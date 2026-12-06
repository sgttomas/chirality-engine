//! The managed installs beneath the harness ports: install state and its
//! lifecycle, what a running supplier reads to follow its active version, and
//! the launcher seam that gives an adapter the executable to run.

use std::sync::Arc;

use async_trait::async_trait;
use chirality_engine_adapters::installed::{ActiveRead, Entry, Installed, Launchable, Launcher, unusable};
use chirality_engine_install::{Installs, InstallsPort};
use tokio::sync::watch;

use crate::api::*;
use crate::ports::HarnessInstalls;

/// The managed installs as the adapters reach them.
pub(crate) struct Managed(pub InstallsPort);

impl Managed {
    pub fn over(installs: &Arc<Installs>) -> Arc<Managed> {
        Arc::new(Managed(InstallsPort(installs.clone())))
    }
}

#[async_trait]
impl HarnessInstalls for Managed {
    fn state(&self, harness: Harness) -> HarnessState {
        self.0.state(harness)
    }

    async fn check_updates(&self) -> Result<()> {
        self.0.check_updates().await
    }

    async fn install(&self, harness: Harness, update: bool) -> Result<()> {
        self.0.install(harness, update).await
    }

    async fn cancel(&self, harness: Harness) -> Result<()> {
        self.0.cancel(harness).await
    }

    async fn rollback(&self, harness: Harness) -> Result<()> {
        self.0.rollback(harness).await
    }
}

#[async_trait]
impl Installed for Managed {
    fn shared(&self, harness: Harness) -> bool {
        Installs::shared(&self.0, harness)
    }

    fn stop_signal(&self) -> watch::Receiver<bool> {
        Installs::stop_signal(&self.0)
    }

    fn is_shut(&self) -> bool {
        Installs::is_shut(&self.0)
    }

    fn shut(&self) {
        Installs::shut(&self.0)
    }

    async fn settle(&self) {
        Installs::settle(&self.0).await
    }

    fn mark_checked(&self, harness: Harness) {
        Installs::mark_checked(&self.0, harness)
    }

    async fn checked(&self, harness: Harness) {
        Installs::checked(&self.0, harness).await
    }

    fn known(&self, harness: Harness, entry: &Entry) -> Option<bool> {
        Installs::known(&self.0, harness, &recorded(entry))
    }

    fn found_read(&self, harness: Harness) -> Option<ActiveRead> {
        Installs::found_read(&self.0, harness).map(read)
    }

    async fn active_entry(&self, harness: Harness) -> Option<ActiveRead> {
        Installs::active_entry(&self.0, harness).await.map(read)
    }

    fn active_now(&self, harness: Harness) -> Option<ActiveRead> {
        Installs::active_now(&self.0, harness).map(read)
    }

    async fn refresh(&self, harness: Harness) -> InstallState {
        Installs::refresh(&self.0, harness).await
    }
}

/// A launch as the assembly composes it: a managed one carries its version's
/// lease, which the adapter holds until the child is reaped; a `path_override`
/// one carries none.
#[async_trait]
impl Launcher for Managed {
    async fn launch(self: Arc<Self>, harness: Harness) -> std::result::Result<Launchable, String> {
        let (state, found) = self.0.launchable(harness).await;
        match (found, unusable(harness, &state)) {
            (Some(found), None) => Ok(Launchable { anchor: found.anchor, path: found.path, lease: found.lease, entry: found.entry.map(entry) }),
            (_, refused) => Err(refused.unwrap_or(format!("{} could not be checked.", harness.name()))),
        }
    }
}

/// An `active.json` entry as the adapters read it.
fn entry(recorded: chirality_engine_install::Entry) -> Entry {
    Entry { version: recorded.version, executable: recorded.executable, sha256: recorded.sha256 }
}

/// An entry the adapters read, as `active.json` records it.
fn recorded(entry: &Entry) -> chirality_engine_install::Entry {
    chirality_engine_install::Entry { version: entry.version.clone(), executable: entry.executable.clone(), sha256: entry.sha256.clone() }
}

/// What `active.json` says, as the adapters read it.
fn read(found: chirality_engine_install::ActiveRead) -> ActiveRead {
    use chirality_engine_install::ActiveRead as Found;
    match found {
        Found::Entry(found) => ActiveRead::Entry(entry(found)),
        Found::Absent => ActiveRead::Absent,
        Found::Unreadable => ActiveRead::Unreadable,
        Found::LockFailed => ActiveRead::LockFailed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Gate;
    use crate::harness::install::Installs;
    use chirality_engine_install::testkit::Scratch;

    #[tokio::test]
    async fn the_managed_installs_answer_through_the_seam_as_they_are() {
        let dir = Scratch::new();
        let config = crate::testkit::harness::harnesses(&dir.0, Some(dir.0.join("codex")), None, None);
        let managed = Managed(InstallsPort(Arc::new(Installs::new(&config, Gate::empty()))));
        assert!(!managed.shared(Harness::Codex), "an override is not the shared folder");
        assert!(managed.shared(Harness::Antigravity));
        assert_eq!(managed.active_entry(Harness::Antigravity).await, Some(ActiveRead::Absent));
        managed.mark_checked(Harness::Antigravity);
        tokio::time::timeout(std::time::Duration::from_secs(1), managed.checked(Harness::Antigravity)).await.expect("checked");
        assert!(!managed.is_shut() && !*managed.stop_signal().borrow());
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        managed.0.track(tokio::spawn({
            let ended = ended.clone();
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                ended.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }));
        managed.settle().await;
        assert!(ended.load(std::sync::atomic::Ordering::SeqCst), "settling waits for a check in flight");
        managed.shut();
        assert!(managed.is_shut() && *managed.stop_signal().borrow());
    }

    #[tokio::test]
    async fn install_state_and_lifecycle_through_the_seam_are_the_ports() {
        let dir = Scratch::new();
        let mut config = crate::testkit::harness::harnesses(&dir.0, Some(dir.0.join("codex")), None, None);
        config.check_updates = false;
        let managed = Managed::over(&Installs::alone(&config));
        let failed = InstallState::Failed { message: "Codex at its path cannot be used.".into() };
        managed.0.publish(Harness::Codex, failed.clone());
        assert_eq!(managed.state(Harness::Codex).install, failed);
        let unmanaged = Err(EngineError::Invalid { message: "Codex is not managed by this application.".into() });
        assert_eq!(managed.install(Harness::Codex, false).await, unmanaged);
        assert_eq!(managed.cancel(Harness::Codex).await, unmanaged);
        assert_eq!(managed.rollback(Harness::Codex).await, unmanaged);
        assert_eq!(managed.check_updates().await, Err(EngineError::Invalid { message: "Update checks are turned off.".into() }));
    }
}

#[cfg(all(test, unix))]
#[path = "managed_tests.rs"]
mod managed_tests;
