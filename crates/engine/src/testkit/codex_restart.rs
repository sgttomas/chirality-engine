//! Codex moves to a newly active version only once no Codex work runs,
//! confirmed with Codex first (`docs/harnesses.md`, Updating Codex), against
//! the scripted Codex: an idle apply, a refusal while a turn runs or while
//! an announced subagent has not yet run, and a confirmation that finds work.

use std::time::Duration;

use serde_json::json;

use super::fake::{Wire, start_engine};
use super::harness::codex_state;
use crate::harness::managed::install;
use crate::*;

/// The engine on the scripted Codex at the Tested Version, with Codex 0.174.2 made
/// active in its managed folder by another application.
pub(super) async fn promoted(name: &str) -> (Engine, tokio::sync::mpsc::UnboundedReceiver<Wire>, Wire, std::sync::Arc<super::fake::FakeCodex>) {
    let (engine, wires, wire, connector, project) = start_engine(name, None).await;
    install(&project.parent().unwrap().join("managed-harnesses"), Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    // The next Codex's handshake is the test's to answer.
    connector.hold("initialize");
    (engine, wires, wire, connector)
}

/// The next Codex started, answering its handshake as `version`.
pub(super) async fn restarted(wires: &mut tokio::sync::mpsc::UnboundedReceiver<Wire>, version: &str) -> Wire {
    let mut wire = tokio::time::timeout(Duration::from_secs(10), wires.recv()).await.expect("Codex is started again").unwrap();
    let initialize = wire.next().await;
    assert_eq!(initialize["method"], "initialize");
    wire.send(json!({ "id": initialize["id"], "result": { "userAgent": format!("chirality/{version} (fake)") } }));
    wire
}

pub(super) async fn running(engine: &Engine, version: &str) {
    let mut events = engine.subscribe();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while codex_state(&engine.snapshot()).running_version.as_deref() != Some(version) {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        let _ = tokio::time::timeout(Duration::from_millis(200), events.recv()).await;
    }
}

pub(super) fn busy(result: Result<()>) {
    assert!(matches!(&result, Err(EngineError::Invalid { message }) if message.contains("working")), "{result:?}");
}

pub(super) fn turn(method: &str, thread: &str, turn: &str) -> serde_json::Value {
    json!({ "method": method, "params": { "threadId": thread, "turn": { "id": turn, "items": [], "status": if method == "turn/started" { "inProgress" } else { "completed" }, "error": null } } })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_codex_moves_to_the_newly_active_version() {
    let (engine, mut wires, mut wire, _connector) = promoted("restart-idle").await;
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": ["t"], "nextCursor": null })).await;
    wire.answer("thread/read", json!({ "thread": { "id": "t", "status": { "type": "idle" } } })).await;
    let _next = restarted(&mut wires, "0.174.2").await;
    applying.await.unwrap().unwrap();
    assert!(wire.is_ended(), "the old Codex was stopped");
    let state = codex_state(&engine.snapshot()).clone();
    assert_eq!((state.running_version.as_deref(), state.pending_restart), (Some("0.174.2"), false));
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.174.2"));
    assert_eq!(engine.apply_harness_update(Harness::Codex).await, Ok(()), "nothing is pending");
    engine.shutdown().await;
}

/// A restart whose own task fails says so, and Codex is unavailable until it is started again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_whose_task_fails_says_codex_could_not_be_restarted() {
    let (engine, _wires, mut wire, connector) = promoted("restart-fault").await;
    connector.fault_next();
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let failed = tokio::time::timeout(Duration::from_secs(10), applying).await.expect("the apply answers").unwrap();
    assert_eq!(failed, Err(EngineError::Unavailable { harness: Harness::Codex, message: "Codex could not be restarted".into() }));
    engine.shutdown().await;
}

/// A turn running refuses an explicit apply, stopping nothing; the restart
/// follows by itself once the turn ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_turn_refuses_apply_and_the_restart_follows_its_end() {
    let (engine, mut wires, mut wire, _connector) = promoted("restart-busy").await;
    wire.send(turn("turn/started", "t", "u"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    busy(engine.apply_harness_update(Harness::Codex).await);
    let state = codex_state(&engine.snapshot()).clone();
    assert_eq!((state.running_version.as_deref(), state.pending_restart), (Some("0.174.0"), true));
    wire.quiet().await;
    assert!(!wire.is_ended(), "nothing was stopped");
    wire.send(turn("turn/completed", "t", "u"));
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let _next = restarted(&mut wires, "0.174.2").await;
    running(&engine, "0.174.2").await;
    assert!(!codex_state(&engine.snapshot()).pending_restart);
    engine.shutdown().await;
}

/// A subagent announced by its parent's spawn has neither a status nor a
/// turn yet: Codex is still working until its first turn has ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_announced_subagent_holds_the_restart_until_its_first_turn_ends() {
    let (engine, mut wires, mut wire, _connector) = promoted("restart-announced").await;
    let spawn = json!({ "type": "subAgentActivity", "id": "call_spawn", "kind": "started", "agentThreadId": "c", "agentPath": "/root/worker", "model": "m" });
    wire.send(json!({ "method": "item/started", "params": { "threadId": "p", "turnId": "t", "item": spawn } }));
    wire.send(json!({ "method": "item/completed", "params": { "threadId": "p", "turnId": "t", "item": spawn } }));
    wire.send(json!({ "method": "thread/status/changed", "params": { "threadId": "c", "status": { "type": "idle" } } }));
    tokio::time::sleep(Duration::from_millis(100)).await;
    busy(engine.apply_harness_update(Harness::Codex).await);
    wire.send(turn("turn/started", "c", "c1"));
    wire.send(turn("turn/completed", "c", "c1"));
    wire.answer("thread/loaded/list", json!({ "data": [], "nextCursor": null })).await;
    let _next = restarted(&mut wires, "0.174.2").await;
    running(&engine, "0.174.2").await;
    engine.shutdown().await;
}

/// Codex says a loaded thread is active, which the engine had not heard:
/// the restart is abandoned and nothing is stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn work_codex_reports_when_asked_abandons_the_restart() {
    let (engine, _wires, mut wire, _connector) = promoted("restart-confirm").await;
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": ["x"], "nextCursor": null })).await;
    wire.answer("thread/read", json!({ "thread": { "id": "x", "status": { "type": "active", "activeFlags": [] } } })).await;
    busy(applying.await.unwrap());
    assert!(!wire.is_ended());
    let state = codex_state(&engine.snapshot()).clone();
    assert_eq!((state.running_version.as_deref(), state.pending_restart), (Some("0.174.0"), true));
    engine.shutdown().await;
}

/// A confirmation Codex fails (here a `thread/read` error) is no
/// confirmation: nothing is stopped, and admission is released.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_confirmation_stops_nothing_and_releases_admission() {
    let (engine, _wires, mut wire, _connector) = promoted("restart-read-error").await;
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    wire.answer("thread/loaded/list", json!({ "data": ["t"], "nextCursor": null })).await;
    let read = wire.next().await;
    assert_eq!(read["method"], "thread/read");
    wire.send(json!({ "id": read["id"], "error": { "code": -32603, "message": "internal error" } }));
    busy(applying.await.unwrap());
    // Tried again on its own; this time the listing fails.
    let list = wire.next().await;
    assert_eq!(list["method"], "thread/loaded/list");
    wire.send(json!({ "id": list["id"], "error": { "code": -32603, "message": "internal error" } }));
    wire.quiet().await;
    assert!(!wire.is_ended(), "nothing was stopped");
    let inner = engine.inner();
    assert!(inner.work.hold(&inner.store).is_some(), "admission is released");
    let state = codex_state(&engine.snapshot()).clone();
    assert_eq!((state.running_version.as_deref(), state.pending_restart), (Some("0.174.0"), true));
    engine.shutdown().await;
}

/// Shutdown while a confirmation waits for a notification to be handled
/// (its account read unanswered): neither the apply nor shutdown waits for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_while_a_confirmation_waits_on_notifications_ends_promptly() {
    let (engine, _wires, mut wire, connector) = promoted("restart-drain").await;
    connector.hold("account/read");
    wire.send(json!({ "method": "account/updated", "params": {} }));
    assert_eq!(wire.next().await["method"], "account/read");
    let applying = tokio::spawn({
        let engine = engine.clone();
        async move { engine.apply_harness_update(Harness::Codex).await }
    });
    // Admission is held just before the confirmation waits for the notification to be handled.
    let inner = engine.inner().clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !inner.work.is_held() {
        assert!(tokio::time::Instant::now() < deadline && !applying.is_finished(), "the apply waits in its confirmation");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(!applying.is_finished(), "the notification is not handled yet");
    tokio::time::timeout(Duration::from_secs(10), engine.shutdown()).await.expect("shutdown ends");
    let applied = tokio::time::timeout(Duration::from_secs(5), applying).await.expect("the apply ends").unwrap();
    assert!(applied.is_err(), "{applied:?}");
}

/// The replacement Codex fails its handshake, so none runs; rolling back
/// to the version before and connecting starts that version.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_after_a_failed_replacement_starts_the_restored_codex() {
    use crate::harness::managed::sha;
    use crate::harness::folder::{ActiveFile, Entry};
    let (engine, mut wires, mut wire, connector, project) = start_engine("restart-rollback", None).await;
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
    let mut replacement = tokio::time::timeout(Duration::from_secs(10), wires.recv()).await.expect("a replacement is started").unwrap();
    let initialize = replacement.next().await;
    replacement.send(json!({ "id": initialize["id"], "error": { "code": -32603, "message": "broken" } }));
    assert!(applying.await.unwrap().is_err());
    assert!(engine.inner().session().is_err(), "no Codex runs");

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
