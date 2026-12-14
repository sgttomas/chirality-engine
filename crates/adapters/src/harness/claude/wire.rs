//! One CLI process per session. Control replies have request IDs; a user turn ends
//! with a result in stdout order. Interrupts and answers can write during a turn.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

use super::{access::{BYPASS, Launch}, invalid};
use crate::frames::{self, FrameError, FrameSink, FrameSource, Frames, Supplier};
use crate::installed::Launchable;
use crate::harness::NativeThread;
use crate::mcp::TurnLease;
use crate::{EngineError, Result, TurnId};
use chirality_engine_anchor::{Pipe, SpawnSpec};

/// The most one stream-json message may hold.
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

#[derive(Deserialize)]
pub struct Frame {
    #[serde(rename = "type")]
    pub kind: String,
    pub subtype: Option<String>,
    #[serde(rename = "permissionMode")]
    pub permission_mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub session_id: Option<String>,
    /// The message's own id, as Claude Code keeps it in the conversation.
    pub uuid: Option<String>,
    pub request_id: Option<String>,
    #[serde(default)]
    pub request: Value,
    pub response: Option<Reply>,
    pub parent_tool_use_id: Option<String>,
    #[serde(default)]
    pub event: Value,
    pub api_message_id: Option<String>,
    #[serde(default)]
    pub message: Value,
    pub result: Option<String>,
    pub is_error: Option<bool>,
    #[serde(default)]
    pub errors: Vec<String>,
    /// Where a message stands in Claude Code's queue (`command_lifecycle`), and the messages a turn answers.
    pub command_uuid: Option<String>,
    #[serde(default)]
    pub state: Value,
    #[serde(default)]
    pub user_message_uuids: Vec<String>,
    /// A task's frames (`system/task_*`): the task, the tool call that started it, and what they tell.
    pub task_id: Option<String>,
    pub tool_use_id: Option<String>,
    #[serde(default)]
    pub status: Value,
    #[serde(default)]
    pub patch: Value,
    #[serde(default)]
    pub prompt: Value,
    #[serde(default)]
    pub summary: Value,
    #[serde(default)]
    pub summary_is_report: Value,
    /// A tool's result as Claude Code itself gives it, beside its text.
    #[serde(default)]
    pub tool_use_result: Value,
}

impl Frame {
    fn starts(&self, prompt: &str) -> bool {
        self.kind == "command_lifecycle" && self.state == "started" && self.command_uuid.as_deref() == Some(prompt)
            && self.parent_tool_use_id.is_none() && self.session_id.is_some()
    }

    /// The frame tells that the message `prompt` has begun its turn.
    fn begins(&self, prompt: &str) -> bool {
        let started = self.kind == "command_lifecycle" && self.command_uuid.as_deref() == Some(prompt) && self.state == "started";
        started || self.user_message_uuids.iter().any(|u| u == prompt) || (self.kind == "user" && self.uuid.as_deref() == Some(prompt))
    }
}

/// What Claude Code says while the engine runs no turn of its: a frame, or a
/// turn Claude Code began by itself, whose frames follow on their own channel.
#[allow(clippy::large_enum_variant, reason = "frames pass one at a time; boxing each would allocate for nothing")]
pub enum Between {
    /// A frame, with the turn whose end it came after, as the engine names it, where known.
    Frame(Frame, Option<TurnId>),
    Turn(mpsc::Receiver<Result<TurnFrame>>, mpsc::WeakSender<Result<TurnFrame>>),
}

#[derive(Deserialize)]
pub struct Reply {
    request_id: String,
    subtype: String,
    error: Option<String>,
    #[serde(default)]
    response: Value,
}

#[derive(Clone)]
pub struct Writer(pub Arc<dyn FrameSink>);
impl Writer {
    pub async fn send(&self, value: Value) -> Result<()> {
        let frame = serde_json::to_vec(&value).map_err(invalid)?;
        self.0.send(&frame).await.map_err(|error| match error {
            FrameError::Io(error) => invalid(error),
            _ => invalid("Claude Code has stopped."),
        })
    }

    pub async fn reply(&self, id: &str, result: Result<Value>) -> Result<()> {
        let reply = match result {
            Ok(response) => json!({"subtype":"success","request_id":id,"response":response}),
            Err(error) => json!({"subtype":"error","request_id":id,"error":error.to_string()}),
        };
        // Once a reply begins, complete the frame even if Claude withdraws the
        // request or ends the turn while its stdin pipe is full.
        let writer = self.clone();
        tokio::spawn(async move { writer.send(json!({"type":"control_response","response":reply})).await })
            .await
            .map_err(invalid)?
    }
}

struct Control {
    answer: oneshot::Sender<Result<Value>>,
    interrupted: Option<Arc<AtomicBool>>,
}
#[allow(clippy::large_enum_variant, reason = "a turn's frames pass one at a time; boxing each would allocate for nothing")]
pub enum TurnFrame {
    Message(Frame),
    /// The CLI withdrew the queued user message before a turn began.
    Cancelled,
}

/// A session-wide mode change alone cannot authorize a turn. Only the first
/// init after Claude starts our command can confirm full access for that turn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grant {
    Waiting,
    Started,
    Full,
    Denied,
}

impl Grant {
    fn observe(&mut self, frame: &Frame, prompt: &str) {
        if frame.parent_tool_use_id.is_some() {
            return;
        }
        let command = frame.kind == "command_lifecycle" && frame.command_uuid.as_deref() == Some(prompt);
        if frame.starts(prompt) && *self == Self::Waiting {
            *self = Self::Started;
        } else if command && frame.state == "completed" {
            *self = Self::Denied;
        } else if frame.kind == "system" {
            let full = frame.permission_mode.as_deref() == Some(BYPASS) && frame.session_id.is_some();
            match frame.subtype.as_deref() {
                Some("init") if full && *self == Self::Started => *self = Self::Full,
                Some("init") => *self = Self::Denied,
                Some("status") if frame.permission_mode.is_some() && !full => *self = Self::Denied,
                _ => {}
            }
        }
    }
}

pub struct ActiveTurn {
    prompt: String,
    channel: mpsc::Sender<Result<TurnFrame>>,
    /// Set once Claude Code has begun this turn; until then a result is another turn's.
    begun: bool,
    grant: Grant,
    /// The engine's name for it, once it has one.
    live: Option<TurnId>,
    /// Dropped as soon as the result arrives, even if publication is behind.
    lease: Option<TurnLease>,
    stopped: bool,
}

#[derive(Default)]
pub struct Dispatch {
    thread: Option<NativeThread>,
    /// The command allowed to begin a lease when Claude Code confirms its start.
    expected: Option<TurnId>,
    controls: HashMap<String, Control>,
    pub turn: Option<ActiveTurn>,
    /// The engine's turn sent while one Claude Code began by itself runs: Claude Code begins it after that one.
    next: Option<ActiveTurn>,
    /// The turn whose result Claude Code sent last, as the engine names it.
    last_ended: Option<TurnId>,
    ended: Option<EngineError>,
    /// Where what Claude Code says while no turn of the engine's runs goes; refused, without it.
    between: Option<mpsc::UnboundedSender<Between>>,
}

/// Where the reader sends a frame.
enum Route {
    Turn(mpsc::Sender<Result<TurnFrame>>),
    Between(mpsc::UnboundedSender<Between>, Option<TurnId>),
    Nowhere,
}
pub struct Connection {
    pub state: Arc<Mutex<Dispatch>>,
    supplier: Supplier,
    /// Set once this connection has asked for Stop, before the supplier has ended.
    stopped: AtomicBool,
    pub writer: Writer,
}

/// How a session's process begins: a new session, one Claude Code keeps,
/// resumed, or a new one holding another's conversation up to and including
/// the message `at` (Claude Code writes it once it is sent a message).
#[derive(Clone, Copy, Debug)]
pub enum Begin<'a> {
    New,
    Resume,
    Fork { from: &'a str, at: &'a str },
}

/// Launches Claude Code for the session `id`, and gives its frames.
/// `approved`: the application's tools Claude Code runs with no prompt, by
/// the names it calls them (`mcp__<namespace>__<tool>`).
pub fn launch(launch: Launchable, cwd: &Path, id: &str, begin: Begin<'_>, app_tools: bool, approved: &[String], mode: impl Into<Launch>) -> Result<Frames> {
    let mode = mode.into();
    let approved = approved.join(",");
    let args = arguments(id, begin, app_tools, &approved, mode)?;
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let mut env: Vec<(&OsStr, Option<&OsStr>)> = Vec::new();
    if mode == Launch::Restricted {
        env.push((OsStr::new("ENABLE_TOOL_SEARCH"), Some(OsStr::new("false"))));
    }
    if launch.managed() {
        // A managed version changes only when the person updates it.
        env.push((OsStr::new("DISABLE_AUTOUPDATER"), Some(OsStr::new("1"))));
    }
    let spec = SpawnSpec { args: &args, env: &env, current_dir: Some(cwd), stdin: Pipe::Piped, stdout: Pipe::Piped, lease: launch.lease.as_ref(), ..SpawnSpec::default() };
    let child = launch.anchor.spawn(&spec).map_err(|e| invalid(format!("Cannot start {}: {e}", launch.path.display())))?;
    Ok(frames::piped(child, launch.lease, MAX_FRAME))
}

/// Claude Code's arguments for the session `id`, begun as `begin`.
pub(super) fn arguments<'a>(id: &'a str, begin: Begin<'a>, app_tools: bool, approved: &'a str, mode: Launch) -> Result<Vec<&'a str>> {
    let mut args = Vec::new();
    if mode == Launch::AllowBypass {
        args.push("--allow-dangerously-skip-permissions");
    }
    if app_tools {
        // The MCP endpoint and its authorization header arrive in initialize on stdin.
        args.push("--await-initialize");
    }
    if !approved.is_empty() {
        args.extend(["--allowedTools", approved]);
    }
    if mode == Launch::Restricted {
        if !app_tools {
            return Err(invalid("Claude Code needs an application tool catalog for restricted mode."));
        }
        args.extend(["--restricted", "--tools", "", "--strict-mcp-config"]);
    }
    args.extend([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--replay-user-messages",
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        "manual",
    ]);
    match begin {
        Begin::New => args.extend(["--session-id", id]),
        Begin::Resume => args.extend(["--resume", id]),
        Begin::Fork { from, at } => args.extend(["--resume", from, "--fork-session", "--resume-session-at", at, "--session-id", id]),
    }
    Ok(args)
}


impl Connection {
    /// The session `id` over Claude Code's frames.
    pub fn over(frames: Frames, id: &str) -> Self {
        let Frames { source, sink, supplier } = frames;
        let writer = Writer(sink);
        let state = Arc::new(Mutex::new(Dispatch::default()));
        tokio::spawn(read(source, id.to_owned(), state.clone(), writer.clone()));
        Self { state, supplier, stopped: AtomicBool::new(false), writer }
    }

    /// What Claude Code says while the engine runs no turn of its, from now on.
    pub fn between(&self) -> mpsc::UnboundedReceiver<Between> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.state.lock().unwrap().between = Some(tx);
        rx
    }

    pub(super) fn hosted(&self, thread: NativeThread, turn: &TurnId) {
        let mut state = self.state.lock().unwrap();
        state.thread = Some(thread);
        state.expected = Some(turn.clone());
    }

    pub(super) fn thread(&self) -> Option<NativeThread> {
        self.state.lock().unwrap().thread.clone()
    }

    pub(super) fn withdraw_tools(&self) {
        let mut state = self.state.lock().unwrap();
        state.expected = None;
        if let Some(turn) = &mut state.turn {
            turn.stopped = true;
            turn.lease = None;
        }
    }

    /// A supplier turn may have ended before the thread publishes it.
    /// Only the channel that started this turn can identify it.
    pub fn own_is(&self, source: &mpsc::WeakSender<Result<TurnFrame>>, live: TurnId) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let Dispatch { turn, thread, .. } = &mut *state;
        if let Some(own) = turn.as_mut().filter(|t| source.upgrade().is_some_and(|tx| tx.same_channel(&t.channel))) {
            if !own.stopped && let Some(thread) = thread {
                own.lease = thread.lease(&live)?;
            }
            own.live = Some(live);
        }
        Ok(())
    }

    pub fn full_access(&self, turn: &TurnId) -> bool {
        let state = self.state.lock().unwrap();
        state.ended.is_none() && state.turn.as_ref().is_some_and(|t| t.live.as_ref() == Some(turn) && t.grant == Grant::Full)
    }

    /// Whether the engine's turn waits behind one Claude Code began by itself.
    pub fn sent_behind(&self) -> bool {
        self.state.lock().unwrap().next.is_some()
    }

    /// Resolves once the child has been reaped.
    pub fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        self.supplier.reaped()
    }

    pub fn alive(&self) -> bool {
        self.state.lock().unwrap().ended.is_none() && !self.supplier.is_reaped() && !self.stopped.load(Ordering::Acquire)
    }

    pub async fn close(&self) {
        self.supplier.end(self.writer.0.close()).await;
    }

    /// Ends the connection with `error`, which every turn it routes to is told, then the process.
    pub async fn fail(&self, error: EngineError) {
        ended(&self.state, error).await;
        self.close().await;
    }

    pub fn turn(&self, prompt: &str) -> Result<mpsc::Receiver<Result<TurnFrame>>> {
        self.turn_of(prompt, None)
    }

    /// The engine's turn `live` whose message is `prompt`: its frames from Claude Code.
    pub fn turn_of(&self, prompt: &str, live: Option<TurnId>) -> Result<mpsc::Receiver<Result<TurnFrame>>> {
        let mut state = self.state.lock().unwrap();
        if let Some(error) = &state.ended {
            return Err(error.clone());
        }
        let (tx, rx) = mpsc::channel(32);
        let turn = ActiveTurn { prompt: prompt.to_owned(), channel: tx, begun: false, grant: Grant::Waiting, live, lease: None, stopped: false };
        match &state.turn {
            None => state.turn = Some(turn),
            Some(own) if own.prompt.is_empty() && state.next.is_none() => state.next = Some(turn),
            Some(_) => return Err(invalid("Claude Code is already running a turn.")),
        }
        Ok(rx)
    }

    pub async fn control(&self, request: Value, interrupted: Option<Arc<AtomicBool>>) -> Result<Value> {
        let id = uuid::Uuid::new_v4().to_string();
        let (answer, done) = oneshot::channel();
        {
            let mut state = self.state.lock().unwrap();
            if let Some(error) = &state.ended {
                return Err(error.clone());
            }
            state.controls.insert(id.clone(), Control { answer, interrupted });
        }
        let mut pending = Pending {
            conn: self,
            id: &id,
            acknowledged: false,
        };
        let call = async {
            self.writer
                .send(json!({"type":"control_request","request_id":id,"request":request}))
                .await?;
            done.await.map_err(|_| invalid("Claude Code stopped before answering."))
        };
        let result = tokio::time::timeout(Duration::from_secs(15), call)
            .await
            .map_err(|_| invalid("Claude Code did not answer the request."))??;
        pending.acknowledged = true;
        result
    }
}

struct Pending<'a> {
    conn: &'a Connection,
    id: &'a str,
    acknowledged: bool,
}
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if !self.acknowledged {
            // A timed-out permission mode or model change may already have taken
            // effect. Reopen the native session before accepting another turn.
            self.conn.state.lock().unwrap().controls.remove(self.id);
            self.conn.stopped.store(true, Ordering::Release);
            self.conn.supplier.stop();
        }
    }
}

/// Where `frame` goes: to the engine's turn, which a result of its own ends;
/// else between turns, where an `init` begins a turn of Claude Code's own,
/// whose frames from this one on go to it, its receiver sent between turns first.
fn routed(state: &mut Dispatch, frame: &Frame) -> Result<Route> {
    // An init before our command starts belongs to Claude Code's own turn.
    let init = frame.kind == "system" && frame.subtype.as_deref() == Some("init") && frame.parent_tool_use_id.is_none();
    if init && state.between.is_some() && state.turn.as_ref().is_some_and(|t| !t.begun) {
        state.next = state.turn.take();
    }
    if let Some(turn) = &mut state.turn {
        turn.begun |= frame.begins(&turn.prompt);
        turn.grant.observe(frame, &turn.prompt);
        if frame.starts(&turn.prompt) && let Some(id) = &state.expected && turn.live.as_ref() == Some(id) {
            turn.lease = state.thread.as_ref().expect("a hosted command has a thread").lease(id)?;
            state.expected = None;
        }
        if frame.kind != "result" {
            return Ok(Route::Turn(turn.channel.clone()));
        }
        if turn.begun {
            let ended = std::mem::replace(&mut state.turn, state.next.take()).unwrap();
            state.last_ended = ended.live;
            return Ok(Route::Turn(ended.channel));
        }
    }
    let Some(between) = state.between.clone() else { return Ok(Route::Nowhere) };
    if state.turn.is_some() || !init {
        return Ok(Route::Between(between, state.last_ended.clone()));
    }
    let (tx, rx) = mpsc::channel(32);
    state.turn = Some(ActiveTurn { prompt: String::new(), channel: tx.clone(), begun: true, grant: Grant::Denied, live: None, lease: None, stopped: false });
    let _ = between.send(Between::Turn(rx, tx.downgrade()));
    Ok(Route::Turn(tx))
}

async fn read(mut source: Box<dyn FrameSource>, session: String, state: Arc<Mutex<Dispatch>>, writer: Writer) {
    let error = loop {
        let line = match source.next().await {
            Ok(line) => line,
            Err(FrameError::Ended) => break invalid("Claude Code has stopped."),
            Err(FrameError::TooLong) => break invalid("Claude Code sent an oversized message."),
            Err(FrameError::Io(e)) => break invalid(e),
        };
        let frame: Frame = match serde_json::from_slice(&line) {
            Ok(value) => value,
            Err(_) => break invalid("Claude Code sent an invalid stream-json message."),
        };
        if frame.session_id.as_ref().is_some_and(|s| s != &session) {
            break invalid("Claude Code reported a different session.");
        }
        if frame.kind == "control_response" {
            if let Some(reply) = frame.response {
                let cancelled = {
                    let mut state = state.lock().unwrap();
                    let Some(control) = state.controls.remove(&reply.request_id) else {
                        continue;
                    };
                    let mut cancelled = None;
                    let result = if reply.subtype == "success" {
                        if let Some(mark) = control.interrupted {
                            mark.store(true, Ordering::Release);
                            let listed = |turn: &Option<ActiveTurn>| {
                                let cancelled = reply.response["cancelled"].as_array();
                                turn.as_ref().is_some_and(|turn| cancelled.is_some_and(|list| list.iter().any(|id| id.as_str() == Some(&turn.prompt))))
                            };
                            // A turn sent behind one Claude Code began is cancelled where it waits.
                            cancelled = if listed(&state.next) { state.next.take() } else if listed(&state.turn) { state.turn.take() } else { None };
                        }
                        Ok(reply.response)
                    } else {
                        Err(invalid(reply.error.unwrap_or_else(|| "Claude Code refused the request.".into())))
                    };
                    let _ = control.answer.send(result);
                    cancelled
                };
                if let Some(turn) = cancelled {
                    let _ = turn.channel.send(Ok(TurnFrame::Cancelled)).await;
                }
            }
            continue;
        }
        let route = match routed(&mut state.lock().unwrap(), &frame) {
            Ok(route) => route,
            Err(error) => break error,
        };
        let orphan = match route {
            Route::Turn(tx) => tx.send(Ok(TurnFrame::Message(frame))).await.err().and_then(|e| match e.0 {
                Ok(TurnFrame::Message(frame)) => Some(frame),
                _ => None,
            }),
            Route::Between(between, after) => between.send(Between::Frame(frame, after)).err().and_then(|e| if let Between::Frame(frame, _) = e.0 { Some(frame) } else { None }),
            Route::Nowhere => Some(frame),
        };
        if let Some(frame) = orphan
            && frame.kind == "control_request"
            && let Some(id) = frame.request_id
            && let Err(e) = writer.reply(&id, Err(invalid("No active Claude Code turn."))).await
        {
            break e;
        }
    };
    ended(&state, error).await;
}

/// The connection ended with `error`: every control waiting and every turn it routes to is told.
async fn ended(state: &Mutex<Dispatch>, error: EngineError) {
    let tx = {
        let mut state = state.lock().unwrap();
        state.ended = Some(error.clone());
        for (_, request) in state.controls.drain() {
            let _ = request.answer.send(Err(error.clone()));
        }
        [state.turn.take(), state.next.take()]
    };
    for tx in tx.into_iter().flatten() {
        let _ = tx.channel.send(Err(error.clone())).await;
    }
}

#[cfg(test)]
mod attribution_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolPolicy;

    #[test]
    fn only_an_explicit_standard_launch_allows_switching_and_all_start_manual() {
        for policy in [ToolPolicy::Standard, ToolPolicy::ApplicationCatalog] {
            for selected in [true, false] {
                let args = arguments("session", Begin::New, true, "", Launch::for_policy(policy, selected)).unwrap();
                assert!(args.windows(2).any(|w| w == ["--permission-mode", "manual"]));
                assert_eq!(args.contains(&"--allow-dangerously-skip-permissions"), selected && policy == ToolPolicy::Standard);
                assert_eq!(args.contains(&"--restricted"), policy == ToolPolicy::ApplicationCatalog);
            }
        }
    }

    #[test]
    fn only_the_started_command_and_its_first_init_can_confirm_full_access() {
        let start = json!({"type":"command_lifecycle","state":"started","command_uuid":"prompt","session_id":"session"});
        let init = json!({"type":"system","subtype":"init","permissionMode":BYPASS,"session_id":"session"});
        let full = |frames: Vec<Value>| {
            let mut grant = Grant::Waiting;
            for frame in frames {
                grant.observe(&serde_json::from_value(frame).unwrap(), "prompt");
            }
            grant == Grant::Full
        };
        assert!(full(vec![start.clone(), init.clone()]));
        assert!(!full(vec![init.clone()]));
        for (key, value) in [("command_uuid", json!("other")), ("session_id", Value::Null), ("state", json!("queued"))] {
            let mut changed = start.clone();
            changed[key] = value;
            assert!(!full(vec![changed, init.clone()]));
        }
        for (key, value) in [("permissionMode", Value::Null), ("permissionMode", json!("default")), ("session_id", Value::Null), ("parent_tool_use_id", json!("task"))] {
            let mut changed = init.clone();
            changed[key] = value;
            assert!(!full(vec![start.clone(), changed]));
        }
        let lower = json!({"type":"system","subtype":"status","permissionMode":"plan","session_id":"session"});
        assert!(!full(vec![start.clone(), init.clone(), lower, init.clone()]));
        let completed = json!({"type":"command_lifecycle","state":"completed","command_uuid":"prompt"});
        assert!(!full(vec![start, init, completed]));
    }
}
