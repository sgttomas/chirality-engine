//! The managed installs beneath the harness ports: install state and its
//! lifecycle, and nothing that launches.

use std::sync::Arc;

use async_trait::async_trait;

use super::install::Installs;
use crate::api::*;
use crate::ports::HarnessInstalls;

#[async_trait]
impl HarnessInstalls for Arc<Installs> {
    fn state(&self, harness: Harness) -> HarnessState {
        self.store().harness(harness)
    }

    async fn check_updates(&self) -> Result<()> {
        Installs::check_updates(self).await
    }

    async fn install(&self, harness: Harness, update: bool) -> Result<()> {
        Installs::install(self, harness, update).await
    }

    async fn cancel(&self, harness: Harness) -> Result<()> {
        Installs::cancel(self, harness).await
    }

    async fn rollback(&self, harness: Harness) -> Result<()> {
        Installs::rollback(self, harness).await
    }
}
