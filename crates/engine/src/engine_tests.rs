//! A test-only adapter registered through the harness ports: what its
//! supplier asks reaches the person, the person's answer reaches it as given,
//! and a read is numbered by the core before the adapter is asked.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::oneshot;

use super::*;
use crate::assembly::Assembly;
use crate::ports::unavailable;
use crate::session::Inner;
use crate::sink::{EventSink, SinkMode, StreamEvent, Update};
use crate::transport::{ConnectFuture, Connector};

impl Engine {
    /// This engine with `adapter` beneath the core in place of its harness's own.
    fn with_adapter(&self, adapter: Arc<dyn HarnessAdapter>) -> Engine {
        let core = &self.inner.core;
        core.store.declare(adapter.harness(), adapter.capabilities());
        let adapters = core.adapters.iter().map(|a| if a.harness() == adapter.harness() { adapter.clone() } else { a.clone() }).collect();
        let core = Core { store: core.store.clone(), gate: core.gate.clone(), adapters, installs: core.installs.clone(), config: core.config.clone(), projects: Default::default() };
        let codex: Arc<Inner> = self.inner.codex.clone();
        Engine { inner: Arc::new(Assembly { core, codex }) }
    }
}

/// A Codex that never starts: these engines run no Codex.
struct NoCodex;

impl Connector for NoCodex {
    fn connect(&self, _prepared: Option<crate::harness::install::Launchable>) -> ConnectFuture {
        Box::pin(async { Err("no Codex here".to_string()) })
    }
}

/// What the supplier received: each answer with the request it answers.
type Received = Arc<Mutex<Vec<(RequestId, Answer)>>>;

/// A supplier the test is: each message asks the person something, and the
/// answer is kept as the supplier would receive it.
struct Synthetic {
    sink: EventSink,
    asks: Mutex<Vec<Request>>,
    waiting: Mutex<Vec<(RequestId, oneshot::Sender<Answer>)>>,
    received: Received,
    /// Each message as it was sent: a new turn, or the running one steered.
    sent: Mutex<Vec<&'static str>>,
    /// Each list of projects the core told it of.
    projects: Mutex<Vec<Vec<ProjectId>>>,
    /// Taking a project in waits until the test lets it go on.
    taking: tokio::sync::Semaphore,
    entered: tokio::sync::Notify,
}

const THREAD: &str = "antigravity:synthetic";

fn summary(project: &ProjectId, status: ThreadStatus) -> ThreadSummary {
    ThreadSummary {
        id: ThreadId(THREAD.into()),
        harness: Some(Harness::Antigravity),
        harness_settings: None,
        project: project.clone(),
        title: Some("Synthetic".into()),
        status,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: 1,
        settings: None,
    }
}

#[async_trait]
impl HarnessAdapter for Synthetic {
    fn harness(&self) -> Harness {
        Harness::Antigravity
    }

    fn capabilities(&self) -> Vec<HarnessAction> {
        vec![HarnessAction::Send, HarnessAction::Approve, HarnessAction::Question]
    }

    async fn open(&self, project: &ProjectId, _message: Message, _settings: SessionSettings) -> Result<ThreadId> {
        let status = if self.asks.lock().unwrap().is_empty() { ThreadStatus::Working } else { ThreadStatus::NeedsApproval };
        let mut updates = vec![Update::Thread(summary(project, status))];
        for (n, request) in self.asks.lock().unwrap().drain(..).enumerate() {
            let id = RequestId(format!("synthetic-{n}"));
            let (tx, rx) = oneshot::channel();
            self.waiting.lock().unwrap().push((id.clone(), tx));
            let received = self.received.clone();
            let answered = id.clone();
            tokio::spawn(async move {
                if let Ok(answer) = rx.await {
                    received.lock().unwrap().push((answered, answer));
                }
            });
            updates.push(Update::Pending(PendingRequest { id, thread: ThreadId(THREAD.into()), request }));
        }
        self.sink.commit(updates).expect("a standard sink takes every change");
        Ok(ThreadId(THREAD.into()))
    }

    async fn prompt(&self, _thread: &ThreadId, _message: Message, _settings: SessionSettings) -> Result<()> {
        self.sent.lock().unwrap().push("prompt");
        Ok(())
    }

    async fn steer(&self, _thread: &ThreadId, _message: Message, _settings: SessionSettings) -> Result<()> {
        self.sent.lock().unwrap().push("steer");
        Ok(())
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        Ok(())
    }

    /// Something streams while the history is read: it is after the read's number.
    async fn history(&self, thread: &ThreadId) -> Result<History> {
        let item = Item { id: ItemId("late".into()), body: ItemBody::AgentMessage { text: "late".into() }, done: true };
        self.sink.commit(vec![Update::Stream(StreamEvent::Item { thread: thread.clone(), turn: TurnId("u".into()), item })]).expect("taken");
        Ok(History::Unkept { since: None })
    }

    async fn answer(&self, request: &RequestId, answer: Answer) -> Result<()> {
        let mut waiting = self.waiting.lock().unwrap();
        let at = waiting.iter().position(|(id, _)| id == request).ok_or_else(|| EngineError::NotFound { what: format!("request {}", request.0) })?;
        let (id, tx) = waiting.remove(at);
        let _ = tx.send(answer);
        self.sink.commit(vec![Update::Resolved(id)]).expect("taken");
        Ok(())
    }

    fn mark_read(&self, _thread: &ThreadId) {}

    async fn options(&self, _project: &ProjectId, _thread: Option<&ThreadId>, _settings: Option<HarnessSettings>) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }

    fn projects_changed(&self, projects: &[Project]) {
        self.projects.lock().unwrap().push(projects.iter().map(|p| p.id.clone()).collect());
    }

    async fn project_added(&self, _project: &Project) -> Result<()> {
        self.entered.notify_one();
        self.taking.acquire().await.expect("open").forget();
        Ok(())
    }

    async fn project_removed(&self, _project: &ProjectId) {}
}

fn config(name: &str) -> (EngineConfig, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("chirality-synthetic-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let config = EngineConfig {
        harnesses: crate::testkit::harness::harnesses(&root, None, None, None),
        codex_home: Some(root.join("home")),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        codex_settings: Vec::new(),
        tools: None,
    };
    (config, root)
}

/// An engine with the synthetic adapter beneath its core, and that adapter.
fn synthetic(name: &str, asks: Vec<Request>) -> (Engine, Arc<Synthetic>, std::path::PathBuf) {
    let (config, root) = config(name);
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = engine.gate().sink(Harness::Antigravity, SinkMode::Standard);
    let adapter = Arc::new(Synthetic {
        sink,
        asks: Mutex::new(asks),
        waiting: Mutex::default(),
        received,
        sent: Mutex::default(),
        projects: Mutex::default(),
        taking: tokio::sync::Semaphore::new(0),
        entered: tokio::sync::Notify::new(),
    });
    (engine.with_adapter(adapter.clone()), adapter, root)
}

#[tokio::test]
async fn a_new_adapter_passes_its_suppliers_requests_and_the_persons_answers_unaltered() {
    let approval = Request::Choice { title: "Edit notes.md".into(), detail: Some("Write two lines".into()), options: vec![HarnessChoice { id: "once".into(), label: "Allow once".into() }] };
    let question = Request::Question { questions: vec![Question { id: "pick".into(), header: Some("Pick".into()), text: "Which?".into(), options: vec!["A".into(), "B".into()], free_text: true }] };
    let (engine, synthetic, root) = synthetic("requests", vec![approval.clone(), question.clone()]);
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::Antigravity, message, HarnessSettings::default()).await.unwrap();
    let snapshot = engine.snapshot();
    let state = &snapshot.harnesses[Harness::Antigravity as usize];
    assert_eq!(state.capabilities, vec![HarnessAction::Send, HarnessAction::Approve, HarnessAction::Question], "the actions are the adapter's own");
    let asked: Vec<_> = snapshot.pending.iter().map(|p| (p.thread.clone(), p.request.clone())).collect();
    assert_eq!(asked, vec![(thread.clone(), approval), (thread.clone(), question)], "the person sees what the supplier asked, as it asked it");
    let answers = [Answer::Choice { id: "once".into() }, Answer::Answers { answers: vec![("pick".into(), "a typed answer".into())] }];
    for (pending, answer) in snapshot.pending.iter().zip(answers.clone()) {
        engine.answer(&pending.id, answer).await.unwrap();
    }
    let ids: Vec<_> = snapshot.pending.iter().map(|p| p.id.clone()).collect();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while synthetic.received.lock().unwrap().len() < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the supplier receives both answers");
    let mut got = synthetic.received.lock().unwrap().clone();
    got.sort_by(|a, b| a.0.0.cmp(&b.0.0));
    assert_eq!(got, ids.into_iter().zip(answers).collect::<Vec<_>>(), "each answer reaches the supplier as the person gave it");
    assert!(engine.snapshot().pending.is_empty());
    let twice = engine.answer(&RequestId("synthetic-0".into()), Answer::Decline).await;
    assert!(matches!(twice, Err(EngineError::NotFound { .. })), "nothing is answered twice: {twice:?}");
    let unknown = engine.answer(&RequestId("harness-request-9".into()), Answer::Decline).await;
    assert!(matches!(unknown, Err(EngineError::NotFound { .. })), "a request no harness told of is no one's: {unknown:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_read_is_numbered_by_the_core_before_its_adapter_is_asked() {
    let (engine, _received, root) = synthetic("numbered", Vec::new());
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let mut events = engine.subscribe();
    let thread = engine.start_harness_thread(&ProjectId("p".into()), Harness::Antigravity, message, HarnessSettings::default()).await.unwrap();
    let born = events.try_recv().unwrap().seq - 1;
    let view = engine.read_thread(&thread).await.unwrap();
    let late = events.try_recv().unwrap();
    assert!(matches!(late.event, Event::Item { .. }));
    assert!(view.seq < late.seq, "what streamed during the read is after its number");
    assert_eq!(view.seq, born, "an unkept thread is numbered from before the core first told of it");
    assert!(view.turns.is_empty());
    assert_eq!(view.summary.id, thread);
    assert_eq!(engine.adapter(Harness::Antigravity).access_ceiling(&thread), None);
    assert_eq!(engine.adapter(Harness::Antigravity).subagent_caller(&thread), None);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_session_harness_refuses_what_its_supplier_does_not_offer() {
    let (config, root) = config("refusals");
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    let thread = ThreadId("claudeCode:absent".into());
    let message = || Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let refused = unavailable().to_string();
    let turn = TurnId("t".into());
    let errors = [
        engine.fork(&thread, &turn).await.unwrap_err(),
        engine.revert(&thread, &turn).await.unwrap_err(),
        engine.rename(&thread, "x".into()).await.unwrap_err(),
        engine.archive(&thread).await.unwrap_err(),
        engine.send(&thread, message(), TurnSettings { model: "m".into(), effort: None, access: Access::Ask }).await.unwrap_err(),
    ];
    assert!(errors.iter().all(|e| e.to_string() == refused), "{errors:?}");
    let claude = engine.adapter(Harness::ClaudeCode);
    let turn_settings = || SessionSettings::Turn(TurnSettings { model: "m".into(), effort: None, access: Access::Ask });
    assert_eq!(claude.steer(&thread, message(), turn_settings()).await.unwrap_err().to_string(), refused);
    assert_eq!(claude.open(&ProjectId("p".into()), message(), turn_settings()).await.unwrap_err().to_string(), refused);
    for refusal in [claude.sign_in().await, claude.cancel_sign_in().await, claude.sign_out().await] {
        assert_eq!(refusal.unwrap_err().to_string(), refused);
    }
    claude.apply_update().await.expect("a new session runs the active version");
    let unknown = claude.prompt(&thread, message(), SessionSettings::Harness(HarnessSettings::default())).await.unwrap_err();
    assert!(matches!(unknown, EngineError::NotFound { .. }), "{unknown:?}");
    // Nothing to mark: the thread is not there, and nothing is told.
    let before = engine.snapshot().seq;
    engine.mark_read(&thread);
    assert_eq!(engine.snapshot().seq, before);
    assert_eq!(Harness::Codex.prefix(), "codex");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_message_to_a_working_thread_steers_it_and_any_other_starts_a_turn() {
    let (engine, synthetic, root) = synthetic("steer", Vec::new());
    let message = || Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let settings = || TurnSettings { model: "m".into(), effort: None, access: Access::Ask };
    let working = engine.start_harness_thread(&ProjectId("p".into()), Harness::Antigravity, message(), HarnessSettings::default()).await.unwrap();
    engine.send(&working, message(), settings()).await.unwrap();
    engine.send(&ThreadId("antigravity:idle".into()), message(), settings()).await.unwrap();
    assert_eq!(*synthetic.sent.lock().unwrap(), ["steer", "prompt"]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_change_reaches_every_adapter_before_the_next_begins() {
    let (engine, synthetic, root) = synthetic("projects", Vec::new());
    std::fs::create_dir_all(root.join("folder")).unwrap();
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), root.join("folder"));
        async move { engine.add_project(folder).await }
    });
    synthetic.entered.notified().await;
    let project = engine.snapshot().projects[0].id.clone();
    let removing = tokio::spawn({
        let (engine, project) = (engine.clone(), project.clone());
        async move { engine.remove_project(&project).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!removing.is_finished(), "the removal waits for the addition to reach every adapter");
    synthetic.taking.add_permits(1);
    adding.await.unwrap().unwrap();
    removing.await.unwrap().unwrap();
    assert!(engine.snapshot().projects.is_empty());
    assert_eq!(*synthetic.projects.lock().unwrap(), vec![vec![project], vec![]], "the adapter's last list is the newest");
    assert!(projects::load(&root.join("state")).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_installs_change_harness_state_in_the_cores_one_order() {
    let (config, root) = config("installs-order");
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    engine.checked().await;
    let (gate, before) = (engine.gate().clone(), engine.snapshot().seq);
    gate.hold();
    let checking = std::thread::spawn({
        let (codex, runtime) = (engine.inner().codex.clone(), tokio::runtime::Handle::current());
        move || {
            let _entered = runtime.enter();
            codex.check_harnesses(None);
        }
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while gate.waiting() == 0 {
        assert!(std::time::Instant::now() < deadline, "the check's change reaches the sink");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(engine.snapshot().seq, before, "nothing changes while the core holds its changes");
    gate.release();
    checking.join().unwrap();
    assert!(engine.snapshot().seq > before, "applied once the core takes changes again");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
