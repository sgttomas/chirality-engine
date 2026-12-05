//! Where a native session's supplier comes from: the executable active now,
//! which the adapter launches with its own arguments. In tests the launched
//! process's frames can be watched as they pass, or recorded frames stand
//! where its process would be.

#[cfg(test)]
use std::sync::Arc;

use super::install::Launchable;
use super::{Harnesses, invalid, sentence};
use crate::api::*;
use crate::frames::Frames;

pub(super) enum Start {
    Launch(Launchable),
    #[cfg(test)]
    Watched(Launchable, Arc<dyn super::supplied::Suppliers>, Harness),
    /// Recorded frames, and the id a new Claude Code session takes.
    #[cfg(test)]
    Instead(Frames, Option<String>),
}

impl Start {
    /// The supplier's frames, `launch` launching it.
    pub fn frames(self, launch: impl FnOnce(Launchable) -> Result<Frames>) -> Result<Frames> {
        match self {
            Start::Launch(executable) => launch(executable),
            #[cfg(test)]
            Start::Watched(executable, suppliers, harness) => Ok(suppliers.launched(harness, launch(executable)?)),
            #[cfg(test)]
            Start::Instead(frames, _) => Ok(frames),
        }
    }

    /// The id a new session takes when it is not the adapter's to choose.
    pub fn new_session(&self) -> Option<String> {
        match self {
            #[cfg(test)]
            Start::Instead(_, id) => id.clone(),
            _ => None,
        }
    }
}

impl Harnesses {
    /// The supplier of a new session of `harness`: resolved and validated
    /// again each time, so a new session runs the version active now.
    pub(super) async fn start(&self, harness: Harness) -> Result<Start> {
        #[cfg(test)]
        if let Some(suppliers) = self.suppliers.get() {
            let chosen = suppliers.new_session();
            if let Some(frames) = suppliers.instead(harness) {
                return Ok(Start::Instead(frames, chosen));
            }
            return Ok(Start::Watched(self.launch(harness).await?, suppliers.clone(), harness));
        }
        Ok(Start::Launch(self.launch(harness).await?))
    }

    async fn launch(&self, harness: Harness) -> Result<Launchable> {
        self.installs.launch(harness).await.map_err(|message| invalid(sentence(message)))
    }
}

#[cfg(all(test, unix))]
#[path = "start_tests.rs"]
mod tests;
