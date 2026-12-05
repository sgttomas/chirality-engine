//! Which Codex session each part of the engine acts on, against the scripted
//! Codex (`docs/harnesses.md`, Updating Codex): a start under way that a
//! revive must keep, a retired session's loop that wakes late, a restart
//! that becomes pending as a start succeeds, and a connection asked for
//! while the running Codex's connection has ended.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::codex_lifecycle::{fail, started};
use super::codex_restart::{restarted, running};
use super::fake::start_engine;
use super::harness::codex_state;
use crate::harness::install::tests::managed::{install, sha};
use crate::harness::install::tests::{ActiveFile, Entry};
use crate::session::{Inner, Session};
use crate::*;

async fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(tokio::time::Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// A start failed; the next is under way when Codex's active version is
/// noticed to change while its runtime still says `Failed` (as it does
/// until that start marks Codex starting). That start succeeds and is
/// kept: the next connection starts no other Codex.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_under_way_that_succeeds_is_kept_through_a_revive() {
    let (engine, mut wires, wire, connector, _project) = start_engine("revive-under-way", None).await;
    let inner = engine.inner().clone();
    connector.hold("initialize");
    wire.kill();
    let (replacement, initialize) = started(&mut wires).await;
    fail(&replacement, &initialize);
    until("the failed start is forgotten", || inner.connected.ended().is_none()).await;

    let connecting = tokio::spawn({
        let inner = inner.clone();
        async move { inner.connect().await }
    });
    let (next, initialize) = started(&mut wires).await;
    inner.store.change_harness(Harness::Codex, |s| s.runtime = HarnessRuntime::Failed { message: "Codex did not start".into() });
    inner.revive_connection();
    next.send(json!({ "id": initialize["id"], "result": { "userAgent": "chirality/0.174.0 (fake)" } }));
    tokio::time::timeout(Duration::from_secs(10), connecting).await.expect("connected").unwrap().unwrap();

    let again = tokio::spawn({
        let inner = inner.clone();
        async move { inner.connect().await }
    });
    assert!(tokio::time::timeout(Duration::from_millis(500), wires.recv()).await.is_err(), "no second Codex is started");
    tokio::time::timeout(Duration::from_secs(10), again).await.expect("connected").unwrap().unwrap();
    assert!(!next.is_ended());
    engine.shutdown().await;
}

/// Retires `session` as a restart does, and stops it.
fn retire(inner: &Inner, session: &Arc<Session>) {
    assert!(session.client.try_freeze());
    session.retired.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(inner.retire(session));
    session.client.close();
    session.stopper.stop();
}

/// A retired session's loop that runs only once a newer session runs (as
/// one held up by its thread listing would) ends without touching it: the
/// newer session stays current and handling, and no other Codex starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retired_sessions_loop_leaves_a_newer_session_alone() {
    let (engine, mut wires, _wire, _connector, _project) = start_engine("retired-loop", None).await;
    let inner = engine.inner().clone();
    retire(&inner, &inner.session().unwrap());
    let (second, incoming) = inner.open(None).await.unwrap();
    let _second_wire = wires.recv().await.unwrap();
    retire(&inner, &second);
    let (third, next) = inner.open(None).await.unwrap();
    let third_wire = wires.recv().await.unwrap();
    tokio::spawn(inner.clone().run(third.clone(), next));

    tokio::time::timeout(Duration::from_secs(5), inner.clone().run(second, incoming)).await.expect("the retired loop ends");
    assert!(Arc::ptr_eq(&inner.session().unwrap(), &third), "the newer session is still current");
    assert!(third.client.is_handling(), "and still handles what it is sent");
    assert!(!third_wire.is_ended());
    assert!(tokio::time::timeout(Duration::from_millis(300), wires.recv()).await.is_err(), "no other Codex is started");
    engine.shutdown().await;
}

/// A retry of 0.174.2 is held at its handshake while a rollback makes
/// 0.174.0 active, and the rollback is noticed while no Codex runs. The
/// retry's handshake then succeeds: the restart now pending follows on its
/// own once Codex is idle, onto 0.174.0.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_pending_as_a_start_succeeds_follows_once_idle() {
    let (engine, mut wires, mut wire, connector, project) = start_engine("pending-on-start", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    let before = install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    let after = install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    let entry = |version: &str, exe: &std::path::Path| Entry { version: version.into(), executable: "bin/tool".into(), sha256: sha(exe) };
    let file = ActiveFile { active: entry("0.174.2", &after), previous: Some(entry("0.174.0", &before)) };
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

    let inner = engine.inner().clone();
    let retry = tokio::spawn({
        let inner = inner.clone();
        async move { inner.connect().await }
    });
    let (mut retrying, initialize) = started(&mut wires).await;
    engine.rollback_harness(Harness::Codex).await.unwrap();
    let restored = entry("0.174.0", &before);
    until("the rollback is checked", || inner.installs.known(Harness::Codex, &restored) == Some(true)).await;
    inner.notice_codex().await;
    assert!(!codex_state(&engine.snapshot()).pending_restart, "nothing runs yet");
    retrying.send(json!({ "id": initialize["id"], "result": { "userAgent": "chirality/0.174.2 (fake)" } }));
    tokio::time::timeout(Duration::from_secs(10), retry).await.expect("connected").unwrap().unwrap();

    retrying.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let _restored = restarted(&mut wires, "0.174.0").await;
    running(&engine, "0.174.0").await;
    engine.shutdown().await;
}

/// Apply holds the restart lock, waiting for the shared folder's `.lock`,
/// when the running Codex's connection ends. A connection asked for then
/// does not answer `Ok` on the ended connection: it waits for the
/// replacement, which starts once Apply is done, and answers with it running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_on_an_ended_transport_waits_for_its_replacement() {
    let (engine, mut wires, wire, connector, project) = start_engine("ended-connect", None).await;
    let folder = project.parent().unwrap().join("managed-harnesses/codex");
    std::fs::create_dir_all(&folder).unwrap();
    let held = crate::harness::folder::lock(&folder, true, &tokio::sync::watch::channel(false).1).unwrap();
    connector.hold("initialize");
    let inner = engine.inner().clone();
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    until("apply holds the restart lock", || inner.restarting.try_lock().is_err()).await;
    let ended = inner.session().unwrap();
    wire.kill();
    until("the ended connection is no longer handled", || !ended.client.is_handling()).await;
    tokio::time::sleep(Duration::from_millis(50)).await;

    let connecting = tokio::spawn({
        let inner = inner.clone();
        async move { inner.connect().await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!connecting.is_finished(), "waits rather than answering on the ended connection");
    drop(held);
    applying.await.unwrap().unwrap();
    let replacement = restarted(&mut wires, "0.174.0").await;
    tokio::time::timeout(Duration::from_secs(10), connecting).await.expect("connected").unwrap().unwrap();
    let live = inner.live_session().expect("a live Codex");
    assert!(!Arc::ptr_eq(&live, &ended) && !replacement.is_ended());
    engine.shutdown().await;
}

/// On a single-threaded runtime, a connection asked for at once after the
/// running Codex's connection ends, before its loop has run: it waits for
/// that end to be handled, and answers with the replacement running.
#[tokio::test]
async fn a_connection_asked_for_as_the_transport_ends_waits_for_its_replacement() {
    let body = "test \"$1\" = --version && { echo 'codex-cli 0.174.0'; exit 0; }";
    let (engine, mut wires, wire, _connector, _project) = super::fake::start_engine_on("eof-at-once", None, |root| Some(crate::testkit::script_exe::script_exe(&root.join("override/codex"), body))).await;
    let inner = engine.inner().clone();
    wire.kill();
    tokio::time::timeout(Duration::from_secs(10), inner.connect()).await.expect("answers").expect("the replacement runs");
    let replacement = wires.try_recv().expect("a replacement was started");
    let live = inner.live_session().expect("a live Codex");
    assert!(!live.client.has_ended() && !replacement.is_ended());
    engine.shutdown().await;
}
