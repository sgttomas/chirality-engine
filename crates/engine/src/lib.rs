//! Chirality engine for desktop applications: the harness-agnostic core
//! (crate `chirality-engine-core`), each harness's adapter beneath it and the
//! managed installs, wired together. An application makes one [`Engine`] with
//! [`new`] or [`start`], reads [`Engine::snapshot`], follows
//! [`Engine::subscribe`] and acts through its methods. See `docs/PRD.md`.

pub use chirality_engine_mcp as mcp;
pub use chirality_engine_core::*;
pub use chirality_engine_embedded as embedded;

#[cfg(test)]
mod assembly;
#[cfg(test)]
mod assembly_tests;
mod checks;
#[cfg(test)]
mod harness;
mod managed;

#[cfg(test)]
mod codex_port_tests;
#[cfg(test)]
mod ceiling_tests;
#[cfg(test)]
mod access_levels_tests;
#[cfg(test)]
mod ceiling_requests_tests;
#[cfg(test)]
mod ceiling_reports_tests;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tools_tests;
#[cfg(test)]
mod transport_tests;

use std::sync::Arc;

use chirality_engine_adapters::codex::{self, CodexAdapter, CodexStore, Inner, Launch, ProcessConnector};
use chirality_engine_adapters::harness::{Harnesses, NativeAdapter, NativeStore};
use chirality_engine_adapters::installed::Installed;
use chirality_engine_core::assignment::Binding;
use chirality_engine_install::{Installs, InstallsPort};
use managed::Managed;

#[cfg(test)]
use assembly::{Assembly, Reach};
#[cfg(test)]
use chirality_engine_adapters::codex::{protocol, rpc, session, transport};
#[cfg(test)]
use chirality_engine_adapters::frames;

/// Settings that choose nothing: the supplier's own selections, at an access the engine does not know.
#[cfg(test)]
fn unset() -> TurnSettings {
    TurnSettings { access: Access::Unknown, values: Default::default() }
}

/// An engine still starting that no caller has yet: shut down if dropped so.
struct Unowned(Option<Engine>);

impl Drop for Unowned {
    fn drop(&mut self) {
        if let Some(engine) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move { engine.shutdown().await });
        }
    }
}

/// [`new`], then [`Engine::connect`]: each harness is started or checked, and
/// the engine handed over once any can run (`Unavailable` when none can).
pub async fn start(config: EngineConfig) -> Result<Engine> {
    connected(new(config)?).await
}

/// Connects, and hands the engine over once it has; an engine never handed
/// over (its start failed, or the caller gave up on it) is shut down.
async fn connected(engine: Engine) -> Result<Engine> {
    let mut unowned = Unowned(Some(engine.clone()));
    engine.connect().await?;
    unowned.0 = None;
    Ok(engine)
}

/// The engine with its projects, each harness found and launched as
/// `config.harnesses` says (`Invalid` for a launch setting a harness's
/// adapter does not carry out). It must be made within a Tokio runtime
/// (`Invalid` otherwise), where it checks each harness's installation in the
/// background: the snapshot shows `Checking` until each check ends, and a call
/// for a harness waits for that harness's check only. A supplier whose one
/// process serves every thread (Codex) is never waited for: when it is
/// installed and projects exist, it starts in the background; with no project
/// yet, it starts when one is added, the person signs in, or one of its
/// threads is started.
pub fn new(config: EngineConfig) -> Result<Engine> {
    made(config, &Binding::new())
}

/// [`new`], the engine's own tools answered through `tools`.
fn made(config: EngineConfig, tools: &Binding) -> Result<Engine> {
    in_runtime()?;
    let gate = Gate::empty();
    let installs = Arc::new(Installs::new(&config.harnesses, gate.clone()));
    let launch = Launch { home: config.harnesses.get(Harness::Codex).home.clone(), settings: codex::settings(&config), env: None, cwd: None };
    let connector = ProcessConnector { launch, installs: Managed::over(&installs) };
    let make_codex = move |config, harnesses, installed, store| Inner::new(config, harnesses, installed, store, Arc::new(connector));
    let (engine, codex) = assemble(config, gate, installs.clone(), make_codex, tools)?;
    checks::check_harnesses(&installs, &codex);
    Ok(engine)
}

/// The core and each harness's adapter beneath it, every standard session
/// served the engine's own tools (answered through `tools`) before the application's.
fn assemble(config: EngineConfig, gate: Arc<Gate>, installs: Arc<Installs>, make_codex: impl FnOnce(EngineConfig, Arc<Harnesses>, Arc<dyn Installed>, Arc<CodexStore>) -> Arc<Inner>, tools: &Binding) -> Result<(Engine, Arc<Inner>)> {
    chirality_engine_adapters::launch::check(&config.harnesses)?;
    if let Some(tools) = &config.tools {
        tools.check()?;
    }
    check_external(&config.external, config.tools.as_ref(), &config.harnesses)?;
    let served = tools.served(config.tools.filter(|t| !t.namespaces.is_empty()));
    let config = EngineConfig { tools: Some(served), ..config };
    let projects = projects::load(&config.state_dir)?;
    let managed = Managed::over(&installs);
    let installed: Arc<dyn Installed> = managed.clone();
    let native = Arc::new(NativeStore::new([Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec()));
    let harnesses = Arc::new(Harnesses::new(installed.clone(), managed, config.harnesses.clone(), config.tools.clone().map(Arc::new), native).with_external(config.external.clone()));
    let store = Arc::new(CodexStore::new(gate.sink(Harness::Codex, SinkMode::Standard), Arc::new(InstallsPort(installs.clone()))));
    let inner = make_codex(config.clone(), harnesses.clone(), installed, store);
    checks::follow_promotions(&installs, &inner);
    let roots = config.workflow_roots.clone();
    let adapters: Vec<Arc<dyn HarnessAdapter>> = vec![
        Arc::new(CodexAdapter(inner.clone())) as Arc<dyn HarnessAdapter>,
        Arc::new(NativeAdapter::new(Harness::Antigravity, harnesses.clone(), roots.clone())),
        Arc::new(NativeAdapter::new(Harness::ClaudeCode, harnesses.clone(), roots)),
    ];
    let engine = Engine::assemble(config, gate, adapters, Arc::new(InstallsPort(installs.clone())), &projects, tools)?;
    #[cfg(test)]
    let engine = engine.with_reach(Arc::new(Arc::new(Assembly { codex: inner.clone(), installs })));
    Ok((engine, inner))
}

/// The engine checks harnesses and starts Codex in tasks of its own.
fn in_runtime() -> Result<()> {
    match tokio::runtime::Handle::try_current() {
        Ok(_) => Ok(()),
        Err(_) => Err(EngineError::Invalid { message: "The engine must be made within a Tokio runtime.".into() }),
    }
}

#[cfg(test)]
mod embedded_reexport_tests {
    use crate::embedded::{EmbeddedEngine, EmbeddedLimits};

    #[test]
    fn embedded_types_are_reexported() {
        let limits = EmbeddedLimits { pending_calls: 1, calls_per_turn: 1, argument_bytes: 1024, result_bytes: 1024, event_bytes: 256 * 1024 };
        assert!(EmbeddedEngine::max_bytes(&limits) > 0);
    }
}
