//! One run of a scenario: its folders, the engine, and either the real Codex
//! against the stub model (live or recording) or a recorded transcript.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec};
use tokio::sync::broadcast;

use super::apptools::{self, TestTools};
use super::record::{Recorder, Replay};
use super::stub::{Script, Stub};
use super::transcript::{self, Places};
use crate::Reach;
use crate::api::*;
use crate::testkit::CodexSettings;
use crate::transport::{Connector, Launch, ProcessConnector};
use crate::Engine;

/// Codex at its Tested Version, named by `CHIRALITY_TEST_CODEX`; the tests that run it
/// are skipped without it.
pub fn codex() -> Option<PathBuf> {
    std::env::var_os("CHIRALITY_TEST_CODEX").map(PathBuf::from).filter(|p| p.is_file())
}

pub fn codex_present() -> bool {
    codex().is_some()
}

/// Where runs against Codex at its Tested Version keep their folders:
/// A test's harnesses: the executables named, a scratch managed folder
/// under `root` and Codex's scratch home `root/home` (never the person's own).
pub fn harnesses(root: &Path, codex: Option<PathBuf>, antigravity: Option<PathBuf>, claude_code: Option<PathBuf>) -> HarnessesConfig {
    let path = |path_override| HarnessConfig { path_override, ..HarnessConfig::default() };
    let codex = HarnessConfig { home: Some(root.join("home")), ..path(codex) };
    let each = [(Harness::Codex, codex), (Harness::Antigravity, path(antigravity)), (Harness::ClaudeCode, path(claude_code))].into();
    HarnessesConfig { managed_dir: Some(root.join("managed-harnesses")), each, ..HarnessesConfig::default() }
}

/// `harnesses` with Codex's home at `home`, a scratch one.
pub fn codex_home(mut harnesses: HarnessesConfig, home: PathBuf) -> HarnessesConfig {
    harnesses.each.entry(Harness::Codex).or_default().home = Some(home);
    harnesses
}

/// Codex's state in a snapshot.
pub fn codex_state(snapshot: &Snapshot) -> &HarnessState {
    &snapshot.harnesses[Harness::Codex as usize]
}

/// `CHIRALITY_TEST_SCRATCH`, or a folder in the system's temporary directory.
pub fn scratch() -> PathBuf {
    std::env::var_os("CHIRALITY_TEST_SCRATCH").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("chirality-engine-tests"))
}

/// A Chirality Library edition's `workflows` folder, named by
/// `CHIRALITY_TEST_LIBRARY`; the tests that read it are skipped without it.
pub fn library() -> Option<PathBuf> {
    std::env::var_os("CHIRALITY_TEST_LIBRARY").map(PathBuf::from).filter(|p| p.is_dir())
}

/// A fresh root holding the project, the Codex home, the engine's state,
/// the person's home and a temporary folder.
pub struct Run {
    pub root: PathBuf,
}

static RUNS: AtomicUsize = AtomicUsize::new(0);

impl Run {
    pub fn new(base: &Path, name: &str) -> Run {
        let n = RUNS.fetch_add(1, Ordering::SeqCst);
        let root = base.join(format!("{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["project", "home", "state", "userhome", "tmp"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Run { root: root.canonicalize().unwrap() }
    }

    pub fn project(&self) -> PathBuf {
        self.root.join("project")
    }

    /// `codex` names the executable a live run launches; a replay names none, so
    /// what it produces is the same with `CHIRALITY_TEST_CODEX` set or not.
    pub(super) fn config(&self, tools: Option<&Arc<TestTools>>, codex: Option<PathBuf>) -> EngineConfig {
        EngineConfig {
            harnesses: harnesses(&self.root, codex, None, None),
            state_dir: self.root.join("state"),
            workflow_roots: library().into_iter().collect(),
            tools: tools.map(|t| t.app_tools()),
            external: Vec::new(),
        }
    }

    pub(super) fn places(&self, stub_port: u16) -> Places {
        let path = |p: PathBuf| p.display().to_string();
        let mut pairs = vec![
            ("<project>".to_string(), path(self.project())),
            ("<codex-home>".to_string(), path(self.root.join("home"))),
            ("<root>".to_string(), path(self.root.clone())),
        ];
        if let Some(library) = library() {
            pairs.push(("<library>".to_string(), path(library)));
        }
        if stub_port != 0 {
            pairs.push(("<stub>".to_string(), format!("127.0.0.1:{stub_port}")));
        }
        Places::new(pairs)
    }

    /// Codex's environment: nothing inherited; the network goes nowhere but loopback.
    fn environment(&self) -> Vec<(String, String)> {
        let mut env = vec![
            ("PATH".to_string(), "/usr/bin:/bin:/usr/sbin:/sbin".to_string()),
            ("HOME".to_string(), self.root.join("userhome").display().to_string()),
            ("TMPDIR".to_string(), format!("{}/", self.root.join("tmp").display())),
            ("TZ".to_string(), "UTC".to_string()),
            ("LANG".to_string(), "en_US.UTF-8".to_string()),
            ("NO_PROXY".to_string(), "127.0.0.1,localhost,::1".to_string()),
            ("no_proxy".to_string(), "127.0.0.1,localhost,::1".to_string()),
        ];
        for name in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
            env.push((name.to_string(), "http://127.0.0.1:9".to_string()));
        }
        env
    }
}

enum Mode {
    Live { stub: Stub, recorder: Option<Recorder> },
    Replay(Arc<Replay>),
}

/// What a scenario works with.
pub struct Ctx {
    pub engine: Engine,
    pub events: broadcast::Receiver<Numbered>,
    pub run: Run,
    /// When set, keeps every event and each thread view the scenario reads.
    pub tape: Option<std::sync::Mutex<Tape>>,
    /// The application's tools, for the scenarios that have them.
    pub tools: Option<Arc<TestTools>>,
    mode: Mode,
    places: Places,
}

/// The events since taping began, and each view read with how many events preceded it.
pub struct Tape {
    pub rx: broadcast::Receiver<Numbered>,
    pub events: Vec<Event>,
    pub reads: Vec<(usize, ThreadView)>,
}

impl Tape {
    pub fn drain(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(numbered) => self.events.push(numbered.event),
                Err(broadcast::error::TryRecvError::Lagged(n)) => panic!("{n} events lost"),
                Err(_) => return,
            }
        }
    }
}

impl Ctx {
    /// The real Codex against the stub; with `record`, the frames are kept.
    pub async fn live(name: &str, record: bool) -> Ctx {
        Ctx::live_with(name, record, None).await
    }

    /// Live, with `app_tools` in place of the scenario's own; the engine's
    /// start-up check of them is skipped, so Codex's own can be seen.
    pub async fn live_with(name: &str, record: bool, app_tools: Option<AppTools>) -> Ctx {
        Ctx::live_configured(name, record, |config| {
            if app_tools.is_some() {
                config.tools = app_tools;
            }
        })
        .await
    }

    /// Live, with the engine's configuration as `configure` leaves it.
    pub async fn live_configured(name: &str, record: bool, configure: impl FnOnce(&mut EngineConfig)) -> Ctx {
        let run = Run::new(&scratch(), name);
        let stub = Stub::start().await;
        let tools = apptools::for_scenario(name);
        let mut config = run.config(tools.as_ref(), codex());
        configure(&mut config);
        let mut settings = vec!["analytics.enabled=false".to_string(), "model_provider=\"openai\"".to_string(), format!("openai_base_url=\"{}\"", stub.base_url())];
        settings.extend(crate::transport::settings(&config));
        let launch = Launch { home: config.harnesses.get(Harness::Codex).home.clone(), settings, env: Some(run.environment()), cwd: Some(run.project()) };
        let recorder = record.then(Recorder::new);
        let installs = crate::harness::install::Installs::alone(&config.harnesses);
        let mut connector: Arc<dyn crate::transport::Connector> = Arc::new(ProcessConnector { launch, installs: crate::managed::Managed::over(&installs) });
        let mut tap = None;
        if let Some(recorder) = &recorder {
            connector = recorder.connector(connector);
            tap = Some(recorder.tap());
        }
        let places = run.places(stub.port);
        let engine = Engine::start_with(config, connector, tap).await.expect("the engine starts");
        let events = engine.subscribe();
        Ctx { engine, events, run, tape: None, tools, mode: Mode::Live { stub, recorder }, places }
    }

    /// The engine over `replay`, the recorded transcript for `name`, which
    /// `connector` connects it to.
    async fn over(name: &str, run: Run, replay: Arc<Replay>, connector: Arc<dyn Connector>) -> Ctx {
        let places = run.places(0);
        let tools = apptools::for_scenario(name);
        let engine = match Engine::start_with(run.config(tools.as_ref(), None), connector, None).await {
            Ok(engine) => engine,
            Err(e) => panic!("the engine did not start: {e}; {:?}", replay.failure()),
        };
        let events = engine.subscribe();
        Ctx { engine, events, run, tape: None, tools, mode: Mode::Replay(replay), places }
    }

    /// Reads a thread, keeping the view on the tape if there is one.
    pub async fn read_thread(&self, thread: &ThreadId) -> ThreadView {
        let view = self.engine.read_thread(thread).await.expect("the thread reads");
        if let Some(tape) = &self.tape {
            let mut tape = tape.lock().unwrap();
            tape.drain();
            let at = tape.events.len();
            tape.reads.push((at, view.clone()));
        }
        view
    }

    pub fn is_live(&self) -> bool {
        matches!(self.mode, Mode::Live { .. })
    }

    /// Scripts the stub model for turns whose message carries `STUB[key]`.
    pub fn script(&self, key: &str, script: Script) {
        if let Mode::Live { stub, .. } = &self.mode {
            stub.script(key, script);
        }
    }

    /// Ends Codex as if it had died. In a replay the transcript does, where
    /// Codex was recorded ending, once this is called, so nothing is asked of
    /// the Codex running by then, which may already be its replacement.
    pub fn kill_codex(&self) {
        match &self.mode {
            Mode::Live { .. } => self.engine.inner().kill_codex(),
            Mode::Replay(replay) => replay.kill(),
        }
    }

    /// Returns once the engine has sent everything the recording has before its `nth` (from 1)
    /// frame like `frame`; live, after `live`, as nothing can be known of Codex's progress.
    pub async fn sent_before(&self, nth: usize, frame: serde_json::Value, live: Duration) {
        match &self.mode {
            Mode::Replay(replay) => replay.reached(nth, &frame).await,
            Mode::Live { .. } => tokio::time::sleep(live).await,
        }
    }

    /// The next event `pick` accepts, skipping others.
    pub async fn wait<T>(&mut self, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
        let limit = if self.is_live() { Duration::from_secs(60) } else { Duration::from_secs(10) };
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            if let Some(failure) = self.replay_failure() {
                panic!("replay failed waiting for {what}: {failure}");
            }
            let step = (tokio::time::Instant::now() + Duration::from_millis(200)).min(deadline);
            let event = match tokio::time::timeout_at(step, self.events.recv()).await {
                Ok(Ok(numbered)) => numbered.event,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(e)) => panic!("events ended waiting for {what}: {e}"),
                Err(_) if tokio::time::Instant::now() < deadline => continue,
                Err(_) => panic!("timed out waiting for {what}"),
            };
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    }

    pub async fn turn_ended(&mut self, thread: &ThreadId) -> (TurnId, TurnState) {
        self.wait("the turn to end", |e| match e {
            Event::TurnEnded { thread: t, turn, state } if t == thread => Some((turn.clone(), state.clone())),
            _ => None,
        })
        .await
    }

    /// The application's tools this scenario runs with.
    pub fn app_tools(&self) -> Arc<TestTools> {
        self.tools.clone().expect("this scenario has the application's tools")
    }

    pub async fn pending(&mut self, thread: &ThreadId) -> PendingRequest {
        self.wait("a request", |e| match e {
            Event::Pending { request } if &request.thread == thread => Some(request.clone()),
            _ => None,
        })
        .await
    }

    fn replay_failure(&self) -> Option<String> {
        match &self.mode {
            Mode::Replay(replay) => replay.failure(),
            Mode::Live { .. } => None,
        }
    }

    /// Ends the run: shuts the engine down, writes or checks the transcript.
    pub async fn finish(self, name: &str) {
        match &self.mode {
            Mode::Live { recorder: Some(recorder), .. } => {
                recorder.stop();
                assert_eq!(codex_state(&self.engine.snapshot()).running_version.as_deref(), Some(transcript::VERSION));
                self.engine.shutdown().await;
                transcript::write(name, &recorder.finish(name, self.places.clone()));
            }
            Mode::Live { recorder: None, .. } => self.engine.shutdown().await,
            Mode::Replay(replay) => {
                self.engine.shutdown().await;
                replay.finish();
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = std::fs::remove_dir_all(&self.run.root);
    }
}

/// How long a scenario over its recording may take, from the engine's start to its shutdown.
const REPLAY_LIMIT: Duration = Duration::from_secs(60);

/// Runs `scenario` over the recorded transcript for `name`, played through
/// the real client, from the engine's start to its shutdown.
pub async fn replayed<T>(name: &str, scenario: impl AsyncFnOnce(&mut Ctx) -> T) -> T {
    replayed_through(name, REPLAY_LIMIT, |replay| replay, scenario).await
}

/// [`replayed`], within `limit` and over the connection `connector` makes of
/// the recording. It fails at once, saying what differed, when the engine
/// sends what the recording does not have: the recording answers nothing
/// after that, and a call the scenario waits on would wait without end. One
/// still running at `limit` fails saying where its recording stands.
pub(super) async fn replayed_through<T>(name: &str, limit: Duration, connector: impl FnOnce(Arc<Replay>) -> Arc<dyn Connector>, scenario: impl AsyncFnOnce(&mut Ctx) -> T) -> T {
    let run = Run::new(&std::env::temp_dir().join("chirality-engine-replay"), name);
    let root = run.root.clone();
    let replay = Replay::killed_by_scenario(transcript::read(name), run.places(0));
    let whole = async {
        let mut ctx = Ctx::over(name, run, replay.clone(), connector(replay.clone())).await;
        let done = scenario(&mut ctx).await;
        ctx.finish(name).await;
        done
    };
    let failure = tokio::select! {
        biased;
        failure = replay.failed() => format!("replay: {failure}"),
        ended = tokio::time::timeout(limit, whole) => match ended {
            Ok(done) => return done,
            Err(_) => format!("the replay of {name} has not ended in {limit:?}: {}", replay.stands()),
        },
    };
    let _ = std::fs::remove_dir_all(root);
    panic!("{failure}");
}

/// The settings scenarios run with; the stub accepts any model.
pub fn settings(access: Access) -> TurnSettings {
    CodexSettings { model: "gpt-6.2-sol".into(), effort: Some(Effort("low".into())), access }.told()
}

pub fn text(text: &str) -> Message {
    Message { text: text.into(), attachments: Vec::new(), workflow: None, threads: Vec::new() }
}

/// Runs this test executable again for `case` alone, apart from the person's
/// account, with `env` as its whole environment and `scratch` as its folder;
/// `true` when it passed within `limit`. It is launched as a harness is,
/// through the anchor, so its supervisor ends everything it started. On macOS
/// it can use its scratch profile and loopback; the account's real home,
/// system keychains and external network are out of its reach.
pub(super) async fn run_isolated(binary: &Path, scratch: &Path, case: &str, env: &[(&str, std::ffi::OsString)], limit: Duration) -> bool {
    use std::ffi::OsStr;
    let (program, mut args) = isolated(binary, scratch);
    args.extend(["--ignored", "--exact", case, "--nocapture"].map(Into::into));
    let args: Vec<&OsStr> = args.iter().map(|arg| arg.as_os_str()).collect();
    let env: Vec<(&OsStr, Option<&OsStr>)> = env.iter().map(|(name, value)| (OsStr::new(name), Some(value.as_os_str()))).collect();
    let spec = SpawnSpec { args: &args, env: &env, env_clear: true, current_dir: Some(scratch), stdout: Pipe::Inherit, stderr: Pipe::Inherit, ..SpawnSpec::default() };
    let test = Anchor::open(&program, None).expect("the test executable").spawn(&spec).expect("the isolated test starts").stop_handle();
    match tokio::time::timeout(limit, test.exited()).await {
        Ok(exit) => exit.success(),
        Err(_) => {
            test.stop();
            test.exited().await;
            false
        }
    }
}

/// The program and first arguments that run this test executable in isolation.
#[cfg(target_os = "macos")]
fn isolated(binary: &Path, scratch: &Path) -> (PathBuf, Vec<std::ffi::OsString>) {
    let test = std::env::current_exe().unwrap();
    // A supplier may resolve macOS accounts independently of HOME.
    let define = |name: &str, value: &dyn std::fmt::Display| ["-D".to_string(), format!("{name}={value}")];
    let mut args: Vec<String> = [define("PERSON_HOME", &std::env::var("HOME").unwrap()), define("HARNESS", &binary.display()), define("TEST_EXE", &test.display()), define("SCRATCH", &scratch.display())]
        .into_iter()
        .flatten()
        .collect();
    args.push("-p".into());
    args.push(
        r##"(version 1)
(allow default)
(deny file-read* file-write* (subpath (param "PERSON_HOME")))
(allow file-read-metadata (path-ancestors (param "SCRATCH")))
(allow file-read* file-write* (subpath (param "SCRATCH")))
(allow file-read* (literal (param "HARNESS")) (literal (param "TEST_EXE")))
(deny process-exec (literal "/usr/bin/security"))
(deny mach-lookup (global-name-regex #"(?i:securityd|keychain|SecurityAgent)"))
(deny file-read* (subpath "/Library/Keychains") (subpath "/System/Library/Keychains"))
(deny network*)
(allow network* (local unix-socket))
(allow network-outbound (remote ip "localhost:*"))
(allow network-inbound (local ip "localhost:*"))
"##
        .into(),
    );
    let mut args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
    args.push(test.into());
    ("/usr/bin/sandbox-exec".into(), args)
}

#[cfg(not(target_os = "macos"))]
fn isolated(_: &Path, _: &Path) -> (PathBuf, Vec<std::ffi::OsString>) {
    (std::env::current_exe().unwrap(), Vec::new())
}
