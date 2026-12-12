//! Antigravity's connection: its launch as a stand-in for the CLI sees it and
//! as the process table shows its end, and its frames with no process behind them.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use chirality_engine_adapters::frames::{FrameError, FrameSink, FrameSource};
use chirality_engine_adapters::installed::Launchable;
use chirality_engine_adapters::harness::antigravity::wire::*;
use crate::testkit::frames::{StandIn, stand_in};
use crate::testkit::processes::{pid_in, running};
use crate::testkit::script_exe::script_exe;
use std::path::PathBuf;

/// A stand-in for `agy`: it notes its arguments, starts a grandchild, and stays until its input ends.
const CLI: &str = "printf '%s\\n' \"$@\" > args\nsleep 30 >/dev/null 2>&1 &\necho $! > grandchild\ncat > /dev/null";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("chirality-agy-wire-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir.canonicalize().unwrap())
    }

    fn args(&self) -> Vec<String> {
        std::fs::read_to_string(self.0.join("args")).unwrap().lines().map(String::from).collect()
    }

    fn cli(&self) -> Launchable {
        let path = script_exe(&self.0.join("agy"), CLI);
        Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path, lease: None, entry: None }
    }

    /// The stand-in as a managed version, which also notes whether it was given the launch's lease to hold.
    fn managed_cli(&self) -> Launchable {
        use std::os::unix::io::AsRawFd;
        let lease = std::fs::File::open(&self.0).unwrap();
        let holds = format!("if [ -e /dev/fd/{} ]; then echo held; else echo dropped; fi > lease", lease.as_raw_fd());
        let path = script_exe(&self.0.join("agy"), &format!("{holds}\n{CLI}"));
        Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path, lease: Some(lease), entry: None }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn the_launch_is_the_acp_server_and_ends_with_its_group() {
    let dir = Scratch::new("launch");
    let frames = launch(dir.cli(), &dir.0, None).unwrap();
    let grandchild = pid_in(&dir.0.join("grandchild")).await;
    assert_eq!(dir.args(), ["acp"]);
    assert!(running(&grandchild));
    let conn = Connection::over(frames);
    assert!(conn.alive());
    tokio::time::timeout(Duration::from_secs(5), conn.close()).await.expect("ended with its input");
    tokio::time::timeout(Duration::from_secs(5), conn.exited()).await.expect("reaped");
    assert!(!running(&grandchild), "what the CLI started ended with it");

    std::fs::remove_file(dir.0.join("grandchild")).unwrap();
    let frames = launch(dir.managed_cli(), &dir.0, Some("estimator")).unwrap();
    pid_in(&dir.0.join("grandchild")).await;
    assert_eq!(dir.args(), ["acp", "--agent", "estimator"]);
    assert_eq!(std::fs::read_to_string(dir.0.join("lease")).unwrap().trim(), "held", "a managed version holds the launch's lease on it for as long as it runs");
    tokio::time::timeout(Duration::from_secs(5), frames.supplier.end(frames.sink.close())).await.expect("ended with its input");

    let missing = Launchable { path: dir.0.join("gone"), ..dir.cli() };
    std::fs::remove_file(dir.0.join("agy")).unwrap();
    let failed = launch(missing, &dir.0, None).err().expect("the executable changed");
    assert!(failed.to_string().starts_with(&format!("Cannot start {}", dir.0.join("gone").display())), "{failed}");
}

/// The error the connection ended with, as its next request is told it.
async fn ended_with(conn: &Connection) -> String {
    ended_within(conn, Duration::from_secs(5)).await
}

async fn ended_within(conn: &Connection, limit: Duration) -> String {
    let deadline = std::time::Instant::now() + limit;
    while std::time::Instant::now() < deadline {
        if !conn.alive() {
            return conn.setup("initialize", json!({}), |_| Ok(())).await.unwrap_err().to_string();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the connection did not end");
}

struct Fails(Option<FrameError>);

#[async_trait::async_trait]
impl FrameSource for Fails {
    async fn next(&mut self) -> std::result::Result<Vec<u8>, FrameError> {
        Err(self.0.take().unwrap_or(FrameError::Ended))
    }
}

async fn ended_by(error: FrameError) -> String {
    let (mut frames, _supplier) = stand_in();
    frames.source = Box::new(Fails(Some(error)));
    ended_with(&Connection::over(frames)).await
}

async fn ended_on(line: &str) -> String {
    let (frames, supplier) = stand_in();
    supplier.says.send(line.as_bytes().to_vec()).unwrap();
    ended_with(&Connection::over(frames)).await
}

#[tokio::test]
async fn the_end_of_its_frames_is_told_as_what_ended_them() {
    assert_eq!(ended_by(FrameError::Ended).await, "Antigravity stopped");
    assert_eq!(ended_by(FrameError::TooLong).await, "Antigravity sent an oversized ACP frame");
    assert_eq!(ended_by(FrameError::Io(std::io::Error::other("the pipe broke"))).await, "the pipe broke");
    assert_eq!(ended_on("not json").await, "Antigravity sent an invalid ACP frame");
    assert_eq!(ended_on("Open the following link to authenticate the ACP server: https://example.invalid").await, "Sign in to Antigravity in Harnesses, then try again.");
}

/// What the connection ends with over a launched stand-in that only says `says`.
async fn a_cli_saying(dir: &Scratch, says: &str) -> String {
    let path = script_exe(&dir.0.join("agy"), &format!("{says}\ncat > /dev/null"));
    let cli = Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path, lease: None, entry: None };
    // A frame of the limit's length takes a loaded machine a while to read.
    ended_within(&Connection::over(launch(cli, &dir.0, None).unwrap()), Duration::from_secs(60)).await
}

#[tokio::test]
async fn a_frame_from_the_cli_may_be_as_long_as_the_limit_and_no_longer() {
    const SIXTEEN_MEBIBYTES: usize = 16 * 1024 * 1024;
    assert_eq!(MAX_FRAME, SIXTEEN_MEBIBYTES);
    let dir = Scratch::new("limit");
    let line = |bytes: usize| format!("head -c {bytes} /dev/zero | tr '\\0' a; echo");
    assert_eq!(a_cli_saying(&dir, &line(MAX_FRAME)).await, "Antigravity sent an invalid ACP frame", "a whole frame, though none of Antigravity's");
    assert_eq!(a_cli_saying(&dir, &line(MAX_FRAME + 1)).await, "Antigravity sent an oversized ACP frame");
}

struct Refuses;

#[async_trait::async_trait]
impl FrameSink for Refuses {
    async fn send(&self, _: &[u8]) -> std::result::Result<(), FrameError> {
        Err(FrameError::Io(std::io::Error::other("the pipe is full")))
    }
    async fn close(&self) {}
}

#[tokio::test]
async fn a_request_is_one_frame_and_its_answer_another() {
    let (frames, mut supplier): (_, StandIn) = stand_in();
    let conn = Connection::over(frames);
    let answering = tokio::spawn(async move {
        let request = supplier.next().await.unwrap();
        assert_eq!(request, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1}}));
        supplier.say(&json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": 1}}));
        while supplier.sent.recv().await.is_some() {}
    });
    let answer = tokio::time::timeout(Duration::from_secs(5), conn.setup("initialize", json!({"protocolVersion": 1}), |_| Ok(()))).await.expect("answered").unwrap();
    assert_eq!(answer, json!({"protocolVersion": 1}));
    tokio::time::timeout(Duration::from_secs(5), conn.close()).await.expect("closed");
    tokio::time::timeout(Duration::from_secs(5), answering).await.expect("its input ended").unwrap();
    assert_eq!(conn.writer.send(json!({})).await.unwrap_err().to_string(), "Antigravity stopped");
    assert_eq!(Writer(Arc::new(Refuses)).send(json!({})).await.unwrap_err().to_string(), "the pipe is full");
}

#[tokio::test]
async fn an_authentication_error_points_to_the_harnesses_view() {
    let (frames, mut supplier) = stand_in();
    let conn = Connection::over(frames);
    let answering = tokio::spawn(async move {
        let request = supplier.next().await.unwrap();
        supplier.say(&json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32000, "message": "Authentication required"}}));
        while supplier.sent.recv().await.is_some() {}
    });
    let error = conn.setup("session/new", json!({}), |_| Ok(())).await.unwrap_err();
    assert_eq!(error.to_string(), "Sign in to Antigravity in Harnesses, then try again.");
    conn.close().await;
    answering.await.unwrap();
}
