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
        self.sink.commit(vec![Update::Thread(summary(thread, ThreadStatus::Working)), Update::Stream(StreamEvent::TurnStarted { thread: thread.clone(), turn })]).unwrap();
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

    async fn history(&self, _thread: &ThreadId) -> Result<History> {
        Ok(History::Turns(Vec::new()))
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
    let turns = Arc::new(Turns { sink: gate.sink(Harness::ClaudeCode, SinkMode::Standard), declared, calls: Mutex::default() });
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
