//! A check of Codex's installation that `active.json` superseded while it
//! ran is never published over the newer one, and what is active now is
//! what is decided on (`docs/harnesses.md`, Managed harnesses). A `.lock`
//! that cannot be taken is published whatever `active.json` says.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::codex_prepare::{appears, gated};
use super::codex_restart::{restarted, running};
use super::codex_targets::{answer_listing, apply, entry, held_listing, kept, make_active, preparing};
use super::fake::start_engine;
use super::harness::codex_state;
use super::releases::Scratch;
use crate::harness::install::tests::managed::install;
use crate::*;

fn ready_at(state: &HarnessState, at: &str) -> bool {
    matches!(&state.install, InstallState::Ready { version, .. } if version == at)
}

/// The engine starts with 0.173.0 active (0.171.0 its previous), and its
/// first check is held in 0.173.0's version probe. A rollback to 0.171.0
/// completes and is published. When the first check ends, 0.173.0 is never
/// published over it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_check_superseded_by_a_rollback_is_never_published() {
    let dir = Scratch::new("superseded-startup");
    let managed = dir.managed();
    let previous = entry("0.171.0", &install(&managed, Harness::Codex, "0.171.0", "codex-cli 0.171.0", None));
    install(&managed, Harness::Codex, "0.173.0", "codex-cli 0.173.0", None);
    let (after, gate, waiting) = gated(&managed);
    make_active(&managed, after, Some(previous));
    std::fs::write(&gate, b"").unwrap();
    let engine = Engine::new(dir.config()).unwrap();
    appears(&waiting).await;
    assert_eq!(codex_state(&engine.snapshot()).install, InstallState::Checking);

    engine.rollback_harness(Harness::Codex).await.unwrap();
    assert!(ready_at(codex_state(&engine.snapshot()), "0.171.0"), "{:?}", codex_state(&engine.snapshot()));
    let mut events = engine.subscribe();
    std::fs::remove_file(&gate).unwrap();
    // The rollback has already marked Codex checked: the held probe's end is waited for by time.
    let stale = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(numbered) = events.recv().await
                && let Event::Harness { state } = numbered.event
                && state.harness == Harness::Codex
                && ready_at(&state, "0.173.0")
            {
                return state;
            }
        }
    });
    if let Ok(state) = stale.await {
        panic!("the superseded check is not published: {state:?}");
    }
    assert!(ready_at(codex_state(&engine.snapshot()), "0.171.0"), "{:?}", codex_state(&engine.snapshot()));
    engine.shutdown().await;
}

/// With 0.171.0 running, Apply's first check of a newly active 0.173.0 is
/// held in its version probe while another application makes a ready
/// 0.174.0 active. The superseded check is not the end of Apply: it decides
/// again for 0.174.0, and moves to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_apply_whose_first_check_is_superseded_moves_to_the_newer_version() {
    let (engine, mut wires, mut wire, connector, managed) = preparing("superseded-apply").await;
    let (after, gate, waiting) = gated(&managed);
    make_active(&managed, after.clone(), None);
    assert_eq!(engine.inner().installs.known(Harness::Codex, &after), None, "0.173.0 is checked by Apply");
    std::fs::write(&gate, b"").unwrap();
    let applying = apply(&engine);
    appears(&waiting).await;

    install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    connector.fake.hold("initialize");
    std::fs::remove_file(&gate).unwrap();
    let listing = held_listing(&mut wire).await;
    answer_listing(&wire, &listing);
    let _next = restarted(&mut wires, "0.174.0").await;
    tokio::time::timeout(Duration::from_secs(10), applying).await.expect("apply ends").unwrap().unwrap();
    running(&engine, "0.174.0").await;
    assert!(wire.is_ended());
    assert_eq!(connector.prepared.load(Ordering::SeqCst), 1);
    engine.shutdown().await;
}

/// 0.171.0 runs and is the active version, ready. Its folder's `.lock` is
/// replaced with a folder. Apply publishes the installation as failed and
/// says why, and the running Codex keeps running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lock_that_cannot_be_taken_is_published_and_refused() {
    let (engine, mut wires, wire, _connector, project) = start_engine("superseded-lock", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    install(&managed, Harness::Codex, "0.171.0", "codex-cli 0.171.0", None);
    engine.inner().notice_codex().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(ready_at(&state, "0.171.0") && !state.pending_restart, "{state:?}");

    let lock = managed.join("codex/.lock");
    let _ = std::fs::remove_file(&lock);
    std::fs::create_dir(&lock).unwrap();
    let applied = engine.apply_harness_update(Harness::Codex).await;
    assert!(matches!(&applied, Err(EngineError::Invalid { message }) if message.contains("cannot be read")), "{applied:?}");
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Failed { message } if message.contains("cannot be read")), "{state:?}");
    assert!(!state.pending_restart);
    kept(&engine, &wire, &mut wires).await;
    engine.shutdown().await;
}
