//! When Codex starts (`docs/harnesses.md`, When Codex starts): never while the
//! engine is made, in the background when it is installed and projects exist,
//! on first need otherwise, and never when it is not installed or unusable.

use std::path::PathBuf;
use std::time::Duration;

use super::fake::FakeCodex;
use super::harness::{codex_state, harnesses};
use crate::*;

pub(super) struct Root(pub PathBuf);

impl Root {
    pub fn new(name: &str) -> Root {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("chirality-lazy-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["home", "state", "project"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Root(root.canonicalize().unwrap())
    }

    pub fn config(&self, harnesses: HarnessesConfig) -> EngineConfig {
        EngineConfig {
            harnesses: super::harness::codex_home(harnesses, self.0.join("home")),
            state_dir: self.0.join("state"),
            workflow_roots: Vec::new(),
            tools: None,
            external: Vec::new(),
        }
    }

    /// A project the person added before this start.
    pub fn with_project(&self) -> Project {
        let project = crate::projects::project_for(&self.0.join("project")).unwrap();
        crate::projects::save(&self.0.join("state"), std::slice::from_ref(&project)).unwrap();
        project
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
pub(super) fn script(path: &std::path::Path, body: &str) {
    super::script_exe::script_exe(path, body);
}

async fn no_connection(wires: &mut tokio::sync::mpsc::UnboundedReceiver<super::fake::Wire>) {
    assert!(tokio::time::timeout(Duration::from_millis(300), wires.recv()).await.is_err(), "Codex was started");
}

#[tokio::test]
async fn with_no_harness_installed_everything_else_is_usable_and_codex_never_starts() {
    let root = Root::new("none");
    root.with_project();
    let engine = Engine::new(root.config(harnesses(&root.0, None, None, None))).unwrap();
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.harnesses.iter().map(|h| (h.harness, h.install.clone(), h.runtime.clone())).collect::<Vec<_>>(), Harness::ALL.map(|h| (h, InstallState::NotInstalled, HarnessRuntime::Idle)));
    assert!(snapshot.harnesses.iter().all(|h| h.managed), "the engine would install each on this platform");
    assert_eq!(snapshot.projects.len(), 1);
    let error = engine.sign_in(Harness::Codex).await.unwrap_err();
    assert_eq!(error, EngineError::Unavailable { harness: Harness::Codex, message: "Codex is not installed".into() });
    std::fs::create_dir_all(root.0.join("second")).unwrap();
    engine.add_project(root.0.join("second")).await.unwrap();
    assert_eq!(codex_state(&engine.snapshot()).runtime, HarnessRuntime::Idle, "never started");
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ready_codex_with_projects_starts_in_the_background() {
    let root = Root::new("background");
    root.with_project();
    let (connector, mut wires) = FakeCodex::new();
    connector.hold("initialize");
    let engine = Engine::made_with(root.config(harnesses(&root.0, None, None, None)), connector, None).unwrap();
    // Made, and usable, while Codex has not answered.
    assert_eq!(engine.snapshot().projects.len(), 1);
    let mut wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.expect("Codex starts without being asked").unwrap();
    let initialize = wire.next().await;
    assert_eq!(initialize["method"], "initialize");
    assert_eq!(codex_state(&engine.snapshot()).runtime, HarnessRuntime::Starting);
    wire.send(serde_json::json!({ "id": initialize["id"], "result": { "userAgent": "chirality/0.174.0 (fake)" } }));
    wire.answer("thread/list", serde_json::json!({ "data": [], "nextCursor": null })).await;
    let mut events = engine.subscribe();
    while codex_state(&engine.snapshot()).runtime != HarnessRuntime::Running {
        tokio::time::timeout(Duration::from_secs(5), events.recv()).await.expect("Codex runs").unwrap();
    }
    assert_eq!(codex_state(&engine.snapshot()).running_version.as_deref(), Some("0.174.0"));
    engine.shutdown().await;
    assert_eq!(codex_state(&engine.snapshot()).running_version, None, "nothing runs once it has shut down");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ready_codex_without_projects_waits_for_a_project_or_a_sign_in() {
    for first in ["add_project", "sign_in"] {
        let root = Root::new(first);
        let (connector, mut wires) = FakeCodex::new();
        let engine = Engine::made_with(root.config(harnesses(&root.0, None, None, None)), connector, None).unwrap();
        no_connection(&mut wires).await;
        assert_eq!(codex_state(&engine.snapshot()).runtime, HarnessRuntime::Idle);
        let acting = {
            let engine = engine.clone();
            let project = root.0.join("project");
            tokio::spawn(async move {
                match first {
                    "add_project" => engine.add_project(project).await.map(|_| ()),
                    _ => engine.sign_in(Harness::Codex).await,
                }
            })
        };
        let mut wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.expect("Codex starts").unwrap();
        match first {
            "add_project" => {
                acting.await.unwrap().unwrap();
                wire.answer("thread/list", serde_json::json!({ "data": [], "nextCursor": null })).await;
            }
            _ => {
                wire.answer("account/login/start", serde_json::json!({ "type": "chatgpt", "loginId": "l", "authUrl": "https://example.invalid/login" })).await;
                acting.await.unwrap().unwrap();
            }
        }
        engine.shutdown().await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn codex_below_its_minimum_is_incompatible_and_never_started() {
    let root = Root::new("old");
    root.with_project();
    let codex = root.0.join("codex");
    let started = root.0.join("started");
    script(&codex, &format!("test \"$1\" = --version && {{ echo 'codex-cli 0.173.0'; exit 0; }}\ntouch '{}'", started.display()));
    let engine = Engine::new(root.config(harnesses(&root.0, Some(codex.clone()), None, None))).unwrap();
    engine.checked().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(!state.managed, "a path override is not managed");
    assert_eq!(state.install, InstallState::Incompatible { version: "0.173.0".into(), minimum: "0.174.0".into(), path: codex, update_available: None, rollback_version: None });
    let error = engine.start_thread(&engine.snapshot().projects[0].id, Harness::Codex, super::harness::text("Hello"), super::harness::settings(Access::Ask)).await.unwrap_err();
    assert_eq!(error, EngineError::Unavailable { harness: Harness::Codex, message: "Codex 0.173.0 is older than 0.174.0".into() });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!started.exists(), "Codex was never started");
    engine.shutdown().await;
}

#[tokio::test]
async fn a_path_override_that_cannot_be_probed_is_failed() {
    let root = Root::new("missing");
    let engine = Engine::new(root.config(harnesses(&root.0, Some(root.0.join("no-codex")), None, Some(root.0.join("no-claude"))))).unwrap();
    for harness in [Harness::Codex, Harness::ClaudeCode] {
        let state = &engine.snapshot().harnesses[harness as usize];
        assert!(!state.managed);
        let InstallState::Failed { message } = &state.install else { panic!("{state:?}") };
        assert!(message.ends_with("cannot be used: the file cannot be read."), "{message}");
    }
    assert_eq!(engine.snapshot().harnesses[Harness::Antigravity as usize].install, InstallState::NotInstalled);
    engine.shutdown().await;
}

/// Shutdown during Codex's first version probe: the probe's process is
/// killed and reaped before `shutdown` returns, and what it would have
/// reported is never published.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_ends_a_version_probe_and_publishes_nothing_after() {
    let root = Root::new("probe-shutdown");
    let (codex, pid_file) = (root.0.join("codex"), root.0.join("probe-pid"));
    script(&codex, &format!("echo $$ > '{}'\n/bin/sleep 1.1\necho 'codex-cli 0.174.0'", pid_file.display()));
    let engine = Engine::new(root.config(harnesses(&root.0, Some(codex), None, None))).unwrap();
    assert_eq!(codex_state(&engine.snapshot()).install, InstallState::Checking);
    let pid = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file).ok().filter(|p| p.ends_with('\n')) {
                return pid.trim().to_string();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the probe started");
    let mut events = engine.subscribe();
    engine.shutdown().await;
    let alive = std::process::Command::new("/bin/kill").args(["-0", &pid]).stderr(std::process::Stdio::null()).status().unwrap().success();
    assert!(!alive, "the probe's process is killed and reaped when shutdown returns");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(codex_state(&engine.snapshot()).install, InstallState::Checking, "never Ready");
    while let Ok(event) = events.try_recv() {
        if let Event::Harness { state } = event.event {
            assert!(!matches!(state.install, InstallState::Ready { .. }), "{state:?}");
        }
    }
}

/// A call for Claude Code waiting on its first check when the engine shuts
/// down: the probe is the only one that ever runs, and nothing is published
/// as `Ready` or `Starting` once `shutdown` has returned.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_ends_a_call_waiting_on_a_first_check_without_another_probe() {
    let root = Root::new("waiting-shutdown");
    let project = root.with_project();
    let (claude, calls) = (root.0.join("claude"), root.0.join("calls"));
    script(&claude, &format!("echo \"$1\" >> '{}'\n/bin/sleep 1.1\necho '2.1.338 (Claude Code)'", calls.display()));
    let engine = Engine::new(root.config(harnesses(&root.0, None, None, Some(claude)))).unwrap();
    let probed = || std::fs::read_to_string(&calls).unwrap_or_default().lines().count();
    tokio::time::timeout(Duration::from_secs(5), async {
        while probed() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the first check started");
    let waiting = tokio::spawn({
        let (engine, project) = (engine.clone(), project.id.clone());
        async move { engine.harness_options(&project, Harness::ClaudeCode, None, None).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiting.is_finished(), "it waits for the first check");
    engine.shutdown().await;
    let mut events = engine.subscribe();
    assert!(waiting.await.unwrap().is_err(), "the waiting call ends");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(probed(), 1, "no second version probe");
    while let Ok(event) = events.try_recv() {
        if let Event::Harness { state } = event.event {
            assert!(state.harness != Harness::ClaudeCode || !(matches!(state.install, InstallState::Ready { .. }) || state.runtime == HarnessRuntime::Starting), "{state:?}");
        }
    }
    let state = &engine.snapshot().harnesses[Harness::ClaudeCode as usize];
    assert!(!matches!(state.install, InstallState::Ready { .. }) && state.runtime != HarnessRuntime::Starting, "{state:?}");
}

/// The host's launch settings reach the native harness: the restricted Claude
/// Code launch, with no application tools, is restricted to the engine's own,
/// each pre-approved.
#[cfg(unix)]
#[tokio::test]
async fn native_options_are_kept_by_the_engine() {
    let root = Root::new("options");
    let project = root.with_project();
    let claude = root.0.join("claude");
    let started = root.0.join("started");
    script(&claude, &format!("test \"$1\" = --version && {{ echo '2.1.338 (Claude Code)'; exit 0; }}\nprintf '%s\\n' \"$@\" > '{}'", started.display()));
    let mut harnesses = harnesses(&root.0, None, None, Some(claude));
    harnesses.each.entry(Harness::ClaudeCode).or_default().tools = ToolPolicy::ApplicationCatalog;
    let engine = Engine::new(root.config(harnesses)).unwrap();
    engine.checked().await;
    assert!(matches!(engine.snapshot().harnesses[Harness::ClaudeCode as usize].install, InstallState::Ready { .. }));
    engine.harness_options(&project.id, Harness::ClaudeCode, None, None).await.unwrap_err();
    let args = std::fs::read_to_string(&started).expect("launched");
    let args: Vec<&str> = args.lines().collect();
    assert!(args.contains(&"--strict-mcp-config") && args.contains(&"--restricted"), "{args:?}");
    let allowed = args.iter().position(|a| *a == "--allowedTools").map(|at| args[at + 1]).unwrap_or_default();
    assert_eq!(allowed.split(',').collect::<Vec<_>>(), ["mcp__chirality__assign", "mcp__chirality__message", "mcp__chirality__threads", "mcp__chirality__read", "mcp__chirality__close"]);
    engine.shutdown().await;
}

/// Codex at its Tested Version (`CHIRALITY_TEST_CODEX`), anchored: probed through its
/// anchor, then `app-server` launched through it in a scratch home, which
/// answers `initialize`. Skipped without it.
#[tokio::test]
async fn live_codex_is_probed_and_launched_through_its_anchor() {
    use crate::transport::{Connector, Launch, ProcessConnector};
    let Some(codex) = super::harness::codex() else { return };
    let root = Root::new("live-anchor");
    let config = root.config(harnesses(&root.0, Some(codex.clone()), None, None));
    let installs = crate::harness::install::Installs::alone(&config.harnesses);
    let InstallState::Ready { version, path, .. } = installs.inspect(Harness::Codex).await else { panic!("Codex at its Tested Version is not ready") };
    assert_eq!((version.as_str(), path), ("0.174.0", codex.clone()));
    let probed = chirality_engine_anchor::probe(&codex, None, &[std::ffi::OsStr::new("--version")]).await.unwrap();
    eprintln!("Codex at its Tested Version: version {:?}, sha256 {}", probed.version, chirality_engine_anchor::hex(&probed.sha256));
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string()), ("HOME".to_string(), root.0.join("home").display().to_string())];
    let launch = Launch { home: Some(root.0.join("home")), settings: vec!["analytics.enabled=false".into()], env: Some(env), cwd: Some(root.0.join("project")) };
    let connection = ProcessConnector { launch, installs: crate::managed::Managed::over(&installs) }.connect(None).await.unwrap();
    let initialize = serde_json::json!({ "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "chirality", "title": "Chirality", "version": "0" }, "capabilities": { "experimentalApi": true } } });
    connection.outgoing.send(initialize.to_string()).unwrap();
    let mut incoming = connection.incoming;
    let answer = tokio::time::timeout(Duration::from_secs(30), incoming.recv()).await.expect("Codex answers").expect("a line");
    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
    assert!(answer["result"]["userAgent"].as_str().unwrap().contains("/0.174.0"), "{answer}");
    connection.stopper.stop();
    tokio::time::timeout(Duration::from_secs(10), connection.stopper.reaped()).await.expect("reaped");
}
