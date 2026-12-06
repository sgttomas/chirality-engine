//! Chirality engine for desktop applications: the harness-agnostic core
//! (crate `chirality-engine-core`), each harness's adapter beneath it and the
//! managed installs, wired together. An application makes one [`Engine`] with
//! [`new`] or [`start`], reads [`Engine::snapshot`], follows
//! [`Engine::subscribe`] and acts through its methods. See `docs/PRD.md`.

pub use chirality_engine_adapters::mcp;
pub use chirality_engine_core::*;
pub use chirality_engine_embedded as embedded;

#[cfg(test)]
mod assembly;
#[cfg(test)]
mod assembly_tests;
mod checks;
mod installs;

#[cfg(test)]
mod codex_port_tests;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tools_tests;
#[cfg(test)]
mod transport_tests;

use std::sync::Arc;

use chirality_engine_adapters::assignment::Assignments;
use chirality_engine_adapters::codex::{self, CodexAdapter, CodexStore, Inner, Launch, ProcessConnector};
use chirality_engine_adapters::harness::{Harnesses, NativeAdapter, NativeStore};
use chirality_engine_adapters::hooks::EngineHooks;
use chirality_engine_adapters::installed::Installed;
use installs::install::Installs;
use installs::installs_port::Managed;

#[cfg(test)]
use assembly::{Assembly, Reach};
#[cfg(test)]
use installs as harness;
#[cfg(test)]
use chirality_engine_adapters::codex::{marker, protocol, rpc, session, tools, transport};
#[cfg(test)]
use chirality_engine_adapters::{assignment, frames};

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

/// Starts Codex and reads the account, models, projects and threads:
/// [`new`], then [`Engine::connect`].
pub async fn start(config: EngineConfig, options: NativeHarnessOptions) -> Result<Engine> {
    connected(new(config, options)?).await
}

/// Connects, and hands the engine over once it has; an engine never handed
/// over (its start failed, or the caller gave up on it) is shut down.
async fn connected(engine: Engine) -> Result<Engine> {
    let mut unowned = Unowned(Some(engine.clone()));
    engine.connect().await?;
    unowned.0 = None;
    Ok(engine)
}

/// The engine with its projects, its native harnesses launched with
/// `options`. It must be made within a Tokio runtime (`Invalid` otherwise),
/// where it checks each harness's installation in the background: the
/// snapshot shows `Checking` until each check ends, and a call for a harness
/// waits for that harness's check only. Codex is never waited for: when it is
/// installed and projects exist, it starts in the background; with no project
/// yet, it starts when one is added, the person signs in, or a Codex thread is
/// started.
pub fn new(config: EngineConfig, options: NativeHarnessOptions) -> Result<Engine> {
    in_runtime()?;
    let gate = Gate::empty();
    let installs = Arc::new(Installs::new(&config.harnesses, gate.clone()));
    let launch = Launch { home: config.codex_home.clone(), settings: codex::settings(&config), env: None, cwd: None };
    let connector = ProcessConnector { launch, installs: installs.clone() };
    let make_codex = move |config, harnesses, installed, store, hooks| Inner::new(config, harnesses, installed, store, Arc::new(connector), hooks);
    let (engine, codex) = assemble(config, options, gate, installs.clone(), make_codex)?;
    checks::check_harnesses(&installs, &codex, None);
    Ok(engine)
}

/// The core, each harness's adapter beneath it, and the one wiring of thread
/// assignment into the Codex adapter.
fn assemble(config: EngineConfig, options: NativeHarnessOptions, gate: Arc<Gate>, installs: Arc<Installs>, make_codex: impl FnOnce(EngineConfig, Arc<Harnesses>, Arc<dyn Installed>, Arc<CodexStore>, Arc<dyn EngineHooks>) -> Arc<Inner>) -> Result<(Engine, Arc<Inner>)> {
    let hooks: Arc<dyn EngineHooks> = Arc::new(Assignments::default());
    if let Some(tools) = &config.tools {
        codex::validate(tools, hooks.namespace())?;
    }
    let projects = projects::load(&config.state_dir)?;
    let installed: Arc<dyn Installed> = Arc::new(Managed(installs.clone()));
    let native = Arc::new(NativeStore::new([Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec()));
    let harnesses = Arc::new(Harnesses::new(installed.clone(), installs.clone(), options, config.tools.clone().map(Arc::new), native, &config.state_dir)?);
    let store = Arc::new(CodexStore::new(gate.sink(Harness::Codex, SinkMode::Standard), Arc::new(Managed(installs.clone()))));
    let inner = make_codex(config.clone(), harnesses.clone(), installed, store, hooks);
    checks::follow_promotions(&installs, &inner);
    let roots = config.workflow_roots.clone();
    let adapters: Vec<Arc<dyn HarnessAdapter>> = vec![
        Arc::new(CodexAdapter(inner.clone())) as Arc<dyn HarnessAdapter>,
        Arc::new(NativeAdapter::new(Harness::Antigravity, harnesses.clone(), roots.clone())),
        Arc::new(NativeAdapter::new(Harness::ClaudeCode, harnesses.clone(), roots)),
    ];
    let engine = Engine::assemble(config, gate, adapters, Arc::new(Managed(installs.clone())), &projects);
    for project in &projects {
        harnesses.list(&project.id);
    }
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
