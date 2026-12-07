//! The managed installs on the core's port (`IF-13` `HarnessInstalls`):
//! install state and its lifecycle. It offers no launch.

use std::ops::Deref;
use std::sync::Arc;

use async_trait::async_trait;
use chirality_engine_core::ports::HarnessInstalls;

use crate::api::*;
use crate::install::Installs;

/// The managed installs as the core reaches them.
pub struct InstallsPort(pub Arc<Installs>);

impl Deref for InstallsPort {
    type Target = Arc<Installs>;
    fn deref(&self) -> &Arc<Installs> {
        &self.0
    }
}

#[async_trait]
impl HarnessInstalls for InstallsPort {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::ActiveRead;
    use crate::sink::Gate;
    use crate::testkit::Scratch;

    #[tokio::test]
    async fn the_managed_installs_answer_through_the_seam_as_they_are() {
        let dir = Scratch::new();
        let config = HarnessesConfig { managed_dir: Some(dir.0.join("managed-harnesses")), each: [(Harness::Codex, HarnessConfig { path_override: Some(dir.0.join("codex")), ..HarnessConfig::default() })].into(), ..HarnessesConfig::default() };
        let managed = InstallsPort(Arc::new(Installs::new(&config, Gate::empty())));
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
