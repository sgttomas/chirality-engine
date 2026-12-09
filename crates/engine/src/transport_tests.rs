//! The Codex line channel over a launched process and over frames: what it
//! ends, when it is marked ended, and what it carries.

use std::path::Path;
use std::sync::Arc;

use chirality_engine_adapters::codex::transport::*;
use chirality_engine_adapters::installed::{Launchable, Launcher};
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
    let codex = crate::api::HarnessConfig { settings: vec!["features.multi_agent_v2.max_concurrent_threads_per_session=4".into()], ..Default::default() };
    let harnesses = crate::api::HarnessesConfig { each: [(crate::api::Harness::Codex, codex)].into(), ..Default::default() };
    let config = crate::api::EngineConfig { harnesses, state_dir: "state".into(), workflow_roots: Vec::new(), tools: None, external: Vec::new() };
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

/// A stopper with no process to wait for is reaped at once.
#[tokio::test]
async fn a_stopper_without_a_process_is_reaped_at_once() {
    struct Nothing;
    impl Stopper for Nothing {
        fn stop(&self) {}
        fn kill(&self) {}
    }
    Nothing.stop();
    Nothing.kill();
    tokio::time::timeout(std::time::Duration::from_secs(1), Nothing.reaped()).await.expect("reaped at once");
}

/// A Codex prepared from its package is launched as prepared, with the
/// package's `codex-path` first on the `PATH` it inherits.
#[cfg(unix)]
#[tokio::test]
async fn a_prepared_codex_runs_with_its_package_tools_first() {
    struct Unasked;
    #[async_trait::async_trait]
    impl Launcher for Unasked {
        async fn launch(self: Arc<Self>, _: crate::Harness) -> Result<Launchable, String> {
            Err("a prepared Codex is launched as prepared".into())
        }
    }
    let dir = std::env::temp_dir().join(format!("chirality-transport-package-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("codex-path")).unwrap();
    let bin = script_exe(&dir.join("bin").join("codex"), "echo \"$PATH\"\ncat > /dev/null");
    let connector = ProcessConnector { launch: Launch { home: None, settings: Vec::new(), env: None, cwd: None }, installs: Arc::new(Unasked) };
    let mut connection = connector.connect(Some(anchored(&bin))).await.unwrap();
    let path = tokio::time::timeout(std::time::Duration::from_secs(10), connection.incoming.recv()).await.expect("Codex says its PATH").unwrap();
    let tools = dir.join("codex-path").canonicalize().unwrap();
    assert!(path.starts_with(&format!("{}:", tools.display())), "{path}");
    drop(connection.outgoing);
    let _ = std::fs::remove_dir_all(dir);
}
