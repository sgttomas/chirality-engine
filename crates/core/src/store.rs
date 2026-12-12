//! The snapshot an application reads, and the event stream that keeps it
//! current. Every change goes through here, so events follow state in order.
//! It holds what every harness shares; each adapter keeps its own supplier
//! state and hands changes in through its [`crate::sink::EventSink`].

#![deny(clippy::await_holding_lock)]

mod queue;

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use tokio::sync::{broadcast, mpsc};

use crate::api::*;
use crate::assignment::{Ended, shape};
use crate::queue::TurnQueue;
use crate::routing::{Change, Routes};
use crate::sink::{RuntimePatch, StreamEvent, Update};

#[derive(Default)]
struct State {
    threads: HashMap<ThreadId, (Harness, ThreadSummary)>,
    /// The number of the last event before each thread was first told.
    born: HashMap<ThreadId, u64>,
    requests: Vec<(Harness, PendingRequest)>,
    harnesses: Vec<HarnessState>,
    projects: Vec<Project>,
    /// The number of the last event before each fence, until it is read.
    fences: HashMap<u64, u64>,
    /// The number of the last event sent.
    seq: u64,
    /// Reports observed by tests. A later turn can finish before its
    /// predecessor's end event reaches the subscriber.
    #[cfg(any(test, feature = "testkit"))]
    owed: HashMap<ThreadId, Vec<(TurnId, Option<ThreadId>)>>,
    /// How many `assign` calls are opening a thread on each harness.
    opening: HashMap<Harness, usize>,
    /// Threads first told while an `assign` opened one on their harness: what
    /// is told of them waits, in order, until it is known whether one is the
    /// assigned thread, so no event of it is told without its assigner.
    holding: HashMap<ThreadId, Harness>,
    held: Vec<(ThreadId, Event)>,
    deliveries_stopped: bool,
}

/// The thread an event tells of, if any.
fn about(event: &Event) -> Option<&ThreadId> {
    match event {
        Event::Thread { thread } => Some(&thread.id),
        Event::ThreadRemoved { thread } | Event::TurnStarted { thread, .. } | Event::TurnEnded { thread, .. } | Event::Item { thread, .. } | Event::ItemDelta { thread, .. } => Some(thread),
        Event::Queued { queued } => Some(&queued.thread),
        Event::Pending { request } => Some(&request.thread),
        Event::Harness { .. } | Event::Projects { .. } | Event::Resolved { .. } | Event::Dequeued { .. } => None,
    }
}

/// While it lives, threads first told on its harness have their events held ([`Store::opening`]).
pub(crate) struct Opening<'a> {
    store: &'a Store,
    harness: Harness,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut state = self.store.state.lock().unwrap();
        let left = state.opening.remove(&self.harness).unwrap_or(1) - 1;
        if left > 0 {
            state.opening.insert(self.harness, left);
            return;
        }
        let harness = self.harness;
        let released: HashSet<ThreadId> = state.holding.iter().filter(|(_, h)| **h == harness).map(|(t, _)| t.clone()).collect();
        state.holding.retain(|t, _| !released.contains(t));
        self.store.release(&mut state, |thread| released.contains(thread), |_| {});
    }
}

pub(crate) struct Store {
    state: Mutex<State>,
    events: broadcast::Sender<Numbered>,
    /// The routing index, which every thread an adapter tells of is recorded in.
    routes: OnceLock<Routes>,
    /// What waits for a thread's running turn to end, told of each turn and thread as they are applied.
    turns: TurnQueue,
    /// Each turn that ends, told to the assignments, which report it where it owes a report.
    ended: mpsc::UnboundedSender<Ended>,
    /// How many turn ends have been told so, for tests to wait on.
    #[cfg(any(test, feature = "testkit"))]
    pub told_ends: std::sync::atomic::AtomicUsize,
    ended_receiver: Mutex<Option<mpsc::UnboundedReceiver<Ended>>>,
}

/// A harness before the engine has looked: not installed, idle, with no actions until its adapter declares them, no version record until the installs give it, and no account or models until its supplier tells them.
fn initial(harness: Harness) -> HarnessState {
    HarnessState {
        harness,
        managed: false,
        install: InstallState::NotInstalled,
        operation: None,
        runtime: HarnessRuntime::Idle,
        running_version: None,
        pending_restart: false,
        capabilities: HarnessCapabilities::default(),
        minimum_version: String::new(),
        tested_version: String::new(),
        account: Account::Unknown,
        models: Vec::new(),
    }
}

/// A restart is pending while the version installed is `Ready` and differs from the one running.
pub fn pending_restart(running: Option<&String>, install: &InstallState) -> bool {
    match (running, install) {
        (Some(running), InstallState::Ready { version, .. }) => running != version,
        _ => false,
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Store {
    pub fn new() -> Store {
        let state = State { harnesses: Harness::ALL.into_iter().map(initial).collect(), ..State::default() };
        let (ended, receiver) = mpsc::unbounded_channel();
        Store {
            state: Mutex::new(state),
            events: broadcast::channel(4096).0,
            routes: OnceLock::new(),
            turns: TurnQueue::new(),
            ended,
            ended_receiver: Mutex::new(Some(receiver)),
            #[cfg(any(test, feature = "testkit"))]
            told_ends: Default::default(),
        }
    }

    /// Each turn that ends from now on, once: for the one task that reports them.
    pub fn turn_ends(&self) -> Option<mpsc::UnboundedReceiver<Ended>> {
        self.ended_receiver.lock().unwrap().take()
    }

    pub fn turns(&self) -> &TurnQueue {
        &self.turns
    }

    /// Records every thread told from now on in `routes`.
    pub fn route_with(&self, routes: Routes) {
        let _ = self.routes.set(routes);
    }

    /// The harness the routing index routes a thread to.
    pub fn routed(&self, id: &ThreadId) -> Option<Harness> {
        self.routes.get()?.harness(id)
    }

    /// Records a route as an earlier run would have.
    #[cfg(feature = "testkit")]
    pub fn record_route(&self, harness: Harness, thread: ThreadSummary) {
        self.routes.get().expect("an assembled engine routes").apply(vec![Change::Record(harness, Box::new(thread))]);
    }

    /// The thread that assigned this one, and whether it has closed the assignment.
    pub fn assignment(&self, id: &ThreadId) -> (Option<ThreadId>, bool) {
        self.routes.get().map_or((None, false), |r| r.assignment(id))
    }

    /// Records that `by` assigned the thread, and tells the thread so.
    /// Records that `by` assigned the thread, under `title` where it has none,
    /// and tells the thread so: what was held of it is told now, with both.
    pub fn assigned(&self, id: &ThreadId, by: &ThreadId, title: Option<String>) {
        self.routes.get().expect("an assembled engine routes").apply(vec![Change::Assigned(id.clone(), by.clone(), title.clone())]);
        let mut state = self.state.lock().unwrap();
        let Some((_, thread)) = state.threads.get_mut(id) else { return };
        thread.assigned_by = Some(by.clone());
        thread.title = thread.title.take().or(title.clone());
        let thread = thread.clone();
        let patch = |event: &mut Event| {
            if let Event::Thread { thread } = event {
                thread.assigned_by = Some(by.clone());
                thread.title = thread.title.take().or(title.clone());
            }
        };
        match state.holding.remove(id) {
            Some(_) => self.release(&mut state, |thread| thread == id, patch),
            None => self.send(&mut state, Event::Thread { thread }),
        }
    }

    /// The threads whose events are held, and how many events are.
    #[cfg(any(test, feature = "testkit"))]
    pub(crate) fn holding(&self) -> (Vec<ThreadId>, usize) {
        let state = self.state.lock().unwrap();
        (state.holding.keys().cloned().collect(), state.held.len())
    }

    /// Holds what is told of threads first told on `harness` until the guard is dropped, or one is [`Store::assigned`].
    pub(crate) fn opening(&self, harness: Harness) -> Opening<'_> {
        *self.state.lock().unwrap().opening.entry(harness).or_default() += 1;
        Opening { store: self, harness }
    }

    /// Tells, in the order they came, the held events of the threads `of` picks, each as `patch` leaves it.
    fn release(&self, state: &mut State, of: impl Fn(&ThreadId) -> bool, patch: impl Fn(&mut Event)) {
        let (now, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.held).into_iter().partition(|(thread, _)| of(thread));
        state.held = kept;
        for (_, mut event) in now {
            patch(&mut event);
            self.send(state, event);
        }
    }

    /// Tells `event`, or holds it with what is held of its thread.
    fn publish(&self, state: &mut State, event: Event) {
        let thread = about(&event).cloned();
        self.publish_about(state, thread, event);
    }

    /// Tells `event`, which is about `thread`, or holds it with what is held of that thread.
    fn publish_about(&self, state: &mut State, thread: Option<ThreadId>, event: Event) {
        match thread.filter(|thread| state.holding.contains_key(thread)) {
            Some(thread) => state.held.push((thread, event)),
            None => self.send(state, event),
        }
    }

    /// Whether the thread's assignment was found from its first message and its close is not yet read.
    pub(crate) fn unconfirmed(&self, id: &ThreadId) -> bool {
        self.routes.get().is_some_and(|r| r.unconfirmed(id))
    }

    /// Records the assignment found from the thread's first message, which was not closed.
    pub(crate) fn confirmed(&self, id: &ThreadId) {
        self.routes.get().expect("an assembled engine routes").apply(vec![Change::Confirmed(id.clone())]);
    }

    /// Records that the thread's assignment is closed.
    pub fn closed(&self, id: &ThreadId) {
        self.routes.get().expect("an assembled engine routes").apply(vec![Change::Closed(id.clone())]);
    }

    /// Writes what the routing index could not write before.
    pub fn save_routes(&self) {
        self.routes.get().iter().for_each(|routes| routes.save());
    }

    /// Each harness's threads in `project`, as the routing index recorded them.
    pub fn recorded(&self, project: &ProjectId) -> Vec<(Harness, ThreadSummary)> {
        self.routes.get().map(|r| r.recorded(project)).unwrap_or_default()
    }

    /// The points the threads in `project` whose suppliers have not made them yet were forked at.
    pub fn forks(&self, project: &ProjectId) -> Vec<(Harness, ThreadId, crate::sink::ForkPoint)> {
        self.routes.get().map(|r| r.forks(project)).unwrap_or_default()
    }

    /// What a harness's threads offer, as its adapter declares it; told with its next change.
    pub fn declare(&self, harness: Harness, capabilities: HarnessCapabilities) {
        self.state.lock().unwrap().harnesses[harness as usize].capabilities = capabilities;
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Numbered> {
        self.events.subscribe()
    }

    /// Numbers an event and sends it, under the state's lock, so the numbers
    /// follow the order of the changes and a snapshot knows the last it holds.
    fn send(&self, state: &mut State, event: Event) {
        state.seq += 1;
        let _ = self.events.send(Numbered { seq: state.seq, event });
    }

    /// Holds the store as a long read would, until the guard is dropped.
    #[cfg(any(test, feature = "testkit"))]
    pub fn busy(&self) -> impl Drop + '_ {
        self.state.lock().unwrap()
    }

    /// The number of the last event sent.
    pub fn seq(&self) -> u64 {
        self.state.lock().unwrap().seq
    }

    pub fn snapshot(&self) -> Snapshot {
        let state = self.state.lock().unwrap();
        let mut threads: Vec<ThreadSummary> = state.threads.values().map(|(_, t)| t.clone()).collect();
        threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        Snapshot {
            harnesses: state.harnesses.clone(),
            projects: state.projects.clone(),
            threads,
            pending: state.requests.iter().map(|(_, r)| r.clone()).collect(),
            queued: self.turns.personal(),
            seq: state.seq,
        }
    }

    pub fn harness(&self, harness: Harness) -> HarnessState {
        self.state.lock().unwrap().harnesses[harness as usize].clone()
    }

    /// Changes one harness's state, and says so if it changed. A restart is
    /// pending while the version installed is `Ready` and differs from the
    /// one running: an incompatible or failed one is never moved to.
    fn change_harness_in(&self, state: &mut State, harness: Harness, change: impl FnOnce(&mut HarnessState)) {
        let entry = &mut state.harnesses[harness as usize];
        let before = entry.clone();
        change(entry);
        entry.pending_restart = pending_restart(entry.running_version.as_ref(), &entry.install);
        if *entry != before {
            let event = Event::Harness { state: entry.clone() };
            self.send(state, event);
        }
    }

    pub fn projects(&self) -> Vec<Project> {
        self.state.lock().unwrap().projects.clone()
    }

    pub fn set_projects(&self, projects: Vec<Project>) {
        let mut state = self.state.lock().unwrap();
        state.projects = projects.clone();
        self.send(&mut state, Event::Projects { projects });
    }

    pub fn summary(&self, id: &ThreadId) -> Option<ThreadSummary> {
        self.state.lock().unwrap().threads.get(id).map(|(_, t)| t.clone())
    }

    /// The harness whose adapter told of the request.
    pub fn request_owner(&self, id: &RequestId) -> Option<Harness> {
        self.state.lock().unwrap().requests.iter().find(|(_, r)| &r.id == id).map(|(h, _)| *h)
    }

    /// The number of the last event before a fence, once; `None` for a fence not applied or already read.
    pub fn take_fence(&self, id: u64) -> Option<u64> {
        self.state.lock().unwrap().fences.remove(&id)
    }

    /// The number of the last event before the thread was first told of.
    pub fn born(&self, id: &ThreadId) -> Option<u64> {
        self.state.lock().unwrap().born.get(id).copied()
    }

    /// Tells the turn-delivery queue of a turn's start or end before anyone
    /// hears of it, and the assignments of its end; and shapes an item as
    /// every harness's are (another thread's mark read, the engine's own tools named).
    fn turned(&self, state: &mut State, event: &mut StreamEvent) {
        match event {
            StreamEvent::TurnStarted { thread, turn } => self.dequeued(state, thread, self.turns.started(thread, turn)),
            StreamEvent::SupplierTurnStarted { thread, turn } => self.turns.supplier_started(thread, turn),
            StreamEvent::TurnEnded { thread, turn, state: ending } => {
                let owed = self.turns.ended(thread, turn);
                #[cfg(any(test, feature = "testkit"))]
                state.owed.entry(thread.clone()).or_default().push((turn.clone(), owed.clone()));
                let _ = self.ended.send(Ended { thread: thread.clone(), turn: turn.clone(), state: ending.clone(), owed });
                #[cfg(any(test, feature = "testkit"))]
                self.told_ends.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            StreamEvent::Item { item, .. } => shape(item),
            StreamEvent::ItemDelta { .. } => {}
        }
    }

    /// The thread the thread's last ended turn owes a report.
    #[cfg(test)]
    pub fn owed(&self, thread: &ThreadId) -> Option<ThreadId> {
        self.state.lock().unwrap().owed.get(thread).and_then(|ends| ends.last()).and_then(|(_, owed)| owed.clone())
    }

    #[cfg(feature = "testkit")]
    pub fn take_owed(&self, thread: &ThreadId, turn: &TurnId) -> Option<ThreadId> {
        let mut state = self.state.lock().unwrap();
        let ends = state.owed.get_mut(thread).expect("the thread has ended a turn");
        let index = ends.iter().position(|(id, _)| id == turn).expect("the observed turn has ended");
        ends.remove(index).1
    }

    /// Applies an adapter's changes in order, each told as one numbered event,
    /// then records in the routing index what they did to threads in the
    /// projects the engine has. A thread that leaves with its project keeps its route.
    pub(crate) fn apply(&self, owner: Harness, updates: Vec<Update>) {
        let mut state = self.state.lock().unwrap();
        let mut routing = Vec::new();
        let has = |state: &State, project: &ProjectId| state.projects.iter().any(|p| &p.id == project);
        for update in updates {
            match update {
                Update::Thread(mut thread) => {
                    // Who assigned a thread is the engine's to know: its supplier tells only of an
                    // assignment made before the routing index kept them, which is kept from now on.
                    let recorded = self.routes.get().and_then(|r| r.assignment(&thread.id).0);
                    let recovered = thread.assigned_by.take().filter(|_| recorded.is_none());
                    thread.assigned_by = recorded.or(recovered.clone());
                    thread.title = thread.title.take().or_else(|| self.routes.get().and_then(|r| r.title(&thread.id)));
                    if has(&state, &thread.project) {
                        routing.push(Change::Record(owner, Box::new(thread.clone())));
                        routing.extend(recovered.map(|by| Change::Recovered(thread.id.clone(), by)));
                    }
                    let at = state.seq;
                    state.born.entry(thread.id.clone()).or_insert(at);
                    if !state.threads.contains_key(&thread.id) && state.opening.contains_key(&owner) {
                        state.holding.insert(thread.id.clone(), owner);
                    }
                    state.threads.insert(thread.id.clone(), (owner, thread.clone()));
                    self.publish(&mut state, Event::Thread { thread });
                }
                Update::ThreadRemoved(thread) => {
                    if state.threads.get(&thread).is_some_and(|(_, t)| has(&state, &t.project)) {
                        routing.push(Change::Forget(thread.clone()));
                    }
                    state.threads.remove(&thread);
                    state.born.remove(&thread);
                    #[cfg(any(test, feature = "testkit"))]
                    state.owed.remove(&thread);
                    self.dequeued(&mut state, &thread, self.turns.archived(&thread));
                    self.publish(&mut state, Event::ThreadRemoved { thread });
                }
                Update::Pending(request) => {
                    state.requests.push((owner, request.clone()));
                    self.publish(&mut state, Event::Pending { request });
                }
                Update::Resolved(request) => {
                    // Told after its request, which may be held with its thread.
                    let thread = state.requests.iter().find(|(_, r)| r.id == request).map(|(_, r)| r.thread.clone());
                    state.requests.retain(|(_, r)| r.id != request);
                    self.publish_about(&mut state, thread, Event::Resolved { request });
                }
                Update::Stream(mut event) => {
                    self.turned(&mut state, &mut event);
                    self.publish(&mut state, event.into());
                }
                Update::Account(account) => self.change_harness_in(&mut state, owner, |s| s.account = account),
                Update::Models(models) => self.change_harness_in(&mut state, owner, |s| s.models = models),
                Update::Runtime(RuntimePatch { runtime, running_version }) => self.change_harness_in(&mut state, owner, |s| {
                    s.runtime = runtime.unwrap_or_else(|| s.runtime.clone());
                    s.running_version = running_version.unwrap_or_else(|| s.running_version.clone());
                }),
                Update::Install(change) => self.change_harness_in(&mut state, owner, |s| change.apply(s)),
                Update::Fence(id) => {
                    let at = state.seq;
                    state.fences.insert(id, at);
                }
                Update::Fork(thread, point) => {
                    if state.threads.get(&thread).is_some_and(|(_, t)| has(&state, &t.project)) {
                        routing.push(Change::Fork(thread, point));
                    }
                }
            }
        }
        drop(state);
        if let Some(routes) = self.routes.get().filter(|_| !routing.is_empty()) {
            routes.apply(routing);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sink::InstallChange;

    #[test]
    fn events_are_numbered_in_order_and_a_snapshot_knows_the_last_it_holds() {
        let store = Store::new();
        let mut events = store.subscribe();
        assert_eq!(store.snapshot().seq, 0);
        let running = || vec![Update::Runtime(RuntimePatch { runtime: Some(HarnessRuntime::Running), running_version: None })];
        store.apply(Harness::Codex, running());
        store.apply(Harness::Codex, vec![Update::Account(Account::SignedOut)]);
        store.apply(Harness::Codex, vec![Update::ThreadRemoved(ThreadId("t".into()))]);
        let seqs: Vec<u64> = std::iter::from_fn(|| events.try_recv().ok()).map(|n| n.seq).collect();
        assert_eq!(seqs, [1, 2, 3]);
        assert_eq!(store.snapshot().seq, 3);
        // No change, no event, no number.
        store.apply(Harness::Codex, running());
        store.apply(Harness::Codex, vec![Update::Runtime(RuntimePatch { runtime: None, running_version: Some(None) })]);
        assert_eq!(store.snapshot().seq, 3);
        store.apply(Harness::Codex, vec![Update::Runtime(RuntimePatch { runtime: None, running_version: Some(Some("1".into())) })]);
        assert_eq!((store.harness(Harness::Codex).runtime, store.harness(Harness::Codex).running_version), (HarnessRuntime::Running, Some("1".into())), "each field the patch leaves out stays");
    }

    #[test]
    fn a_new_threads_events_wait_while_any_assignment_opens_on_its_harness() {
        let store = Store::new();
        let mut events = store.subscribe();
        let (first, second) = (store.opening(Harness::Codex), store.opening(Harness::Codex));
        let thread = ThreadSummary { id: ThreadId("w".into()), harness: Harness::Codex, project: ProjectId("p".into()), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 1, settings: None };
        store.apply(Harness::Codex, vec![Update::Thread(thread)]);
        drop(first);
        assert!(events.try_recv().is_err(), "held while the other assignment opens");
        drop(second);
        assert!(matches!(events.try_recv().map(|n| n.event), Ok(Event::Thread { thread }) if thread.id.0 == "w"));
        store.apply(Harness::Codex, vec![Update::Stream(StreamEvent::TurnStarted { thread: ThreadId("w".into()), turn: TurnId("u".into()) })]);
        assert!(matches!(events.try_recv().map(|n| n.event), Ok(Event::TurnStarted { .. })), "once released, its events are told as they come");
        // Events about no thread are never held.
        let unheld = [Event::Projects { projects: vec![] }, Event::Resolved { request: RequestId("r".into()) }];
        assert!(unheld.iter().all(|e| about(e).is_none()));
    }

    #[test]
    fn a_held_requests_resolution_is_told_after_it_and_the_snapshot_agrees() {
        let store = Store::new();
        let mut events = store.subscribe();
        let holding = store.opening(Harness::ClaudeCode);
        let thread = ThreadSummary { id: ThreadId("w".into()), harness: Harness::ClaudeCode, project: ProjectId("p".into()), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 1, settings: None };
        let request = PendingRequest { id: RequestId("r".into()), thread: thread.id.clone(), request: Request::Permissions { reason: None } };
        store.apply(Harness::ClaudeCode, vec![Update::Thread(thread), Update::Pending(request), Update::Resolved(RequestId("r".into()))]);
        assert!(events.try_recv().is_err(), "all held while the assignment opens");
        assert_eq!(store.holding(), (vec![ThreadId("w".into())], 3));
        drop(holding);
        assert_eq!(store.holding(), (Vec::new(), 0));
        let told: Vec<&str> = std::iter::from_fn(|| events.try_recv().ok())
            .map(|n| match n.event {
                Event::Thread { .. } => "thread",
                Event::Pending { .. } => "pending",
                Event::Resolved { .. } => "resolved",
                _ => "other",
            })
            .collect();
        assert_eq!(told, ["thread", "pending", "resolved"]);
        assert!(store.snapshot().pending.is_empty(), "a subscriber that applies them ends where the snapshot is");
        // A request of a thread not held is resolved at once.
        store.apply(Harness::ClaudeCode, vec![Update::Resolved(RequestId("gone".into()))]);
        assert!(matches!(events.try_recv().map(|n| n.event), Ok(Event::Resolved { .. })));
    }

    #[test]
    fn a_thread_is_born_before_its_first_event_and_requests_keep_their_owner() {
        let store = Store::new();
        store.apply(Harness::Codex, vec![Update::Stream(StreamEvent::TurnStarted { thread: ThreadId("other".into()), turn: TurnId("t".into()) })]);
        let thread = ThreadSummary {
            id: ThreadId("a".into()),
            harness: Harness::ClaudeCode,
            project: ProjectId("p".into()),
            title: None,
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: None,
            subagent: None,
            assigned_by: None,
            updated_at: 1,
            settings: None,
        };
        store.apply(Harness::ClaudeCode, vec![Update::Thread(thread.clone()), Update::Thread(thread)]);
        assert_eq!(store.born(&ThreadId("a".into())), Some(1));
        let request = PendingRequest { id: RequestId("r".into()), thread: ThreadId("a".into()), request: Request::Permissions { reason: None } };
        store.apply(Harness::ClaudeCode, vec![Update::Pending(request)]);
        assert_eq!(store.request_owner(&RequestId("r".into())), Some(Harness::ClaudeCode));
        store.apply(Harness::ClaudeCode, vec![Update::Resolved(RequestId("r".into())), Update::ThreadRemoved(ThreadId("a".into()))]);
        assert_eq!((store.request_owner(&RequestId("r".into())), store.born(&ThreadId("a".into()))), (None, None));
        assert!(store.snapshot().threads.is_empty());
    }

    #[test]
    fn an_account_and_models_are_their_harnesses_and_told_with_it() {
        let store = Store::new();
        let mut events = store.subscribe();
        let model = Model { id: "m".into(), name: "M".into(), efforts: vec![], default_effort: None, is_default: true };
        store.apply(Harness::ClaudeCode, vec![Update::Account(Account::SignedOut), Update::Models(vec![model.clone()])]);
        let told: Vec<(Harness, Account, usize)> = std::iter::from_fn(|| events.try_recv().ok())
            .map(|n| match n.event {
                Event::Harness { state } => (state.harness, state.account, state.models.len()),
                other => panic!("a harness event, not {other:?}"),
            })
            .collect();
        assert_eq!(told, [(Harness::ClaudeCode, Account::SignedOut, 0), (Harness::ClaudeCode, Account::SignedOut, 1)]);
        let snapshot = store.snapshot();
        assert_eq!((&snapshot.harnesses[Harness::ClaudeCode as usize].models, &snapshot.harnesses[Harness::Codex as usize].account), (&vec![model], &Account::Unknown), "another harness's are its own");
        store.apply(Harness::ClaudeCode, vec![Update::Account(Account::SignedOut)]);
        assert!(events.try_recv().is_err(), "an unchanged account tells nothing");
    }

    #[test]
    fn declared_actions_are_told_with_the_harness() {
        let store = Store::new();
        store.declare(Harness::Antigravity, HarnessCapabilities { actions: vec![HarnessAction::Send], settings: vec![HarnessSetting::Model], tool_pre_approval: false, external_mcp_auth: false });
        let mut events = store.subscribe();
        store.apply(Harness::Antigravity, vec![Update::Install(InstallChange::new(|s| s.managed = true))]);
        let Ok(Numbered { event: Event::Harness { state }, .. }) = events.try_recv() else { panic!("a harness event") };
        assert_eq!((state.capabilities.actions, state.capabilities.settings), (vec![HarnessAction::Send], vec![HarnessSetting::Model]));
    }

    #[test]
    fn an_install_change_keeps_to_the_install_and_a_fence_is_read_once() {
        let store = Store::new();
        store.apply(Harness::Codex, vec![Update::Install(InstallChange::new(|s| {
            s.managed = true;
            s.runtime = HarnessRuntime::Running;
            s.capabilities.actions = vec![HarnessAction::Send];
        }))]);
        let state = store.harness(Harness::Codex);
        assert!(state.managed);
        assert_eq!((state.runtime, state.capabilities), (HarnessRuntime::Idle, HarnessCapabilities::default()), "the installs set no runtime and no actions");
        store.apply(Harness::Codex, vec![Update::Fence(7)]);
        assert_eq!(store.take_fence(7), Some(1));
        assert_eq!(store.take_fence(7), None);
        assert_eq!(store.seq(), 1, "a fence is told to no one");
    }
}
