//! What a move to another Codex version recovers from, against the scripted
//! Codex (`docs/harnesses.md`, Updating Codex): a start that failed and was
//! tried again before a rollback, an `apply` its caller stopped waiting for,
//! an incompatible version made active, and a thread closed mid-turn.

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::json;

use super::codex_restart::{busy, promoted, restarted, running, turn};
use super::fake::start_engine;
use super::harness::codex_state;
use crate::harness::install::tests::managed::{install, sha};
use crate::harness::install::tests::{ActiveFile, Entry};
use crate::*;

/// The replacement fails its handshake; a connection tried again while that
/// version is still active fails too. Rolled back, the next connection starts
/// the restored version instead of answering with the earlier failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_retried_and_failed_before_a_rollback_is_made_again() {
    let (engine, mut wires, mut wire, connector, project) = start_engine("restart-retry", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    let before = install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    let after = install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    let entry = |version: &str, exe: &std::path::Path| Entry { version: version.into(), executable: "bin/tool".into(), sha256: sha(exe) };
    let file = ActiveFile { active: entry("0.174.2", &after), previous: Some(entry("0.174.0", &before)) };
    std::fs::write(managed.join("codex/active.json"), serde_json::to_vec(&file).unwrap()).unwrap();
    connector.hold("initialize");
    let fail_next = async |wires: &mut tokio::sync::mpsc::UnboundedReceiver<super::fake::Wire>| {
        let mut next = tokio::time::timeout(Duration::from_secs(10), wires.recv()).await.expect("a Codex is started").unwrap();
        let initialize = next.next().await;
        next.send(json!({ "id": initialize["id"], "error": { "code": -32603, "message": "broken" } }));
    };
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    fail_next(&mut wires).await;
    assert!(applying.await.unwrap().is_err());

    let retry = tokio::spawn({
        let inner = engine.inner().clone();
        async move { inner.connect().await }
    });
    fail_next(&mut wires).await;
    assert!(retry.await.unwrap().is_err(), "0.174.2 fails again");
    assert!(engine.inner().session().is_err());

    engine.rollback_harness(Harness::Codex).await.unwrap();
    let connecting = tokio::spawn({
        let inner = engine.inner().clone();
        async move { inner.connect().await }
    });
    let _restored = restarted(&mut wires, "0.174.0").await;
    tokio::time::timeout(Duration::from_secs(10), connecting).await.expect("connected").unwrap().unwrap();
    running(&engine, "0.174.0").await;
    assert!(engine.inner().session().is_ok());
    engine.shutdown().await;
}

/// The caller of `apply` stops waiting while the replacement answers its
/// handshake: the restart goes on as the engine's own, and the replacement
/// becomes the running Codex. A connection asked for meanwhile waits for it
/// rather than answering with no Codex running, or starting another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_apply_dropped_during_the_replacements_start_still_completes() {
    let (engine, mut wires, mut wire, _connector) = promoted("restart-dropped").await;
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let mut replacement = tokio::time::timeout(Duration::from_secs(10), wires.recv()).await.expect("a replacement is started").unwrap();
    let initialize = replacement.next().await;
    applying.abort();
    let _ = applying.await;
    assert!(wire.is_ended(), "the old Codex was stopped");
    let connecting = tokio::spawn({
        let inner = engine.inner().clone();
        async move { inner.connect().await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!connecting.is_finished(), "waits for the replacement");
    replacement.send(json!({ "id": initialize["id"], "result": { "userAgent": "chirality/0.174.2 (fake)" } }));
    tokio::time::timeout(Duration::from_secs(10), connecting).await.expect("connected").unwrap().unwrap();
    running(&engine, "0.174.2").await;
    assert!(engine.inner().session().is_ok());
    assert!(wires.try_recv().is_err(), "no other Codex was started");
    engine.shutdown().await;
}

/// Another application makes active a version below the minimum while
/// 0.174.0 runs: no restart is pending, so none is tried, nor tried again
/// and again; Codex keeps running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_incompatible_active_version_is_never_restarted_to() {
    let (engine, _wires, wire, _connector, project) = start_engine("restart-incompatible", None).await;
    install(&project.parent().unwrap().join("managed-harnesses"), Harness::Codex, "0.173.0", "codex-cli 0.173.0", None);
    let inner = engine.inner();
    inner.notice_codex().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Incompatible { version, .. } if version == "0.173.0"), "{state:?}");
    assert_eq!((state.running_version.as_deref(), state.pending_restart), (Some("0.174.0"), false));
    // Even asked to, the restart ends at once instead of trying again.
    inner.restart_when_idle();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut due = 0;
    for _ in 0..50 {
        due += usize::from(inner.restart_due.load(Ordering::SeqCst));
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(due, 0, "no restart keeps being tried");
    assert_eq!(engine.apply_harness_update(Harness::Codex).await, Ok(()), "nothing is pending");
    assert!(!wire.is_ended() && inner.session().is_ok(), "Codex still runs");
    engine.shutdown().await;
}

/// A thread closed while its turn runs, with no `turn/completed`: the
/// snapshot no longer shows it working, and the pending restart follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_closed_mid_turn_no_longer_holds_the_restart() {
    let (engine, mut wires, mut wire, connector, folder) = start_engine("restart-closed", None).await;
    super::fake::routed(&engine, &folder, &[json!({"id": "t1"})]);
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    wire.answer("thread/list", json!({ "data": [], "nextCursor": null })).await;
    adding.await.unwrap().expect("the project is added");
    wire.send(json!({ "method": "thread/started", "params": { "thread": { "id": "t1", "status": { "type": "idle" }, "cwd": folder.display().to_string() } } }));
    wire.send(turn("turn/started", "t1", "u"));
    let working = |engine: &Engine| engine.snapshot().threads.iter().any(|t| t.id.0 == "t1" && t.status == ThreadStatus::Working);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !working(&engine) {
        assert!(tokio::time::Instant::now() < deadline, "the turn is shown running");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    install(&folder.parent().unwrap().join("managed-harnesses"), Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    connector.hold("initialize");
    busy(engine.apply_harness_update(Harness::Codex).await);

    wire.send(json!({ "method": "thread/closed", "params": { "threadId": "t1" } }));
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let _next = restarted(&mut wires, "0.174.2").await;
    running(&engine, "0.174.2").await;
    assert!(!working(&engine), "closed: not working");
    let inner = engine.inner();
    assert!(inner.work.quiet(&inner.store));
    engine.shutdown().await;
}
