//! The engine's tests reach what the assembly made an engine of: the Codex
//! adapter's own state and the managed installs, beside the core.

use std::ops::Deref;
use std::sync::Arc;

use chirality_engine_adapters::assignment::delivery::{Delivery, Posted};
use chirality_engine_adapters::codex::rpc::Incoming;
use chirality_engine_adapters::codex::session::Session;
use chirality_engine_adapters::codex::{Connector, Inner, Tap};
use chirality_engine_adapters::installed::Launchable;
use tokio::sync::mpsc;

use crate::api::*;
use chirality_engine_install::{Installs, versions};
use crate::{Engine, Gate, assemble, checks, connected, in_runtime};

pub(crate) struct Assembly {
    /// The Codex adapter: one app-server for every Codex thread.
    pub codex: Arc<Inner>,
    pub installs: Arc<Installs>,
}

impl Deref for Assembly {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.codex
    }
}

impl Assembly {
    pub async fn connect(&self) -> Result<()> {
        self.codex.connect().await
    }

    pub async fn notice_codex(&self) {
        self.codex.notice_codex().await
    }

    pub fn restart_when_idle(&self) {
        self.codex.restart_when_idle()
    }

    pub async fn open(&self, prepared: Option<Launchable>) -> Result<(Arc<Session>, mpsc::UnboundedReceiver<Incoming>)> {
        self.codex.open(prepared).await
    }

    pub async fn run(self: Arc<Self>, session: Arc<Session>, incoming: mpsc::UnboundedReceiver<Incoming>) {
        self.codex.clone().run(session, incoming).await
    }

    /// Tests post through the assembly as the Codex adapter does.
    pub async fn post(&self, thread: ThreadId, delivery: Delivery) -> Posted {
        self.codex.post(thread, delivery).await
    }
}

/// How the engine's tests make an engine and reach what it was made of.
pub(crate) trait Reach: Sized {
    /// [`crate::new`] with the default native options.
    fn new(config: EngineConfig) -> Result<Self>;
    fn new_with_native_options(config: EngineConfig, options: NativeHarnessOptions) -> Result<Self>;
    /// [`crate::start`] with the default native options.
    async fn start(config: EngineConfig) -> Result<Self>;
    async fn start_with(config: EngineConfig, connector: Arc<dyn Connector>, tap: Option<Tap>) -> Result<Self>;
    /// An engine over the given Codex connection, its Codex installation taken as ready at its Tested Version.
    fn made_with(config: EngineConfig, connector: Arc<dyn Connector>, tap: Option<Tap>) -> Result<Self>;
    /// Waits for every harness's first check.
    async fn checked(&self);
    fn inner(&self) -> &Arc<Assembly>;
}

impl Reach for Engine {
    fn new(config: EngineConfig) -> Result<Engine> {
        crate::new(config, NativeHarnessOptions::default())
    }

    fn new_with_native_options(config: EngineConfig, options: NativeHarnessOptions) -> Result<Engine> {
        crate::new(config, options)
    }

    async fn start(config: EngineConfig) -> Result<Engine> {
        crate::start(config, NativeHarnessOptions::default()).await
    }

    async fn start_with(config: EngineConfig, connector: Arc<dyn Connector>, tap: Option<Tap>) -> Result<Engine> {
        connected(Engine::made_with(config, connector, tap)?).await
    }

    fn made_with(config: EngineConfig, connector: Arc<dyn Connector>, tap: Option<Tap>) -> Result<Engine> {
        in_runtime()?;
        let gate = Gate::empty();
        let installs = Arc::new(Installs::new(&config.harnesses, gate.clone()));
        let codex = InstallState::Ready { version: versions(Harness::Codex).tested.into(), path: "codex".into(), update_available: None, rollback_version: None };
        let make_codex = move |config, harnesses, installed, store, hooks| Inner::tapped(config, harnesses, installed, store, connector, tap, hooks);
        let (engine, inner) = assemble(config, NativeHarnessOptions::default(), gate, installs.clone(), make_codex)?;
        checks::check_harnesses_given(&installs, &inner, codex);
        Ok(engine)
    }

    async fn checked(&self) {
        for harness in Harness::ALL {
            self.inner().installs.checked(harness).await;
        }
    }

    fn inner(&self) -> &Arc<Assembly> {
        self.reach().and_then(|reach| reach.downcast_ref::<Arc<Assembly>>()).expect("an engine the assembly made")
    }
}
