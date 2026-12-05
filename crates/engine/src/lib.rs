//! Chirality engine: a built-in agent for applications, over the Codex app-server.
//!
//! An application creates one [`Engine`], reads [`Engine::snapshot`], follows
//! [`Engine::subscribe`] and acts through the methods below. See `docs/PRD.md`.

pub mod api;
pub use chirality_engine_embedded as embedded;

mod account;
mod assignment;
mod calls;
mod codex_work;
mod events;
mod frames;
mod harness;
pub mod mcp;
mod hooks;
mod mapping;
mod marker;
mod once;
mod projects;
mod protocol;
mod restart;
mod rpc;
mod session;
mod store;
mod threads;
mod tools;
mod transport;
mod turns;
mod workflows;

#[cfg(test)]
mod testkit;

pub use api::*;

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::broadcast;

use harness::install::Installs;
use session::Inner;
use transport::{Launch, ProcessConnector};

/// The running engine. Cheap to clone; every clone is the same engine.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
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
        let hooks: Arc<dyn hooks::EngineHooks> = Arc::new(assignment::Assignments::default());
        if let Some(tools) = &config.tools {
            tools::validate(tools, hooks.namespace())?;
        }
        let installs = Arc::new(Installs::new(&config.harnesses, Arc::new(store::Store::new())));
        let launch = Launch { home: config.codex_home.clone(), settings: transport::settings(&config), env: None, cwd: None };
        let connector = Arc::new(ProcessConnector { launch, installs: installs.clone() });
        let engine = Engine { inner: Inner::new(config, options, installs, connector, None, hooks)? };
        engine.inner.check_harnesses(None);
        Ok(engine)
    }

    /// Starts Codex and reads the account, models and threads, once: every
    /// caller waits for the same start, and has its result.
    pub async fn connect(&self) -> Result<()> {
        self.inner.connect().await
    }

    #[cfg(test)]
    pub(crate) async fn start_with(config: EngineConfig, connector: Arc<dyn transport::Connector>, tap: Option<rpc::Tap>) -> Result<Engine> {
        Self::made_with(config, connector, tap)?.connected().await
    }

    /// An engine over the given Codex connection, its Codex installation taken as ready at the pin.
    #[cfg(test)]
    pub(crate) fn made_with(config: EngineConfig, connector: Arc<dyn transport::Connector>, tap: Option<rpc::Tap>) -> Result<Engine> {
        in_runtime()?;
        let hooks: Arc<dyn hooks::EngineHooks> = Arc::new(assignment::Assignments::default());
        let installs = Arc::new(Installs::new(&config.harnesses, Arc::new(store::Store::new())));
        let codex = InstallState::Ready { version: harness::install::CODEX_MINIMUM.into(), path: "codex".into(), update_available: None, rollback_version: None };
        let engine = Engine { inner: Inner::new(config, NativeHarnessOptions::default(), installs, connector, tap, hooks)? };
        engine.inner.check_harnesses(Some(codex));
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
    pub(crate) fn inner(&self) -> &Arc<Inner> {
        &self.inner
    }

    // Harnesses

    /// Reads each managed harness's `active.json` again, then its release
    /// channel: `update_available` is set where a newer version is offered. A
    /// channel that cannot be read changes nothing. `Invalid` with update checks off.
    pub async fn check_harness_updates(&self) -> Result<()> {
        self.inner.installs.check_updates().await
    }

    /// Installs a managed harness from its official channel; returns once
    /// accepted, its progress and result arriving as `Event::Harness`.
    pub async fn install_harness(&self, harness: Harness) -> Result<()> {
        self.inner.installs.install(harness, false).await
    }

    /// Updates a managed harness to its channel's newest version, as [`Engine::install_harness`].
    pub async fn update_harness(&self, harness: Harness) -> Result<()> {
        self.inner.installs.install(harness, true).await
    }

    /// Cancels an install or update in flight; the installation is as it was.
    pub async fn cancel_harness_install(&self, harness: Harness) -> Result<()> {
        self.inner.installs.cancel(harness).await
    }

    /// Makes the previous version active again, checked and probed first.
    pub async fn rollback_harness(&self, harness: Harness) -> Result<()> {
        self.inner.installs.rollback(harness).await
    }

    /// Codex: restarts it on the active version when no Codex work runs
    /// (`Invalid`, stopping nothing, while some does). Antigravity and Claude
    /// Code: nothing (a new session runs the active version).
    pub async fn apply_harness_update(&self, harness: Harness) -> Result<()> {
        match harness {
            Harness::Codex => self.inner.apply_codex().await,
            _ => Ok(()),
        }
    }

    /// Ends Codex (one still starting too) and every turn in it, once; every
    /// caller returns when that is done.
    pub async fn shutdown(&self) {
        self.inner.shutdown().await
    }

    pub fn snapshot(&self) -> Snapshot {
        self.inner.store.snapshot()
    }

    /// Every change from now on, in order and numbered ([`Numbered`]); a
    /// receiver that lags has missed some and reads the snapshot again.
    pub fn subscribe(&self) -> broadcast::Receiver<Numbered> {
        self.inner.store.subscribe()
    }

    /// A call addressed to Codex starts it first (or waits for its start);
    /// with Codex not installed, too old or unusable, it fails at once.
    async fn codex_ready(&self) -> Result<()> {
        self.connect().await
    }

    // Account

    /// Starts a ChatGPT sign-in; the account becomes `SigningIn { url }`.
    pub async fn sign_in(&self) -> Result<()> {
        self.codex_ready().await?;
        self.inner.sign_in().await
    }

    pub async fn cancel_sign_in(&self) -> Result<()> {
        self.codex_ready().await?;
        self.inner.cancel_sign_in().await
    }

    pub async fn sign_out(&self) -> Result<()> {
        self.codex_ready().await?;
        self.inner.sign_out().await
    }

    // Projects

    pub async fn add_project(&self, path: PathBuf) -> Result<Project> {
        self.inner.add_project(path).await
    }

    pub async fn remove_project(&self, project: &ProjectId) -> Result<()> {
        self.inner.remove_project(project).await
    }

    // Workflows

    /// The workflows available in a project: the configured roots and its own.
    pub async fn workflows(&self, project: &ProjectId) -> Result<Vec<Workflow>> {
        self.inner.workflows(project)
    }

    /// A workflow's instructions, its `WORKFLOW.md`, for the person to read, with its name, summary
    /// and source from the same read; only one of the project's workflows (the configured roots and
    /// its own) is read.
    pub async fn read_workflow(&self, project: &ProjectId, workflow: &WorkflowId) -> Result<WorkflowDocument> {
        self.inner.read_workflow(project, workflow)
    }

    // Threads

    pub async fn read_thread(&self, thread: &ThreadId) -> Result<ThreadView> {
        if harness::is_native(thread) { return self.inner.harnesses.read(thread).await; }
        self.codex_ready().await?;
        self.inner.read_thread(thread).await
    }

    /// The model and settings the runtime offers for this project draft or existing thread.
    /// Passing a selection applies it and returns the resulting (possibly different) choices.
    pub async fn harness_options(&self, project: &ProjectId, harness: Harness, thread: Option<&ThreadId>, settings: Option<HarnessSettings>) -> Result<Vec<HarnessOption>> {
        self.inner.harnesses.options(project, harness, thread, settings).await
    }

    /// Starts a thread with a session-oriented harness, taking the project's prepared session if present.
    pub async fn start_harness_thread(&self, project: &ProjectId, harness: Harness, message: Message, settings: HarnessSettings) -> Result<ThreadId> {
        self.native_send(project.clone(), harness, None, message, settings).await
    }

    /// Sends through the harness that owns the thread.
    pub async fn send_harness(&self, thread: &ThreadId, message: Message, settings: HarnessSettings) -> Result<()> {
        let summary = self.inner.store.native_summary(thread).ok_or_else(|| EngineError::NotFound { what: format!("harness thread {}", thread.0) })?;
        self.native_send(summary.project, summary.harness.expect("native thread"), Some(thread.clone()), message, settings).await.map(|_| ())
    }

    async fn native_send(&self, project: ProjectId, harness: Harness, thread: Option<ThreadId>, message: Message, settings: HarnessSettings) -> Result<ThreadId> {
        let inner = self.inner.clone();
        let task = tokio::spawn(async move {
            let input = harness::prompt(&inner, &project, &message)?;
            inner.harnesses.send(project, harness, thread, message, settings, input).await
        });
        task.await.map_err(|e| EngineError::Invalid { message: e.to_string() })?
    }

    /// Starts a thread in a project and sends its first message.
    pub async fn start_thread(&self, project: &ProjectId, message: Message, settings: TurnSettings) -> Result<ThreadId> {
        self.codex_ready().await?;
        self.inner.start_thread(project, message, settings).await
    }

    /// Sends a message; starts a turn, or steers the running one. A subagent
    /// takes none: Codex takes its messages only from its parent's agent.
    pub async fn send(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
        harness::require_codex(thread)?;
        self.codex_ready().await?;
        self.inner.send(thread, message, settings).await
    }

    /// Stops the thread's running turn; a subagent's too (its parent's agent is not told).
    pub async fn interrupt(&self, thread: &ThreadId) -> Result<()> {
        if harness::is_native(thread) { return self.inner.harnesses.interrupt(thread).await; }
        self.codex_ready().await?;
        self.inner.interrupt(thread).await
    }

    /// A new thread holding this one's history up to and including `through`.
    pub async fn fork(&self, thread: &ThreadId, through: &TurnId) -> Result<ThreadId> {
        harness::require_codex(thread)?;
        self.codex_ready().await?;
        self.inner.fork(thread, through).await
    }

    /// Removes the turns from `from` onward from the conversation. Codex does
    /// not undo their file changes.
    pub async fn revert(&self, thread: &ThreadId, from: &TurnId) -> Result<()> {
        harness::require_codex(thread)?;
        self.codex_ready().await?;
        self.inner.revert(thread, from).await
    }

    pub async fn rename(&self, thread: &ThreadId, title: String) -> Result<()> {
        harness::require_codex(thread)?;
        self.codex_ready().await?;
        self.inner.rename(thread, title).await
    }

    /// Archives the thread; Codex archives its subagents with it.
    pub async fn archive(&self, thread: &ThreadId) -> Result<()> {
        harness::require_codex(thread)?;
        self.codex_ready().await?;
        self.inner.archive(thread).await
    }

    /// The person has looked at the thread.
    pub fn mark_read(&self, thread: &ThreadId) {
        if harness::is_native(thread) {
            self.inner.store.change_native(thread, |t| t.unread = false);
            return;
        }
        self.inner.mark_read(thread)
    }

    // The person's part

    pub async fn answer(&self, request: &RequestId, answer: Answer) -> Result<()> {
        if request.0.starts_with("harness-request-") { return self.inner.harnesses.answer(request, answer); }
        self.codex_ready().await?;
        self.inner.answer(request, answer).await
    }

    /// A text file inside the project folder, for a preview; a path outside it is refused.
    pub async fn read_file(&self, project: &ProjectId, path: PathBuf) -> Result<String> {
        self.inner.read_file(project, path)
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
