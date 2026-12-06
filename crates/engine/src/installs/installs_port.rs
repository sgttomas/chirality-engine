//! The managed installs beneath the harness ports: install state and its
//! lifecycle, what a running supplier reads to follow its active version, and
//! the launcher seam that gives an adapter the executable to run.

use std::sync::Arc;

use async_trait::async_trait;
use chirality_engine_adapters::installed::{ActiveRead, Entry, Installed, Launchable, Launcher};
use tokio::sync::watch;

use super::install::Installs;
use crate::api::*;
use crate::ports::HarnessInstalls;

/// The managed installs as the core and the adapters reach them.
pub(crate) struct Managed(pub Arc<Installs>);

#[async_trait]
impl HarnessInstalls for Managed {
    fn state(&self, harness: Harness) -> HarnessState {
        self.0.store().harness(harness)
    }

    async fn check_updates(&self) -> Result<()> {
        Installs::check_updates(&self.0).await
    }

    async fn install(&self, harness: Harness, update: bool) -> Result<()> {
        Installs::install(&self.0, harness, update).await
    }

    async fn cancel(&self, harness: Harness) -> Result<()> {
        Installs::cancel(&self.0, harness).await
    }

    async fn rollback(&self, harness: Harness) -> Result<()> {
        Installs::rollback(&self.0, harness).await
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
        Installs::known(&self.0, harness, entry)
    }

    fn found_read(&self, harness: Harness) -> Option<ActiveRead> {
        Installs::found_read(&self.0, harness)
    }

    async fn active_entry(&self, harness: Harness) -> Option<ActiveRead> {
        Installs::active_entry(&self.0, harness).await
    }

    fn active_now(&self, harness: Harness) -> Option<ActiveRead> {
        Installs::active_now(&self.0, harness)
    }

    async fn refresh(&self, harness: Harness) -> InstallState {
        Installs::refresh(&self.0, harness).await
    }
}

#[async_trait]
impl Launcher for Installs {
    async fn launch(self: Arc<Self>, harness: Harness) -> std::result::Result<Launchable, String> {
        Installs::launch(&self, harness).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Gate;
    use crate::harness::install::tests::Scratch;

    #[tokio::test]
    async fn the_managed_installs_answer_through_the_seam_as_they_are() {
        let dir = Scratch::new();
        let config = crate::testkit::harness::harnesses(&dir.0, Some(dir.0.join("codex")), None, None);
        let managed = Managed(Arc::new(Installs::new(&config, Gate::empty())));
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
}
