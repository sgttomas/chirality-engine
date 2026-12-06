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
