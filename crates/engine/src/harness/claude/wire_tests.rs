//! Claude Code's connection: its launch as a stand-in for the CLI sees it and
//! as the process table shows its end, and its frames with no process behind them.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use chirality_engine_adapters::frames::{FrameError, FrameSink, FrameSource, Frames};
use chirality_engine_adapters::installed::Launchable;
use chirality_engine_adapters::harness::claude::wire::*;
use crate::api::*;
use crate::testkit::frames::{StandIn, stand_in};
use crate::testkit::processes::{pid_in, running};
use crate::testkit::script_exe::script_exe;
use std::path::PathBuf;

/// A stand-in for `claude`: it notes its arguments and the settings the launch
/// may give it, starts a grandchild, and stays until its input ends.
const CLI: &str = "printf '%s\\n' \"$@\" > args\nprintf '%s\\n' \"${DISABLE_AUTOUPDATER-unset}\" \"${ENABLE_TOOL_SEARCH-unset}\" > settings\nsleep 30 >/dev/null 2>&1 &\necho $! > grandchild\ncat > /dev/null";
const STREAMING: [&str; 12] =
    ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio", "--permission-mode", "manual"];

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("chirality-claude-wire-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir.canonicalize().unwrap())
    }

    fn lines(&self, file: &str) -> Vec<String> {
        std::fs::read_to_string(self.0.join(file)).unwrap().lines().map(String::from).collect()
    }

    /// The stand-in, as a harness the person named or (with a lease) a managed
    /// one, which also notes whether it was given that lease to hold.
    fn cli(&self, managed: bool) -> Launchable {
        use std::os::unix::io::AsRawFd;
        let lease = managed.then(|| std::fs::File::open(&self.0).unwrap());
        let holds = lease.as_ref().map_or(String::new(), |lease| format!("if [ -e /dev/fd/{} ]; then echo held; else echo dropped; fi > lease\n", lease.as_raw_fd()));
        let path = script_exe(&self.0.join("claude"), &format!("{holds}{CLI}"));
        Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path, lease, entry: None }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn the_launch_is_the_streaming_cli_for_the_session_and_ends_with_its_group() {
    let dir = Scratch::new("launch");
    let frames = launch(dir.cli(false), &dir.0, "session-1", Begin::New, false, &[], ToolPolicy::default()).unwrap();
    let grandchild = pid_in(&dir.0.join("grandchild")).await;
    assert_eq!(dir.lines("args"), [&STREAMING[..], &["--session-id", "session-1"]].concat());
    assert_eq!(dir.lines("settings"), ["unset", "unset"], "a harness the person named keeps its own updates and tool search");
    assert!(running(&grandchild));
    let conn = Connection::over(frames, "session-1");
    assert!(conn.alive());
    tokio::time::timeout(Duration::from_secs(5), conn.close()).await.expect("ended with its input");
    assert!(!conn.alive());
    tokio::time::timeout(Duration::from_secs(5), conn.exited()).await.expect("reaped");
    assert!(!running(&grandchild), "what the CLI started ended with it");
}

#[tokio::test]
async fn a_managed_restricted_resumed_launch_says_so() {
    let dir = Scratch::new("restricted");
    let approved = ["mcp__estimate__check".to_string(), "mcp__estimate__plot".to_string()];
    let frames = launch(dir.cli(true), &dir.0, "session-2", Begin::Resume, true, &approved, ToolPolicy::ApplicationCatalog).unwrap();
    pid_in(&dir.0.join("grandchild")).await;
    let restricted = ["--await-initialize", "--allowedTools", "mcp__estimate__check,mcp__estimate__plot", "--restricted", "--tools", "", "--strict-mcp-config"];
    assert_eq!(dir.lines("args"), [&restricted[..], &STREAMING[..], &["--resume", "session-2"]].concat());
    assert_eq!(dir.lines("settings"), ["1", "false"], "a managed version is not updated behind the person, and offers the catalog only");
    assert_eq!(dir.lines("lease"), ["held"], "and holds the launch's lease on it for as long as it runs");
    tokio::time::timeout(Duration::from_secs(5), frames.supplier.end(frames.sink.close())).await.expect("ended with its input");

    let refused = launch(dir.cli(false), &dir.0, "session-3", Begin::New, false, &[], ToolPolicy::ApplicationCatalog).err().expect("no catalog to restrict to");
    assert!(refused.to_string().contains("needs an application tool catalog"), "{refused}");
    let missing = Launchable { path: dir.0.join("gone"), ..dir.cli(false) };
    std::fs::remove_file(dir.0.join("claude")).unwrap();
    let failed = launch(missing, &dir.0, "session-4", Begin::New, false, &[], ToolPolicy::default()).err().expect("the executable changed");
    assert!(failed.to_string().starts_with(&format!("Cannot start {}", dir.0.join("gone").display())), "{failed}");
}

#[tokio::test]
async fn a_fork_launch_resumes_the_source_at_the_message_as_a_session_of_its_own() {
    let dir = Scratch::new("fork");
    let frames = launch(dir.cli(false), &dir.0, "fork-1", Begin::Fork { from: "source-1", at: "message-1" }, false, &[], ToolPolicy::default()).unwrap();
    pid_in(&dir.0.join("grandchild")).await;
    let forked = ["--resume", "source-1", "--fork-session", "--resume-session-at", "message-1", "--session-id", "fork-1"];
    assert_eq!(dir.lines("args"), [&STREAMING[..], &forked[..]].concat());
    tokio::time::timeout(Duration::from_secs(5), frames.supplier.end(frames.sink.close())).await.expect("ended with its input");
}

/// A CLI that ends before it answers its first request: the open fails, and waits for nothing.
#[tokio::test]
async fn a_cli_that_ends_before_it_answers_fails_the_open() {
    let dir = Scratch::new("open");
    let path = script_exe(&dir.0.join("claude"), "exit 0");
    let launch = Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path, lease: None, entry: None };
    let project = crate::projects::project_for(&dir.0).unwrap();
    let opening = chirality_engine_adapters::harness::claude::open(crate::harness::start::Start::launch(launch), &project, None, None, chirality_engine_adapters::harness::start::Servers { endpoint: None, external: &[] }, &[], ToolPolicy::default());
    let failed = tokio::time::timeout(Duration::from_secs(5), opening).await.expect("no wait for an answer that cannot come");
    assert!(failed.is_err());
}

/// A connection over frames a test supplies, and the supplier's side of them.
fn connection() -> (Connection, StandIn) {
    let (frames, supplier) = stand_in();
    (Connection::over(frames, "session"), supplier)
}

/// The error the connection ended with, as its next turn is told it.
async fn ended_with(conn: &Connection) -> String {
    ended_within(conn, Duration::from_secs(5)).await
}

async fn ended_within(conn: &Connection, limit: Duration) -> String {
    let deadline = std::time::Instant::now() + limit;
    while std::time::Instant::now() < deadline {
        if let Err(error) = conn.turn("prompt") {
            return error.to_string();
        }
        conn.state.lock().unwrap().turn.take();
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
    ended_with(&Connection::over(frames, "session")).await
}

#[tokio::test]
async fn the_end_of_its_frames_is_told_as_what_ended_them() {
    assert_eq!(ended_by(FrameError::Ended).await, "Claude Code has stopped.");
    assert_eq!(ended_by(FrameError::TooLong).await, "Claude Code sent an oversized message.");
    assert_eq!(ended_by(FrameError::Io(std::io::Error::other("the pipe broke"))).await, "the pipe broke");

    let (conn, supplier) = connection();
    supplier.says.send(b"not json".to_vec()).unwrap();
    assert_eq!(ended_with(&conn).await, "Claude Code sent an invalid stream-json message.");
    let (conn, supplier) = connection();
    supplier.say(&json!({"type": "system", "session_id": "another"}));
    assert_eq!(ended_with(&conn).await, "Claude Code reported a different session.");
}

/// What the connection ends with over a launched stand-in that only says `says`.
async fn a_cli_saying(dir: &Scratch, says: &str) -> String {
    let path = script_exe(&dir.0.join("claude"), &format!("{says}\ncat > /dev/null"));
    let cli = Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path, lease: None, entry: None };
    let frames = launch(cli, &dir.0, "session", Begin::New, false, &[], ToolPolicy::default()).unwrap();
    // A frame of the limit's length takes a loaded machine a while to read.
    ended_within(&Connection::over(frames, "session"), Duration::from_secs(60)).await
}

#[tokio::test]
async fn a_frame_from_the_cli_may_be_as_long_as_the_limit_and_no_longer() {
    const SIXTEEN_MEBIBYTES: usize = 16 * 1024 * 1024;
    assert_eq!(MAX_FRAME, SIXTEEN_MEBIBYTES);
    let dir = Scratch::new("limit");
    let line = |bytes: usize| format!("head -c {bytes} /dev/zero | tr '\\0' a; echo");
    assert_eq!(a_cli_saying(&dir, &line(MAX_FRAME)).await, "Claude Code sent an invalid stream-json message.", "a whole frame, though none of Claude Code's");
    assert_eq!(a_cli_saying(&dir, &line(MAX_FRAME + 1)).await, "Claude Code sent an oversized message.");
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
async fn a_frame_that_cannot_be_written_says_why() {
    let (conn, mut supplier) = connection();
    conn.writer.send(json!({"type": "user"})).await.unwrap();
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), supplier.next()).await.expect("written"), Some(json!({"type": "user"})));
    let closing = tokio::spawn(async move {
        while supplier.sent.recv().await.is_some() {}
    });
    tokio::time::timeout(Duration::from_secs(5), conn.close()).await.expect("closed");
    tokio::time::timeout(Duration::from_secs(5), closing).await.expect("its input ended").unwrap();
    assert_eq!(conn.writer.send(json!({})).await.unwrap_err().to_string(), "Claude Code has stopped.");
    assert_eq!(Writer(Arc::new(Refuses)).send(json!({})).await.unwrap_err().to_string(), "the pipe is full");
}

#[tokio::test]
async fn a_request_left_unanswered_stops_the_session() {
    let (conn, supplier) = connection();
    assert!(conn.alive());
    let unanswered = tokio::time::timeout(Duration::from_millis(100), conn.control(json!({"subtype": "set_model"}), None)).await;
    assert!(unanswered.is_err(), "no answer came");
    assert!(!conn.alive(), "it is not used again, even before it has ended");
    let exit = tokio::time::timeout(Duration::from_secs(5), supplier.supervised.exited()).await.expect("stopped");
    assert_eq!(exit.code, None, "by its supervisor");
    tokio::time::timeout(Duration::from_secs(5), conn.exited()).await.expect("reaped");
}

/// A supplier's request with no turn to take it is refused, and a refusal
/// that cannot be written ends the connection, saying why.
#[tokio::test]
async fn an_unwritable_refusal_of_a_request_no_turn_takes_ends_the_connection() {
    let (frames, supplier) = stand_in();
    let conn = Connection::over(Frames { sink: Arc::new(Refuses), ..frames }, "session");
    let request = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool"}});
    supplier.says.send(serde_json::to_vec(&request).unwrap()).unwrap();
    assert!(ended_with(&conn).await.contains("the pipe is full"));
}

/// Claude Code's restricted launch takes the application's catalog only: a session in
/// which it reports another tool server is refused.
#[tokio::test]
async fn a_restricted_session_refuses_another_tool_server() {
    let tool = AppTool { name: "read_label".into(), description: "Reads a label.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask };
    let handler: Arc<dyn ToolHandler> = Arc::new(|_: ToolCall| async { ToolOutput::text("ok") });
    let tools = Arc::new(AppTools { namespaces: vec![ToolNamespace { name: "estimate".into(), description: "Estimate tools".into(), tools: vec![tool] }], handler });
    let bridge = chirality_engine_adapters::mcp::Bridge::start(tools, chirality_engine_adapters::mcp::Attribution::SessionBound).await.unwrap();
    let endpoint = bridge.endpoint().clone();
    let (frames, mut claude) = stand_in();
    let opening = tokio::spawn({
        let endpoint = endpoint.clone();
        async move { chirality_engine_adapters::harness::claude::over(frames, "session-1".into(), Vec::new(), true, Some(&endpoint), &[], ToolPolicy::ApplicationCatalog).await.map(|_| ()) }
    });
    let reply = |request: &serde_json::Value, response: serde_json::Value| json!({"type": "control_response", "response": {"subtype": "success", "request_id": request["request_id"], "response": response}});
    let initialize = claude.next().await.expect("the initialize request");
    assert_eq!(initialize["request"]["subtype"], "initialize");
    claude.say(&reply(&initialize, json!({"mcp_servers_applied": true})));
    let status = claude.next().await.expect("the tool servers' status request");
    assert_eq!(status["request"]["subtype"], "mcp_status");
    let server = &endpoint.servers()[0];
    let ours = json!({"name": server.name(), "status": "connected", "source": "dynamic", "tools": server.tool_names().iter().map(|n| json!({"name": n})).collect::<Vec<_>>()});
    claude.say(&reply(&status, json!({"mcpServers": [ours, {"name": "elsewhere", "status": "connected"}]})));
    let refused = tokio::time::timeout(Duration::from_secs(5), opening).await.expect("the open ends").unwrap();
    assert_eq!(refused.err().map(|e| e.to_string()), Some("Claude Code found an additional tool server in restricted mode.".into()));
    bridge.close().await;
}

/// A result Claude Code tells before the engine's message has begun its turn
/// is another turn's: it goes between turns and leaves the engine's turn running.
#[tokio::test]
async fn a_result_before_the_engines_message_begins_is_not_its_turns() {
    let (conn, supplier) = connection();
    let mut between = conn.between();
    let mut turn = conn.turn("mine").unwrap();
    supplier.say(&json!({"type": "result", "subtype": "success", "is_error": false}));
    let Some(Between::Frame(frame, _)) = tokio::time::timeout(Duration::from_secs(5), between.recv()).await.unwrap() else { panic!("not told between turns") };
    assert_eq!(frame.kind, "result");
    supplier.say(&json!({"type": "command_lifecycle", "command_uuid": "mine", "state": "started", "session_id": "session"}));
    supplier.say(&json!({"type": "result", "subtype": "success", "is_error": false}));
    let mut kinds = Vec::new();
    while let Ok(Some(Ok(TurnFrame::Message(frame)))) = tokio::time::timeout(Duration::from_secs(5), turn.recv()).await {
        kinds.push(frame.kind);
    }
    assert_eq!(kinds, ["command_lifecycle", "result"], "the turn's own result ends it");
    drop(supplier);
}

/// With no one to take what Claude Code says between turns, its request is refused.
#[tokio::test]
async fn a_request_between_turns_no_one_takes_is_refused() {
    let (conn, mut supplier) = connection();
    drop(conn.between());
    supplier.say(&json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool"}}));
    let refused = supplier.next().await.unwrap();
    assert_eq!(refused["response"]["error"], "No active Claude Code turn.");
}

/// The engine's message sent while Claude Code runs a turn it began by itself
/// is its next turn, which a Stop can cancel where it waits; a third is refused.
#[tokio::test]
async fn a_message_sent_while_claude_code_runs_its_own_turn_is_the_turn_after_it() {
    let (conn, mut supplier) = connection();
    let mut between = conn.between();
    supplier.say(&json!({"type": "system", "subtype": "init"}));
    let Some(Between::Turn { frames: mut own, .. }) = tokio::time::timeout(Duration::from_secs(5), between.recv()).await.unwrap() else { panic!("no turn of its own") };
    let mut mine = conn.turn("mine").expect("sent behind Claude Code's own turn");
    assert_eq!(conn.turn("third").err(), Some(EngineError::Invalid { message: "Claude Code is already running a turn.".into() }));
    supplier.say(&json!({"type": "result", "subtype": "success", "is_error": false}));
    let kinds = |rx: &mut tokio::sync::mpsc::Receiver<_>| {
        let mut kinds = Vec::new();
        while let Ok(Ok(TurnFrame::Message(frame))) = rx.try_recv() {
            kinds.push(frame.kind);
        }
        kinds
    };
    supplier.taken().await;
    assert_eq!(kinds(&mut own), ["system", "result"], "its own turn's result ends its own turn");
    supplier.say(&json!({"type": "command_lifecycle", "command_uuid": "mine", "state": "started", "session_id": "session"}));
    supplier.say(&json!({"type": "result", "subtype": "success", "is_error": false}));
    supplier.taken().await;
    assert_eq!(kinds(&mut mine), ["command_lifecycle", "result"], "then the engine's");

    supplier.say(&json!({"type": "system", "subtype": "init"}));
    let Some(Between::Turn { frames: _own, .. }) = tokio::time::timeout(Duration::from_secs(5), between.recv()).await.unwrap() else { panic!("no turn of its own") };
    let mut waiting = conn.turn("waiting").unwrap();
    let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let control = conn.control(json!({"subtype": "interrupt", "cancel_queued": true}), Some(stopped));
    let answered = async {
        let asked = supplier.next().await.unwrap();
        supplier.say(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": asked["request_id"], "response": {"cancelled": ["waiting"]}}}));
    };
    let (sent, ()) = tokio::join!(control, answered);
    sent.unwrap();
    let cancelled = tokio::time::timeout(Duration::from_secs(5), waiting.recv()).await.unwrap();
    assert!(matches!(cancelled, Some(Ok(TurnFrame::Cancelled))), "cancelled where it waited");
}

/// What Claude Code says between turns names the turn whose result came last, as the engine names it.
#[tokio::test]
async fn a_frame_between_turns_names_the_turn_it_came_after() {
    let (conn, supplier) = connection();
    let mut between = conn.between();
    let mut next = async || tokio::time::timeout(Duration::from_secs(5), between.recv()).await.unwrap().unwrap();
    let _mine = conn.turn_of("mine", Some(TurnId("turn-mine".into()))).unwrap();
    supplier.say(&json!({"type": "command_lifecycle", "command_uuid": "mine", "state": "started", "session_id": "session"}));
    supplier.say(&json!({"type": "result", "subtype": "success", "is_error": false}));
    supplier.say(&json!({"type": "system", "subtype": "task_progress"}));
    let Between::Frame(_, after) = next().await else { panic!("a frame") };
    assert_eq!(after, Some(TurnId("turn-mine".into())));
    supplier.say(&json!({"type": "system", "subtype": "init"}));
    let Between::Turn { frames: _own, source, .. } = next().await else { panic!("a turn of its own") };
    conn.own_is(&source, TurnId("turn-own".into())).unwrap();
    supplier.say(&json!({"type": "result", "subtype": "success", "is_error": false}));
    supplier.say(&json!({"type": "system", "subtype": "task_progress"}));
    let Between::Frame(_, after) = next().await else { panic!("a frame") };
    assert_eq!(after, Some(TurnId("turn-own".into())));
}

/// Publication of the older turn can trail its result. Keep its sender alive
/// while identifying it, so a test that only checked liveness would fail.
#[tokio::test]
async fn a_late_turn_id_cannot_name_the_next_turn() {
    let (conn, cli) = connection();
    let mut between = conn.between();
    let mut next = async || tokio::time::timeout(Duration::from_secs(5), between.recv()).await.unwrap().unwrap();
    let init = json!({"type":"system","subtype":"init"});
    let result = json!({"type":"result","subtype":"success","is_error":false});
    cli.say(&init);
    let Between::Turn { frames: _first, source: old, .. } = next().await else { panic!("missing first turn") };
    let _held = old.upgrade().unwrap();
    cli.say(&result);
    cli.say(&init);
    let Between::Turn { frames: _second, source: active, .. } = next().await else { panic!("missing second turn") };
    let id = TurnId("second".into());
    conn.own_is(&active, id.clone()).unwrap();
    conn.own_is(&old, TurnId("first".into())).unwrap();
    cli.say(&result);
    cli.say(&json!({"type":"system","subtype":"task_progress"}));
    let Between::Frame(_, after) = next().await else { panic!("missing progress") };
    assert_eq!(after, Some(id));
}
