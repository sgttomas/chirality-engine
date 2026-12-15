//! One scenario on one harness, inside the isolated run: the engine over the
//! harness's supplier, each step given to the engine's public API and its
//! expectation checked, and everything the engine says kept for the checks
//! the parent makes after.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast;

#[path = "admission.rs"]
mod admission;
#[path = "capable.rs"]
mod capable;

use super::drive::{self, Settings};
use super::scenario::{Ending, Scenario, Step};
use super::supply::{Native, Recording};
use crate::Reach;
use crate::Engine;
use crate::api::*;
use crate::testkit::record::{Recorder, Replay};
use crate::testkit::transcript::Places;
use crate::transport::{Launch, ProcessConnector};

/// What the run starts each harness's supplier with: the executable (live), or nothing (replay).
pub struct Live {
    pub binary: PathBuf,
    /// The stub model's base URL, which Codex is configured with.
    pub model: String,
}

enum Supply {
    CodexLive { recorder: Recorder, launch: Launch },
    CodexReplay(Arc<Replay>),
    Native(Arc<Native>),
}

/// The engine's outputs, a JSON value a line: every event, snapshot and view.
struct Out(std::fs::File);

impl Out {
    fn keep(&mut self, kind: &str, value: impl serde::Serialize) {
        let line = json!({ "kind": kind, "value": value }).to_string() + "\n";
        self.0.write_all(line.as_bytes()).unwrap();
    }
}

/// What is kept for the interface's replay data while taping.
struct Taped {
    rx: broadcast::Receiver<Numbered>,
    before: Snapshot,
    events: Vec<Event>,
    reads: Vec<Value>,
}

impl Taped {
    fn drain(&mut self) {
        while let Ok(numbered) = self.rx.try_recv() {
            self.events.push(numbered.event);
        }
    }
}

pub struct Runner {
    harness: Harness,
    root: PathBuf,
    live: Option<Live>,
    supply: Supply,
    places: Places,
    engine: Option<Engine>,
    events: broadcast::Receiver<Numbered>,
    out: Out,
    project: Option<Project>,
    thread: Option<ThreadId>,
    pending: Option<PendingRequest>,
    settings: Option<Settings>,
    configured: Option<drive::Configured>,
    tape: Option<Taped>,
    /// How many times the engine has restarted.
    restarts: usize,
    /// Live: Claude Code's conversations as each restart found them.
    kept: Vec<(usize, String, Vec<Value>)>,
    /// Set when the engine's events came faster than they were kept.
    lost: Arc<std::sync::atomic::AtomicBool>,
    /// The thread forked, while the steps are its fork's.
    source: Option<ThreadId>,
    /// Set when the scenario ends before its last step.
    ended: bool,
}

/// The run's folders as placeholders, so a recording holds none of this machine's paths.
pub fn places(root: &Path) -> Places {
    let path = |p: PathBuf| p.display().to_string();
    let project = path(root.join("project"));
    let key = project.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Places::new(vec![("<project>".into(), project), ("<codex-home>".into(), path(root.join("home"))), ("<root>".into(), path(root.to_path_buf())), ("<project-key>".into(), key)])
}

fn config(harness: Harness, root: &Path, binary: Option<&Path>) -> EngineConfig {
    let own = |h: Harness| {
        let path_override = if h == harness { binary.map(Path::to_path_buf) } else { Some(root.join(format!("absent-{}", h.name().replace(' ', "-")))) };
        let home = (h == Harness::Codex).then(|| root.join("home"));
        (h, HarnessConfig { path_override, home, ..HarnessConfig::default() })
    };
    EngineConfig {
        harnesses: HarnessesConfig { managed_dir: Some(root.join("managed")), allow_managed_installs: false, check_updates: false, each: Harness::ALL.map(own).into() },
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    }
}

/// Codex's environment: nothing inherited; the network goes nowhere but loopback.
fn codex_environment(root: &Path) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = [
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".to_string()),
        ("HOME", root.join("userhome").display().to_string()),
        ("TMPDIR", format!("{}/", root.join("tmp").display())),
        ("TZ", "UTC".into()),
        ("LANG", "en_US.UTF-8".into()),
        ("NO_PROXY", "127.0.0.1,localhost,::1".into()),
        ("no_proxy", "127.0.0.1,localhost,::1".into()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    for name in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        env.push((name.to_string(), "http://127.0.0.1:9".to_string()));
    }
    env
}

impl Runner {
    pub async fn new(harness: Harness, root: &Path, live: Option<Live>) -> Runner {
        let places = places(root);
        let supply = match (&live, harness) {
            (Some(live), Harness::Codex) => {
                let config = config(harness, root, Some(&live.binary));
                let mut settings = vec!["analytics.enabled=false".to_string(), "model_provider=\"openai\"".to_string(), format!("openai_base_url=\"{}\"", live.model)];
                settings.extend(crate::transport::settings(&config));
                let launch = Launch { home: config.harnesses.get(Harness::Codex).home.clone(), settings, env: Some(codex_environment(root)), cwd: Some(root.join("project")) };
                Supply::CodexLive { recorder: Recorder::new(), launch }
            }
            (None, Harness::Codex) => Supply::CodexReplay(Replay::ending(recording(root).sessions.concat(), places.clone(), true)),
            (Some(_), _) => Supply::Native(Native::live(places.clone())),
            (None, _) => Supply::Native(Native::replay(places.clone(), &recording(root))),
        };
        let out = Out(std::fs::OpenOptions::new().create(true).append(true).open(root.join("out/engine.ndjson")).unwrap());
        let (_, events) = broadcast::channel(1);
        let mut runner = Runner { harness, root: root.into(), live, supply, places, engine: None, events, out, project: None, thread: None, pending: None, settings: None, configured: None, tape: None, restarts: 0, kept: Vec::new(), lost: Arc::default(), source: None, ended: false };
        runner.start_engine().await;
        let project = runner.engine().add_project(root.join("project")).await.expect("the project is added");
        runner.project = Some(project);
        runner
    }

    fn engine(&self) -> &Engine {
        self.engine.as_ref().expect("the engine runs")
    }

    fn project(&self) -> ProjectId {
        self.project.as_ref().expect("the project").id.clone()
    }

    fn thread(&self) -> ThreadId {
        self.thread.clone().expect("a thread was started")
    }

    async fn start_engine(&mut self) {
        let binary = self.live.as_ref().map(|l| l.binary.clone());
        let config = config(self.harness, &self.root, binary.as_deref());
        let engine = match &self.supply {
            Supply::CodexLive { recorder, launch } => {
                let installs = crate::harness::install::Installs::alone(&config.harnesses);
                let connector = recorder.connector(Arc::new(ProcessConnector { launch: launch.clone(), installs: crate::managed::Managed::over(&installs) }));
                Engine::made_with(config, connector, Some(recorder.tap())).expect("the engine is made over Codex")
            }
            Supply::CodexReplay(replay) => Engine::made_with(config, replay.clone(), None).expect("the engine is made over the recording"),
            Supply::Native(native) => {
                let engine = Engine::new(config).expect("the engine is made");
                let _ = engine.inner().harnesses.suppliers.set(native.clone());
                engine
            }
        };
        // Kept from before the engine connects, so nothing it says as it starts escapes the checks.
        self.keep_events(&engine);
        self.events = engine.subscribe();
        self.out.keep("snapshot", engine.snapshot());
        match &self.supply {
            Supply::Native(_) => {
                engine.checked().await;
                if self.live.is_none() {
                    let version = recording(&self.root).version().expect("the recording names its version");
                    let ready = InstallState::Ready { version, path: format!("/work/{}", self.harness.name().replace(' ', "-").to_lowercase()).into(), update_available: None, rollback_version: None };
                    engine.inner().installs.publish(self.harness, ready);
                }
                let _ = engine.connect().await;
            }
            _ => {
                if let Err(e) = engine.connect().await {
                    engine.shutdown().await;
                    panic!("the engine did not start: {e}; {:?}", self.failure());
                }
            }
        }
        self.out.keep("snapshot", engine.snapshot());
        self.engine = Some(engine);
    }

    /// Keeps every event `engine` says, to `out/engine.ndjson`.
    fn keep_events(&self, engine: &Engine) {
        let mut collected = engine.subscribe();
        let mut out = Out(self.out.0.try_clone().unwrap());
        let lost = self.lost.clone();
        tokio::spawn(async move {
            loop {
                match collected.recv().await {
                    Ok(numbered) => out.keep("event", numbered),
                    Err(broadcast::error::RecvError::Lagged(_)) => lost.store(true, std::sync::atomic::Ordering::SeqCst),
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }

    fn failure(&self) -> Option<String> {
        match &self.supply {
            Supply::CodexReplay(replay) => replay.failure(),
            Supply::Native(native) => native.failure(),
            Supply::CodexLive { .. } => None,
        }
    }

    /// The next event `pick` takes, of the current thread.
    async fn wait<T>(&mut self, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
        let limit = if self.live.is_some() { Duration::from_secs(90) } else { Duration::from_secs(20) };
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            if let Some(failure) = self.failure() {
                panic!("the replay departed from its recording waiting for {what}: {failure}");
            }
            let step = (tokio::time::Instant::now() + Duration::from_millis(200)).min(deadline);
            match tokio::time::timeout_at(step, self.events.recv()).await {
                Ok(Ok(numbered)) => {
                    if let Some(found) = pick(&numbered.event) {
                        return found;
                    }
                }
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => {}
                Ok(Err(e)) => panic!("events ended waiting for {what}: {e}"),
                Err(_) if tokio::time::Instant::now() < deadline => {}
                Err(_) => panic!("timed out waiting for {what}"),
            }
        }
    }

    async fn read(&mut self) -> ThreadView {
        let view = self.engine().read_thread(&self.thread()).await.expect("the thread reads");
        self.out.keep("view", &view);
        if let Some(tape) = &mut self.tape {
            tape.drain();
            tape.reads.push(json!({ "afterEvents": tape.events.len(), "view": view }));
        }
        view
    }

    fn message(&self, text: &str, workflow: Option<WorkflowId>) -> Message {
        Message { text: text.into(), attachments: Vec::new(), workflow, threads: Vec::new() }
    }

    async fn workflow_id(&self, name: &str) -> WorkflowId {
        let workflows = self.engine().workflows(&self.project()).await.unwrap();
        workflows.into_iter().find(|w| w.name == name).unwrap_or_else(|| panic!("no workflow {name}")).id
    }

    pub async fn step(&mut self, step: &Step) {
        let thread = self.thread.clone();
        let for_thread = move |t: &ThreadId| Some(t) == thread.as_ref();
        match step {
            Step::Workflow { name, description, body } => {
                let folder = self.root.join("project/.chirality/workflows").join(name);
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(folder.join("WORKFLOW.md"), format!("---\nname: {name}\ndescription: {description}\n---\n{body}\n")).unwrap();
            }
            Step::Configure(how) => {
                let configured = drive::configure(self.harness, self.engine(), &self.project(), how).await;
                self.settings = Some(configured.settings.clone());
                self.configured = Some(configured);
            }
            Step::Start { text, workflow, configured } => {
                let workflow = match workflow {
                    Some(name) => Some(self.workflow_id(name).await),
                    None => None,
                };
                let settings = match configured {
                    true => self.settings.clone().expect("settings were configured"),
                    false => drive::default_settings(self.harness, self.engine()),
                };
                let message = self.message(text, workflow);
                let thread = drive::start(self.harness, self.engine(), &self.project(), message, &settings).await.expect("the thread starts");
                self.settings = Some(settings);
                self.thread = Some(thread);
            }
            Step::Send { text } => {
                let settings = self.settings.clone().unwrap_or_else(|| drive::default_settings(self.harness, self.engine()));
                drive::send(self.engine(), &self.thread(), self.message(text, None), &settings).await.expect("the message is sent");
            }
            Step::TurnEnds(ending) => {
                let state = self.wait("the turn to end", |e| match e {
                    Event::TurnEnded { thread, state, .. } if for_thread(thread) => Some(state.clone()),
                    _ => None,
                }).await;
                let expected = match ending {
                    Ending::Completed => TurnState::Completed,
                    Ending::Interrupted => TurnState::Interrupted,
                };
                assert_eq!(state, expected);
            }
            Step::Says(text) => {
                let view = self.read().await;
                let said = view.turns.last().map(agent_text).unwrap_or_default();
                assert!(said.contains(text.as_str()), "the last turn says {said:?}, not {text:?}");
            }
            Step::AsksApproval | Step::Asks { .. } => {
                let request = self.wait("a request", |e| match e {
                    Event::Pending { request } if for_thread(&request.thread) => Some(request.clone()),
                    _ => None,
                }).await;
                match step {
                    Step::Asks { question, options } => {
                        let asked = drive::questions(&request.request);
                        let same = |offered: &Vec<String>| offered.len() == options.len() && offered.iter().zip(options).all(|(label, wanted)| drive::offers(label, wanted));
                        assert!(asked.iter().any(|(q, o)| q == question && same(o)), "asked {asked:?}, not {question:?} {options:?}");
                    }
                    _ => assert!(drive::is_approval(&request.request), "not an approval: {:?}", request.request),
                }
                self.out.keep("request", &request);
                self.pending = Some(request);
            }
            Step::Allow => {
                let request = self.pending.take().expect("a request to answer");
                self.engine().answer(&request.id, drive::allow(&request.request)).await.expect("the request is answered");
            }
            Step::Answer(replies) => {
                let request = self.pending.take().expect("a question to answer");
                self.engine().answer(&request.id, drive::answer(&request.request, replies)).await.expect("the question is answered");
            }
            Step::Streams(text) => {
                let mut streamed = String::new();
                self.wait("the turn to stream", |e| match e {
                    Event::ItemDelta { thread, kind: TextKind::AgentMessage, text: delta, .. } if for_thread(thread) => {
                        streamed.push_str(delta);
                        streamed.contains(text.as_str()).then_some(())
                    }
                    Event::Item { thread, item: Item { body: ItemBody::AgentMessage { text: whole, .. }, .. }, .. } if for_thread(thread) => whole.contains(text.as_str()).then_some(()),
                    Event::TurnEnded { thread, state, .. } if for_thread(thread) => panic!("the turn ended before it streamed: {state:?}"),
                    _ => None,
                }).await;
            }
            Step::Stop => self.engine().interrupt(&self.thread()).await.expect("the turn stops"),
            Step::Restart => {
                let engine = self.engine.take().unwrap();
                self.out.keep("snapshot", engine.snapshot());
                engine.shutdown().await;
                drop(engine);
                self.restarts += 1;
                // Claude Code's own record as this restart finds it: what the engine reads to resume.
                match (&self.supply, &self.live) {
                    (Supply::Native(_), Some(_)) if self.harness == Harness::ClaudeCode => {
                        let restart = self.restarts;
                        self.kept.extend(conversations(&self.root.join("profile")).into_iter().map(|(path, rows)| (restart, path, rows)));
                    }
                    (Supply::Native(_), None) => recording(&self.root).restore(&self.places, self.restarts),
                    _ => {}
                }
                self.start_engine().await;
            }
            Step::Lacks(texts) => {
                let view = self.read().await;
                let all: Vec<String> = view.turns.iter().map(agent_text).collect();
                let found: Vec<&String> = texts.iter().filter(|text| all.iter().any(|said| said.contains(text.as_str()))).collect();
                assert!(found.is_empty(), "the thread already holds {found:?}: {all:?}");
            }
            Step::Remembers(texts) => {
                let view = self.read().await;
                let all: Vec<String> = view.turns.iter().map(agent_text).collect();
                let mut at = 0;
                for text in texts {
                    at += all[at..].iter().position(|said| said.contains(text.as_str())).unwrap_or_else(|| panic!("the thread does not hold {text:?} in order: {all:?}"));
                }
            }
            Step::SettingsKept => {
                let summary = self.engine().snapshot().threads.into_iter().find(|t| Some(&t.id) == self.thread.as_ref()).expect("the thread is listed");
                assert!(drive::kept(&summary, self.settings.as_ref().unwrap()), "{summary:?} lost {:?}", self.settings);
            }
            Step::WorkflowChosen(name) => {
                let id = self.workflow_id(name).await;
                let view = self.read().await;
                let first = view.turns.first().and_then(|t| t.items.iter().find_map(|i| match &i.body {
                    ItemBody::UserMessage { workflow, .. } => Some(workflow.clone()),
                    _ => None,
                }));
                assert_eq!(first, Some(Some(id)), "the first message lost its workflow");
            }
            Step::ElsewhereFails { text } => {
                let other = drive::elsewhere(self.harness);
                assert!(drive::fails_elsewhere(self.engine(), &self.project(), other, self.message(text, None)).await, "{other:?} started without its executable");
                let state = self.engine().snapshot().harnesses.into_iter().find(|h| h.harness == other).unwrap();
                assert!(!matches!(state.install, InstallState::Ready { .. }), "{other:?} reads as ready");
            }
            Step::Tape => {
                let engine = self.engine();
                self.tape = Some(Taped { rx: engine.subscribe(), before: engine.snapshot(), events: Vec::new(), reads: Vec::new() });
            }
            Step::Read => {
                self.read().await;
            }
            Step::Export => self.export().await,
            Step::Declared => self.declared().await,
            Step::Tries(action) => self.tries(*action).await,
            Step::Arrives(texts) => self.arrives(texts).await,
            Step::SendFrom { sender, text, report } => self.send_from(sender, text, *report).await,
            Step::SenderArchived(sender) => self.sender_archived(sender),
            Step::ReceiverClosed => self.receiver_closed(),
            Step::ArrivesFrom(arrivals) => self.arrives_from(arrivals).await,
            Step::NothingArrives => self.nothing_arrives().await,
            Step::Forks => self.forks().await,
            Step::Source => self.thread = Some(self.source.take().expect("a fork's steps")),
        }
        let snapshot = self.engine().snapshot();
        self.out.keep("snapshot", snapshot);
    }

    /// What was taped, as the interface's replay data takes it.
    async fn export(&mut self) {
        let mut tape = self.tape.take().expect("taping began");
        tape.drain();
        let engine = self.engine();
        let project = self.project();
        let mut workflows = Vec::new();
        let mut instructions = serde_json::Map::new();
        for workflow in engine.workflows(&project).await.unwrap().into_iter().filter(|w| w.source == "project") {
            let doc = engine.read_workflow(&project, &workflow.id).await.unwrap();
            instructions.insert(workflow.id.0.clone(), json!(doc.body));
            workflows.push(workflow);
        }
        let configured = self.configured.as_ref();
        let data = json!({
            "options": configured.and_then(|c| c.offered.clone()), "configuredOptions": configured.and_then(|c| c.chosen.clone()),
            "before": tape.before, "events": tape.events, "after": engine.snapshot(), "reads": tape.reads,
            "workflows": workflows, "instructions": instructions,
        });
        std::fs::write(self.root.join("out/export.json"), serde_json::to_vec_pretty(&data).unwrap()).unwrap();
    }

    /// Ends the run: the engine shut down, and, live, the recording written.
    pub async fn finish(mut self, name: &str) {
        assert!(!self.lost.load(std::sync::atomic::Ordering::SeqCst), "events came faster than they were kept");
        let engine = self.engine.take().unwrap();
        let version = engine.snapshot().harnesses.into_iter().find(|h| h.harness == self.harness).and_then(|h| match (h.running_version, h.install) {
            (Some(running), _) => Some(running),
            (None, InstallState::Ready { version, .. }) => Some(version),
            _ => None,
        });
        if let Supply::CodexLive { recorder, .. } = &self.supply {
            recorder.stop();
        }
        engine.shutdown().await;
        drop(engine);
        tokio::time::sleep(Duration::from_millis(300)).await;
        match &self.supply {
            Supply::CodexLive { recorder, .. } => {
                assert_eq!(version.as_deref(), Some(crate::testkit::transcript::VERSION), "Codex ran another version");
                let entries = recorder.finish(name, self.places.clone());
                self.write(Recording { sessions: vec![entries], files: Vec::new() });
            }
            Supply::CodexReplay(replay) => replay.finish(),
            Supply::Native(native) if self.live.is_some() => {
                let protocol = if self.harness == Harness::Antigravity { "antigravity.acp" } else { "claude-code.stream-json" };
                let version = version.expect("the harness reported its version");
                let files = std::mem::take(&mut self.kept);
                self.write(native.recording(protocol, &version, name, files));
            }
            Supply::Native(native) => {
                if let Some(failure) = native.failure() {
                    panic!("the replay departed from its recording: {failure}");
                }
                native.finish();
            }
        }
    }

    fn write(&self, recording: Recording) {
        std::fs::write(self.root.join("recorded.ndjson"), recording.text()).unwrap();
    }
}

fn recording(root: &Path) -> Recording {
    Recording::read(&root.join("recording.ndjson"))
}

fn agent_text(turn: &Turn) -> String {
    turn.items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::AgentMessage { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The conversations Claude Code kept in `profile`, which it reads again to
/// resume one and the engine reads for its history: each file's rows.
fn conversations(profile: &Path) -> Vec<(String, Vec<Value>)> {
    let mut found = Vec::new();
    let Ok(projects) = std::fs::read_dir(profile.join("projects")) else { return found };
    for project in projects.flatten() {
        for file in std::fs::read_dir(project.path()).into_iter().flatten().flatten() {
            let path = file.path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                let rows = std::fs::read_to_string(&path).unwrap().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
                found.push((path.display().to_string(), rows));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Runs the scenario at `root` on `harness`, as the isolated child.
pub async fn run(harness: Harness, root: &Path, live: Option<Live>, name: &str, scenario: &Scenario) {
    let mut runner = Runner::new(harness, root, live).await;
    for (n, step) in scenario.steps.iter().enumerate() {
        if runner.ended {
            break;
        }
        let done = tokio::time::timeout(Duration::from_secs(150), runner.step(step)).await;
        assert!(done.is_ok(), "step {n} ({step:?}) did not finish in time");
    }
    runner.finish(name).await;
}
