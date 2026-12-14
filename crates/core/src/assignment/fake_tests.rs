//! A supplier for each harness beneath an assembled core, as the tests of
//! assignment drive it: each turn runs until the test ends it with a reply,
//! and its history is what it was sent and said.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use super::Binding;
use crate::api::*;
use crate::ports::{HarnessAdapter, HarnessInstalls, History};
use crate::sink::{EventSink, Gate, SinkMode, StreamEvent, Update};
use crate::{Engine, Harness};

pub(super) fn id(s: &str) -> ThreadId {
    ThreadId(s.into())
}

pub(super) fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] }
}

pub(super) fn at(access: Access) -> TurnSettings {
    TurnSettings { access, values: [("model".to_string(), "m".to_string())].into() }
}

/// One harness's supplier: what it was asked, and its threads' history.
pub(super) struct Fake {
    harness: Harness,
    sink: EventSink,
    pub calls: Mutex<Vec<String>>,
    turns: Mutex<Vec<(ThreadId, Turn)>>,
    summaries: Mutex<HashMap<ThreadId, ThreadSummary>>,
    next: AtomicUsize,
    /// What each thread's access is as the supplier reports it.
    pub ceilings: Mutex<HashMap<ThreadId, Access>>,
    /// Each subagent the supplier names, with its root thread.
    pub subagents: Mutex<HashMap<ThreadId, ThreadId>>,
    /// History cannot be read.
    pub unreadable: AtomicBool,
    /// History is never answered.
    pub hangs: AtomicBool,
    /// A thread's summary says no access, though its ceiling is known.
    pub summaries_unknown: AtomicBool,
    /// History says the supplier has not kept the thread.
    pub unkept: AtomicBool,
    /// A new thread's first turn ends as it is opened, before the open returns.
    pub quick: Mutex<Option<String>>,
    /// Messages it refuses.
    pub refuses: Mutex<Vec<String>>,
    /// How many of its turns have ended.
    ended: AtomicUsize,
}

impl Fake {
    fn new(harness: Harness, gate: &Arc<Gate>) -> Arc<Fake> {
        Arc::new(Fake {
            harness,
            sink: gate.sink(harness, SinkMode::Standard),
            calls: Mutex::default(),
            turns: Mutex::default(),
            summaries: Mutex::default(),
            next: AtomicUsize::new(1),
            ceilings: Mutex::default(),
            subagents: Mutex::default(),
            unreadable: AtomicBool::new(false),
            hangs: AtomicBool::new(false),
            summaries_unknown: AtomicBool::new(false),
            unkept: AtomicBool::new(false),
            quick: Mutex::default(),
            refuses: Mutex::default(),
            ended: AtomicUsize::new(0),
        })
    }

    fn call(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn commit(&self, thread: &ThreadId, change: impl FnOnce(&mut ThreadSummary), mut more: Vec<Update>) {
        let summary = {
            let mut summaries = self.summaries.lock().unwrap();
            let summary = summaries.get_mut(thread).expect("a thread of this supplier");
            change(summary);
            summary.clone()
        };
        more.insert(0, Update::Thread(summary));
        self.sink.commit(more).unwrap();
    }

    /// A turn begins with the message: the thread works.
    fn begin(&self, thread: &ThreadId, text: &str, settings: &TurnSettings) {
        let turn = TurnId(format!("turn-{}", self.next.fetch_add(1, Ordering::SeqCst)));
        let body = ItemBody::UserMessage { text: text.into(), attachments: vec![], workflow: None, threads: vec![], from: None };
        let item = Item { id: ItemId(format!("{}-user", turn.0)), body, done: true };
        self.turns.lock().unwrap().push((thread.clone(), Turn { id: turn.clone(), items: vec![item.clone()], state: TurnState::Running }));
        // A summary that says no access, as Claude Code's and Antigravity's adapters' do.
        let access = if self.summaries_unknown.load(Ordering::SeqCst) { Access::Unknown } else { settings.access };
        let settings = TurnSettings { access, ..settings.clone() };
        let started = StreamEvent::TurnStarted { thread: thread.clone(), turn: turn.clone() };
        self.commit(thread, |s| (s.status, s.settings) = (ThreadStatus::Working, Some(settings)), vec![Update::Stream(started), Update::Stream(StreamEvent::Item { thread: thread.clone(), turn, item })]);
    }

    /// The thread's running turn ends with `reply`, as `state` says.
    pub fn end(&self, thread: &ThreadId, reply: &str, state: TurnState) {
        self.end_saying(thread, vec![(reply, None)], state)
    }

    /// The thread's running turn ends with these messages, as `state` says.
    pub fn end_saying(&self, thread: &ThreadId, said: Vec<(&str, Option<MessagePhase>)>, state: TurnState) {
        let turn = {
            let mut turns = self.turns.lock().unwrap();
            let (_, turn) = turns.iter_mut().rev().find(|(t, turn)| t == thread && turn.state == TurnState::Running).expect("a running turn");
            for (n, (text, phase)) in said.into_iter().enumerate() {
                let id = if n == 0 { format!("{}-reply", turn.id.0) } else { format!("{}-reply-{n}", turn.id.0) };
                turn.items.push(Item { id: ItemId(id), body: ItemBody::AgentMessage { text: text.into(), phase }, done: true });
            }
            turn.state = state.clone();
            turn.clone()
        };
        self.ended.fetch_add(1, Ordering::SeqCst);
        let item = turn.items.last().unwrap().clone();
        let events = vec![Update::Stream(StreamEvent::Item { thread: thread.clone(), turn: turn.id.clone(), item }), Update::Stream(StreamEvent::TurnEnded { thread: thread.clone(), turn: turn.id, state })];
        self.commit(thread, |s| s.status = ThreadStatus::Idle, events);
    }

    /// The text of each turn's first message on the thread, as the supplier was sent it.
    pub fn sent(&self, thread: &ThreadId) -> Vec<String> {
        let turns = self.turns.lock().unwrap();
        turns.iter().filter(|(t, _)| t == thread).filter_map(|(_, turn)| match &turn.items[0].body {
            ItemBody::UserMessage { text, .. } => Some(text.clone()),
            _ => None,
        }).collect()
    }

    fn opened(&self, project: &ProjectId, message: Message, settings: TurnSettings) -> ThreadId {
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        let thread = match self.harness {
            Harness::Codex => ThreadId(format!("codex-{n}")),
            harness => ThreadId(format!("{}:{n}", harness.prefix())),
        };
        let summary = ThreadSummary { id: thread.clone(), harness: self.harness, project: project.clone(), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: n as i64, settings: None };
        self.summaries.lock().unwrap().insert(thread.clone(), summary);
        self.ceilings.lock().unwrap().insert(thread.clone(), settings.access);
        self.begin(&thread, &message.text, &settings);
        if let Some(reply) = self.quick.lock().unwrap().take() {
            self.end(&thread, &reply, TurnState::Completed);
        }
        thread
    }
}

#[async_trait]
impl HarnessAdapter for Fake {
    fn harness(&self) -> Harness {
        self.harness
    }

    fn capabilities(&self) -> HarnessCapabilities {
        use HarnessAction::*;
        let tool_pre_approval = self.harness != Harness::Antigravity;
        // As the real adapters declare it: Codex alone renames a thread.
        let actions = if self.harness == Harness::Codex { vec![Send, Stop, Rename, Archive] } else { vec![Send, Stop, Archive] };
        HarnessCapabilities { actions, settings: vec![HarnessSetting::Model], tool_pre_approval, session_settings: false, external_mcp_auth: false }
    }

    async fn open(&self, project: &ProjectId, message: Message, settings: TurnSettings) -> Result<ThreadId> {
        self.call(format!("open {:?}", settings.access));
        Ok(self.opened(project, message, settings))
    }

    /// Within the ceiling where this supplier has a level there: Antigravity has none below full access.
    async fn open_bounded(&self, project: &ProjectId, message: Message, settings: TurnSettings, ceiling: Access) -> Result<ThreadId> {
        self.call(format!("open {:?} within {ceiling:?} {}", settings.access, settings.value("model").unwrap_or("-")));
        if self.harness == Harness::Antigravity && ceiling != Access::FullAccess {
            return Err(EngineError::access_ceiling(self.harness, ceiling));
        }
        let access = match settings.access {
            Access::Unknown if ceiling != Access::Unknown => ceiling,
            asked if asked != Access::Unknown && asked.within(ceiling) => asked,
            _ => Access::ReadOnly,
        };
        Ok(self.opened(project, message, TurnSettings { access, ..settings }))
    }

    async fn prompt(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
        self.call(format!("prompt {} {:?}", thread.0, settings.access));
        if self.refuses.lock().unwrap().iter().any(|r| message.text.ends_with(r.as_str())) {
            return Err(EngineError::Invalid { message: "refused".into() });
        }
        self.begin(thread, &message.text, &settings);
        Ok(())
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        Ok(())
    }

    async fn rename(&self, thread: &ThreadId, title: String) -> Result<()> {
        self.commit(thread, |s| s.title = Some(title), vec![]);
        Ok(())
    }

    async fn close(&self, thread: &ThreadId) -> Result<()> {
        self.summaries.lock().unwrap().remove(thread);
        self.sink.commit(vec![Update::ThreadRemoved(thread.clone())]).unwrap();
        Ok(())
    }

    async fn history(&self, thread: &ThreadId) -> Result<History> {
        if self.hangs.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        if self.unreadable.load(Ordering::SeqCst) {
            return Err(EngineError::Supplier { harness: self.harness, message: "unreadable".into() });
        }
        if self.unkept.load(Ordering::SeqCst) {
            return Ok(History::Unkept { since: None });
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

    /// Takes in the threads recorded, as after a restart: idle, with no history read yet.
    fn recorded(&self, threads: Vec<ThreadSummary>) {
        for thread in threads {
            self.summaries.lock().unwrap().insert(thread.id.clone(), thread.clone());
            self.sink.commit(vec![Update::Thread(thread)]).unwrap();
        }
    }

    async fn project_added(&self, _project: &Project) -> Result<()> {
        Ok(())
    }

    async fn project_removed(&self, _project: &ProjectId) {}

    fn access_ceiling(&self, assigner: &ThreadId) -> Option<Access> {
        self.ceilings.lock().unwrap().get(assigner).copied()
    }

    fn subagent_caller(&self, thread: &ThreadId) -> Option<ThreadId> {
        self.subagents.lock().unwrap().get(thread).cloned()
    }
}

struct NoInstalls;

#[async_trait]
impl HarnessInstalls for NoInstalls {
    fn state(&self, _harness: Harness) -> HarnessState {
        unreachable!()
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

/// An engine over a supplier for each harness, its state in `root`, with the engine's tools.
pub(super) struct World {
    pub engine: Engine,
    pub fakes: Vec<Arc<Fake>>,
    pub tools: AppTools,
    pub root: PathBuf,
    pub projects: Vec<Project>,
}

pub(super) fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("chirality-assignment-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for project in ["p", "q"] {
        std::fs::create_dir_all(root.join(project)).unwrap();
    }
    root.canonicalize().unwrap()
}

impl World {
    /// The engine again over `root`'s state, as after a restart, the other engine left as it is.
    pub fn again(root: &std::path::Path) -> World {
        World::new(root)
    }

    pub fn new(root: &std::path::Path) -> World {
        let config = EngineConfig { harnesses: HarnessesConfig::default(), state_dir: root.join("state"), workflow_roots: Vec::new(), tools: None, external: Vec::new() };
        let gate = Gate::empty();
        let fakes: Vec<Arc<Fake>> = Harness::ALL.into_iter().map(|h| Fake::new(h, &gate)).collect();
        let adapters = fakes.iter().map(|f| f.clone() as Arc<dyn HarnessAdapter>).collect();
        let projects: Vec<Project> = ["p", "q"].iter().map(|p| Project { id: ProjectId((*p).into()), name: p.to_uppercase(), path: root.join(p) }).collect();
        let binding = Binding::new();
        let tools = binding.served(None).tools().clone();
        let engine = Engine::assemble(config, gate, adapters, Arc::new(NoInstalls), &projects, &binding).unwrap();
        World { engine, fakes, tools, root: root.to_path_buf(), projects }
    }

    pub fn fake(&self, harness: Harness) -> &Arc<Fake> {
        &self.fakes[harness as usize]
    }

    pub fn fake_of(&self, thread: &ThreadId) -> &Arc<Fake> {
        self.fake(crate::owner(thread))
    }

    /// A thread the person starts on `harness` in project `p`, at `access`, its first turn ended.
    pub async fn thread(&self, harness: Harness, access: Access) -> ThreadId {
        let thread = self.engine.start_thread(&ProjectId("p".into()), harness, message("Hello."), at(access)).await.unwrap();
        self.end(&thread, "Hi.").await;
        thread
    }

    pub async fn end(&self, thread: &ThreadId, reply: &str) {
        self.fake_of(thread).end(thread, reply, TurnState::Completed);
        self.engine.core().gate.flush().await;
    }

    /// The answer to `caller`'s call of `tool`.
    pub async fn call(&self, caller: &ThreadId, tool: &str, arguments: Value) -> ToolOutput {
        let call = ToolCall { thread: caller.clone(), project: ProjectId("p".into()), turn: TurnId("t".into()), item: ItemId("i".into()), namespace: Some(super::NAMESPACE.into()), tool: tool.into(), arguments: arguments.to_string() };
        let output = self.tools.handler.call(call).await;
        self.engine.core().gate.flush().await;
        output
    }

    /// The JSON a call answered with, which must have succeeded.
    pub async fn answer(&self, caller: &ThreadId, tool: &str, arguments: Value) -> Value {
        let output = self.call(caller, tool, arguments).await;
        let ToolContent::Text(text) = &output.content[0] else { panic!("text") };
        assert!(output.success, "{tool} failed: {text}");
        serde_json::from_str(text).unwrap()
    }

    /// The text a call failed with.
    pub async fn refused(&self, caller: &ThreadId, tool: &str, arguments: Value) -> String {
        let output = self.call(caller, tool, arguments).await;
        let ToolContent::Text(text) = &output.content[0] else { panic!("text") };
        assert!(!output.success, "{tool} succeeded: {text}");
        text.clone()
    }

    pub fn summary(&self, thread: &ThreadId) -> ThreadSummary {
        self.engine.snapshot().threads.into_iter().find(|t| &t.id == thread).expect("listed")
    }

    /// Waits until `done` holds.
    pub async fn until(&self, what: &str, done: impl Fn() -> bool) {
        let waited = tokio::time::timeout(Duration::from_secs(5), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        assert!(waited.await.is_ok(), "waited for {what}");
    }

    /// Waits until every turn that has ended has been looked at for a report, and what it posted is given.
    pub async fn settled(&self) {
        let looked = &self.engine.core().assignments.looked;
        let ended = || self.fakes.iter().map(|f| f.ended.load(Ordering::SeqCst)).sum::<usize>();
        self.until("the turn ends to be looked at", || looked.load(Ordering::SeqCst) >= ended()).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        self.engine.core().gate.flush().await;
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A thread's first message on its supplier, as a delivery the engine did not see start would have sent it.
pub(super) async fn started_unseen(world: &World, thread: &ThreadId, text: &str) {
    world.fake_of(thread).prompt(thread, message(text), at(Access::Ask)).await.unwrap();
    world.engine.core().gate.flush().await;
}

/// Every ordered pair of harnesses, each with itself too.
pub(super) fn pairs() -> Vec<(Harness, Harness)> {
    Harness::ALL.into_iter().flat_map(|a| Harness::ALL.into_iter().map(move |b| (a, b))).collect()
}
