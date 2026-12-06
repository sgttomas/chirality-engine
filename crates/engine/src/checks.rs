//! Each harness's installation checked as the engine starts, and Codex told
//! when its active version changes: the managed installs wired to the Codex
//! adapter, which starts Codex once its check finds it ready.

use std::sync::Arc;

use chirality_engine_adapters::codex::{Inner, PASSES};

use crate::api::*;
use crate::installs::folder::ActiveRead;
use crate::installs::install::Installs;

/// Checks each harness's installation without waiting: what needs nothing
/// run is published at once, the rest is `Checking` until its probe, in a
/// task of its own, finishes. A call for a harness waits for its own check
/// only. Codex starts as its check finishes `Ready` with projects. `given`
/// is Codex's installation when the caller gives its connection (tests).
pub(crate) fn check_harnesses(installs: &Arc<Installs>, codex: &Arc<Inner>, given: Option<InstallState>) {
    for harness in Harness::ALL {
        let known = if harness == Harness::Codex { given.clone() } else { None }.or_else(|| installs.quick(harness));
        let managed = installs.managed(harness);
        let install = known.clone().unwrap_or(InstallState::Checking);
        installs.store().change_harness(harness, move |s| {
            s.managed = managed;
            s.install = install;
        });
        if known.is_some() {
            // Read as absent, so a later read that differs (one that cannot be read) is checked and published.
            if !(harness == Harness::Codex && given.is_some()) && known == Some(InstallState::NotInstalled) && installs.shared(harness) {
                installs.publish_found(harness, InstallState::NotInstalled, Some(ActiveRead::Absent));
            }
            // No `active.json`, yet a folder: what a first install that crashed left is removed.
            if known == Some(InstallState::NotInstalled) && managed && installs.folder(harness).is_some_and(|f| f.is_dir()) {
                let pruned = installs.clone();
                installs.track(tokio::spawn(async move { pruned.prune(harness).await }));
            }
            codex.checked(harness);
            continue;
        }
        let (inner, probing) = (Arc::downgrade(codex), installs.clone());
        installs.track(tokio::spawn(async move {
            let (state, found) = probing.inspect_found(harness).await;
            // Versions no process runs any more are removed as the engine starts.
            probing.prune(harness).await;
            match inner.upgrade() {
                Some(inner) => probed(&probing, &inner, harness, state, found).await,
                None => {
                    probing.publish_found(harness, state, found);
                    probing.mark_checked(harness);
                }
            }
        }));
    }
}

/// A first check's result, published unless the engine has shut down
/// (nothing a probe found is said after that; under the same lock as
/// shutdown) or `active.json` changed since it was read (a rollback, a
/// promotion). Then what it names now is checked, unless a check that
/// read it has been published meanwhile.
async fn probed(installs: &Arc<Installs>, codex: &Arc<Inner>, harness: Harness, mut state: InstallState, mut found: Option<ActiveRead>) {
    for _ in 0..PASSES {
        match codex.unless_shut_down(|| installs.publish_current(harness, state, found)) {
            None => {
                installs.mark_checked(harness);
                return;
            }
            Some(true) => break,
            Some(false) => {}
        }
        if installs.found_read(harness).is_some_and(|read| Some(read) == installs.active_now(harness)) {
            break;
        }
        (state, found) = installs.inspect_found(harness).await;
    }
    codex.checked(harness);
}

/// A promotion or rollback of Codex moves it to that version once no Codex work runs.
pub(crate) fn follow_promotions(installs: &Installs, codex: &Arc<Inner>) {
    let weak = Arc::downgrade(codex);
    *installs.promoted.lock().unwrap() = Some(Box::new(move |harness| {
        if let Some(inner) = weak.upgrade().filter(|_| harness == Harness::Codex) {
            // A Codex installed now starts as at the engine's start; a running one moves once idle.
            inner.revive_connection();
            inner.checked(Harness::Codex);
            tokio::spawn(async move { inner.notice_codex().await });
        }
    }));
}
