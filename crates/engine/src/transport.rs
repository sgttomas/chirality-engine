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
use crate::harness::install::{Installs, Launchable, package_tools};

/// One live connection: lines out, lines in. `incoming` ends when Codex ends.
pub(crate) struct Connection {
    pub outgoing: mpsc::UnboundedSender<String>,
    pub incoming: mpsc::UnboundedReceiver<String>,
    pub stopper: Box<dyn Stopper>,
    /// Set by the transport the moment its source ends, while lines it read
    /// before may still wait in `incoming`.
    pub ended: Ended,
}

/// That a connection's source has ended: nothing it delivers is to be acted on after.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ended(Arc<std::sync::atomic::AtomicBool>);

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
pub(crate) const SUBAGENT_TOOLS: &str = "features.multi_agent_v2_dynamic_tools=true";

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
pub(crate) fn settings(config: &crate::api::EngineConfig) -> Vec<String> {
    let mut settings: Vec<String> = SUBAGENT_LIMITS.iter().map(|s| s.to_string()).collect();
    settings.extend(config.codex_settings.iter().cloned());
    settings.push(SUBAGENT_TOOLS.into());
    settings
}

/// Ends a connection's process.
pub(crate) trait Stopper: Send + Sync {
    /// Asks the process to end, and ends it if it does not.
    fn stop(&self);
    /// Ends the process at once, as if it had died.
    fn kill(&self);
    /// Resolves once the process has ended and been reaped (at once without a process).
    fn reaped(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async {})
    }
}

pub(crate) type ConnectFuture = std::pin::Pin<Box<dyn Future<Output = Result<Connection, String>> + Send>>;
pub(crate) type PrepareFuture = std::pin::Pin<Box<dyn Future<Output = Result<Option<Launchable>, String>> + Send>>;

/// Makes a fresh connection to Codex.
pub(crate) trait Connector: Send + Sync {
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
pub(crate) struct Launch {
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

pub(crate) struct ProcessConnector {
    pub launch: Launch,
    pub installs: Arc<Installs>,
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

fn spawn(launch: &Launch, exe: Launchable) -> Result<Connection, String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::testkit::script_exe::script_exe;
    #[cfg(unix)]
    use std::time::Duration;
    #[cfg(unix)]
    use std::process::Stdio;

    #[cfg(unix)]
    fn launch() -> Launch {
        Launch { home: None, settings: Vec::new(), env: Some(vec![("PATH".into(), "/usr/bin:/bin".into())]), cwd: None }
    }

    #[cfg(unix)]
    fn anchored(path: &Path) -> Launchable {
        Launchable { anchor: chirality_engine_anchor::Anchor::open(path, None).unwrap(), path: path.into(), lease: None, entry: None }
    }

    /// The subagent limits come before the application's settings, so a setting of its own
    /// wins; the subagent tools come last.
    #[test]
    fn the_application_can_set_its_own_subagent_limits() {
        let config = crate::api::EngineConfig {
            harnesses: Default::default(),
            codex_home: None,
            state_dir: "state".into(),
            workflow_roots: Vec::new(),
            codex_settings: vec!["features.multi_agent_v2.max_concurrent_threads_per_session=4".into()],
            tools: None,
        };
        let settings = settings(&config);
        let at = |s: &str| settings.iter().position(|x| x == s).unwrap();
        assert!(at("features.multi_agent_v2.max_concurrent_threads_per_session=8") < at("features.multi_agent_v2.max_concurrent_threads_per_session=4"));
        assert_eq!(settings.last().map(String::as_str), Some(SUBAGENT_TOOLS));
        assert!(settings.contains(&"features.multi_agent_v2.enabled=true".to_string()));
    }

    /// A process that writes many lines and ends: the end is marked while the
    /// lines are still waiting to be read, so nothing read after can be acted on.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_end_is_marked_before_the_lines_still_buffered_are_read() {
        let dir = std::env::temp_dir().join(format!("chirality-transport-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = script_exe(&dir.join("lines"), "i=0\nwhile [ $i -lt 512 ]; do echo \"{\\\"n\\\":$i}\"; i=$((i+1)); done");
        // Its stopper is kept, as a session keeps it: dropping it would stop the process.
        let Connection { mut incoming, ended, stopper: _stopper, .. } = spawn(&launch(), anchored(&script)).unwrap();
        for _ in 0..500 {
            if ended.is_set() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(ended.is_set(), "the end is marked");
        let mut lines = 0;
        while incoming.recv().await.is_some() {
            lines += 1;
        }
        assert_eq!(lines, 512, "every line written is still there to read after the end is marked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A process that takes a moment to end after it is asked to: reaped is
    /// only once it has, not when the request is made.
    #[cfg(unix)]
    #[tokio::test]
    async fn reaped_is_once_the_process_has_ended() {
        let dir = std::env::temp_dir().join(format!("chirality-reaped-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("pid");
        let script = script_exe(&dir.join("slow"), &format!("echo $$ > {}\nexec sleep 1", pid_file.display()));
        let connection = spawn(&launch(), anchored(&script)).unwrap();
        let mut pid = String::new();
        for _ in 0..200 {
            pid = std::fs::read_to_string(&pid_file).unwrap_or_default().trim().to_string();
            if !pid.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let alive = || std::process::Command::new("kill").args(["-0", &pid]).stderr(Stdio::null()).status().unwrap().success();
        let started = std::time::Instant::now();
        connection.stopper.stop();
        assert!(alive(), "still running just after the request");
        tokio::time::timeout(Duration::from_secs(5), connection.stopper.reaped()).await.expect("reaped in time");
        assert!(started.elapsed() >= Duration::from_millis(500), "reaped only after it ended");
        assert!(!alive(), "gone once reaped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in for Codex that starts a grandchild and stays: until its
    /// input ends, or (`stays`) whatever its input does.
    #[cfg(unix)]
    async fn codex_with_a_grandchild(name: &str, stays: bool) -> (Connection, String, String, std::path::PathBuf) {
        use crate::testkit::processes::pid_in;
        let dir = std::env::temp_dir().join(format!("chirality-transport-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let end = if stays { "exec sleep 30" } else { "cat > /dev/null" };
        let script = script_exe(&dir.join("codex"), &format!("echo $$ > {0}/pid\nsleep 30 >/dev/null 2>&1 &\necho $! > {0}/grandchild\n{end}", dir.display()));
        let connection = spawn(&launch(), anchored(&script)).unwrap();
        let (pid, grandchild) = (pid_in(&dir.join("pid")).await, pid_in(&dir.join("grandchild")).await);
        (connection, pid, grandchild, dir)
    }

    /// Codex ends once its input closes, within the grace a stop gives it,
    /// and what it started ends with it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stop_lets_codex_end_with_its_input_and_ends_what_it_started() {
        use crate::testkit::processes::running;
        let (Connection { outgoing, stopper, .. }, pid, grandchild, dir) = codex_with_a_grandchild("stop", false).await;
        drop(outgoing);
        stopper.stop();
        tokio::time::timeout(Duration::from_secs(1), stopper.reaped()).await.expect("ended with its input, well within its grace");
        assert!(!running(&pid) && !running(&grandchild), "Codex and what it started have ended");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Codex that stays when it is stopped is ended, with what it started,
    /// once its grace is over.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stop_ends_a_codex_that_stays_once_its_grace_is_over() {
        use crate::frames::GRACE;
        use crate::testkit::processes::running;
        let (connection, pid, grandchild, dir) = codex_with_a_grandchild("stays", true).await;
        let started = std::time::Instant::now();
        connection.stopper.stop();
        tokio::time::timeout(GRACE + Duration::from_secs(5), connection.stopper.reaped()).await.expect("stopped once its grace was over");
        assert!(started.elapsed() >= GRACE, "given its grace first");
        assert!(!running(&pid) && !running(&grandchild), "Codex and what it started have ended");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A kill waits for nothing: Codex and what it started end at once.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_kill_ends_codex_and_what_it_started_at_once() {
        use crate::testkit::processes::running;
        let (connection, pid, grandchild, dir) = codex_with_a_grandchild("kill", true).await;
        assert!(running(&pid) && running(&grandchild));
        connection.stopper.kill();
        tokio::time::timeout(Duration::from_secs(1), connection.stopper.reaped()).await.expect("ended without its grace");
        assert!(!running(&pid) && !running(&grandchild), "Codex and what it started have ended");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Frames in are lines in, and lines out are frames out; the connection
    /// ends at the first frame that is not text, and its input closes when
    /// `outgoing` is dropped.
    #[tokio::test]
    async fn a_connection_carries_lines_over_frames_until_they_end() {
        let (frames, mut codex) = crate::testkit::frames::stand_in();
        let Connection { outgoing, mut incoming, ended, stopper: _stopper } = Connection::over(frames);
        outgoing.send("{\"id\":1}".into()).unwrap();
        assert_eq!(codex.next().await, Some(serde_json::json!({"id": 1})));
        codex.says.send(b"{\"id\":1,\"result\":{}}".to_vec()).unwrap();
        assert_eq!(incoming.recv().await.as_deref(), Some("{\"id\":1,\"result\":{}}"));
        assert!(!ended.is_set());
        codex.says.send(vec![0xff, 0xfe]).unwrap();
        codex.says.send(b"{\"after\":true}".to_vec()).unwrap();
        assert_eq!(incoming.recv().await, None, "nothing after a frame that is not text");
        assert!(ended.is_set());
        drop(outgoing);
        assert_eq!(codex.next().await, None, "its input closes with the last sender");

        let (frames, codex) = crate::testkit::frames::stand_in();
        let Connection { incoming, ended, stopper: _stopper, .. } = Connection::over(frames);
        drop(incoming);
        codex.says.send(b"{}".to_vec()).unwrap();
        for _ in 0..500 {
            if ended.is_set() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(ended.is_set(), "with no one to read its lines, the connection has ended");
    }

    /// A line Codex's input does not take ends the writing, and closes that input.
    #[tokio::test]
    async fn a_line_that_cannot_be_written_closes_codex_s_input() {
        use crate::frames::{FrameError, FrameSink};
        use std::sync::atomic::{AtomicBool, Ordering};

        #[derive(Default)]
        struct Refuses(AtomicBool);

        #[async_trait::async_trait]
        impl FrameSink for Refuses {
            async fn send(&self, _: &[u8]) -> Result<(), FrameError> {
                Err(FrameError::Ended)
            }
            async fn close(&self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let (mut frames, _codex) = crate::testkit::frames::stand_in();
        let sink = Arc::new(Refuses::default());
        frames.sink = sink.clone();
        let connection = Connection::over(frames);
        connection.outgoing.send("refused".into()).unwrap();
        for _ in 0..500 {
            if sink.0.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(sink.0.load(Ordering::SeqCst), "closed, with the sender still held");
    }
}
