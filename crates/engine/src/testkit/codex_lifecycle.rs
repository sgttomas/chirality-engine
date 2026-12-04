//! How Codex's connection, restart and recovery meet, against the scripted
//! Codex (`docs/harnesses.md`, Updating Codex): a rollback finished while a
//! start is under way, a connection asked for while a dead Codex is replaced,
//! an `apply` dropped while Codex reports work, shutdown while a stopped Codex
//! is reaped, and an active version abandoned until `active.json` changes.

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::json;

use super::codex_restart::{promoted, restarted, running, turn};
use super::fake::{Wire, start_engine};
use super::harness::codex_state;
use crate::harness::install::tests::managed::{install, sha};
use crate::harness::install::tests::{ActiveFile, Entry};
use crate::*;

pub(super) type Wires = tokio::sync::mpsc::UnboundedReceiver<Wire>;

/// The next Codex started, held at its handshake: the connection and the `initialize` request.
pub(super) async fn started(wires: &mut Wires) -> (Wire, serde_json::Value) {
    let mut next = tokio::time::timeout(Duration::from_secs(10), wires.recv()).await.expect("a Codex is started").unwrap();
    let initialize = next.next().await;
    assert_eq!(initialize["method"], "initialize");
    (next, initialize)
}

pub(super) fn fail(wire: &Wire, initialize: &serde_json::Value) {
    wire.send(json!({ "id": initialize["id"], "error": { "code": -32603, "message": "broken" } }));
}

/// A connection tried again on 0.173.0 is held at its handshake while
/// rollback makes 0.171.0 active; that attempt then fails. Its failure is
/// not kept: the next connection starts the restored version.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_while_a_start_is_under_way_lets_the_next_connection_start_the_restored_codex() {
    let (engine, mut wires, mut wire, connector, project) = start_engine("restart-inflight", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    let before = install(&managed, Harness::Codex, "0.171.0", "codex-cli 0.171.0", None);
    let after = install(&managed, Harness::Codex, "0.173.0", "codex-cli 0.173.0", None);
    let entry = |version: &str, exe: &std::path::Path| Entry { version: version.into(), executable: "bin/tool".into(), sha256: sha(exe) };
    let file = ActiveFile { active: entry("0.173.0", &after), previous: Some(entry("0.171.0", &before)) };
    std::fs::write(managed.join("codex/active.json"), serde_json::to_vec(&file).unwrap()).unwrap();
    connector.hold("initialize");
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let (replacement, initialize) = started(&mut wires).await;
    fail(&replacement, &initialize);
    assert!(applying.await.unwrap().is_err());

    let retry = tokio::spawn({
        let inner = engine.inner().clone();
        async move { inner.connect().await }
    });
    let (retrying, initialize) = started(&mut wires).await;
    engine.rollback_harness(Harness::Codex).await.unwrap();
    fail(&retrying, &initialize);
    assert!(retry.await.unwrap().is_err(), "the attempt on 0.173.0 fails");

    let connecting = tokio::spawn({
        let inner = engine.inner().clone();
        async move { inner.connect().await }
    });
    let _restored = restarted(&mut wires, "0.171.0").await;
    tokio::time::timeout(Duration::from_secs(10), connecting).await.expect("connected").unwrap().unwrap();
    running(&engine, "0.171.0").await;
    assert!(engine.inner().session().is_ok());
    engine.shutdown().await;
}

/// Codex dies and its replacement is held at its handshake: a connection
/// asked for meanwhile waits for the replacement rather than answering
/// `Ok` while no Codex runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_asked_for_while_a_dead_codex_is_replaced_waits_for_it() {
    let (engine, mut wires, wire, connector, _project) = start_engine("recover-connect", None).await;
    connector.hold("initialize");
    wire.kill();
    let (replacement, initialize) = started(&mut wires).await;
    let inner = engine.inner().clone();
    assert!(inner.session().is_err(), "no Codex runs yet");
    let connecting = tokio::spawn({
        let inner = inner.clone();
        async move { inner.connect().await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!connecting.is_finished(), "waits for the replacement");
    replacement.send(json!({ "id": initialize["id"], "result": { "userAgent": "chirality/0.171.0 (fake)" } }));
    tokio::time::timeout(Duration::from_secs(10), connecting).await.expect("connected").unwrap().unwrap();
    assert!(inner.session().is_ok(), "the replacement runs");
    engine.shutdown().await;
}

/// The caller of `apply` stops waiting while Codex is asked which threads it
/// has loaded; Codex then reports one working. Once that turn ends, the
/// restart still follows on its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_apply_dropped_while_codex_reports_work_still_restarts_once_quiet() {
    let (engine, mut wires, mut wire, _connector) = promoted("restart-dropped-busy").await;
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    let list = wire.next().await;
    assert_eq!(list["method"], "thread/loaded/list");
    applying.abort();
    let _ = applying.await;
    wire.send(json!({ "id": list["id"], "result": { "data": ["x"], "nextCursor": null } }));
    wire.send(turn("turn/started", "x", "u"));
    wire.answer("thread/read", json!({ "thread": { "id": "x", "status": { "type": "active", "activeFlags": [] } } })).await;
    wire.quiet().await;
    assert!(!wire.is_ended(), "nothing was stopped");
    wire.send(turn("turn/completed", "x", "u"));
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let _next = restarted(&mut wires, "0.173.0").await;
    running(&engine, "0.173.0").await;
    engine.shutdown().await;
}

/// Shutdown asked for just after an apply stopped the old Codex returns
/// only once that Codex has been reaped (here 700 ms after it stopped).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_during_an_apply_waits_for_the_stopped_codex_to_be_reaped() {
    let (engine, _wires, mut wire, connector) = promoted("restart-reap").await;
    connector.reap_after(Duration::from_millis(700));
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !wire.is_ended() {
        assert!(tokio::time::Instant::now() < deadline, "the old Codex is stopped");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let stopped = std::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(10), engine.shutdown()).await.expect("shutdown ends");
    assert!(stopped.elapsed() >= Duration::from_millis(600), "returned {:?} after the stop, before the reap", stopped.elapsed());
    assert!(applying.await.unwrap().is_err(), "no replacement starts after shutdown");
}

/// `active.json` names 0.173.0, whose executable says it is 0.172.0: the
/// entry is found unusable and remembered, and a later re-read of the same
/// file neither checks it nor restarts to it again. A changed file is tried.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_abandoned_active_version_is_not_tried_again_until_it_changes() {
    let (engine, _wires, _wire, _connector, project) = start_engine("restart-abandoned", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    install(&managed, Harness::Codex, "0.173.0", "codex-cli 0.172.0", None);
    let inner = engine.inner().clone();
    inner.notice_codex().await;
    let entry = inner.installs.active_entry(Harness::Codex).await.unwrap().entry().cloned().unwrap();
    assert_eq!(inner.installs.known(Harness::Codex, &entry), Some(false), "{:?}", codex_state(&engine.snapshot()));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while inner.restart_due.load(Ordering::SeqCst) {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    inner.notice_codex().await;
    let mut due = usize::from(inner.restart_due.load(Ordering::SeqCst));
    for _ in 0..50 {
        due += usize::from(inner.restart_due.load(Ordering::SeqCst));
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(due, 0, "the unchanged entry is not tried again");
    assert_eq!(inner.installs.known(Harness::Codex, &entry), Some(false));
    assert_eq!(codex_state(&engine.snapshot()).running_version.as_deref(), Some("0.171.0"));

    install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    inner.notice_codex().await;
    let changed = inner.installs.active_entry(Harness::Codex).await.unwrap().entry().cloned().unwrap();
    assert_eq!(inner.installs.known(Harness::Codex, &changed), Some(true), "a changed entry is checked");
    assert!(codex_state(&engine.snapshot()).pending_restart);
    engine.shutdown().await;
}
