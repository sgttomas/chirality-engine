//! Each harness's first check as the engine starts: what needs nothing run is
//! published at once, what a crashed first install left is removed, and the
//! rest is probed, then the versions no process runs any more are removed.

use std::sync::Arc;

use crate::api::*;
use crate::folder::ActiveRead;
use crate::install::Installs;

impl Installs {
    /// Publishes the harness's state as far as it is known without hashing or
    /// running anything; `false` when it has to be probed, and it is
    /// `Checking` until then. `given` is Codex's installation when the caller
    /// gives its connection (tests).
    pub fn begin_check(self: &Arc<Self>, harness: Harness, given: &Option<InstallState>) -> bool {
        let known = if harness == Harness::Codex { given.clone() } else { None }.or_else(|| self.quick(harness));
        let managed = self.managed(harness);
        let install = known.clone().unwrap_or(InstallState::Checking);
        self.store().change_harness(harness, move |s| {
            s.managed = managed;
            s.install = install;
        });
        let Some(known) = known else { return false };
        // Read as absent, so a later read that differs (one that cannot be read) is checked and published.
        if !(harness == Harness::Codex && given.is_some()) && known == InstallState::NotInstalled && self.shared(harness) {
            self.publish_found(harness, InstallState::NotInstalled, Some(ActiveRead::Absent));
        }
        // No `active.json`, yet a managed folder: what a first install that crashed left is removed.
        if known == InstallState::NotInstalled {
            let pruned = self.clone();
            self.track(tokio::spawn(async move { pruned.prune(harness).await }));
        }
        true
    }

    /// A first check's probe, with what it read of `active.json`; then the
    /// versions no process runs any more are removed.
    pub async fn probe_first(self: &Arc<Self>, harness: Harness) -> (InstallState, Option<ActiveRead>) {
        let (state, found) = self.inspect_found(harness).await;
        self.prune(harness).await;
        (state, found)
    }
}
