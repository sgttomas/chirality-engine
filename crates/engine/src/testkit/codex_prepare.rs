//! A move to another Codex version prepares its release before anything is
//! held or asked of Codex, and stops Codex only if, at that moment, Codex is
//! still quiet and `active.json` still names the release prepared
//! (`docs/harnesses.md`, Updating Codex). Against the scripted Codex, with
//! each launch prepared by the production [`crate::transport::ProcessConnector`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::codex_restart::{busy, restarted, running, turn};
use super::codex_targets::{Preparing, Wires, answer_listing, apply, entry, held_listing, kept, make_active, preparing, preparing_with, working};
use super::fake::{Wire, start_engine};
use super::harness::codex_state;
use crate::harness::install::tests::Entry;
use crate::harness::install::tests::managed::{install, script, verified};
use crate::*;

/// An engine running 0.171.0 whose Apply is preparing 0.173.0, held in that
/// release's version probe until `gate` is removed.
struct Held {
    engine: Engine,
    wires: Wires,
    wire: Wire,
    connector: Arc<Preparing>,
    managed: PathBuf,
    gate: PathBuf,
    previous: Entry,
    applying: tokio::task::JoinHandle<Result<()>>,
}

/// 0.173.0's executable, made one whose version probe waits while `gate`
/// exists, then fails if `managed/fail` exists.
pub(super) fn gated(managed: &Path) -> (Entry, PathBuf, PathBuf) {
    let (gate, waiting) = (managed.join("gate"), managed.join("waiting"));
    let source = managed.join(".tools/codex/0.173.0/gated");
    let (g, w, f) = (gate.display(), waiting.display(), managed.join("fail").display().to_string());
    script(&source, &format!("test \"$1\" = --version || exit 0\nif [ -e '{g}' ]; then touch '{w}'; while [ -e '{g}' ]; do sleep 0.05; done; fi\nif [ -e '{f}' ]; then exit 1; fi\necho 'codex-cli 0.173.0'"));
    let version = managed.join("codex/0.173.0");
    std::fs::copy(&source, version.join("bin/tool")).unwrap();
    verified(&version, &["bin/tool"]);
    (entry("0.173.0", &version.join("bin/tool")), gate, waiting)
}

pub(super) async fn appears(path: &Path) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(tokio::time::Instant::now() < deadline, "{} does not appear", path.display());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// 0.173.0, with 0.171.0 as its previous, is active and verified ready, but
/// another entry's probe is the one remembered: Apply's preparation probes
/// 0.173.0 again, and is held there.
async fn held(name: &str) -> Held {
    held_by(name, apply).await
}

/// [`held`], the move to 0.173.0 begun by `begin` (Apply, or the automatic restart).
async fn held_by(name: &str, begin: fn(&Engine) -> tokio::task::JoinHandle<Result<()>>) -> Held {
    let (engine, wires, wire, connector, managed) = preparing(name).await;
    let previous = entry("0.171.0", &install(&managed, Harness::Codex, "0.171.0", "codex-cli 0.171.0", None));
    let (after, gate, waiting) = gated(&managed);
    let inner = engine.inner().clone();
    make_active(&managed, after.clone(), Some(previous.clone()));
    inner.installs.refresh(Harness::Codex).await;
    assert_eq!(inner.installs.known(Harness::Codex, &after), Some(true));
    make_active(&managed, previous.clone(), None);
    inner.installs.inspect(Harness::Codex).await;
    make_active(&managed, after.clone(), Some(previous.clone()));
    assert!(codex_state(&engine.snapshot()).pending_restart);

    std::fs::write(&gate, b"").unwrap();
    let applying = begin(&engine);
    appears(&waiting).await;
    assert!(!inner.work.is_held(), "nothing is held while the release is prepared");
    Held { engine, wires, wire, connector, managed, gate, previous, applying }
}

async fn applied(applying: tokio::task::JoinHandle<Result<()>>) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap()
}

/// Codex starts a turn of its own while 0.173.0 is prepared. Apply says
/// Codex is working and stops nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_codex_starts_while_the_release_is_prepared_stops_nothing() {
    let Held { engine, mut wires, wire, connector, gate, applying, .. } = held("prepare-turn").await;
    wire.send(turn("turn/started", "t1", "u"));
    let inner = engine.inner().clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while inner.work.quiet(&inner.store) {
        assert!(tokio::time::Instant::now() < deadline, "the turn is noted");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    std::fs::remove_file(&gate).unwrap();
    busy(applied(applying).await);
    kept(&engine, &wire, &mut wires).await;
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 0);
    engine.shutdown().await;
}

/// A rollback to the running 0.171.0 completes while 0.173.0 is prepared.
/// The preparation ends after it: 0.171.0 is not stopped, and what the
/// preparation found of 0.173.0 is never published over the rollback.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_while_the_release_is_prepared_is_kept() {
    let Held { engine, mut wires, wire, connector, gate, previous, applying, .. } = held("prepare-rollback").await;
    engine.rollback_harness(Harness::Codex).await.unwrap();
    let inner = engine.inner().clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while inner.installs.known(Harness::Codex, &previous) != Some(true) || codex_state(&engine.snapshot()).pending_restart {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let mut events = engine.subscribe();
    std::fs::remove_file(&gate).unwrap();
    applied(applying).await.unwrap();
    while let Ok(numbered) = events.try_recv() {
        if let Event::Harness { state } = numbered.event {
            let superseded = matches!(&state.install, InstallState::Ready { version, .. } if version == "0.173.0");
            assert!(!(state.harness == Harness::Codex && superseded), "the preparation is not published: {state:?}");
        }
    }
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.171.0"), "{state:?}");
    assert!(!state.pending_restart);
    assert_eq!(inner.installs.known(Harness::Codex, &previous), Some(true));
    kept(&engine, &wire, &mut wires).await;
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 0);
    engine.shutdown().await;
}

/// Another application makes 0.174.0 active while 0.173.0 is prepared.
/// The move is decided again for 0.174.0, which is prepared and moved to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_version_made_active_while_the_release_is_prepared_is_moved_to() {
    let Held { engine, mut wires, mut wire, connector, managed, gate, applying, .. } = held("prepare-newer").await;
    install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    engine.inner().notice_codex().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.174.0") && state.pending_restart, "{state:?}");

    connector.fake.hold("initialize");
    std::fs::remove_file(&gate).unwrap();
    let listing = held_listing(&mut wire).await;
    answer_listing(&wire, &listing);
    let _next = restarted(&mut wires, "0.174.0").await;
    applied(applying).await.unwrap();
    running(&engine, "0.174.0").await;
    assert!(wire.is_ended());
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 1);
    engine.shutdown().await;
}

/// The restart waiting for Codex's work to end, not an explicit Apply.
fn automatic(engine: &Engine) -> tokio::task::JoinHandle<Result<()>> {
    engine.inner().restart_when_idle();
    tokio::spawn(async { Ok(()) })
}

/// While the automatic restart prepares 0.173.0, another application makes
/// a ready 0.174.0 active, and only then does 0.173.0's probe fail. That
/// failure is of a superseded entry: the move is decided again and made to 0.174.0.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_superseded_preparation_that_fails_moves_to_the_newer_version() {
    let Held { engine, mut wires, mut wire, connector, managed, gate, .. } = held_by("prepare-superseded-fails", automatic).await;
    std::fs::write(managed.join("fail"), b"").unwrap();
    install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    engine.inner().notice_codex().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.174.0") && state.pending_restart, "{state:?}");

    connector.fake.hold("initialize");
    std::fs::remove_file(&gate).unwrap();
    let listing = held_listing(&mut wire).await;
    answer_listing(&wire, &listing);
    let _next = restarted(&mut wires, "0.174.0").await;
    running(&engine, "0.174.0").await;
    assert!(wire.is_ended());
    let inner = engine.inner().clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while inner.restart_due.load(Ordering::SeqCst) || codex_state(&engine.snapshot()).pending_restart {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    engine.shutdown().await;
}

/// A rollback to the running 0.171.0 completes while 0.173.0 is prepared,
/// and only then does 0.173.0's probe fail. Apply has nothing left to move
/// to: it succeeds, and 0.171.0 keeps running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_preparation_failing_after_a_rollback_to_the_running_version_is_no_error() {
    let Held { engine, mut wires, wire, connector, managed, gate, previous, applying, .. } = held("prepare-rollback-fails").await;
    engine.rollback_harness(Harness::Codex).await.unwrap();
    let inner = engine.inner().clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while inner.installs.known(Harness::Codex, &previous) != Some(true) || codex_state(&engine.snapshot()).pending_restart {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    std::fs::write(managed.join("fail"), b"").unwrap();
    std::fs::remove_file(&gate).unwrap();
    applied(applying).await.unwrap();
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.171.0") && !state.pending_restart, "{state:?}");
    kept(&engine, &wire, &mut wires).await;
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 0);
    engine.shutdown().await;
}

/// Apply's first check of a newly active 0.173.0 is held in its version
/// probe while a rollback to the running 0.171.0 completes. The probe then
/// finds 0.173.0 ready, which is never published over the rollback.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_check_superseded_by_a_rollback_is_not_published() {
    let (engine, mut wires, wire, connector, managed) = preparing("verify-rollback").await;
    let previous = entry("0.171.0", &install(&managed, Harness::Codex, "0.171.0", "codex-cli 0.171.0", None));
    let (after, gate, waiting) = gated(&managed);
    let inner = engine.inner().clone();
    inner.installs.refresh(Harness::Codex).await;
    make_active(&managed, after.clone(), Some(previous.clone()));
    assert_eq!(inner.installs.known(Harness::Codex, &after), None, "0.173.0 is checked by Apply");
    std::fs::write(&gate, b"").unwrap();
    let applying = apply(&engine);
    appears(&waiting).await;

    engine.rollback_harness(Harness::Codex).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while inner.installs.known(Harness::Codex, &previous) != Some(true) {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut events = engine.subscribe();
    std::fs::remove_file(&gate).unwrap();
    applied(applying).await.unwrap();
    while let Ok(numbered) = events.try_recv() {
        if let Event::Harness { state } = numbered.event {
            let superseded = matches!(&state.install, InstallState::Ready { version, .. } if version == "0.173.0") || state.pending_restart;
            assert!(!(state.harness == Harness::Codex && superseded), "the superseded check is not published: {state:?}");
        }
    }
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.171.0") && !state.pending_restart, "{state:?}");
    kept(&engine, &wire, &mut wires).await;
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 0);
    engine.shutdown().await;
}

/// A host that installs nothing (`allow_managed_installs: false`) still runs
/// the shared folder's active version: Apply moves the running 0.171.0 to
/// the 0.173.0 another application made active.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_that_installs_nothing_moves_to_the_shared_active_version() {
    let (engine, mut wires, mut wire, connector, _managed) = preparing_with("shared-no-installs", false).await;
    assert!(!codex_state(&engine.snapshot()).managed);
    connector.fake.hold("initialize");
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;
    answer_listing(&wire, &listing);
    let _next = restarted(&mut wires, "0.173.0").await;
    applied(applying).await.unwrap();
    running(&engine, "0.173.0").await;
    assert!(wire.is_ended());
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 1);
    engine.shutdown().await;
}

/// `active.json` is removed, then written again in a form that cannot be
/// read. Each Apply checks the installation again: not installed, then failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_active_file_made_unreadable_is_published() {
    let (engine, _wires, mut wire, _connector, project) = start_engine("active-unreadable", None).await;
    working(&engine, &mut wire, &project).await;
    let active = project.parent().unwrap().join("managed-harnesses/codex/active.json");
    install(&project.parent().unwrap().join("managed-harnesses"), Harness::Codex, "0.173.0", "codex-cli 0.173.0", None);
    engine.inner().notice_codex().await;
    assert!(codex_state(&engine.snapshot()).pending_restart);

    std::fs::remove_file(&active).unwrap();
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    assert_eq!(codex_state(&engine.snapshot()).install, InstallState::NotInstalled);
    std::fs::write(&active, b"{ not json").unwrap();
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Failed { message } if message.contains("cannot be read")), "{state:?}");
    assert!(!state.pending_restart);
    engine.shutdown().await;
}
