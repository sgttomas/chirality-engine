//! The snapshot an application reads, and the event stream that keeps it
//! current. Every change goes through here, so events follow state in order.
//! It holds what every harness shares; each adapter keeps its own supplier
//! state and hands changes in through its [`crate::sink::EventSink`].

#![deny(clippy::await_holding_lock)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

use crate::api::*;
use crate::sink::{RuntimePatch, Update};

#[derive(Default)]
struct State {
    threads: HashMap<ThreadId, (Harness, ThreadSummary)>,
    /// The number of the last event before each thread was first told.
    born: HashMap<ThreadId, u64>,
    requests: Vec<(Harness, PendingRequest)>,
    harnesses: Vec<HarnessState>,
    account: Account,
    models: Vec<Model>,
    projects: Vec<Project>,
    /// The number of the last event sent.
    seq: u64,
}

pub(crate) struct Store {
    state: Mutex<State>,
    events: broadcast::Sender<Numbered>,
}

/// A harness before the engine has looked: not installed, idle, with no actions until its adapter declares them.
fn initial(harness: Harness) -> HarnessState {
    HarnessState { harness, managed: false, install: InstallState::NotInstalled, operation: None, runtime: HarnessRuntime::Idle, running_version: None, pending_restart: false, capabilities: Vec::new() }
}

/// A restart is pending while the version installed is `Ready` and differs from the one running.
pub(crate) fn pending_restart(running: Option<&String>, install: &InstallState) -> bool {
    match (running, install) {
        (Some(running), InstallState::Ready { version, .. }) => running != version,
        _ => false,
    }
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Store {
    pub fn new() -> Store {
        let state = State { harnesses: Harness::ALL.into_iter().map(initial).collect(), ..State::default() };
        Store { state: Mutex::new(state), events: broadcast::channel(4096).0 }
    }

    /// The actions a harness's threads offer, as its adapter declares them; told with its next change.
    pub fn declare(&self, harness: Harness, capabilities: Vec<HarnessAction>) {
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
            account: state.account.clone(),
            models: state.models.clone(),
            projects: state.projects.clone(),
            threads,
            pending: state.requests.iter().map(|(_, r)| r.clone()).collect(),
            seq: state.seq,
        }
    }

    pub fn harness(&self, harness: Harness) -> HarnessState {
        self.state.lock().unwrap().harnesses[harness as usize].clone()
    }

    /// Changes one harness's state, and says so if it changed. A restart is
    /// pending while the version installed is `Ready` and differs from the
    /// one running: an incompatible or failed one is never moved to.
    pub fn change_harness(&self, harness: Harness, change: impl FnOnce(&mut HarnessState)) {
        let mut state = self.state.lock().unwrap();
        self.change_harness_in(&mut state, harness, change);
    }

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

    /// The number of the last event before the thread was first told of.
    pub fn born(&self, id: &ThreadId) -> Option<u64> {
        self.state.lock().unwrap().born.get(id).copied()
    }

    /// Applies an adapter's changes in order, each told as one numbered event.
    pub(crate) fn apply(&self, owner: Harness, updates: Vec<Update>) {
        let mut state = self.state.lock().unwrap();
        for update in updates {
            match update {
                Update::Thread(thread) => {
                    let at = state.seq;
                    state.born.entry(thread.id.clone()).or_insert(at);
                    state.threads.insert(thread.id.clone(), (owner, thread.clone()));
                    self.send(&mut state, Event::Thread { thread });
                }
                Update::ThreadRemoved(thread) => {
                    state.threads.remove(&thread);
                    state.born.remove(&thread);
                    self.send(&mut state, Event::ThreadRemoved { thread });
                }
                Update::Pending(request) => {
                    state.requests.push((owner, request.clone()));
                    self.send(&mut state, Event::Pending { request });
                }
                Update::Resolved(request) => {
                    state.requests.retain(|(_, r)| r.id != request);
                    self.send(&mut state, Event::Resolved { request });
                }
                Update::Stream(event) => self.send(&mut state, event.into()),
                Update::Account(account) => {
                    state.account = account.clone();
                    self.send(&mut state, Event::Account { account });
                }
                Update::Models(models) => {
                    state.models = models.clone();
                    self.send(&mut state, Event::Models { models });
                }
                Update::Runtime(RuntimePatch { runtime, running_version }) => self.change_harness_in(&mut state, owner, |s| {
                    if let Some(runtime) = runtime {
                        s.runtime = runtime;
                    }
                    if let Some(running_version) = running_version {
                        s.running_version = running_version;
                    }
                }),
            }
        }
    }
}

/// The harnesses' part of the store, which managed installs read and change:
/// install state, never threads, requests or the stream's other events.
pub(crate) struct HarnessBoard(Arc<Store>);

impl HarnessBoard {
    pub fn new(store: Arc<Store>) -> HarnessBoard {
        HarnessBoard(store)
    }

    pub fn harness(&self, harness: Harness) -> HarnessState {
        self.0.harness(harness)
    }

    pub fn change_harness(&self, harness: Harness, change: impl FnOnce(&mut HarnessState)) {
        self.0.change_harness(harness, change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sink::StreamEvent;

    #[test]
    fn events_are_numbered_in_order_and_a_snapshot_knows_the_last_it_holds() {
        let store = Store::new();
        let mut events = store.subscribe();
        assert_eq!(store.snapshot().seq, 0);
        store.change_harness(Harness::Codex, |s| s.runtime = HarnessRuntime::Running);
        store.apply(Harness::Codex, vec![Update::Account(Account::SignedOut)]);
        store.apply(Harness::Codex, vec![Update::ThreadRemoved(ThreadId("t".into()))]);
        let seqs: Vec<u64> = std::iter::from_fn(|| events.try_recv().ok()).map(|n| n.seq).collect();
        assert_eq!(seqs, [1, 2, 3]);
        assert_eq!(store.snapshot().seq, 3);
        store.change_harness(Harness::Codex, |s| s.runtime = HarnessRuntime::Running);
        // No change, no event, no number.
        store.apply(Harness::Codex, vec![Update::Runtime(RuntimePatch { runtime: Some(HarnessRuntime::Running), running_version: None })]);
        assert_eq!(store.snapshot().seq, 3);
    }

    #[test]
    fn a_thread_is_born_before_its_first_event_and_requests_keep_their_owner() {
        let store = Store::new();
        store.apply(Harness::Codex, vec![Update::Stream(StreamEvent::TurnStarted { thread: ThreadId("other".into()), turn: TurnId("t".into()) })]);
        let thread = ThreadSummary {
            id: ThreadId("a".into()),
            harness: Some(Harness::ClaudeCode),
            harness_settings: None,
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
    fn declared_actions_are_told_with_the_harness() {
        let store = Store::new();
        store.declare(Harness::Antigravity, vec![HarnessAction::Send]);
        let mut events = store.subscribe();
        store.change_harness(Harness::Antigravity, |s| s.managed = true);
        let Ok(Numbered { event: Event::Harness { state }, .. }) = events.try_recv() else { panic!("a harness event") };
        assert_eq!(state.capabilities, vec![HarnessAction::Send]);
    }
}
