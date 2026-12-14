//! A test-only adapter registered through the harness ports: what its
//! supplier asks reaches the person, the person's answer reaches it as given,
//! and a read is numbered by the core before the adapter is asked.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::oneshot;

use super::*;
use crate::sink::{EventSink, SinkMode, StreamEvent, Update};

/// A harness beneath the core that is never asked anything.
pub(super) struct Idle(pub Harness);

#[async_trait]
impl HarnessAdapter for Idle {
    fn harness(&self) -> Harness {
        self.0
    }

    fn capabilities(&self) -> HarnessCapabilities {
        HarnessCapabilities::default()
    }

    async fn open(&self, _project: &ProjectId, _message: Message, _settings: TurnSettings) -> Result<ThreadId> {
        Err(crate::ports::unavailable())
    }

    async fn prompt(&self, _thread: &ThreadId, _message: Message, _settings: TurnSettings) -> Result<()> {
        Err(crate::ports::unavailable())
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        Ok(())
    }

    async fn history(&self, _thread: &ThreadId) -> Result<History> {
        Ok(History::Turns(Vec::new()))
    }

    async fn answer(&self, request: &RequestId, _answer: Answer) -> Result<()> {
        Err(EngineError::NotFound { what: format!("request {}", request.0) })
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

/// Managed installs with nothing to install.
pub(super) struct NoInstalls;

#[async_trait]
impl HarnessInstalls for NoInstalls {
    fn state(&self, harness: Harness) -> HarnessState {
        HarnessState { harness, managed: false, install: InstallState::NotInstalled, operation: None, runtime: HarnessRuntime::Idle, running_version: None, pending_restart: false, capabilities: HarnessCapabilities::default(), minimum_version: String::new(), tested_version: String::new(), account: Account::Unknown, models: Vec::new() }
    }
    async fn check_updates(&self) -> Result<()> {
        Ok(())
    }
    async fn install(&self, _harness: Harness, _update: bool) -> Result<()> {
        Ok(())
    }
    async fn cancel(&self, _harness: Harness) -> Result<()> {
        Ok(())
    }
    async fn rollback(&self, _harness: Harness) -> Result<()> {
        Ok(())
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
    /// Each message as it was sent (a new turn, or the running one steered), and each read.
    sent: Mutex<Vec<&'static str>>,
    /// Each list of projects the core told it of.
    projects: Mutex<Vec<Vec<ProjectId>>>,
    /// Each time the core told it the threads it recorded of its harness.
    recorded: Mutex<Vec<Vec<ThreadSummary>>>,
    /// Taking a project in waits until the test lets it go on.
    taking: tokio::sync::Semaphore,
    entered: tokio::sync::Notify,
}

const THREAD: &str = "antigravity:synthetic";

/// Settings a test's message is sent with, which no test adapter reads.
pub(super) fn any_settings() -> TurnSettings {
    TurnSettings { access: Access::Ask, values: Default::default() }
}

fn summary(project: &ProjectId, status: ThreadStatus) -> ThreadSummary {
    ThreadSummary {
        id: ThreadId(THREAD.into()),
        harness: Harness::Antigravity,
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

    fn capabilities(&self) -> HarnessCapabilities {
        HarnessCapabilities { actions: vec![HarnessAction::Send, HarnessAction::Approve, HarnessAction::Question, HarnessAction::Steer], settings: vec![HarnessSetting::Model], tool_pre_approval: false, session_settings: false, external_mcp_auth: false }
    }

    async fn open(&self, project: &ProjectId, _message: Message, _settings: TurnSettings) -> Result<ThreadId> {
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

    async fn prompt(&self, _thread: &ThreadId, _message: Message, _settings: TurnSettings) -> Result<()> {
        self.sent.lock().unwrap().push("prompt");
        Ok(())
    }

    async fn steer(&self, _thread: &ThreadId, _message: Message, _settings: TurnSettings) -> Result<()> {
        self.sent.lock().unwrap().push("steer");
        Ok(())
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        Ok(())
    }

    /// Something streams while the history is read: it is after the read's number.
    async fn history(&self, thread: &ThreadId) -> Result<History> {
        let item = Item { id: ItemId("late".into()), body: ItemBody::AgentMessage { text: "late".into(), phase: None }, done: true };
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

    fn mark_read(&self, _thread: &ThreadId) {
        self.sent.lock().unwrap().push("read");
    }

    async fn options(&self, _project: &ProjectId, _thread: Option<&ThreadId>, _settings: Option<TurnSettings>) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }

    fn projects_changed(&self, projects: &[Project]) {
        self.projects.lock().unwrap().push(projects.iter().map(|p| p.id.clone()).collect());
    }

    fn recorded(&self, threads: Vec<ThreadSummary>) {
        self.recorded.lock().unwrap().push(threads);
    }

    async fn project_added(&self, _project: &Project) -> Result<()> {
        self.entered.notify_one();
        self.taking.acquire().await.expect("open").forget();
        Ok(())
    }

    async fn project_removed(&self, _project: &ProjectId) {}
}

pub(super) fn config(name: &str) -> (EngineConfig, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("chirality-synthetic-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let config = EngineConfig {
        harnesses: HarnessesConfig::default(),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    };
    (config, root)
}

/// The project the synthetic engine starts with.
pub(super) fn project_p(root: &std::path::Path) -> Project {
    Project { id: ProjectId("p".into()), name: "p".into(), path: root.join("p") }
}

/// An engine with the synthetic adapter beneath its core, and that adapter.
fn synthetic(name: &str, asks: Vec<Request>) -> (Engine, Arc<Synthetic>, std::path::PathBuf) {
    let (config, root) = config(name);
    let (engine, adapter) = synthetic_over(config, &root, asks);
    (engine, adapter, root)
}

/// [`synthetic`] over `config`, which may be another engine's before it.
fn synthetic_over(config: EngineConfig, root: &std::path::Path, asks: Vec<Request>) -> (Engine, Arc<Synthetic>) {
    let gate = Gate::empty();
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = gate.sink(Harness::Antigravity, SinkMode::Standard);
    let adapter = Arc::new(Synthetic {
        sink,
        asks: Mutex::new(asks),
        waiting: Mutex::default(),
        received,
        sent: Mutex::default(),
        projects: Mutex::default(),
        recorded: Mutex::default(),
        taking: tokio::sync::Semaphore::new(0),
        entered: tokio::sync::Notify::new(),
    });
    let adapters: Vec<Arc<dyn HarnessAdapter>> = vec![Arc::new(Idle(Harness::Codex)), adapter.clone(), Arc::new(Idle(Harness::ClaudeCode))];
    let engine = Engine::assemble(config, gate, adapters, Arc::new(NoInstalls), &[project_p(root)], &Default::default()).unwrap();
    // The projects it is told of from here on.
    adapter.projects.lock().unwrap().clear();
    (engine, adapter)
}

#[tokio::test]
async fn a_new_adapter_passes_its_suppliers_requests_and_the_persons_answers_unaltered() {
    let approval = Request::Choice { title: "Edit notes.md".into(), detail: Some("Write two lines".into()), options: vec![HarnessChoice { id: "once".into(), label: "Allow once".into() }] };
    let question = Request::Question { questions: vec![Question { id: "pick".into(), header: Some("Pick".into()), text: "Which?".into(), options: vec!["A".into(), "B".into()], free_text: true }] };
    let (engine, synthetic, root) = synthetic("requests", vec![approval.clone(), question.clone()]);
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::Antigravity, message, any_settings()).await.unwrap();
    let snapshot = engine.snapshot();
    let state = &snapshot.harnesses[Harness::Antigravity as usize];
    assert_eq!(state.capabilities.actions, vec![HarnessAction::Send, HarnessAction::Approve, HarnessAction::Question, HarnessAction::Steer], "the actions are the adapter's own");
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
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::Antigravity, message, any_settings()).await.unwrap();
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
async fn a_message_to_a_working_thread_steers_it_and_any_other_starts_a_turn() {
    let (engine, synthetic, root) = synthetic("steer", Vec::new());
    let message = || Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let settings = || any_settings();
    let working = engine.start_thread(&ProjectId("p".into()), Harness::Antigravity, message(), any_settings()).await.unwrap();
    engine.send(&working, message(), settings()).await.unwrap();
    let idle = ThreadSummary { id: ThreadId("antigravity:idle".into()), ..summary(&ProjectId("p".into()), ThreadStatus::Idle) };
    synthetic.sink.commit(vec![Update::Thread(idle)]).unwrap();
    engine.send(&ThreadId("antigravity:idle".into()), message(), settings()).await.unwrap();
    assert_eq!(*synthetic.sent.lock().unwrap(), ["steer", "prompt"]);
    let unknown = engine.send(&ThreadId("antigravity:unknown".into()), message(), settings()).await;
    assert!(matches!(unknown, Err(EngineError::NotFound { .. })), "a thread the routing index does not have is no harness's: {unknown:?}");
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
    let project = engine.snapshot().projects[1].id.clone();
    let removing = tokio::spawn({
        let (engine, project) = (engine.clone(), project.clone());
        async move { engine.remove_project(&project).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!removing.is_finished(), "the removal waits for the addition to reach every adapter");
    synthetic.taking.add_permits(1);
    adding.await.unwrap().unwrap();
    removing.await.unwrap().unwrap();
    assert_eq!(engine.snapshot().projects, vec![project_p(&root)]);
    let p = ProjectId("p".into());
    assert_eq!(*synthetic.projects.lock().unwrap(), vec![vec![p.clone(), project], vec![p]], "the adapter's last list is the newest");
    assert_eq!(projects::load(&root.join("state")).unwrap(), vec![project_p(&root)]);
    let _ = std::fs::remove_dir_all(root);
}

/// The routing index outlives the engine: the next one, over the same state
/// folder, tells the adapter its threads in each project it starts with or
/// adds, and routes each call for one of them to that adapter.
#[tokio::test]
async fn a_restarted_engine_tells_each_adapter_its_recorded_threads_and_routes_them() {
    let (config, root) = config("restarted");
    let (engine, _) = synthetic_over(config.clone(), &root, Vec::new());
    let message = || Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::Antigravity, message(), any_settings()).await.unwrap();
    drop(engine);

    let (engine, synthetic) = synthetic_over(config, &root, Vec::new());
    let told = synthetic.recorded.lock().unwrap().clone();
    assert_eq!(told.len(), 1, "once, for the project it starts with");
    assert_eq!(told[0].iter().map(|t| (&t.id, t.title.as_deref(), &t.status)).collect::<Vec<_>>(), [(&thread, Some("Synthetic"), &ThreadStatus::Idle)]);
    let settings = any_settings();
    engine.send(&thread, message(), settings).await.unwrap();
    assert_eq!(*synthetic.sent.lock().unwrap(), ["prompt"], "routed to its harness by the index");
    std::fs::create_dir_all(root.join("q")).unwrap();
    synthetic.taking.add_permits(1);
    engine.add_project(root.join("q")).await.unwrap();
    assert_eq!(synthetic.recorded.lock().unwrap().len(), 2, "and again for a project added");
    assert!(synthetic.recorded.lock().unwrap()[1].is_empty(), "which has none");
    let _ = std::fs::remove_dir_all(root);
}

/// A thread whose route could not be written while the engine ran is written
/// when it shuts down, and the next engine has it.
#[tokio::test]
async fn a_route_not_written_while_running_is_written_at_shutdown() {
    let (config, root) = config("shutdown-routes");
    let (engine, _) = synthetic_over(config.clone(), &root, Vec::new());
    // A folder where the index's write is staged makes the write fail.
    let blocked = root.join("state/routing.json.tmp");
    std::fs::create_dir_all(&blocked).unwrap();
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::Antigravity, message, any_settings()).await.unwrap();
    assert!(!root.join("state/routing.json").exists());
    std::fs::remove_dir(&blocked).unwrap();
    engine.shutdown().await;
    drop(engine);
    let (_engine, synthetic) = synthetic_over(config, &root, Vec::new());
    assert_eq!(synthetic.recorded.lock().unwrap()[0].iter().map(|t| &t.id).collect::<Vec<_>>(), [&thread]);
    let _ = std::fs::remove_dir_all(root);
}

/// Two engines on one state folder each keep their own threads in the index,
/// and the next engine opens both.
#[tokio::test]
async fn two_engines_on_one_state_folder_both_keep_their_threads() {
    let (config, root) = config("two-engines");
    let (first, _) = synthetic_over(config.clone(), &root, Vec::new());
    let (second, other) = synthetic_over(config.clone(), &root, Vec::new());
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let lead = first.start_thread(&ProjectId("p".into()), Harness::Antigravity, message, any_settings()).await.unwrap();
    let id = ThreadId("antigravity:second".into());
    other.sink.commit(vec![Update::Thread(ThreadSummary { id: id.clone(), ..summary(&ProjectId("p".into()), ThreadStatus::Idle) })]).unwrap();
    first.shutdown().await;
    second.shutdown().await;
    drop((first, second));
    let (third, synthetic) = synthetic_over(config, &root, Vec::new());
    let mut told: Vec<ThreadId> = synthetic.recorded.lock().unwrap()[0].iter().map(|t| t.id.clone()).collect();
    told.sort();
    assert_eq!(told, [id.clone(), lead]);
    let settings = any_settings();
    third.send(&id, Message { text: "again".into(), attachments: vec![], workflow: None, threads: vec![] }, settings).await.unwrap();
    assert_eq!(*synthetic.sent.lock().unwrap(), ["prompt"], "routed to its harness");
    let _ = std::fs::remove_dir_all(root);
}

/// Marking a thread read reaches its harness; a thread no harness has is nothing to mark.
#[tokio::test]
async fn only_a_routed_thread_is_marked_read() {
    let (engine, synthetic, root) = synthetic("mark-read", Vec::new());
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::Antigravity, message, any_settings()).await.unwrap();
    let before = engine.snapshot().seq;
    engine.mark_read(&ThreadId("antigravity:unknown".into()));
    engine.mark_read(&thread);
    assert_eq!(engine.snapshot().seq, before, "the synthetic adapter tells nothing of a read");
    assert_eq!(*synthetic.sent.lock().unwrap(), ["read"], "once, for the routed thread");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_delivery_keeps_the_receivers_selections_and_uses_read_only_for_unknown_access() {
    let (engine, adapter, root) = synthetic("delivery-settings", Vec::new());
    let mut thread = summary(&ProjectId("p".into()), ThreadStatus::Idle);
    for (access, expected) in [(Access::Ask, Access::Ask), (Access::Unknown, Access::ReadOnly)] {
        let values = std::collections::BTreeMap::from([("model".into(), "chosen".into())]);
        thread.settings = Some(TurnSettings { access, values: values.clone() });
        adapter.sink.commit(vec![Update::Thread(thread.clone())]).unwrap();
        engine.core().gate.flush().await;
        assert_eq!(engine.core().receiving(&thread.id), TurnSettings { access: expected, values });
    }
    let _ = std::fs::remove_dir_all(root);
}
