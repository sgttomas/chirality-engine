//! The line channel to one Codex app-server process: start, stop, and the
//! signal that it has ended.
//!
//! A [`Connector`] makes a [`Connection`] each time the engine (re)starts
//! Codex. The production connector runs `codex app-server`; tests use a replay
//! connector that plays a recorded transcript through the same interface.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chirality_engine_anchor::{Pipe, SpawnSpec};
use tokio::sync::mpsc;

use crate::api::Harness;
use crate::frames::{self, Frames, Supplier};
use crate::installed::{Launchable, Launcher};

/// One live connection: lines out, lines in. `incoming` ends when Codex ends.
pub struct Connection {
    pub outgoing: mpsc::UnboundedSender<String>,
    pub incoming: mpsc::UnboundedReceiver<String>,
    pub stopper: Box<dyn Stopper>,
    /// Set by the transport the moment its source ends, while lines it read
    /// before may still wait in `incoming`.
    pub ended: Ended,
}

/// That a connection's source has ended: nothing it delivers is to be acted on after.
#[derive(Clone, Debug, Default)]
pub struct Ended(Arc<std::sync::atomic::AtomicBool>);

impl Ended {
    pub fn mark(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn is_set(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Gives a new subagent its parent's tools, the engine's and the application's
/// (Codex 0.171.0 gives a new subagent all of its parent's or none, and all
/// only with this feature, which is off unless a Codex home turns it on). The
/// engine refuses its own tools to a subagent.
pub const SUBAGENT_TOOLS: &str = "features.multi_agent_v2_dynamic_tools=true";

/// Subagents run at most eight threads at once to a session, the parent's included, and are
/// told not to start their own. Codex 0.171.0's multi-agent v2 has no depth limit
/// (`agent_max_depth` is multi-agent v1's): a subagent has the tools to start subagents
/// whenever its model declares v2, as every current model does. The text is the subagent's
/// usage hint, in place of the model's own.
pub(crate) const SUBAGENT_LIMITS: [&str; 3] = [
    "features.multi_agent_v2.enabled=true",
    "features.multi_agent_v2.max_concurrent_threads_per_session=8",
    "features.multi_agent_v2.subagent_usage_hint_text=\"You are a subagent: do the task you were given and report your result to your parent. Do not start subagents of your own.\"",
];

/// [`SUBAGENT_LIMITS`], then the application's `-c` settings (a later one wins, so the
/// application can set its own), then [`SUBAGENT_TOOLS`].
pub fn settings(config: &crate::api::EngineConfig) -> Vec<String> {
    let mut settings: Vec<String> = SUBAGENT_LIMITS.iter().map(|s| s.to_string()).collect();
    settings.extend(config.harnesses.get(Harness::Codex).settings.iter().cloned());
    settings.push(SUBAGENT_TOOLS.into());
    settings
}

/// Ends a connection's process.
pub trait Stopper: Send + Sync {
    /// Asks the process to end, and ends it if it does not.
    fn stop(&self);
    /// Ends the process at once, as if it had died.
    fn kill(&self);
    /// Resolves once the process has ended and been reaped (at once without a process).
    fn reaped(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async {})
    }
}

pub type ConnectFuture = std::pin::Pin<Box<dyn Future<Output = Result<Connection, String>> + Send>>;
pub type PrepareFuture = std::pin::Pin<Box<dyn Future<Output = Result<Option<Launchable>, String>> + Send>>;

/// Makes a fresh connection to Codex.
pub trait Connector: Send + Sync {
    /// The executable the next connection launches, resolved, checked and
    /// leased now (`None` when the connector launches no executable), so a
    /// move to another version stops nothing until its replacement is ready.
    fn prepare(&self) -> PrepareFuture {
        Box::pin(async { Ok(None) })
    }
    /// A connection, launching `prepared` when given rather than resolving again.
    fn connect(&self, prepared: Option<Launchable>) -> ConnectFuture;
}

/// How the engine launches `codex app-server`; the executable is resolved at each launch, or prepared before it.
#[derive(Clone, Debug)]
pub struct Launch {
    pub home: Option<PathBuf>,
    /// `-c key=value` settings, in order.
    pub settings: Vec<String>,
    /// Replaces the inherited environment when set (tests run with a closed one).
    pub env: Option<Vec<(String, String)>>,
    pub cwd: Option<PathBuf>,
}

/// The settings every engine session needs from Codex.
pub(crate) const SESSION_SETTINGS: &[&str] = &["features.default_mode_request_user_input=true"];

impl Launch {
    pub fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        for setting in SESSION_SETTINGS.iter().map(|s| s.to_string()).chain(self.settings.iter().cloned()) {
            args.push("-c".into());
            args.push(setting);
        }
        args.push("app-server".into());
        args
    }

    /// `PATH` with the package's `codex-path` folder (which holds `rg`) first.
    fn path_var(bin: &Path, inherited: Option<&str>) -> Option<String> {
        let tools = package_tools(bin)?;
        let rest = inherited.unwrap_or("/usr/bin:/bin:/usr/sbin:/sbin");
        Some(format!("{}:{rest}", tools.display()))
    }
}

/// `<package>/codex-path` for a binary at `<package>/bin/codex`, if present:
/// the folder put first on Codex's `PATH` (it holds `rg`).
fn package_tools(bin: &Path) -> Option<PathBuf> {
    let package = bin.canonicalize().ok()?.parent()?.parent()?.to_path_buf();
    let tools = package.join("codex-path");
    tools.is_dir().then_some(tools)
}

pub struct ProcessConnector {
    pub launch: Launch,
    pub installs: Arc<dyn Launcher>,
}

impl Connector for ProcessConnector {
    fn prepare(&self) -> PrepareFuture {
        let installs = self.installs.clone();
        Box::pin(async move { installs.launch(Harness::Codex).await.map(Some) })
    }

    fn connect(&self, prepared: Option<Launchable>) -> ConnectFuture {
        let (launch, installs) = (self.launch.clone(), self.installs.clone());
        Box::pin(async move {
            // Resolved and validated again at each start, unless prepared: the version active
            // now, its lease taken, opened with its digest; that same anchor and lease are launched.
            let exe = match prepared {
                Some(exe) => exe,
                None => installs.launch(Harness::Codex).await?,
            };
            spawn(&launch, exe)
        })
    }
}

pub fn spawn(launch: &Launch, exe: Launchable) -> Result<Connection, String> {
    let args: Vec<OsString> = launch.args().into_iter().map(OsString::from).collect();
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let mut env: Vec<(OsString, Option<OsString>)> = Vec::new();
    let inherited = match &launch.env {
        Some(vars) => {
            env.extend(vars.iter().map(|(k, v)| (OsString::from(k), Some(OsString::from(v)))));
            vars.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.clone())
        }
        None => std::env::var("PATH").ok(),
    };
    if let Some(path) = Launch::path_var(&exe.path, inherited.as_deref()) {
        env.push(("PATH".into(), Some(path.into())));
    }
    if let Some(home) = &launch.home {
        env.push(("CODEX_HOME".into(), Some(home.clone().into_os_string())));
    }
    let env: Vec<(&OsStr, Option<&OsStr>)> = env.iter().map(|(k, v)| (k.as_os_str(), v.as_deref())).collect();
    let spec = SpawnSpec {
        args: &args,
        env: &env,
        env_clear: launch.env.is_some(),
        current_dir: launch.cwd.as_deref(),
        stdin: Pipe::Piped,
        stdout: Pipe::Piped,
        stderr: Pipe::Piped,
        lease: exe.lease.as_ref(),
        wrapper: None,
    };
    let child = exe.anchor.spawn(&spec).map_err(|e| format!("cannot start {}: {e}", exe.path.display()))?;
    Ok(Connection::over(frames::piped(child, exe.lease, usize::MAX)))
}

impl Connection {
    /// A connection over Codex's frames. Its input closes when `outgoing` is
    /// dropped, which ends Codex; its end is marked the moment its frames
    /// end, before the lines already read are handled.
    pub fn over(frames: Frames) -> Connection {
        let Frames { mut source, sink, supplier } = frames;
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (in_tx, in_rx) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(line) = out_rx.recv().await {
                if sink.send(line.as_bytes()).await.is_err() {
                    break;
                }
            }
            sink.close().await;
        });
        let ended = Ended::default();
        tokio::spawn({
            let ended = ended.clone();
            async move {
                while let Ok(frame) = source.next().await {
                    let Ok(line) = String::from_utf8(frame) else { break };
                    if in_tx.send(line).is_err() {
                        break;
                    }
                }
                ended.mark();
                drop(in_tx);
            }
        });
        Connection { outgoing: out_tx, incoming: in_rx, stopper: Box::new(ProcessStopper { supplier }), ended }
    }
}

/// Codex's process, through its supervisor.
struct ProcessStopper {
    supplier: Supplier,
}

impl Stopper for ProcessStopper {
    fn stop(&self) {
        let supplier = self.supplier.clone();
        tokio::spawn(async move { supplier.end(std::future::ready(())).await });
    }
    fn kill(&self) {
        self.supplier.stop();
    }
    fn reaped(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        self.supplier.reaped()
    }
}
