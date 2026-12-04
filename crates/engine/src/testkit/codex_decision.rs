//! The decision to stop Codex for a move to another version
//! (`docs/harnesses.md`, Updating Codex), against the scripted Codex: one
//! deadline bounds the whole confirmation, and the last look at Codex's work
//! and the stop are one decision, after everything slow.

use std::time::Duration;

use serde_json::json;

use super::codex_restart::{busy, promoted, turn};
use super::codex_targets::{answer_listing, apply, held_listing, kept};
use super::harness::codex_state;
use super::releases::Scratch;
use crate::*;

/// Long enough for the restart to reach the look-up it waits on.
const SETTLE: Duration = Duration::from_millis(300);

/// Codex starts a turn of its own after confirming it is idle, while the
/// restart waits to look up its target (here, on what the installs last
/// checked). The turn is noted before the look-up ends: Apply says Codex is
/// working and stops nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_turn_noted_while_the_target_is_looked_up_stops_nothing() {
    let (engine, mut wires, mut wire, _connector) = promoted("decision-turn").await;
    let inner = engine.inner().clone();
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;
    let found = inner.installs.hold_found();
    answer_listing(&wire, &listing);
    tokio::time::sleep(SETTLE).await;

    wire.send(turn("turn/started", "t1", "u"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while inner.work.quiet(&inner.store) {
        assert!(tokio::time::Instant::now() < deadline, "the turn is noted");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!wire.is_ended(), "the old Codex still runs as the turn is noted");
    drop(found);

    busy(tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap());
    kept(&engine, &wire, &mut wires).await;
    assert!(codex_state(&engine.snapshot()).pending_restart);
    engine.shutdown().await;
}

/// Two account notifications arrive after Codex confirmed it is idle. The
/// first one's account read is answered, the second's never is. The
/// confirmation's deadline still ends Apply, which stops nothing and
/// releases admission: Send and Stop go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_notification_never_handled_after_the_confirmation_ends_it_at_its_deadline() {
    let (engine, mut wires, mut wire, connector) = promoted("decision-deadline").await;
    connector.hold("account/read");
    let inner = engine.inner().clone();
    let began = tokio::time::Instant::now();
    let applying = apply(&engine);
    let listing = held_listing(&mut wire).await;
    let found = inner.installs.hold_found();
    answer_listing(&wire, &listing);
    tokio::time::sleep(SETTLE).await;

    wire.send(json!({ "method": "account/updated", "params": {} }));
    wire.send(json!({ "method": "account/updated", "params": {} }));
    let first = wire.next().await;
    assert_eq!(first["method"], "account/read");
    wire.send(json!({ "id": first["id"], "result": { "account": null } }));
    assert_eq!(wire.next().await["method"], "account/read", "the second is left unanswered");
    drop(found);

    let applied = tokio::time::timeout(Duration::from_secs(14), applying).await.expect("the deadline ends apply").unwrap();
    busy(applied);
    assert!(began.elapsed() < Duration::from_secs(13), "within the confirmation's deadline: {:?}", began.elapsed());
    assert!(!inner.work.is_held(), "admission is released");
    tokio::time::timeout(Duration::from_secs(1), inner.work.request()).await.expect("a request is admitted");
    kept(&engine, &wire, &mut wires).await;
    engine.shutdown().await;
}

/// The engine starts with an empty managed folder: Codex is not installed.
/// An `active.json` that cannot be read is then written, and Apply checks
/// the installation again: it has failed.
#[tokio::test]
async fn an_unreadable_active_file_after_an_empty_start_is_published() {
    let dir = Scratch::new("decision-absent");
    let engine = Engine::new(dir.config()).unwrap();
    engine.checked().await;
    assert_eq!(codex_state(&engine.snapshot()).install, InstallState::NotInstalled);

    std::fs::create_dir_all(dir.managed().join("codex")).unwrap();
    std::fs::write(dir.managed().join("codex/active.json"), b"{ not json").unwrap();
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Failed { message } if message.contains("cannot be read")), "{state:?}");
    assert!(!state.pending_restart);
    engine.shutdown().await;
}
