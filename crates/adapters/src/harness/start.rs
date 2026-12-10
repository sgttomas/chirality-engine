//! Where a native session's supplier comes from: the executable active now,
//! which the adapter launches with its own arguments. In tests the launched
//! process's frames can be watched as they pass, or recorded frames stand
//! where its process would be.

use std::sync::Arc;

use crate::installed::Launchable;
use super::adapter::NativeSession;
use super::{Harnesses, antigravity, claude, invalid, sentence};
use crate::api::*;
use crate::frames::Frames;
use crate::mcp::Endpoint;

/// The MCP servers a new session's supplier is given: the session's own
/// endpoint where the application has tools, and the application's servers.
#[derive(Clone, Copy)]
pub struct Servers<'a> {
    pub endpoint: Option<&'a Endpoint>,
    pub external: &'a [ExternalServer],
}

/// The supplier of a session: its executable to launch, and in tests what
/// the adapter reads in place of the launched process's frames.
pub struct Start {
    pub launch: Option<Launchable>,
    pub through: Option<Through>,
    /// The id a new session takes when it is not the adapter's to choose.
    pub session: Option<String>,
}

/// The frames the adapter reads, given the launched process's, if one was launched.
pub type Through = Box<dyn FnOnce(Option<Frames>) -> Frames + Send>;

impl Start {
    pub fn launch(executable: Launchable) -> Start {
        Start { launch: Some(executable), through: None, session: None }
    }

    /// In tests: `launch`, if any, with `through` giving the frames the adapter reads.
    #[cfg(any(test, feature = "testkit"))]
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
        #[cfg(any(test, feature = "testkit"))]
        if let Some(suppliers) = self.suppliers.get() {
            return super::supplied::start(suppliers.clone(), harness, self.launch(harness)).await;
        }
        Ok(Start::launch(self.launch(harness).await?))
    }

    /// A session of `harness` in `project`, a new one, `native` resumed, or
    /// `native` begun as `fork`, given `endpoint` and the application's own servers.
    pub(super) async fn connect(&self, harness: Harness, project: &Project, native: Option<&str>, fork: Option<&claude::Fork>, endpoint: Option<&Endpoint>) -> Result<Arc<dyn NativeSession>> {
        let config = self.config.get(harness);
        // A restricted launch's endpoint serves the application's catalog alone, when it has one.
        if config.tools == ToolPolicy::ApplicationCatalog && endpoint.is_none() {
            return Err(invalid(format!("The restricted {} launch requires application tools.", harness.name())));
        }
        let start = self.start(harness).await?;
        let servers = Servers { endpoint, external: &self.external };
        match harness {
            Harness::Antigravity => antigravity::open(start, project, native, servers, config.agent.as_deref()).await,
            _ => {
                let offered = match config.tools {
                    ToolPolicy::ApplicationCatalog => self.served.as_deref().and_then(Served::application_tools),
                    ToolPolicy::Standard => self.served.as_deref().map(Served::tools),
                };
                claude::open(start, project, native, fork, servers, &offered.map(claude::approved).unwrap_or_default(), config.tools).await
            }
        }
    }

    async fn launch(&self, harness: Harness) -> Result<Launchable> {
        self.launcher.clone().launch(harness).await.map_err(|message| invalid(sentence(message)))
    }
}
