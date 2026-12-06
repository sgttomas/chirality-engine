//! What a move to another Codex version stops, against the scripted Codex
//! (`docs/harnesses.md`, Updating Codex): `active.json` is read again once
//! Codex has confirmed it is idle, the exact release to launch is prepared
//! before the running Codex is stopped, a missing `active.json` is
//! published, and a live Codex's controls work whatever is active on disk.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::codex_restart::{restarted, running, turn};
use super::fake::{FakeCodex, Wire, start_engine};
use super::harness::codex_state;
use crate::harness::managed::{install, sha};
use crate::harness::folder::{ActiveFile, Entry};
use crate::harness::install::Installs;
use chirality_engine_adapters::installed::Launchable;
use crate::transport::{ConnectFuture, Connector, Launch, PrepareFuture, ProcessConnector};
use crate::*;

pub(super) type Wires = tokio::sync::mpsc::UnboundedReceiver<Wire>;

fn managed(project: &Path) -> PathBuf {
    project.parent().unwrap().join("managed-harnesses")
}

pub(super) fn entry(version: &str, exe: &Path) -> Entry {
    Entry { version: version.into(), executable: "bin/tool".into(), sha256: sha(exe) }
}

pub(super) fn make_active(managed: &Path, active: Entry, previous: Option<Entry>) {
    std::fs::write(managed.join("codex/active.json"), serde_json::to_vec(&ActiveFile { active, previous }).unwrap()).unwrap();
}

/// Apply's spawned restart, which the test lets go on by answering Codex.
pub(super) fn apply(engine: &Engine) -> tokio::task::JoinHandle<Result<()>> {
    let engine = engine.clone();
    tokio::spawn(async move { engine.apply_harness_update(Harness::Codex).await })
}

/// The confirmation's `thread/loaded/list`, held for the test to answer.
pub(super) async fn held_listing(wire: &mut Wire) -> Value {
    let listing = wire.next().await;
    assert_eq!(listing["method"], "thread/loaded/list", "{listing}");
    listing
}

pub(super) fn answer_listing(wire: &Wire, listing: &Value) {
    wire.send(json!({ "id": listing["id"], "result": { "data": [], "nextCursor": null } }));
}

/// The running 0.174.0 is still the live Codex, and no other was started.
pub(super) async fn kept(engine: &Engine, wire: &Wire, wires: &mut Wires) {
    assert!(!wire.is_ended(), "the running Codex is not stopped");
    assert!(tokio::time::timeout(Duration::from_millis(300), wires.recv()).await.is_err(), "no other Codex is started");
    assert!(engine.inner().live_session().is_some());
    assert_eq!(codex_state(&engine.snapshot()).running_version.as_deref(), Some("0.174.0"));
}

/// While Codex confirms it is idle for a move to 0.174.2, another
/// application makes an incomplete 0.174.3 active and an update check
/// publishes it as failed. The confirmation then succeeds: 0.174.0 is not
/// stopped, and Apply says why nothing moved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_entry_made_unusable_while_codex_confirms_stops_nothing() {
    let (engine, mut wires, mut wire, _connector, project) = start_engine("confirm-unusable", None).await;
    let managed = managed(&project);
    let exe = install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;

    make_active(&managed, entry("0.174.3", &exe), None);
    let server = super::releases::Server::start().await;
    engine.inner().installs.use_channels(server.channels());
    engine.check_harness_updates().await.unwrap();
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(state.install, InstallState::Failed { .. }) && !state.pending_restart, "{state:?}");

    answer_listing(&wire, &listing);
    let applied = tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap();
    assert!(matches!(&applied, Err(EngineError::Invalid { .. })), "{applied:?}");
    kept(&engine, &wire, &mut wires).await;
    engine.shutdown().await;
}

/// While Codex confirms it is idle for a move to 0.174.2, a rollback makes
/// the running 0.174.0 active again. Nothing is left to move to: 0.174.0 is
/// neither stopped nor started again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_to_the_running_version_while_codex_confirms_stops_nothing() {
    let (engine, mut wires, mut wire, _connector, project) = start_engine("confirm-rollback", None).await;
    let managed = managed(&project);
    let before = install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    let after = install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    make_active(&managed, entry("0.174.2", &after), Some(entry("0.174.0", &before)));
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;

    engine.rollback_harness(Harness::Codex).await.unwrap();
    let restored = entry("0.174.0", &before);
    let inner = engine.inner().clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while inner.installs.known(Harness::Codex, &restored) != Some(true) || codex_state(&engine.snapshot()).pending_restart {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    answer_listing(&wire, &listing);
    tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap().unwrap();
    kept(&engine, &wire, &mut wires).await;
    engine.shutdown().await;
}

/// A thread of a known project with a turn running on the scripted Codex.
pub(super) async fn working(engine: &Engine, wire: &mut Wire, folder: &Path) {
    super::fake::routed(engine, folder, &[json!({"id": "t1"})]);
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.to_path_buf());
        async move { engine.add_project(folder).await }
    });
    wire.answer("thread/list", json!({ "data": [], "nextCursor": null })).await;
    adding.await.unwrap().expect("the project is added");
    wire.send(json!({ "method": "thread/started", "params": { "thread": { "id": "t1", "status": { "type": "idle" }, "cwd": folder.display().to_string() } } }));
    wire.send(turn("turn/started", "t1", "u"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !engine.snapshot().threads.iter().any(|t| t.id.0 == "t1" && t.status == ThreadStatus::Working) {
        assert!(tokio::time::Instant::now() < deadline, "the turn is shown running");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// 0.174.2 waits for the busy 0.174.0 when `active.json` is removed. Apply
/// checks the installation again: it is not installed, no restart is
/// pending, and 0.174.0 keeps running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_active_file_is_published_and_clears_the_pending_restart() {
    let (engine, mut wires, mut wire, _connector, project) = start_engine("active-removed", None).await;
    working(&engine, &mut wire, &project).await;
    let managed = managed(&project);
    install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    engine.inner().notice_codex().await;
    assert!(codex_state(&engine.snapshot()).pending_restart);

    std::fs::remove_file(managed.join("codex/active.json")).unwrap();
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    let state = codex_state(&engine.snapshot()).clone();
    assert_eq!(state.install, InstallState::NotInstalled);
    assert!(!state.pending_restart);
    kept(&engine, &wire, &mut wires).await;
    engine.shutdown().await;
}

/// A turn runs when an incomplete version is made active, and Apply leaves
/// the running Codex alone. Stop still reaches that Codex.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_reaches_a_live_codex_whatever_is_active() {
    let (engine, _wires, mut wire, _connector, project) = start_engine("stop-live", None).await;
    working(&engine, &mut wire, &project).await;
    let managed = managed(&project);
    let exe = install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    make_active(&managed, entry("0.174.3", &exe), None);
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    assert!(engine.inner().codex_unusable().is_some(), "{:?}", codex_state(&engine.snapshot()));

    let stopping = tokio::spawn({
        let engine = engine.clone();
        async move { engine.interrupt(&ThreadId("t1".into())).await }
    });
    wire.answer("turn/interrupt", json!({})).await;
    wire.send(turn("turn/completed", "t1", "u"));
    tokio::time::timeout(Duration::from_secs(10), stopping).await.expect("Stop answers").unwrap().unwrap();
    engine.shutdown().await;
}

/// The scripted Codex, preparing each launch as the production connector
/// does: through [`ProcessConnector::prepare`] on the engine's installs.
pub(super) struct Preparing {
    pub fake: Arc<FakeCodex>,
    installs: Mutex<Option<Arc<Installs>>>,
    /// Connections made with a prepared release.
    pub prepared: AtomicUsize,
}

impl Connector for Preparing {
    fn prepare(&self) -> PrepareFuture {
        match self.installs.lock().unwrap().clone() {
            Some(installs) => ProcessConnector { launch: Launch { home: None, settings: Vec::new(), env: None, cwd: None }, installs: crate::managed::Managed::over(&installs) }.prepare(),
            None => Box::pin(async { Ok(None) }),
        }
    }

    fn connect(&self, prepared: Option<Launchable>) -> ConnectFuture {
        if prepared.is_some() {
            self.prepared.fetch_add(1, Ordering::SeqCst);
        }
        self.fake.connect(prepared)
    }
}

/// An engine on [`Preparing`], with 0.174.2 made active by another application.
pub(super) async fn preparing(name: &str) -> (Engine, Wires, Wire, Arc<Preparing>, PathBuf) {
    preparing_with(name, true).await
}

/// [`preparing`], on a host that installs (`allow_managed_installs`) or not.
pub(super) async fn preparing_with(name: &str, installs: bool) -> (Engine, Wires, Wire, Arc<Preparing>, PathBuf) {
    let root = std::env::temp_dir().join(format!("chirality-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let config = EngineConfig {
        harnesses: HarnessesConfig { allow_managed_installs: installs, ..super::harness::harnesses(&root, None, None, None) },
        codex_home: Some(root.join("home")),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        codex_settings: Vec::new(),
        tools: None,
    };
    let (fake, mut wires) = FakeCodex::new();
    let connector = Arc::new(Preparing { fake, installs: Mutex::default(), prepared: AtomicUsize::new(0) });
    let engine = Engine::start_with(config, connector.clone(), None).await.expect("the engine starts");
    *connector.installs.lock().unwrap() = Some(engine.inner().installs.clone());
    let wire = wires.recv().await.expect("a connection");
    let managed = root.join("managed-harnesses");
    install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    (engine, wires, wire, connector, managed)
}

/// 0.174.2 was verified, then a file is added to its folder. Its launch is
/// prepared before anything is asked of Codex or stopped, and fails: 0.174.0
/// keeps running, and the damage is what the snapshot says.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_that_cannot_be_launched_never_stops_the_running_codex() {
    let (engine, mut wires, mut wire, connector, managed) = preparing("prepare-fails").await;
    engine.inner().installs.refresh(Harness::Codex).await;
    assert!(matches!(&codex_state(&engine.snapshot()).install, InstallState::Ready { version, .. } if version == "0.174.2"));
    std::fs::write(managed.join("codex/0.174.2/bin/extra"), b"not in the list").unwrap();

    let applied = tokio::time::timeout(Duration::from_secs(10), apply(&engine)).await.expect("apply ends").unwrap();
    assert!(matches!(&applied, Err(EngineError::Invalid { message }) if message.contains("cannot be used")), "{applied:?}");
    assert!(matches!(codex_state(&engine.snapshot()).install, InstallState::Failed { .. }));
    wire.quiet().await;
    kept(&engine, &wire, &mut wires).await;
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 0);
    engine.shutdown().await;
}

/// An idle Codex moves to 0.174.2 by launching the release prepared, and
/// leased, before the running Codex was stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_replacement_launches_the_release_prepared_before_the_stop() {
    let (engine, mut wires, mut wire, connector, _managed) = preparing("prepare-launches").await;
    connector.fake.hold("initialize");
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;
    answer_listing(&wire, &listing);
    let _next = restarted(&mut wires, "0.174.2").await;
    tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap().unwrap();
    running(&engine, "0.174.2").await;
    assert!(wire.is_ended());
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 1);
    engine.shutdown().await;
}
