//! Where a native session's supplier comes from: the executable active now,
//! which the adapter launches with its own arguments. In tests the launched
//! process's frames can be watched as they pass, or recorded frames stand
//! where its process would be.

use std::sync::Arc;

use crate::installed::Launchable;
use super::adapter::NativeSession;
use super::{Harnesses, Key, Live, Open, Selections, Slot, antigravity, claude, invalid, selections, sentence};
use std::sync::Mutex;
use crate::api::*;
use crate::frames::Frames;
use crate::mcp::{Attribution, Bridge, Endpoint};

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
    pub(super) async fn connect(&self, harness: Harness, project: &Project, native: Option<&str>, fork: Option<&claude::Fork>, endpoint: Option<&Endpoint>, bypass: bool) -> Result<Arc<dyn NativeSession>> {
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
                claude::open(start, project, native, fork, servers, &offered.map(claude::approved).unwrap_or_default(), claude::access::Launch::for_policy(config.tools, bypass)).await
            }
        }
    }

    /// A new session for the key, its saved settings applied.
    pub(super) async fn open(&self, slot: &Slot, key: &Key, bypass: bool, draft: Option<Selections>) -> Result<Open> {
        let record = key.thread.as_ref().map(|id| self.record(id)).transpose()?;
        let native = key.thread.as_ref().and_then(|id| id.0.split_once(':')).map(|(_, native)| native);
        let project = self.project(&key.project)?;
        // The restricted launch is the application's catalog alone.
        let catalog = (self.config.get(key.harness).tools == ToolPolicy::ApplicationCatalog).then(|| self.served.as_ref().and_then(|s| s.application_tools().cloned()));
        let tools = match (&self.served, catalog) {
            (Some(served), None) => Some(Arc::new(slot.during(Bridge::serve(served, Attribution::SessionBound)).await?)),
            (_, Some(Some(app))) => Some(Arc::new(slot.during(Bridge::start(Arc::new(app), Attribution::SessionBound)).await?)),
            (None, None) | (_, Some(None)) => None,
        };
        let fork = key.thread.as_ref().and_then(|id| self.unkept(id));
        let connected = slot
            .during(self.connect(key.harness, &project, native, fork.as_deref(), tools.as_deref().map(Bridge::endpoint), bypass))
            .await;
        let session = match connected {
            Ok(session) => session,
            Err(error) => {
                if let Some(tools) = tools {
                    tools.close().await;
                }
                return Err(error);
            }
        };
        let open = Open {
            tools,
            live: Arc::new(Mutex::new(Live {
                turns: session.take_history(),
                ready: tokio::sync::watch::channel(false).0,
            })),
            session,
            worker: None,
            running: None,
        };
        if *slot.closed.borrow() || native.is_some_and(|id| id != open.session.id()) {
            open.close().await;
            return Err(invalid("The requested session could not be opened."));
        }
        match draft.or_else(|| record.and_then(|r| r.settings).map(|s| s.values)) {
            Some(saved) => selections::restore(slot, open, saved).await,
            None => Ok(open),
        }
    }

    pub(super) async fn launch(&self, harness: Harness) -> Result<Launchable> {
        self.launcher.clone().launch(harness).await.map_err(|message| invalid(sentence(message)))
    }
}
