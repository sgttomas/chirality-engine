//! The core acting on each adapter's declaration: an action a harness does
//! not declare never reaches its adapter, and a message sent while a turn
//! runs on a harness without steer waits for that turn to end.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use super::tests::{Idle, NoInstalls, any_settings, config, project_p};
use super::*;
use crate::queue::{Delivery, Queued, Sender};
use crate::sink::{EventSink, SinkMode, StreamEvent, Update};

/// A session harness whose turns run until the test ends them, which keeps every call it is given.
pub(super) struct Turns {
    pub(super) sink: EventSink,
    declared: HarnessCapabilities,
    calls: Mutex<Vec<String>>,
    /// Each turn begun, as the supplier's history holds it.
    turns: Mutex<Vec<(ThreadId, Turn)>>,
    /// Errors to answer with, in order, each for a call of the kind it names (`prompt` or `history`).
    failing: Mutex<Vec<(&'static str, EngineError)>>,
    /// How long a read of history takes.
    slow: Mutex<Duration>,
}

pub(super) fn summary(thread: &ThreadId, status: ThreadStatus) -> ThreadSummary {
    ThreadSummary {
        id: thread.clone(),
        harness: Harness::ClaudeCode,
        project: ProjectId("p".into()),
        title: None,
        status,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: 1,
        settings: None,
    }
}

impl Turns {
    fn call(&self, call: impl Into<String>) {
        self.calls.lock().unwrap().push(call.into());
    }

    /// The next error scripted for a call of `kind`, if the next scripted is one.
    fn failure(&self, kind: &str) -> Option<EngineError> {
        let mut failing = self.failing.lock().unwrap();
        (failing.first().is_some_and(|(k, _)| *k == kind)).then(|| failing.remove(0).1)
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// A turn begins with the message: the thread works.
    pub(super) fn begin(&self, thread: &ThreadId, text: &str) {
        let turn = TurnId(text.into());
        let body = ItemBody::UserMessage { text: text.into(), attachments: vec![], workflow: None, threads: vec![], from: None };
        let item = Item { id: ItemId(text.into()), body, done: true };
        self.turns.lock().unwrap().push((thread.clone(), Turn { id: turn.clone(), items: vec![item.clone()], state: TurnState::Running }));
        let started = StreamEvent::TurnStarted { thread: thread.clone(), turn: turn.clone() };
        self.sink.commit(vec![Update::Thread(summary(thread, ThreadStatus::Working)), Update::Stream(started), Update::Stream(StreamEvent::Item { thread: thread.clone(), turn, item })]).unwrap();
    }

    /// The thread's running turn ends.
    pub(super) fn end(&self, thread: &ThreadId, text: &str) {
        let (turn, state) = (TurnId(text.into()), TurnState::Completed);
        self.sink.commit(vec![Update::Thread(summary(thread, ThreadStatus::Idle)), Update::Stream(StreamEvent::TurnEnded { thread: thread.clone(), turn, state })]).unwrap();
    }
}

#[async_trait]
impl HarnessAdapter for Turns {
    fn harness(&self) -> Harness {
        Harness::ClaudeCode
    }

    fn capabilities(&self) -> HarnessCapabilities {
        self.declared.clone()
    }

    async fn open(&self, _project: &ProjectId, message: Message, _settings: TurnSettings) -> Result<ThreadId> {
        let thread = ThreadId(format!("claudeCode:{}", message.text));
        self.call(format!("open {}", message.text));
        self.begin(&thread, &message.text);
        Ok(thread)
    }

    async fn prompt(&self, thread: &ThreadId, message: Message, _settings: TurnSettings) -> Result<()> {
        self.call(format!("prompt {}", message.text));
        if let Some(error) = self.failure("prompt") {
            return Err(error);
        }
        if message.text == "refused" {
            return Err(EngineError::Invalid { message: "refused".into() });
        }
        if message.text.ends_with("pends") {
            std::future::pending::<()>().await;
        }
        self.begin(thread, &message.text);
        Ok(())
    }

    async fn steer(&self, _thread: &ThreadId, message: Message, _settings: TurnSettings) -> Result<()> {
        self.call(format!("steer {}", message.text));
        Ok(())
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        self.call("interrupt");
        Ok(())
    }

    async fn stop_subagent(&self, _thread: &ThreadId, subagent: &str) -> Result<()> {
        self.call(format!("stop-subagent {subagent}"));
        Ok(())
    }

    async fn fork(&self, thread: &ThreadId, _through: &TurnId) -> Result<ThreadId> {
        self.call("fork");
        Ok(thread.clone())
    }

    async fn revert(&self, _thread: &ThreadId, _from: &TurnId) -> Result<()> {
        self.call("revert");
        Ok(())
    }

    async fn rename(&self, _thread: &ThreadId, _title: String) -> Result<()> {
        self.call("rename");
        Ok(())
    }

    async fn close(&self, thread: &ThreadId) -> Result<()> {
        self.call("archive");
        self.sink.commit(vec![Update::ThreadRemoved(thread.clone())]).unwrap();
        Ok(())
    }

    async fn history(&self, thread: &ThreadId) -> Result<History> {
        let slow = *self.slow.lock().unwrap();
        tokio::time::sleep(slow).await;
        if let Some(error) = self.failure("history") {
            return Err(error);
        }
        Ok(History::Turns(self.turns.lock().unwrap().iter().filter(|(t, _)| t == thread).map(|(_, turn)| turn.clone()).collect()))
    }

    async fn answer(&self, _request: &RequestId, _answer: Answer) -> Result<()> {
        Ok(())
    }

    fn mark_read(&self, _thread: &ThreadId) {}

    async fn options(&self, _project: &ProjectId, _thread: Option<&ThreadId>, _settings: Option<TurnSettings>) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }

    fn projects_changed(&self, _projects: &[Project]) {}

    fn recorded(&self, _threads: Vec<ThreadSummary>) {}

    async fn project_added(&self, _project: &Project) -> Result<()> {
        Ok(())
    }

    async fn project_removed(&self, _project: &ProjectId) {}
}

pub(super) fn engine_over(name: &str, actions: Vec<HarnessAction>) -> (Engine, Arc<Turns>, std::path::PathBuf) {
    let (config, root) = config(name);
    let gate = Gate::empty();
    let declared = HarnessCapabilities { actions, settings: vec![HarnessSetting::Model], tool_pre_approval: false, external_mcp_auth: false };
    let turns = Arc::new(Turns { sink: gate.sink(Harness::ClaudeCode, SinkMode::Standard), declared, calls: Mutex::default(), turns: Mutex::default(), failing: Mutex::default(), slow: Mutex::default() });
    let adapters: Vec<Arc<dyn HarnessAdapter>> = vec![Arc::new(Idle(Harness::Codex)), Arc::new(Idle(Harness::Antigravity)), turns.clone()];
    let engine = Engine::assemble(config, gate, adapters, Arc::new(NoInstalls), &[project_p(&root)], &Default::default()).unwrap();
    (engine, turns, root)
}

pub(super) fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] }
}

pub(super) async fn send(engine: &Engine, thread: &ThreadId, text: &str) {
    engine.send(thread, message(text), any_settings()).await.unwrap();
}

/// Waits until the adapter has been given `calls`, in order.
pub(super) async fn given(turns: &Turns, calls: &[&str]) {
    let waited = tokio::time::timeout(Duration::from_secs(5), async {
        while turns.calls() != calls {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    assert!(waited.await.is_ok(), "given {:?}, not {calls:?}", turns.calls());
}

pub(super) const WITHOUT_STEER: [HarnessAction; 3] = [HarnessAction::Send, HarnessAction::Stop, HarnessAction::Question];

#[tokio::test]
async fn an_undeclared_action_is_refused_before_its_adapter_and_a_declared_one_reaches_it() {
    use HarnessAction::*;
    let (engine, turns, root) = engine_over("declared", vec![Send]);
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("go"), any_settings()).await.unwrap();
    let turn = TurnId("go".into());
    let refused = [
        (Stop, engine.interrupt(&thread).await.map(|_| ())),
        (Fork, engine.fork(&thread, &turn).await.map(|_| ())),
        (StopSubagent, engine.stop_subagent(&thread, "task").await),
        (Revert, engine.revert(&thread, &turn).await),
        (Rename, engine.rename(&thread, "t".into()).await),
        (Archive, engine.archive(&thread).await),
    ];
    for (action, result) in refused {
        assert_eq!(result, Err(EngineError::unsupported(Harness::ClaudeCode, action)));
    }
    assert_eq!(turns.calls(), ["open go"], "nothing undeclared reached the adapter");
    let other = engine.start_thread(&ProjectId("p".into()), Harness::Antigravity, message("go"), any_settings()).await;
    assert_eq!(other, Err(EngineError::unsupported(Harness::Antigravity, Send)));
    let codex = engine.start_thread(&ProjectId("p".into()), Harness::Codex, message("go"), any_settings()).await;
    assert_eq!(codex, Err(EngineError::unsupported(Harness::Codex, Send)));
    let shown = EngineError::unsupported(Harness::ClaudeCode, Fork).to_string();
    assert_eq!(shown, "Claude Code does not offer fork.");
    let _ = std::fs::remove_dir_all(root);

    let (engine, turns, root) = engine_over("declared-all", vec![Send, Stop, Fork, StopSubagent, Revert, Rename, Archive]);
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("go"), any_settings()).await.unwrap();
    engine.interrupt(&thread).await.unwrap();
    engine.fork(&thread, &turn).await.unwrap();
    engine.stop_subagent(&thread, "task").await.unwrap();
    engine.revert(&thread, &turn).await.unwrap();
    engine.rename(&thread, "t".into()).await.unwrap();
    engine.archive(&thread).await.unwrap();
    assert_eq!(turns.calls(), ["open go", "interrupt", "fork", "stop-subagent task", "revert", "rename", "archive"]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn every_action_has_its_name() {
    use HarnessAction::*;
    let named: Vec<_> = [Send, Stop, Approve, Question, Resume, Steer, Attach, Mention, Fork, StopSubagent, Revert, Rename, Archive, SignIn, SignOut].map(HarnessAction::name).into();
    assert_eq!(named, ["send", "stop", "approve", "question", "resume", "steer", "attach", "mention", "fork", "stop-subagent", "revert", "rename", "archive", "sign-in", "sign-out"]);
}

#[tokio::test]
async fn without_steer_a_message_sent_while_a_turn_runs_starts_its_own_turn_once_it_ends() {
    let (engine, turns, root) = engine_over("queued", WITHOUT_STEER.to_vec());
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
    send(&engine, &thread, "second").await;
    send(&engine, &thread, "third").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(turns.calls(), ["open first"], "nothing arrives while the turn runs: not steered, not interrupting");
    turns.end(&thread, "first");
    given(&turns, &["open first", "prompt second"]).await;
    turns.end(&thread, "second");
    given(&turns, &["open first", "prompt second", "prompt third"]).await;
    turns.end(&thread, "third");
    send(&engine, &thread, "fourth").await;
    assert_eq!(turns.calls().last().map(String::as_str), Some("prompt fourth"), "an idle thread takes it at once");
    turns.end(&thread, "fourth");
    let refused = engine.send(&thread, message("refused"), any_settings()).await;
    assert!(matches!(refused, Err(EngineError::Invalid { .. })), "the adapter's refusal of a message sent at once is the caller's: {refused:?}");
    send(&engine, &thread, "after").await;
    assert_eq!(turns.calls().last().map(String::as_str), Some("prompt after"), "and leaves the thread idle");
    send(&engine, &thread, "refused").await;
    send(&engine, &thread, "last").await;
    turns.end(&thread, "after");
    given(&turns, &["open first", "prompt second", "prompt third", "prompt fourth", "prompt refused", "prompt after", "prompt refused", "prompt last"]).await;
    let deliverer = engine.core().deliverer.lock().unwrap().take().expect("the deliverer runs");
    drop((engine, turns));
    let ended = tokio::time::timeout(Duration::from_secs(5), deliverer).await;
    assert!(matches!(ended, Ok(Ok(()))), "the deliverer ends with the engine: {ended:?}");
    let _ = std::fs::remove_dir_all(root);
}

/// The person's message on a harness with steer is sent at once, even while
/// another thread's message is being delivered to the same thread.
#[tokio::test]
async fn with_steer_the_persons_message_waits_for_no_delivery_under_way() {
    let (engine, turns, root) = engine_over("unheld", vec![HarnessAction::Send, HarnessAction::Steer]);
    let project = ProjectId("p".into());
    let (lead, receiver) = (engine.start_thread(&project, Harness::ClaudeCode, message("lead"), any_settings()).await.unwrap(), engine.start_thread(&project, Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap());
    turns.end(&receiver, "receiver");
    engine.core().gate.flush().await;
    let from = MessageFrom { thread: lead.clone(), title: None, report: None };
    let delivering = tokio::spawn({
        let engine = engine.clone();
        let receiver = receiver.clone();
        async move { engine.deliver(&receiver, from, Delivery::Message, "pends").await }
    });
    let pending = format!("prompt {}", crate::assignment::mark::marked(&MessageFrom { thread: lead.clone(), title: None, report: None }, "pends"));
    given(&turns, &["open lead", "open receiver", &pending]).await;
    send(&engine, &receiver, "mine").await;
    assert_eq!(turns.calls(), ["open lead", "open receiver", pending.as_str(), "prompt mine"]);
    delivering.abort();
    let _ = std::fs::remove_dir_all(root);
}

/// The person's message starting a turn on an idle thread takes it before
/// its supplier tells of the turn: another thread's message waits.
#[tokio::test]
async fn with_steer_a_message_from_another_thread_waits_for_the_persons_turn_being_started() {
    let (engine, turns, root) = engine_over("starting", vec![HarnessAction::Send, HarnessAction::Steer]);
    let project = ProjectId("p".into());
    let (lead, receiver) = (engine.start_thread(&project, Harness::ClaudeCode, message("lead"), any_settings()).await.unwrap(), engine.start_thread(&project, Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap());
    turns.end(&receiver, "receiver");
    engine.core().gate.flush().await;
    let person = tokio::spawn({
        let (engine, receiver) = (engine.clone(), receiver.clone());
        async move { send(&engine, &receiver, "mine pends").await }
    });
    given(&turns, &["open lead", "open receiver", "prompt mine pends"]).await;
    let from = MessageFrom { thread: lead.clone(), title: None, report: None };
    let posted = tokio::time::timeout(Duration::from_secs(5), engine.deliver(&receiver, from, Delivery::Message, "waits")).await.expect("delivery answered");
    assert!(matches!(posted, Ok(Posted::Later)), "{posted:?}");
    assert_eq!(turns.calls(), ["open lead", "open receiver", "prompt mine pends"], "nothing else was sent");
    assert_eq!(engine.core().store.turns().waiting(&receiver), vec![(Sender::Thread(lead), Delivery::Message)]);
    person.abort();
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn with_steer_a_message_sent_while_a_turn_runs_steers_it() {
    let (engine, turns, root) = engine_over("steered", vec![HarnessAction::Send, HarnessAction::Steer]);
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
    send(&engine, &thread, "second").await;
    turns.end(&thread, "first");
    send(&engine, &thread, "third").await;
    assert_eq!(turns.calls(), ["open first", "steer second", "prompt third"]);
    let unsent = engine.send(&ThreadId("claudeCode:unknown".into()), message("x"), any_settings()).await;
    assert!(matches!(unsent, Err(EngineError::NotFound { .. })));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn archiving_drops_what_waits_for_the_thread_and_what_it_sent() {
    let (engine, turns, root) = engine_over("archived", vec![HarnessAction::Send, HarnessAction::Archive]);
    let receiver = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
    let sender = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("sender"), any_settings()).await.unwrap();
    send(&engine, &receiver, "from the person").await;
    let settings = any_settings;
    let from_sender = Queued { to: receiver.clone(), harness: Harness::ClaudeCode, from: Sender::Thread(sender.clone()), kind: Delivery::Message, message: message("from the sender"), settings: settings() };
    engine.core().store.turns().offer(from_sender, false);
    send(&engine, &sender, "for the sender").await;
    engine.archive(&sender).await.unwrap();
    assert_eq!(engine.core().store.turns().waiting(&receiver), vec![(Sender::Person, Delivery::Message)], "what the archived sender sent is dropped");
    engine.archive(&receiver).await.unwrap();
    assert!(engine.core().store.turns().waiting(&receiver).is_empty(), "what waits for an archived thread is dropped");
    turns.end(&receiver, "receiver");
    turns.end(&sender, "sender");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(turns.calls(), ["open receiver", "open sender", "archive", "archive"], "nothing dropped is delivered");
    let _ = std::fs::remove_dir_all(root);
}

fn with(text: &str, attach: bool, mention: bool) -> Message {
    let mut message = message(text);
    if attach {
        message.attachments.push(Attachment::File { path: "notes.md".into() });
    }
    if mention {
        message.threads.push(ThreadRef { thread: ThreadId("other".into()), title: None });
    }
    message
}

#[tokio::test]
async fn a_message_needing_what_its_harness_does_not_declare_is_refused_before_it_is_sent_or_queued() {
    use HarnessAction::*;
    let (engine, turns, root) = engine_over("admits", WITHOUT_STEER.to_vec());
    let (p, none) = (ProjectId("p".into()), any_settings);
    let opened = engine.start_thread(&p, Harness::ClaudeCode, with("attached", true, false), none()).await;
    assert_eq!(opened, Err(EngineError::unsupported(Harness::ClaudeCode, Attach)));
    let codex = engine.start_thread(&p, Harness::Codex, with("mentions", false, true), none()).await;
    assert_eq!(codex, Err(EngineError::unsupported(Harness::Codex, Send)));
    let thread = engine.start_thread(&p, Harness::ClaudeCode, message("first"), none()).await.unwrap();
    // While its turn runs, then once it has ended.
    for running in [true, false] {
        let attached = engine.send(&thread, with("attached", true, false), none()).await;
        assert_eq!(attached, Err(EngineError::unsupported(Harness::ClaudeCode, Attach)));
        let mentioned = engine.send(&thread, with("mentioned", false, true), none()).await;
        assert_eq!(mentioned, Err(EngineError::unsupported(Harness::ClaudeCode, Mention)));
        if running {
            turns.end(&thread, "first");
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(turns.calls(), ["open first"], "nothing refused reached the adapter or waits");
    let _ = std::fs::remove_dir_all(root);

    let (engine, turns, root) = engine_over("admits-declared", vec![Send, Attach, Mention]);
    let thread = engine.start_thread(&p, Harness::ClaudeCode, with("both", true, true), none()).await.unwrap();
    turns.end(&thread, "both");
    engine.send(&thread, with("again", true, true), none()).await.unwrap();
    assert_eq!(turns.calls(), ["open both", "prompt again"]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_send_abandoned_before_its_supplier_answers_frees_the_thread_for_the_next() {
    let (engine, turns, root) = engine_over("abandoned", WITHOUT_STEER.to_vec());
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
    turns.end(&thread, "first");
    let abandoned = tokio::time::timeout(Duration::from_millis(20), engine.send(&thread, message("pends"), any_settings())).await;
    assert!(abandoned.is_err(), "the send was dropped before its supplier answered");
    send(&engine, &thread, "next").await;
    assert_eq!(turns.calls(), ["open first", "prompt pends", "prompt next"], "the next starts its turn at once");
    let _ = std::fs::remove_dir_all(root);
}

/// On one thread, so the deliverer runs only when the test yields: a message
/// whose turn has ended is still dropped when its receiver or sender is
/// archived before the deliverer takes it.
#[tokio::test]
async fn a_message_dropped_after_its_turn_ended_is_never_delivered() {
    let (engine, turns, root) = engine_over("dropped-due", vec![HarnessAction::Send, HarnessAction::Archive]);
    let project = ProjectId("p".into());
    let open = |text: &'static str| engine.start_thread(&project, Harness::ClaudeCode, message(text), any_settings());
    let (receiver, sender) = (open("receiver").await.unwrap(), open("sender").await.unwrap());
    send(&engine, &receiver, "for the archived receiver").await;
    turns.end(&receiver, "receiver");
    engine.archive(&receiver).await.unwrap();
    tokio::task::yield_now().await;
    let second = open("second").await.unwrap();
    let from_sender = Queued { to: second.clone(), harness: Harness::ClaudeCode, from: Sender::Thread(sender.clone()), kind: Delivery::Message, message: message("from the archived sender"), settings: any_settings() };
    assert!(engine.core().store.turns().offer(from_sender, false).is_none());
    turns.end(&second, "second");
    engine.archive(&sender).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(turns.calls(), ["open receiver", "open sender", "archive", "open second", "archive"], "neither was delivered");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_message_from_a_thread_is_marked_with_it_and_a_report_owes_no_report() {
    let (engine, turns, root) = engine_over("marked", WITHOUT_STEER.to_vec());
    let project = ProjectId("p".into());
    let open = |text: &'static str| engine.start_thread(&project, Harness::ClaudeCode, message(text), any_settings());
    let (lead, receiver) = (open("lead").await.unwrap(), open("receiver").await.unwrap());
    let from = |report| MessageFrom { thread: lead.clone(), title: None, report };
    engine.deliver(&receiver, from(None), Delivery::Message, "from the lead").await.unwrap();
    engine.deliver(&receiver, from(Some(TurnEnd::Completed)), Delivery::Report(TurnEnd::Completed), "the lead reports").await.unwrap();
    let mut events = engine.subscribe();
    turns.end(&receiver, "receiver");
    let mark = |report| crate::assignment::mark::marked(&MessageFrom { thread: lead.clone(), title: None, report }, "");
    let (from_lead, reports) = (format!("{}from the lead", mark(None)), format!("{}the lead reports", mark(Some(TurnEnd::Completed))));
    given(&turns, &["open lead", "open receiver", &format!("prompt {from_lead}")]).await;
    assert_eq!(engine.core().store.owed(&receiver), None, "the person's turn owes no report");
    turns.end(&receiver, &from_lead);
    given(&turns, &["open lead", "open receiver", &format!("prompt {from_lead}"), &format!("prompt {reports}")]).await;
    assert_eq!(engine.core().store.owed(&receiver), Some(lead.clone()), "the lead's message's turn owes the lead a report");
    turns.end(&receiver, &reports);
    assert_eq!(engine.core().store.owed(&receiver), None, "the report's turn owes none");
    // A subscriber can see both completed turns before checking either.
    // Read the message first, past the unrelated opening turn.
    assert_eq!(engine.take_owed_report(&receiver, &TurnId(from_lead)), Some(lead.clone()));
    assert_eq!(engine.take_owed_report(&receiver, &TurnId(reports)), None);
    assert_eq!(engine.take_owed_report(&receiver, &TurnId("receiver".into())), None);
    let first_from = |items: &[Item]| items.iter().find_map(|i| match &i.body {
        ItemBody::UserMessage { from, text, .. } => Some((from.clone(), text.clone())),
        _ => None,
    });
    let marked = |report, text: &str| Some((Some(MessageFrom { thread: lead.clone(), title: None, report }), text.to_string()));
    let view = engine.read_thread(&receiver).await.unwrap();
    let read: Vec<_> = view.turns.iter().map(|t| first_from(&t.items)).collect();
    assert_eq!(read, [Some((None, "receiver".to_string())), marked(None, "from the lead"), marked(Some(TurnEnd::Completed), "the lead reports")], "read from the supplier's history");
    let told: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|n| match n.event {
            Event::Item { item, .. } => Some(first_from(&[item])),
            _ => None,
        })
        .collect();
    assert_eq!(told, [marked(None, "from the lead"), marked(Some(TurnEnd::Completed), "the lead reports")], "as the events told it");
    let _ = std::fs::remove_dir_all(root);
}

/// The queue is held in memory only: what waits when the engine stops is
/// written nowhere in its data folder, and is not delivered.
#[tokio::test]
async fn a_message_waiting_when_the_engine_stops_leaves_nothing_on_disk() {
    const SENTINEL: &str = "queued-sentinel-5f1c9a";
    let (engine, turns, root) = engine_over("sentinel", WITHOUT_STEER.to_vec());
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
    send(&engine, &thread, SENTINEL).await;
    engine.shutdown().await;
    turns.end(&thread, "first");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(turns.calls(), ["open first"], "not delivered");
    let mut files = vec![root.clone()];
    let mut read = 0;
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            read += 1;
            assert!(!bytes.windows(SENTINEL.len()).any(|w| w == SENTINEL.as_bytes()), "{} holds the queued message", path.display());
        }
    }
    assert!(read > 0, "the engine wrote its state");
    let _ = std::fs::remove_dir_all(root);
}

fn stopped() -> EngineError {
    EngineError::Unavailable { harness: Harness::ClaudeCode, message: "stopped".into() }
}

/// A message whose supplier stopped as it was sent waits out the supplier's
/// absence, and is told as not delivered when the supplier, back, refuses it,
/// or cannot give the thread's history.
#[tokio::test]
async fn a_message_whose_supplier_stopped_is_told_when_the_supplier_back_refuses_it() {
    let refused = || EngineError::Supplier { harness: Harness::ClaudeCode, message: "no".into() };
    let scripts: [Vec<(&'static str, EngineError)>; 2] = [
        vec![("prompt", stopped()), ("history", stopped()), ("prompt", stopped()), ("prompt", refused())],
        vec![("prompt", stopped()), ("history", refused())],
    ];
    for (n, script) in scripts.into_iter().enumerate() {
        let (engine, turns, root) = engine_over(&format!("unsettled-{n}"), vec![HarnessAction::Send]);
        let receiver = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
        let lead = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("lead"), any_settings()).await.unwrap();
        turns.end(&receiver, "receiver");
        turns.end(&lead, "lead");
        engine.core().gate.flush().await;
        *turns.failing.lock().unwrap() = script;
        let from = MessageFrom { thread: lead, title: None, report: None };
        assert!(matches!(engine.deliver(&receiver, from, Delivery::Message, "Look.").await, Ok(Posted::Later)));
        let told = tokio::time::timeout(Duration::from_secs(9), async {
            loop {
                if let Some(ThreadStatus::Failed { message }) = engine.core().store.summary(&receiver).map(|s| s.status) {
                    return message;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        assert_eq!(told.await.expect("told"), "A message from another thread was not delivered: no", "script {n}");
        assert!(turns.failing.lock().unwrap().is_empty(), "script {n}: every scripted answer was asked for");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// The person's own message, waiting and then refused or lost as its turn
/// starts, is theirs to send again: it is not told as another thread's
/// message not delivered, nor sent again.
#[tokio::test]
async fn the_persons_waiting_message_refused_or_lost_is_not_told_or_sent_again() {
    for (n, failure) in [EngineError::Supplier { harness: Harness::ClaudeCode, message: "no".into() }, stopped()].into_iter().enumerate() {
        let (engine, turns, root) = engine_over(&format!("persons-{n}"), vec![HarnessAction::Send]);
        let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
        send(&engine, &thread, "second").await;
        *turns.failing.lock().unwrap() = vec![("prompt", failure)];
        turns.end(&thread, "first");
        given(&turns, &["open first", "prompt second"]).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(turns.calls(), ["open first", "prompt second"], "{n}: not sent again");
        assert!(!matches!(engine.core().store.summary(&thread).map(|s| s.status), Some(ThreadStatus::Failed { .. })), "{n}: not told as another thread's");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// A read whose history still shows a turn running that its supplier has
/// told ended does not take the thread: a message after it starts at once.
#[tokio::test]
async fn a_read_after_a_turn_was_told_ended_does_not_take_the_thread() {
    let (engine, turns, root) = engine_over("read-ended", vec![HarnessAction::Send]);
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
    turns.end(&thread, "first");
    engine.core().gate.flush().await;
    // A turn whose start was never told, in a history that is behind: the thread is idle by its supplier's word.
    turns.turns.lock().unwrap().push((thread.clone(), Turn { id: TurnId("unseen".into()), items: vec![], state: TurnState::Running }));
    let view = engine.read_thread(&thread).await.unwrap();
    assert_eq!(view.turns.last().map(|t| t.id.0.as_str()), Some("unseen"), "the history is behind");
    let from = MessageFrom { thread: ThreadId("claudeCode:lead".into()), title: None, report: None };
    assert!(matches!(engine.deliver(&thread, from, Delivery::Message, "Now.").await, Ok(Posted::Now)));
    let _ = std::fs::remove_dir_all(root);
}

/// A message whose supplier stopped as it was sent is not sent again once
/// its sender is archived, nor its receiver.
#[tokio::test]
async fn a_message_whose_supplier_stopped_is_not_sent_once_either_thread_is_archived() {
    for receiver_archived in [false, true] {
        let (engine, turns, root) = engine_over(&format!("unsettled-archived-{receiver_archived}"), vec![HarnessAction::Send, HarnessAction::Archive]);
        let p = ProjectId("p".into());
        let receiver = engine.start_thread(&p, Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
        let sender = engine.start_thread(&p, Harness::ClaudeCode, message("sender"), any_settings()).await.unwrap();
        turns.end(&receiver, "receiver");
        turns.end(&sender, "sender");
        engine.core().gate.flush().await;
        *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
        let from = MessageFrom { thread: sender.clone(), title: None, report: None };
        assert!(matches!(engine.deliver(&receiver, from, Delivery::Message, "Once.").await, Ok(Posted::Later)));
        engine.archive(if receiver_archived { &receiver } else { &sender }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        let tries = turns.calls().into_iter().filter(|c| c.starts_with("prompt ") && c.ends_with("Once.")).count();
        assert_eq!(tries, 1, "receiver archived: {receiver_archived}: not sent again");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// The wait for a supplier to come back ends at its deadline, though a read
/// of history is still unanswered then: the message is told as not delivered.
#[tokio::test]
async fn a_message_whose_supplier_stopped_is_told_at_its_deadline_though_its_history_is_unanswered() {
    let (engine, turns, root) = engine_over("unsettled-deadline", vec![HarnessAction::Send]);
    let receiver = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
    turns.end(&receiver, "receiver");
    engine.core().gate.flush().await;
    *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
    *turns.slow.lock().unwrap() = Duration::from_secs(30);
    let from = MessageFrom { thread: ThreadId("claudeCode:lead".into()), title: None, report: None };
    assert!(matches!(engine.deliver(&receiver, from, Delivery::Message, "Late.").await, Ok(Posted::Later)));
    let told = tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            if let Some(ThreadStatus::Failed { message }) = engine.core().store.summary(&receiver).map(|s| s.status) {
                return message;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert_eq!(told.await.expect("told by the deadline"), "A message from another thread was not delivered: Claude Code is not running: it was not back in time");
    assert_eq!(turns.calls().into_iter().filter(|c| c.ends_with("Late.")).count(), 1, "not sent again");
    let _ = std::fs::remove_dir_all(root);
}

/// A report whose supplier stopped as it was sent is not sent once its
/// assignment is closed; nor is a send that never answers waited on past the deadline.
#[tokio::test]
async fn a_report_whose_supplier_stopped_is_not_sent_once_closed_and_a_silent_send_meets_the_deadline() {
    let (engine, turns, root) = engine_over("unsettled-closed", vec![HarnessAction::Send]);
    let p = ProjectId("p".into());
    let (lead, worker) = (engine.start_thread(&p, Harness::ClaudeCode, message("lead"), any_settings()).await.unwrap(), engine.start_thread(&p, Harness::ClaudeCode, message("worker"), any_settings()).await.unwrap());
    turns.end(&lead, "lead");
    turns.end(&worker, "worker");
    engine.core().gate.flush().await;
    engine.core().store.assigned(&worker, &lead, None);
    *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
    let from = MessageFrom { thread: worker.clone(), title: None, report: Some(TurnEnd::Completed) };
    assert!(matches!(engine.deliver(&lead, from, Delivery::Report(TurnEnd::Completed), "Reported.").await, Ok(Posted::Later)));
    engine.core().store.closed(&worker);
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(turns.calls().into_iter().filter(|c| c.ends_with("Reported.")).count(), 1, "not sent after the close");
    // Sent again once back, and that send never answers: told at the deadline.
    *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
    let from = MessageFrom { thread: worker.clone(), title: None, report: None };
    assert!(matches!(engine.deliver(&lead, from, Delivery::Message, "Never answered, pends").await, Ok(Posted::Later)));
    let told = tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            if let Some(ThreadStatus::Failed { message }) = engine.core().store.summary(&lead).map(|s| s.status) {
                return message;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert!(told.await.expect("told by the deadline").ends_with("it was not back in time"));
    let _ = std::fs::remove_dir_all(root);
}

/// Unlike a message sent immediately, this one is in the deliverer's hands
/// when the supplier answers. Only an uncertain reply calls for a history check.
#[tokio::test]
async fn a_waiting_thread_message_retries_only_after_an_uncertain_reply() {
    for uncertain in [false, true] {
        let (engine, turns, root) = engine_over(&format!("queued-reply-{uncertain}"), WITHOUT_STEER.to_vec());
        let receiver = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
        let sender = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("sender"), any_settings()).await.unwrap();
        let from = MessageFrom { thread: sender, title: None, report: None };
        let refused = EngineError::Supplier { harness: Harness::ClaudeCode, message: "declined".into() };
        *turns.failing.lock().unwrap() = vec![("prompt", if uncertain { stopped() } else { refused })];
        assert!(matches!(engine.deliver(&receiver, from.clone(), Delivery::Message, "Look.").await, Ok(Posted::Later)));
        assert_eq!(engine.waiting(Some(&receiver)), 1);
        turns.end(&receiver, "receiver");
        let status = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let status = engine.core().store.summary(&receiver).unwrap().status;
                if matches!(status, ThreadStatus::Working | ThreadStatus::Failed { .. }) && turns.calls().len() > 2 {
                    break status;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.expect("delivery settled");
        let prompt = format!("prompt {}", mark::marked(&from, "Look."));
        if uncertain {
            assert_eq!(status, ThreadStatus::Working);
            assert_eq!(turns.calls()[2..], [prompt.clone(), prompt]);
        } else {
            assert!(matches!(status, ThreadStatus::Failed { message } if message.ends_with("declined")));
            assert_eq!(turns.calls()[2..], [prompt]);
        }
        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
