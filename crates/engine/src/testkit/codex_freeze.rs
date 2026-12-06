//! The decision to stop Codex for a move to another version
//! (`docs/harnesses.md`, Updating Codex), against the scripted Codex: the
//! session stops taking frames at the decision itself, the decision is
//! bounded by the confirmation's deadline even when what it looks up is
//! held, and `active.json` is read after the last drain.

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::json;

use super::codex_restart::{busy, promoted, restarted, turn};
use super::codex_targets::{answer_listing, apply, entry, held_listing, kept, make_active};
use super::fake::start_engine;
use super::harness::codex_state;
use crate::harness::install::tests::managed::install;
use crate::*;

/// Long enough for the restart to reach what it waits on.
const SETTLE: Duration = Duration::from_millis(300);

fn working_t1(engine: &Engine) -> bool {
    engine.snapshot().threads.iter().any(|t| t.id.0 == "t1" && t.status == ThreadStatus::Working)
}

/// A known thread `t1` is idle while 0.174.2 is active. Apply's decision
/// to retire 0.174.0 is made while the running session's lock is held
/// elsewhere, and the old transport then delivers `turn/started` for `t1`.
/// The session already takes no frames: the turn is never queued or shown,
/// and Apply moves to 0.174.2 once the lock is released.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_turn_sent_as_codex_is_retired_is_never_shown() {
    let (engine, mut wires, mut wire, _connector) = promoted("freeze-turn").await;
    let project = std::env::temp_dir().join(format!("chirality-freeze-turn-project-{}", std::process::id()));
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    super::fake::routed(&engine, &project, &[json!({"id": "t1"})]);
    let adding = tokio::spawn({
        let (engine, project) = (engine.clone(), project.clone());
        async move { engine.add_project(project).await }
    });
    wire.answer("thread/list", json!({ "data": [], "nextCursor": null })).await;
    adding.await.unwrap().expect("the project is added");
    wire.send(json!({ "method": "thread/started", "params": { "thread": { "id": "t1", "status": { "type": "idle" }, "cwd": project.display().to_string() } } }));
    let inner = engine.inner().clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !engine.snapshot().threads.iter().any(|t| t.id.0 == "t1") {
        assert!(tokio::time::Instant::now() < deadline, "t1 is known");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let old = inner.session().unwrap();
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;

    let current = inner.current.lock().unwrap();
    answer_listing(&wire, &listing);
    // The decision is made without that lock: the session is retired while it is held.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !old.retired.load(Ordering::SeqCst) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let routed = old.client.routed();
    wire.send(turn("turn/started", "t1", "u"));
    tokio::time::sleep(SETTLE).await;
    assert!(old.retired.load(Ordering::SeqCst), "retired while the running session's lock is held");
    assert_eq!(old.client.routed(), routed, "the turn is dropped, never queued");
    assert!(old.client.drained().await, "nothing is left to handle");
    drop(current);

    let mut next = restarted(&mut wires, "0.174.2").await;
    next.answer("thread/list", json!({ "data": [], "nextCursor": null })).await;
    tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap().unwrap();
    assert!(wire.is_ended(), "0.174.0 is stopped");
    assert!(!working_t1(&engine), "the dropped turn is not shown running: {:?}", engine.snapshot().threads);
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&project);
}

/// After Codex confirms it is idle, the restart's look-up of its target
/// waits on what the installs last checked, held past the confirmation's
/// deadline. Apply still ends at that deadline: it stops nothing, releases
/// admission while the look-up is held, and nothing is retired once the
/// look-up ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_target_look_up_held_past_the_deadline_retires_nothing() {
    let (engine, mut wires, mut wire, _connector) = promoted("freeze-deadline").await;
    let inner = engine.inner().clone();
    *inner.confirm.lock().unwrap() = Some(Duration::from_millis(800));
    let old = inner.session().unwrap();
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;
    let began = tokio::time::Instant::now();
    let found = inner.installs.hold_found();
    answer_listing(&wire, &listing);

    let applied = tokio::time::timeout(Duration::from_secs(4), applying).await.expect("the deadline ends apply while the look-up is held").unwrap();
    busy(applied);
    assert!(began.elapsed() < Duration::from_secs(4));
    assert!(!inner.work.is_held(), "admission is released");
    tokio::time::timeout(Duration::from_secs(1), inner.work.request()).await.expect("a request is admitted");
    assert!(!wire.is_ended() && !old.retired.load(Ordering::SeqCst));
    drop(found);

    tokio::time::sleep(SETTLE).await;
    assert!(!old.retired.load(Ordering::SeqCst), "the look-up's end retires nothing");
    kept(&engine, &wire, &mut wires).await;
    engine.shutdown().await;
}

/// 0.174.2 is active with 0.174.0 as its previous. A notification arrives
/// while Codex confirms it is idle, and its account read is held, so the
/// last drain waits. A rollback to the running 0.174.0 completes meanwhile.
/// Once the read is answered, Apply sees the rollback: 0.174.0 is not
/// stopped, and 0.174.2 is not started.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_during_the_last_drain_stops_nothing() {
    let (engine, mut wires, mut wire, connector, project) = start_engine("freeze-drain", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    let before = install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    let after = install(&managed, Harness::Codex, "0.174.2", "codex-cli 0.174.2", None);
    make_active(&managed, entry("0.174.2", &after), Some(entry("0.174.0", &before)));
    connector.hold("account/read");
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;
    wire.send(json!({ "method": "account/updated", "params": {} }));
    let read = wire.next().await;
    assert_eq!(read["method"], "account/read");
    answer_listing(&wire, &listing);
    tokio::time::sleep(SETTLE).await;
    assert!(!applying.is_finished(), "the last drain waits on the account read");

    engine.rollback_harness(Harness::Codex).await.unwrap();
    let (inner, restored) = (engine.inner().clone(), entry("0.174.0", &before));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while inner.installs.known(Harness::Codex, &restored) != Some(true) || codex_state(&engine.snapshot()).pending_restart {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!wire.is_ended());

    wire.send(json!({ "id": read["id"], "result": { "account": null } }));
    tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap().unwrap();
    kept(&engine, &wire, &mut wires).await;
    engine.shutdown().await;
}
