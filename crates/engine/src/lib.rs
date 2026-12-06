//! Chirality engine: a built-in agent for applications, over the Codex app-server.
//!
//! An application creates one [`Engine`], reads [`Engine::snapshot`], follows
//! [`Engine::subscribe`] and acts through the methods below. See `docs/PRD.md`.

pub mod api;
pub use chirality_engine_embedded as embedded;

mod account;
mod assembly;
mod assignment;
mod calls;
mod codex_port;
mod codex_store;
mod codex_work;
mod engine;
mod events;
mod frames;
mod harness;
pub mod mcp;
mod hooks;
mod mapping;
mod marker;
mod once;
mod ports;
mod projects;
mod protocol;
mod restart;
mod rpc;
mod session;
mod sink;
mod store;
mod threads;
mod tools;
mod transport;
mod turns;
mod workflows;

#[cfg(test)]
mod testkit;

pub use api::*;

use std::sync::Arc;

use assembly::Assembly;
use codex_port::CodexAdapter;
use engine::Core;
use codex_store::CodexStore;
use harness::Harnesses;
use harness::install::Installs;
use harness::native_store::NativeStore;
use harness::port::NativeAdapter;
use ports::HarnessAdapter;
use session::Inner;
use sink::{Gate, SinkMode};
use store::Store;
use transport::{Connector, Launch, ProcessConnector};

/// The running engine. Cheap to clone; every clone is the same engine.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Assembly>,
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

impl Engine {
    /// Starts Codex and reads the account, models, projects and threads:
    /// [`Engine::new`], then [`Engine::connect`].
    pub async fn start(config: EngineConfig) -> Result<Engine> {
        Engine::new(config)?.connected().await
    }

    /// Connects, and hands the engine over once it has; an engine never handed
    /// over (its start failed, or the caller gave up on it) is shut down.
    async fn connected(self) -> Result<Engine> {
        let mut unowned = Unowned(Some(self.clone()));
        self.connect().await?;
        unowned.0 = None;
        Ok(self)
    }

    /// The engine with its projects. It must be made within a Tokio runtime
    /// (`Invalid` otherwise), where it checks each harness's installation in
    /// the background: the snapshot shows `Checking` until each check ends,
    /// and a call for a harness waits for that harness's check only. Codex is
    /// never waited for: when it is installed and projects exist, it starts in
    /// the background; with no project yet, it starts when one is added, the
    /// person signs in, or a Codex thread is started.
    pub fn new(config: EngineConfig) -> Result<Engine> {
        Self::new_with_native_options(config, NativeHarnessOptions::default())
    }

    /// [`Engine::new`], with host-selected launch settings for its native harnesses.
    pub fn new_with_native_options(config: EngineConfig, options: NativeHarnessOptions) -> Result<Engine> {
        in_runtime()?;
        let gate = Gate::new(Arc::new(Store::new()));
        let installs = Arc::new(Installs::new(&config.harnesses, gate.clone()));
        let launch = Launch { home: config.codex_home.clone(), settings: transport::settings(&config), env: None, cwd: None };
        let connector = Arc::new(ProcessConnector { launch, installs: installs.clone() });
        let engine = Self::assemble(config, options, gate, installs, connector, None)?;
        engine.inner.codex.check_harnesses(None);
        Ok(engine)
    }

    /// The core, each harness's adapter beneath it, and the one wiring of thread
    /// assignment into the Codex adapter.
    fn assemble(config: EngineConfig, options: NativeHarnessOptions, gate: Arc<Gate>, installs: Arc<Installs>, connector: Arc<dyn Connector>, tap: Option<rpc::Tap>) -> Result<Engine> {
        let hooks: Arc<dyn hooks::EngineHooks> = Arc::new(assignment::Assignments::default());
        if let Some(tools) = &config.tools {
            tools::validate(tools, hooks.namespace())?;
        }
        let projects = projects::load(&config.state_dir)?;
        let store = gate.store().clone();
        let native = Arc::new(NativeStore::new([Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec()));
        let harnesses = Arc::new(Harnesses::new(installs.clone(), options, config.tools.clone().map(Arc::new), native, &config.state_dir)?);
        let codex = Arc::new(CodexStore::new(gate.sink(Harness::Codex, SinkMode::Standard), Arc::new(installs.clone())));
        let inner = Inner::new(config.clone(), harnesses.clone(), installs.clone(), codex, connector, tap, hooks);
        let roots = config.workflow_roots.clone();
        let adapters: Vec<Arc<dyn HarnessAdapter>> = vec![
            Arc::new(CodexAdapter(inner.clone())) as Arc<dyn HarnessAdapter>,
            Arc::new(NativeAdapter::new(Harness::Antigravity, harnesses.clone(), roots.clone())),
            Arc::new(NativeAdapter::new(Harness::ClaudeCode, harnesses.clone(), roots)),
        ];
        for adapter in adapters.iter() {
            store.declare(adapter.harness(), adapter.capabilities());
        }
        store.set_projects(projects.clone());
        for adapter in adapters.iter() {
            adapter.projects_changed(&projects);
        }
        for project in &projects {
            harnesses.list(&project.id);
        }
        let core = Core { store, gate, adapters, installs: Arc::new(installs.clone()), config: Arc::new(config), projects: Default::default() };
        Ok(Engine { inner: Arc::new(Assembly { core, codex: inner }) })
    }

    /// Starts Codex and reads the account, models and threads, once: every
    /// caller waits for the same start, and has its result.
    pub async fn connect(&self) -> Result<()> {
        self.adapter(Harness::Codex).start().await
    }

    #[cfg(test)]
    pub(crate) async fn start_with(config: EngineConfig, connector: Arc<dyn transport::Connector>, tap: Option<rpc::Tap>) -> Result<Engine> {
        Self::made_with(config, connector, tap)?.connected().await
    }

    /// An engine over the given Codex connection, its Codex installation taken as ready at the pin.
    #[cfg(test)]
    pub(crate) fn made_with(config: EngineConfig, connector: Arc<dyn transport::Connector>, tap: Option<rpc::Tap>) -> Result<Engine> {
        in_runtime()?;
        let gate = Gate::new(Arc::new(Store::new()));
        let installs = Arc::new(Installs::new(&config.harnesses, gate.clone()));
        let codex = InstallState::Ready { version: harness::install::CODEX_MINIMUM.into(), path: "codex".into(), update_available: None, rollback_version: None };
        let engine = Self::assemble(config, NativeHarnessOptions::default(), gate, installs, connector, tap)?;
        engine.inner.codex.check_harnesses(Some(codex));
        Ok(engine)
    }

    /// Waits for every harness's first check.
    #[cfg(test)]
    #[cfg_attr(not(unix), allow(dead_code, reason = "only the Unix tests call it"))]
    pub(crate) async fn checked(&self) {
        for harness in Harness::ALL {
            self.inner.installs.checked(harness).await;
        }
    }

    #[cfg(test)]
    pub(crate) fn inner(&self) -> &Arc<Assembly> {
        &self.inner
    }

    /// The core's side of every adapter's sink.
    #[cfg(test)]
    pub(crate) fn gate(&self) -> &Arc<Gate> {
        &self.inner.core.gate
    }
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

#[cfg(test)]
mod layering_tests {
    use std::path::{Path, PathBuf};

    fn strip_comments(source: &str) -> String {
        let mut out = String::with_capacity(source.len());
        let bytes = source.as_bytes();
        let mut i = 0;
        let mut block_depth = 0usize;
        let mut in_string = false;
        while i < bytes.len() {
            if block_depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    block_depth += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    block_depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            } else if in_string {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    out.push(bytes[i] as char);
                    out.push(bytes[i + 1] as char);
                    i += 2;
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    if ch == '"' {
                        in_string = false;
                    }
                    out.push(ch);
                    i += ch.len_utf8();
                }
            } else if bytes[i] == b'"' {
                in_string = true;
                out.push('"');
                i += 1;
            } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth = 1;
                i += 2;
            } else {
                let ch = source[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }

    fn collect_core_rs(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read src dir") {
            let path = entry.expect("dir entry").path();
            let name = path.file_name().and_then(|n| n.to_str());
            if path.is_dir() {
                if dir == root && matches!(name, Some("assignment" | "testkit")) {
                    continue;
                }
                collect_core_rs(&path, root, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                if dir == root && name == Some("lib.rs") {
                    continue;
                }
                out.push(path);
            }
        }
    }

    #[test]
    fn core_modules_do_not_reference_assignment() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_core_rs(&src, &src, &mut files);
        for path in &files {
            let content = std::fs::read_to_string(path).expect("read core file");
            let code = strip_comments(&content);
            assert!(!code.contains("crate::assignment"), "{} must not reference crate::assignment", path.display());
            assert!(!code.contains("assignment::"), "{} must not reference assignment::", path.display());
        }
        assert!(files.len() >= 16, "expected to check all core modules, checked {}", files.len());
    }
}
