//! Translate a supplier's turn into the shared event stream and the open thread view.

#![deny(clippy::await_holding_lock)]
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

use super::invalid;
use crate::api::*;
use super::native_store::NativeStore;
use crate::sink::StreamEvent;
use chirality_engine_core::now;

static NEXT: AtomicU64 = AtomicU64::new(1);
pub fn next_id(prefix: &str) -> String {
    format!("{prefix}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// A request asked of the person: its thread, the turn whose end withdraws it
/// (none for one asked between turns), and where the answer goes.
type Reply = (ThreadId, Option<TurnId>, Request, oneshot::Sender<Answer>);

#[derive(Default)]
pub struct Replies(Mutex<HashMap<RequestId, Reply>>);

impl Replies {
    /// A request waiting for the person's answer, if any.
    #[cfg(any(test, feature = "testkit"))]
    pub fn pending(&self) -> Option<RequestId> {
        self.0.lock().unwrap().keys().next().cloned()
    }

    pub fn answer(&self, id: &RequestId, answer: Answer) -> Result<()> {
        let mut replies = self.0.lock().unwrap();
        let (_, _, request, _) = replies.get(id).ok_or_else(|| invalid("This request has ended."))?;
        let fits = match (request, &answer) {
            (Request::Form { fields, .. }, Answer::Form { values }) => valid_form(fields, values),
            (Request::Form { .. }, Answer::Decline | Answer::Cancel) => true,
            (Request::Choice { options, .. }, Answer::Choice { id }) => options.iter().any(|o| &o.id == id),
            (Request::Question { questions }, Answer::Answers { answers }) => {
                questions.len() == answers.len()
                    && questions
                        .iter()
                        .all(|q| answers.iter().any(|(id, text)| *id == q.id && (q.free_text || q.options.contains(text))))
            }
            (Request::Question { .. }, Answer::Decline | Answer::Cancel) => true,
            _ => false,
        };
        if !fits {
            return Err(invalid("That answer does not fit this request."));
        }
        let (_, _, _, tx) = replies.remove(id).unwrap();
        tx.send(answer).map_err(|_| invalid("This request has ended."))
    }
}

fn offered_ids(choices: &[HarnessChoice], ids: &[String]) -> bool {
    ids.iter().collect::<HashSet<_>>().len() == ids.len() && ids.iter().all(|id| choices.iter().any(|choice| &choice.id == id))
}

pub fn valid_form(fields: &[FormField], values: &BTreeMap<String, FormValue>) -> bool {
    if values.keys().any(|key| !fields.iter().any(|f| &f.id == key)) {
        return false;
    }
    fields.iter().all(|field| {
        let Some(value) = values.get(&field.id) else { return !field.required };
        match (&field.input, value) {
            (FormInput::Text, FormValue::Text { .. }) => true,
            (FormInput::One { choices } | FormInput::OneOrText { choices }, FormValue::One { id }) => choices.iter().any(|choice| &choice.id == id),
            (FormInput::Many { choices, min, max }, FormValue::Many { ids }) => {
                ids.len() >= *min as usize && max.is_none_or(|limit| ids.len() <= limit as usize) && offered_ids(choices, ids)
            }
            (FormInput::OneOrText { .. } | FormInput::ManyOrText { .. }, FormValue::Text { value }) => !value.trim().is_empty(),
            (FormInput::ManyOrText { choices }, FormValue::Many { ids }) => !ids.is_empty() && offered_ids(choices, ids),
            (FormInput::ManyOrText { choices }, FormValue::ManyWithText { ids, text }) => {
                !ids.is_empty() && !text.trim().is_empty() && offered_ids(choices, ids)
            }
            (FormInput::Boolean, FormValue::Boolean { .. }) => true,
            (FormInput::Number { integer, min, max }, FormValue::Number { value }) => crate::elicitation::number(value).is_some_and(|n| {
                let at = n.as_f64().unwrap_or(f64::NAN);
                (!integer || !n.is_f64()) && min.is_none_or(|min| at >= min) && max.is_none_or(|max| at <= max)
            }),
            _ => false,
        }
    })
}

pub struct Live {
    pub turns: Vec<Turn>,
    pub ready: tokio::sync::watch::Sender<bool>,
}

impl Live {
    /// Whether a turn runs: the last, or one its supplier began beside the engine's.
    pub fn running(&self) -> bool {
        self.turns.iter().rev().any(|t| t.state == TurnState::Running)
    }

    /// Whether a turn its supplier began by itself, which no message began, runs.
    pub fn supplier_running(&self) -> bool {
        self.turns.iter().rev().any(|t| t.state == TurnState::Running && !matches!(t.items.first(), Some(Item { body: ItemBody::UserMessage { .. }, .. })))
    }

    /// Whether a turn a message began runs.
    pub fn engine_running(&self) -> bool {
        self.turns.iter().rev().any(|t| t.state == TurnState::Running && matches!(t.items.first(), Some(Item { body: ItemBody::UserMessage { .. }, .. })))
    }

    fn runs(&self, turn: &TurnId) -> bool {
        self.turns.iter().rev().any(|t| &t.id == turn && t.state == TurnState::Running)
    }
}

/// Once no turn its supplier began by itself runs in `live`: a message then begins a turn of its own.
pub async fn supplier_idle(live: &Mutex<Live>) {
    let mut changed = live.lock().unwrap().ready.subscribe();
    // The live view owns the sender, so while it is held here the wait can end only by a change.
    while live.lock().unwrap().supplier_running() && changed.changed().await.is_ok() {}
}

/// What the person must answer on `thread` among `replies`, most needed first: none when nothing waits.
fn waiting(replies: &HashMap<RequestId, Reply>, thread: &ThreadId) -> Option<ThreadStatus> {
    let need = |r: &Request| if matches!(r, Request::Form { .. } | Request::Question { .. }) { ThreadStatus::NeedsAnswer } else { ThreadStatus::NeedsApproval };
    replies.values().filter(|(t, _, _, _)| t == thread).map(|(_, _, r, _)| need(r)).min_by_key(|s| matches!(s, ThreadStatus::NeedsAnswer))
}

#[derive(Clone)]
pub struct TurnOutput {
    store: Arc<NativeStore>,
    live: Arc<Mutex<Live>>,
    replies: Arc<Replies>,
    thread: ThreadId,
    turn: TurnId,
}

impl TurnOutput {
    pub fn turn_id(&self) -> &TurnId {
        &self.turn
    }

    /// Waits while the core holds a full queue of changes: a supplier's next
    /// frame is taken in once there is room for what it says.
    pub async fn ready(&self) {
        self.store.ready(crate::ports::owner(&self.thread)).await
    }

    pub fn begin(store: Arc<NativeStore>, live: Arc<Mutex<Live>>, replies: Arc<Replies>, thread: ThreadId, message: Message) -> Result<Self> {
        let item = Item {
            id: ItemId(next_id("user")),
            done: true,
            body: ItemBody::UserMessage {
                text: message.text,
                attachments: message.attachments,
                workflow: message.workflow,
                threads: message.threads,
                from: None,
            },
        };
        Self::begin_with(Host { store, live, replies, thread }, Some(item), false)
    }

    /// A turn that begins with `first`, or, one its supplier began, with
    /// nothing the person sent; `beside` the engine's turn running, one its
    /// supplier began first though the engine's began before it was told.
    fn begin_with(host: Host, first: Option<Item>, beside: bool) -> Result<Self> {
        let Host { store, live, replies, thread } = host;
        let mut view = live.lock().unwrap();
        if view.running() != beside {
            return Err(invalid("A turn is already running."));
        }
        // A resumed history may use different turn identifiers or have come from a prior engine.
        let turn = std::iter::repeat_with(|| TurnId(next_id("turn"))).find(|candidate| !view.turns.iter().any(|t| t.id == *candidate)).expect("an unused turn id");
        if !beside {
            view.ready.send_replace(false);
        }
        view.turns.push(Turn {
            id: turn.clone(),
            items: first.iter().cloned().collect(),
            state: TurnState::Running,
        });
        store.change_native(&thread, |t| {
            t.status = ThreadStatus::Working;
            t.updated_at = now();
        });
        let started = match first {
            Some(_) => StreamEvent::TurnStarted { thread: thread.clone(), turn: turn.clone() },
            None => StreamEvent::SupplierTurnStarted { thread: thread.clone(), turn: turn.clone() },
        };
        store.emit(started);
        // A turn its supplier began has no first item.
        let told = first.map(|item| StreamEvent::Item { thread: thread.clone(), turn: turn.clone(), item });
        told.into_iter().for_each(|event| store.emit(event));
        drop(view);
        Ok(Self {
            store,
            live,
            replies,
            thread,
            turn,
        })
    }

    fn current<'a>(&self, view: &'a mut Live) -> Option<&'a mut Turn> {
        view.turns.iter_mut().rev().find(|t| t.id == self.turn && t.state == TurnState::Running)
    }

    /// Its supplier has made the thread this turn is in, a fork until now:
    /// where it was forked is its supplier's to keep from now on.
    pub fn made(&self) {
        self.store.fork_point(&self.thread, None);
    }

    /// Called by a supplier after its prompt has gone to the runtime; a Stop can now target it.
    pub fn started(&self) {
        let mut live = self.live.lock().unwrap();
        if self.current(&mut live).is_some() {
            live.ready.send_replace(true);
        }
    }

    pub fn item(&self, item: Item) {
        let mut view = self.live.lock().unwrap();
        let Some(turn) = self.current(&mut view) else { return };
        if let Some(old) = turn.items.iter_mut().find(|i| i.id == item.id) {
            *old = item.clone();
        } else {
            turn.items.push(item.clone());
        }
        self.store.emit(StreamEvent::Item {
            thread: self.thread.clone(),
            turn: self.turn.clone(),
            item,
        });
    }

    /// `item` as it is now, in this turn whether or not it still runs: a
    /// supplier tells of work a turn started after that turn has ended.
    pub fn revise(&self, item: Item) {
        let mut view = self.live.lock().unwrap();
        let Some(turn) = view.turns.iter_mut().find(|t| t.id == self.turn) else { return };
        match turn.items.iter_mut().find(|i| i.id == item.id) {
            Some(old) => *old = item.clone(),
            None => turn.items.push(item.clone()),
        }
        self.store.emit(StreamEvent::Item { thread: self.thread.clone(), turn: self.turn.clone(), item });
    }

    /// What a session needs to begin turns and ask the person outside this turn.
    pub fn host(&self) -> Host {
        Host { store: self.store.clone(), live: self.live.clone(), replies: self.replies.clone(), thread: self.thread.clone() }
    }

    pub fn delta(&self, id: ItemId, kind: TextKind, text: String) {
        let mut view = self.live.lock().unwrap();
        let Some(turn) = self.current(&mut view) else { return };
        let pos = turn.items.iter().position(|i| i.id == id).unwrap_or_else(|| {
            let body = match kind {
                TextKind::AgentMessage => ItemBody::AgentMessage { text: String::new(), phase: None },
                TextKind::Reasoning => ItemBody::Reasoning { summary: String::new() },
                TextKind::Command => ItemBody::Command {
                    command: String::new(),
                    cwd: Default::default(),
                    output: String::new(),
                    exit_code: None,
                    status: None,
                },
                TextKind::Plan => ItemBody::Plan { steps: vec![] },
            };
            turn.items.push(Item {
                id: id.clone(),
                body,
                done: false,
            });
            turn.items.len() - 1
        });
        match &mut turn.items[pos].body {
            ItemBody::AgentMessage { text: current, .. } | ItemBody::Reasoning { summary: current } | ItemBody::Command { output: current, .. } => {
                current.push_str(&text)
            }
            _ => {}
        }
        self.store.emit(StreamEvent::ItemDelta {
            thread: self.thread.clone(),
            turn: self.turn.clone(),
            item: id,
            kind,
            text,
        });
    }

    pub async fn ask(&self, request: Request) -> Result<Answer> {
        self.host().asked(request, Some(self.turn.clone())).await
    }

    pub fn finish(&self, state: TurnState, settings: TurnSettings) {
        let mut view = self.live.lock().unwrap();
        let Some(turn) = self.current(&mut view) else { return };
        turn.state = state.clone();
        // A subagent its supplier still runs goes on after the turn that started it.
        let unfinished = |item: &Item| !item.done && !matches!(item.body, ItemBody::NativeSubagent { status: NativeSubagentStatus::Running, .. });
        for item in turn.items.iter_mut().filter(|item| unfinished(item)) {
            item.done = true;
            self.store.emit(StreamEvent::Item {
                thread: self.thread.clone(),
                turn: self.turn.clone(),
                item: item.clone(),
            });
        }
        view.ready.send_replace(true);
        // A process may exit before answering or withdrawing a request; one asked between turns is not this turn's.
        let mut replies = self.replies.0.lock().unwrap();
        replies.retain(|id, (thread, turn, _, _)| {
            if *thread == self.thread && turn.as_ref() == Some(&self.turn) {
                self.store.resolve_native(thread, id);
                false
            } else {
                true
            }
        });
        let open = waiting(&replies, &self.thread);
        drop(replies);
        let still = view.running();
        self.store.change_native(&self.thread, |t| {
            t.settings = Some(settings);
            t.status = match (open, &state) {
                (Some(open), _) => open,
                // The engine's turn its supplier began this one beside goes on.
                _ if still => ThreadStatus::Working,
                (None, TurnState::Failed { message }) => ThreadStatus::Failed { message: message.clone() },
                (None, _) => ThreadStatus::Idle,
            };
            t.unread = true;
            t.updated_at = now();
        });
        self.store.emit(StreamEvent::TurnEnded {
            thread: self.thread.clone(),
            turn: self.turn.clone(),
            state,
        });
    }
}

/// A session's thread: where it begins turns and asks the person, in a turn or between turns.
#[derive(Clone)]
pub struct Host {
    store: Arc<NativeStore>,
    live: Arc<Mutex<Live>>,
    replies: Arc<Replies>,
    thread: ThreadId,
}

/// Who asks the person: a running turn, or its thread between turns.
#[derive(Clone)]
pub enum Asker {
    Turn(TurnOutput),
    Between(Host),
}

impl Asker {
    pub async fn ask(&self, request: Request) -> Result<Answer> {
        match self {
            Asker::Turn(out) => out.ask(request).await,
            Asker::Between(host) => host.ask(request).await,
        }
    }
}

impl Host {
    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    /// Each change of whether the thread's turn can be stopped, begun or ended.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<bool> {
        self.live.lock().unwrap().ready.subscribe()
    }

    /// A turn its supplier began by itself; none while another runs.
    pub fn begin_own(&self) -> Result<TurnOutput> {
        TurnOutput::begin_with(self.clone(), None, false)
    }

    /// A turn its supplier began by itself before the engine's turn running
    /// now, which its supplier runs after it; none unless that one runs.
    pub fn begin_own_beside(&self) -> Result<TurnOutput> {
        TurnOutput::begin_with(self.clone(), None, true)
    }

    /// Once the turn `turn` no longer runs, whichever turn runs then: what its
    /// supplier says after that turn's end is told after it.
    pub async fn told(&self, turn: Option<&TurnId>) {
        let mut changed = self.changes();
        while turn.is_some_and(|turn| self.live.lock().unwrap().runs(turn)) && changed.changed().await.is_ok() {}
    }

    /// `request` asked of the person, withdrawn when `turn` ends, or, asked
    /// between turns, only when it is answered or its supplier withdraws it.
    pub async fn ask(&self, request: Request) -> Result<Answer> {
        self.asked(request, None).await
    }

    async fn asked(&self, request: Request, turn: Option<TurnId>) -> Result<Answer> {
        let id = RequestId(next_id("harness-request"));
        let (tx, rx) = oneshot::channel();
        {
            let view = self.live.lock().unwrap();
            if turn.as_ref().is_some_and(|turn| !view.runs(turn)) {
                return Err(invalid("This turn has ended."));
            }
            self.replies.0.lock().unwrap().insert(id.clone(), (self.thread.clone(), turn, request.clone(), tx));
            let question = matches!(request, Request::Form { .. } | Request::Question { .. });
            self.store.native_request(PendingRequest { id: id.clone(), thread: self.thread.clone(), request });
            self.store.change_native(&self.thread, |t| t.status = if question { ThreadStatus::NeedsAnswer } else { ThreadStatus::NeedsApproval });
        }
        let _remove = OpenRequest { host: self, id };
        rx.await.map_err(|_| invalid("This request has ended."))
    }
}

/// Dropping a supplier request (Stop, session close, or a withdrawn request) also withdraws it in the UI.
struct OpenRequest<'a> {
    host: &'a Host,
    id: RequestId,
}
impl Drop for OpenRequest<'_> {
    fn drop(&mut self) {
        let host = self.host;
        let view = host.live.lock().unwrap();
        let mut replies = host.replies.0.lock().unwrap();
        replies.remove(&self.id);
        host.store.resolve_native(&host.thread, &self.id);
        let status = waiting(&replies, &host.thread).or_else(|| view.running().then_some(ThreadStatus::Working));
        // A turn that has ended told its own status; one asked between turns leaves its thread as it found it.
        host.store.change_native(&host.thread, |t| {
            if let Some(status) = status {
                t.status = status;
            } else if matches!(t.status, ThreadStatus::NeedsAnswer | ThreadStatus::NeedsApproval) {
                t.status = ThreadStatus::Idle;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A delta for an item not seen yet starts it as its kind says, with no status its supplier did not give.
    #[test]
    fn a_delta_starts_the_item_its_kind_names() {
        let (_core, store) = super::super::native_store::detached();
        let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store, live.clone(), Arc::default(), ThreadId("claudeCode:t".into()), message).unwrap();
        out.delta(ItemId("c".into()), TextKind::Command, "ok".into());
        let body = live.lock().unwrap().turns[0].items.last().unwrap().body.clone();
        assert_eq!(body, ItemBody::Command { command: String::new(), cwd: Default::default(), output: "ok".into(), exit_code: None, status: None });
    }

    fn opened(id: &ThreadId) -> (chirality_engine_core::Observed, Arc<NativeStore>, Arc<Mutex<Live>>, Arc<Replies>) {
        let (core, store) = super::super::native_store::detached();
        store.publish_native(ThreadSummary {
            harness: Harness::ClaudeCode,
            id: id.clone(),
            project: ProjectId("p".into()),
            title: None,
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: None,
            subagent: None,
            assigned_by: None,
            updated_at: 0,
            settings: None,
        });
        let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
        (core, store, live, Arc::default())
    }

    fn said(id: &str, text: &str) -> Item {
        Item { id: ItemId(id.into()), body: ItemBody::AgentMessage { text: text.into(), phase: None }, done: true }
    }

    fn settled() -> TurnSettings {
        TurnSettings { access: Access::Unknown, values: Default::default() }
    }

    #[test]
    fn an_item_of_an_ended_turn_is_told_again_and_a_turn_of_the_suppliers_own_begins_once_none_runs() {
        let id = ThreadId("claudeCode:t".into());
        let (_core, store, live, replies) = opened(&id);
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store, live.clone(), replies, id, message).unwrap();
        let host = out.host();
        assert_eq!(host.begin_own().err(), Some(invalid("A turn is already running.")));
        out.finish(TurnState::Completed, settled());
        out.revise(said("s", "one"));
        out.revise(said("s", "two"));
        assert_eq!(live.lock().unwrap().turns[0].items[1..], [said("s", "two")], "added, then changed in place");
        host.begin_own().unwrap();
        let view = live.lock().unwrap();
        assert!(view.running() && view.turns[1].items.is_empty(), "a turn no one sent a message to");
    }

    /// A turn its supplier began beside the engine's ends on its own: the
    /// engine's goes on, its thread working, and once it ends the thread is idle.
    #[test]
    fn a_turn_its_supplier_began_beside_the_engines_ends_on_its_own() {
        let id = ThreadId("claudeCode:t".into());
        let (core, store, live, replies) = opened(&id);
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let engine = TurnOutput::begin(store, live.clone(), replies, id.clone(), message).unwrap();
        let host = engine.host();
        assert!(host.begin_own().is_err() && engine.host().begin_own_beside().is_ok_and(|own| {
            own.item(said("o", "Its own."));
            own.finish(TurnState::Failed { message: "It broke.".into() }, settled());
            true
        }));
        assert_eq!(core.summary(&id).unwrap().status, ThreadStatus::Working, "the engine's turn goes on");
        let running = { let view = live.lock().unwrap(); (view.engine_running(), view.supplier_running()) };
        assert_eq!(running, (true, false));
        engine.item(said("m", "Mine."));
        engine.finish(TurnState::Completed, settled());
        let view = live.lock().unwrap();
        assert_eq!((view.turns[0].items[1].clone(), view.turns[1].items[0].clone()), (said("m", "Mine."), said("o", "Its own.")));
        drop(view);
        assert_eq!(core.summary(&id).unwrap().status, ThreadStatus::Idle);
        assert!(TurnOutput::begin_with(host, None, true).is_err(), "none beside when nothing runs");
    }

    /// A request withdrawn between turns leaves a status that is not a wait on the person as it is.
    #[tokio::test]
    async fn a_request_withdrawn_leaves_a_failed_thread_failed() {
        let id = ThreadId("claudeCode:t".into());
        let (core, store, live, replies) = opened(&id);
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store.clone(), live, replies.clone(), id.clone(), message).unwrap();
        out.finish(TurnState::Completed, settled());
        let asked = tokio::spawn({
            let host = out.host();
            async move { host.ask(Request::Choice { title: "Allow?".into(), detail: None, options: Vec::new() }).await }
        });
        while replies.pending().is_none() {
            tokio::task::yield_now().await;
        }
        let failed = ThreadStatus::Failed { message: "It broke.".into() };
        store.change_native(&id, |t| t.status = failed.clone());
        asked.abort();
        let _ = asked.await;
        assert_eq!((core.summary(&id).unwrap().status, replies.pending()), (failed, None));
    }

    /// A turn its supplier began by itself is told as one: a delivery under way stays the queue's.
    #[test]
    fn a_turn_its_supplier_began_leaves_a_delivery_under_way_as_it_was() {
        let id = ThreadId("claudeCode:t".into());
        let (core, store, live, replies) = opened(&id);
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store, live, replies, id.clone(), message).unwrap();
        out.finish(TurnState::Completed, settled());
        core.delivering(&id).expect("the thread is idle");
        out.host().begin_own().unwrap();
        assert!(core.stands(&id).starts_with("Delivering"), "{}", core.stands(&id));
    }

    #[tokio::test]
    async fn a_request_between_turns_reaches_the_person_and_leaves_its_thread_as_it_was() {
        let id = ThreadId("claudeCode:t".into());
        let (core, store, live, replies) = opened(&id);
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store, live, replies.clone(), id.clone(), message).unwrap();
        out.finish(TurnState::Completed, settled());
        assert_eq!(out.ask(Request::Question { questions: Vec::new() }).await.err(), Some(invalid("This turn has ended.")));
        let status = || core.summary(&id).unwrap().status;
        let pending = || replies.0.lock().unwrap().keys().next().cloned();

        let form = Request::Form { title: "Asked".into(), fields: Vec::new() };
        let asked = tokio::spawn({
            let host = out.host();
            async move { host.ask(form).await }
        });
        while pending().is_none() {
            tokio::task::yield_now().await;
        }
        assert_eq!(status(), ThreadStatus::NeedsAnswer);
        replies.answer(&pending().unwrap(), Answer::Form { values: Default::default() }).unwrap();
        assert_eq!(asked.await.unwrap(), Ok(Answer::Form { values: Default::default() }));
        assert_eq!(status(), ThreadStatus::Idle, "answered, with no turn running");

        let choice = Request::Choice { title: "Allow?".into(), detail: None, options: Vec::new() };
        let withdrawn = tokio::spawn({
            let host = out.host();
            async move { host.ask(choice).await }
        });
        while pending().is_none() {
            tokio::task::yield_now().await;
        }
        assert_eq!(status(), ThreadStatus::NeedsApproval);
        let later = out.host().begin_own().unwrap();
        later.finish(TurnState::Completed, settled());
        assert!(pending().is_some(), "a turn's end withdraws its own requests, not one asked between turns");
        withdrawn.abort();
        let _ = withdrawn.await;
        assert_eq!((status(), pending()), (ThreadStatus::Idle, None), "withdrawn by its supplier");
    }
}
