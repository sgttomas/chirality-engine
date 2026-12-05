//! Where a native session's supplier comes from: the executable active now,
//! which the adapter launches with its own arguments. In tests the launched
//! process's frames can be watched as they pass, or recorded frames stand
//! where its process would be.

use super::install::Launchable;
use super::{Harnesses, invalid, sentence};
use crate::api::*;
use crate::frames::Frames;

/// The supplier of a session: its executable to launch, and in tests what
/// the adapter reads in place of the launched process's frames.
pub(super) struct Start {
    launch: Option<Launchable>,
    through: Option<Through>,
    /// The id a new session takes when it is not the adapter's to choose.
    session: Option<String>,
}

/// The frames the adapter reads, given the launched process's, if one was launched.
pub(super) type Through = Box<dyn FnOnce(Option<Frames>) -> Frames + Send>;

impl Start {
    pub fn launch(executable: Launchable) -> Start {
        Start { launch: Some(executable), through: None, session: None }
    }

    /// In tests: `launch`, if any, with `through` giving the frames the adapter reads.
    #[cfg(test)]
    pub fn through(launch: Option<Launchable>, through: Through, session: Option<String>) -> Start {
        Start { launch, through: Some(through), session }
    }

    /// The supplier's frames, `launch` launching it.
    pub fn frames(self, launch: impl FnOnce(Launchable) -> Result<Frames>) -> Result<Frames> {
        let launched = match self.launch {
            Some(executable) => Some(launch(executable)?),
            None => None,
        };
        match (self.through, launched) {
            (Some(through), launched) => Ok(through(launched)),
            (None, Some(frames)) => Ok(frames),
            (None, None) => Err(invalid("There is no supplier to start.")),
        }
    }

    pub fn new_session(&self) -> Option<String> {
        self.session.clone()
    }
}

impl Harnesses {
    /// The supplier of a new session of `harness`: resolved and validated
    /// again each time, so a new session runs the version active now.
    pub(super) async fn start(&self, harness: Harness) -> Result<Start> {
        #[cfg(test)]
        if let Some(suppliers) = self.suppliers.get() {
            return super::supplied::start(suppliers.clone(), harness, self.launch(harness)).await;
        }
        Ok(Start::launch(self.launch(harness).await?))
    }

    async fn launch(&self, harness: Harness) -> Result<Launchable> {
        self.installs.launch(harness).await.map_err(|message| invalid(sentence(message)))
    }
}

#[cfg(all(test, unix))]
#[path = "start_tests.rs"]
mod tests;
