//! The core acting on each adapter's declaration: an action a harness does
//! not declare never reaches its adapter, and a message sent while a turn
//! runs on a harness without steer waits for that turn to end.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use super::tests::{Idle, NoInstalls, config, project_p};
use super::*;
use crate::queue::{Delivery, Queued, Sender};
use crate::sink::{EventSink, SinkMode, StreamEvent, Update};

/// A session harness whose turns run until the test ends them, which keeps every call it is given.
struct Turns {
    sink: EventSink,
    declared: HarnessCapabilities,
    calls: Mutex<Vec<String>>,
    /// Each turn begun, as the supplier's history holds it.
    turns: Mutex<Vec<(ThreadId, Turn)>>,
}

fn summary(thread: &ThreadId, status: ThreadStatus) -> ThreadSummary {
    ThreadSummary {
        id: thread.clone(),
        harness: Some(Harness::ClaudeCode),
        harness_settings: None,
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

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// A turn begins with the message: the thread works.
    fn begin(&self, thread: &ThreadId, text: &str) {
        let turn = TurnId(text.into());
        let body = ItemBody::UserMessage { text: text.into(), attachments: vec![], workflow: None, threads: vec![], from: None };
        let item = Item { id: ItemId(text.into()), body, done: true };
        self.turns.lock().unwrap().push((thread.clone(), Turn { id: turn.clone(), items: vec![item.clone()], state: TurnState::Running }));
        let started = StreamEvent::TurnStarted { thread: thread.clone(), turn: turn.clone() };
        self.sink.commit(vec![Update::Thread(summary(thread, ThreadStatus::Working)), Update::Stream(started), Update::Stream(StreamEvent::Item { thread: thread.clone(), turn, item })]).unwrap();
    }

    /// The thread's running turn ends.
    fn end(&self, thread: &ThreadId, text: &str) {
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

    fn takes(&self, settings: &SessionSettings) -> bool {
        matches!(settings, SessionSettings::Harness(_))
    }

    async fn open(&self, _project: &ProjectId, message: Message, _settings: SessionSettings) -> Result<ThreadId> {
        let thread = ThreadId(format!("claudeCode:{}", message.text));
        self.call(format!("open {}", message.text));
        self.begin(&thread, &message.text);
        Ok(thread)
    }

    async fn prompt(&self, thread: &ThreadId, message: Message, _settings: SessionSettings) -> Result<()> {
        self.call(format!("prompt {}", message.text));
        if message.text == "refused" {
            return Err(EngineError::Invalid { message: "refused".into() });
        }
        if message.text == "pends" {
            std::future::pending::<()>().await;
        }
        self.begin(thread, &message.text);
        Ok(())
    }

    async fn steer(&self, _thread: &ThreadId, message: Message, _settings: SessionSettings) -> Result<()> {
        self.call(format!("steer {}", message.text));
        Ok(())
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        self.call("interrupt");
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
        Ok(History::Turns(self.turns.lock().unwrap().iter().filter(|(t, _)| t == thread).map(|(_, turn)| turn.clone()).collect()))
    }

    async fn answer(&self, _request: &RequestId, _answer: Answer) -> Result<()> {
        Ok(())
    }

    fn mark_read(&self, _thread: &ThreadId) {}

    async fn options(&self, _project: &ProjectId, _thread: Option<&ThreadId>, _settings: Option<HarnessSettings>) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }

    fn projects_changed(&self, _projects: &[Project]) {}

    fn recorded(&self, _threads: Vec<ThreadSummary>) {}

    async fn project_added(&self, _project: &Project) -> Result<()> {
        Ok(())
    }

    async fn project_removed(&self, _project: &ProjectId) {}
}

fn engine_over(name: &str, actions: Vec<HarnessAction>) -> (Engine, Arc<Turns>, std::path::PathBuf) {
    let (config, root) = config(name);
    let gate = Gate::empty();
    let declared = HarnessCapabilities { actions, settings: vec![HarnessSetting::Model] };
    let turns = Arc::new(Turns { sink: gate.sink(Harness::ClaudeCode, SinkMode::Standard), declared, calls: Mutex::default(), turns: Mutex::default() });
    let adapters: Vec<Arc<dyn HarnessAdapter>> = vec![Arc::new(Idle(Harness::Codex)), Arc::new(Idle(Harness::Antigravity)), turns.clone()];
    let engine = Engine::assemble(config, gate, adapters, Arc::new(NoInstalls), &[project_p(&root)]).unwrap();
    (engine, turns, root)
}

fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] }
}

async fn send(engine: &Engine, thread: &ThreadId, text: &str) {
    engine.send_harness(thread, message(text), HarnessSettings::default()).await.unwrap();
}

/// Waits until the adapter has been given `calls`, in order.
async fn given(turns: &Turns, calls: &[&str]) {
    let waited = tokio::time::timeout(Duration::from_secs(5), async {
        while turns.calls() != calls {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    assert!(waited.await.is_ok(), "given {:?}, not {calls:?}", turns.calls());
}

const WITHOUT_STEER: [HarnessAction; 3] = [HarnessAction::Send, HarnessAction::Stop, HarnessAction::Question];

#[tokio::test]
async fn an_undeclared_action_is_refused_before_its_adapter_and_a_declared_one_reaches_it() {
    use HarnessAction::*;
    let (engine, turns, root) = engine_over("declared", vec![Send]);
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("go"), HarnessSettings::default()).await.unwrap();
    let turn = TurnId("go".into());
    let refused = [
        (Stop, engine.interrupt(&thread).await.map(|_| ())),
        (Fork, engine.fork(&thread, &turn).await.map(|_| ())),
        (Revert, engine.revert(&thread, &turn).await),
        (Rename, engine.rename(&thread, "t".into()).await),
        (Archive, engine.archive(&thread).await),
    ];
    for (action, result) in refused {
        assert_eq!(result, Err(EngineError::unsupported(Harness::ClaudeCode, action)));
    }
    assert_eq!(turns.calls(), ["open go"], "nothing undeclared reached the adapter");
    let other = engine.start_harness_thread(&ProjectId("p".into()), Harness::Antigravity, message("go"), HarnessSettings::default()).await;
    assert_eq!(other, Err(EngineError::unsupported(Harness::Antigravity, Send)));
    let codex = engine.start_thread(&ProjectId("p".into()), message("go"), TurnSettings { model: "m".into(), effort: None, access: Access::Ask }).await;
    assert_eq!(codex, Err(EngineError::unsupported(Harness::Codex, Send)));
    let shown = EngineError::unsupported(Harness::ClaudeCode, Fork).to_string();
    assert_eq!(shown, "Claude Code does not offer fork.");
    let _ = std::fs::remove_dir_all(root);

    let (engine, turns, root) = engine_over("declared-all", vec![Send, Stop, Fork, Revert, Rename, Archive]);
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("go"), HarnessSettings::default()).await.unwrap();
    engine.interrupt(&thread).await.unwrap();
    engine.fork(&thread, &turn).await.unwrap();
    engine.revert(&thread, &turn).await.unwrap();
    engine.rename(&thread, "t".into()).await.unwrap();
    engine.archive(&thread).await.unwrap();
    assert_eq!(turns.calls(), ["open go", "interrupt", "fork", "revert", "rename", "archive"]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn every_action_has_its_name() {
    use HarnessAction::*;
    let named: Vec<_> = [Send, Stop, Approve, Question, Resume, Steer, Attach, Mention, Fork, Revert, Rename, Archive].map(HarnessAction::name).into();
    assert_eq!(named, ["send", "stop", "approve", "question", "resume", "steer", "attach", "mention", "fork", "revert", "rename", "archive"]);
}

#[tokio::test]
async fn without_steer_a_message_sent_while_a_turn_runs_starts_its_own_turn_once_it_ends() {
    let (engine, turns, root) = engine_over("queued", WITHOUT_STEER.to_vec());
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), HarnessSettings::default()).await.unwrap();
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
    let refused = engine.send_harness(&thread, message("refused"), HarnessSettings::default()).await;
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

#[tokio::test]
async fn with_steer_a_message_sent_while_a_turn_runs_steers_it() {
    let (engine, turns, root) = engine_over("steered", vec![HarnessAction::Send, HarnessAction::Steer]);
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), HarnessSettings::default()).await.unwrap();
    send(&engine, &thread, "second").await;
    turns.end(&thread, "first");
    send(&engine, &thread, "third").await;
    assert_eq!(turns.calls(), ["open first", "steer second", "prompt third"]);
    let unsent = engine.send(&ThreadId("claudeCode:unknown".into()), message("x"), TurnSettings { model: "m".into(), effort: None, access: Access::Ask }).await;
    assert!(matches!(unsent, Err(EngineError::NotFound { .. })));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn archiving_drops_what_waits_for_the_thread_and_what_it_sent() {
    let (engine, turns, root) = engine_over("archived", vec![HarnessAction::Send, HarnessAction::Archive]);
    let receiver = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), HarnessSettings::default()).await.unwrap();
    let sender = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("sender"), HarnessSettings::default()).await.unwrap();
    send(&engine, &receiver, "from the person").await;
    let settings = || SessionSettings::Harness(HarnessSettings::default());
    let from_sender = Queued { to: receiver.clone(), harness: Harness::ClaudeCode, from: Sender::Thread(sender.clone()), kind: Delivery::Message, message: message("from the sender"), settings: settings() };
    engine.core().store.turns().offer(from_sender);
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

fn turn_settings() -> TurnSettings {
    TurnSettings { model: "m".into(), effort: None, access: Access::Ask }
}

#[tokio::test]
async fn a_message_needing_what_its_harness_does_not_declare_is_refused_before_it_is_sent_or_queued() {
    use HarnessAction::*;
    let (engine, turns, root) = engine_over("admits", WITHOUT_STEER.to_vec());
    let (p, none) = (ProjectId("p".into()), HarnessSettings::default);
    let opened = engine.start_harness_thread(&p, Harness::ClaudeCode, with("attached", true, false), none()).await;
    assert_eq!(opened, Err(EngineError::unsupported(Harness::ClaudeCode, Attach)));
    let codex = engine.start_thread(&p, with("mentions", false, true), turn_settings()).await;
    assert_eq!(codex, Err(EngineError::unsupported(Harness::Codex, Send)));
    let thread = engine.start_harness_thread(&p, Harness::ClaudeCode, message("first"), none()).await.unwrap();
    // While its turn runs, then once it has ended.
    for running in [true, false] {
        let attached = engine.send_harness(&thread, with("attached", true, false), none()).await;
        assert_eq!(attached, Err(EngineError::unsupported(Harness::ClaudeCode, Attach)));
        let mentioned = engine.send_harness(&thread, with("mentioned", false, true), none()).await;
        assert_eq!(mentioned, Err(EngineError::unsupported(Harness::ClaudeCode, Mention)));
        let other_settings = engine.send(&thread, message("turn settings"), turn_settings()).await;
        assert_eq!(other_settings, Err(crate::ports::unavailable()), "a harness that takes no turn settings refuses them");
        if running {
            turns.end(&thread, "first");
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(turns.calls(), ["open first"], "nothing refused reached the adapter or waits");
    let _ = std::fs::remove_dir_all(root);

    let (engine, turns, root) = engine_over("admits-declared", vec![Send, Attach, Mention]);
    let thread = engine.start_harness_thread(&p, Harness::ClaudeCode, with("both", true, true), none()).await.unwrap();
    turns.end(&thread, "both");
    engine.send_harness(&thread, with("again", true, true), none()).await.unwrap();
    assert_eq!(turns.calls(), ["open both", "prompt again"]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_send_abandoned_before_its_supplier_answers_frees_the_thread_for_the_next() {
    let (engine, turns, root) = engine_over("abandoned", WITHOUT_STEER.to_vec());
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), HarnessSettings::default()).await.unwrap();
    turns.end(&thread, "first");
    let abandoned = tokio::time::timeout(Duration::from_millis(20), engine.send_harness(&thread, message("pends"), HarnessSettings::default())).await;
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
    let open = |text: &'static str| engine.start_harness_thread(&project, Harness::ClaudeCode, message(text), HarnessSettings::default());
    let (receiver, sender) = (open("receiver").await.unwrap(), open("sender").await.unwrap());
    send(&engine, &receiver, "for the archived receiver").await;
    turns.end(&receiver, "receiver");
    engine.archive(&receiver).await.unwrap();
    tokio::task::yield_now().await;
    let second = open("second").await.unwrap();
    let from_sender = Queued { to: second.clone(), harness: Harness::ClaudeCode, from: Sender::Thread(sender.clone()), kind: Delivery::Message, message: message("from the archived sender"), settings: SessionSettings::Harness(HarnessSettings::default()) };
    assert!(engine.core().store.turns().offer(from_sender).is_none());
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
    let open = |text: &'static str| engine.start_harness_thread(&project, Harness::ClaudeCode, message(text), HarnessSettings::default());
    let (lead, receiver) = (open("lead").await.unwrap(), open("receiver").await.unwrap());
    let from_lead = |kind, text| engine.message(&receiver, Harness::ClaudeCode, Sender::Thread(lead.clone()), kind, message(text), SessionSettings::Harness(HarnessSettings::default()));
    from_lead(Delivery::Message, "from the lead").await.unwrap();
    from_lead(Delivery::Report(TurnEnd::Completed), "the lead reports").await.unwrap();
    let mut events = engine.subscribe();
    turns.end(&receiver, "receiver");
    given(&turns, &["open lead", "open receiver", "prompt from the lead"]).await;
    assert_eq!(engine.core().store.owed(&receiver), None, "the person's turn owes no report");
    turns.end(&receiver, "from the lead");
    given(&turns, &["open lead", "open receiver", "prompt from the lead", "prompt the lead reports"]).await;
    assert_eq!(engine.core().store.owed(&receiver), Some(lead.clone()), "the lead's message's turn owes the lead a report");
    turns.end(&receiver, "the lead reports");
    assert_eq!(engine.core().store.owed(&receiver), None, "the report's turn owes none");
    let first_from = |items: &[Item]| items.iter().find_map(|i| match &i.body {
        ItemBody::UserMessage { from, .. } => Some(from.clone()),
        _ => None,
    });
    let marked = |report| Some(Some(MessageFrom { thread: lead.clone(), title: None, report }));
    let view = engine.read_thread(&receiver).await.unwrap();
    let read: Vec<_> = view.turns.iter().map(|t| first_from(&t.items)).collect();
    assert_eq!(read, [Some(None), marked(None), marked(Some(TurnEnd::Completed))]);
    let told: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|n| match n.event {
            Event::Item { item, .. } => Some(first_from(&[item])),
            _ => None,
        })
        .collect();
    assert_eq!(told, [marked(None), marked(Some(TurnEnd::Completed))], "as the events told it");
    engine.core().store.apply(Harness::ClaudeCode, vec![Update::ThreadRemoved(receiver.clone())]);
    let unmarked = turns.turns.lock().unwrap().iter().filter(|(t, _)| *t == receiver).map(|(_, turn)| turn.clone()).collect();
    let forgotten = engine.core().store.marked(&receiver, unmarked);
    assert_eq!(forgotten.iter().map(|t| first_from(&t.items)).collect::<Vec<_>>(), vec![Some(None::<MessageFrom>); 3], "a removed thread's marks go with it");
    let _ = std::fs::remove_dir_all(root);
}

/// The queue is held in memory only: what waits when the engine stops is
/// written nowhere in its data folder, and is not delivered.
#[tokio::test]
async fn a_message_waiting_when_the_engine_stops_leaves_nothing_on_disk() {
    const SENTINEL: &str = "queued-sentinel-5f1c9a";
    let (engine, turns, root) = engine_over("sentinel", WITHOUT_STEER.to_vec());
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), HarnessSettings::default()).await.unwrap();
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
