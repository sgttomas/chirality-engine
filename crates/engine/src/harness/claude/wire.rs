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
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot, watch};

use super::invalid;
use crate::embedded::probe::{Pipe, SpawnSpec};
use crate::harness::install::Launchable;
use crate::{EngineError, ClaudeToolPolicy, Result};

#[derive(Deserialize)]
pub(super) struct Frame {
    #[serde(rename = "type")]
    pub kind: String,
    pub subtype: Option<String>,
    #[serde(rename = "permissionMode")]
    pub permission_mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub session_id: Option<String>,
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
}

#[derive(Deserialize)]
pub(super) struct Reply {
    request_id: String,
    subtype: String,
    error: Option<String>,
    #[serde(default)]
    response: Value,
}

#[derive(Clone)]
pub(super) struct Writer(Arc<AsyncMutex<Option<ChildStdin>>>);
impl Writer {
    pub async fn send(&self, value: Value) -> Result<()> {
        let mut data = serde_json::to_vec(&value).map_err(invalid)?;
        data.push(b'\n');
        let mut writer = self.0.lock().await;
        let stdin = writer.as_mut().ok_or_else(|| invalid("Claude Code has stopped."))?;
        stdin.write_all(&data).await.map_err(invalid)?;
        stdin.flush().await.map_err(invalid)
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
pub(super) enum TurnFrame {
    Message(Frame),
    /// The CLI withdrew the queued user message before a turn began.
    Cancelled,
}

struct ActiveTurn {
    prompt: String,
    channel: mpsc::Sender<Result<TurnFrame>>,
}

#[derive(Default)]
struct Dispatch {
    controls: HashMap<String, Control>,
    turn: Option<ActiveTurn>,
    ended: Option<EngineError>,
}
pub(super) struct Connection {
    state: Arc<Mutex<Dispatch>>,
    stop: watch::Sender<bool>,
    reaped: watch::Receiver<bool>,
    pub writer: Writer,
}

impl Connection {
    pub fn start(launch: Launchable, cwd: &Path, id: &str, resume: bool, app_tools: bool, policy: ClaudeToolPolicy) -> Result<Self> {
        let mut args: Vec<&OsStr> = Vec::new();
        let mut env: Vec<(&OsStr, Option<&OsStr>)> = Vec::new();
        if app_tools {
            // The MCP endpoint and its authorization header arrive in initialize on stdin.
            args.push(OsStr::new("--await-initialize"));
        }
        if policy == ClaudeToolPolicy::ApplicationCatalog {
            if !app_tools {
                return Err(invalid("Claude Code needs an application tool catalog for restricted mode."));
            }
            args.extend(["--restricted", "--tools", "", "--strict-mcp-config"].map(OsStr::new));
            env.push((OsStr::new("ENABLE_TOOL_SEARCH"), Some(OsStr::new("false"))));
        }
        if launch.managed() {
            // A managed version changes only when the person updates it.
            env.push((OsStr::new("DISABLE_AUTOUPDATER"), Some(OsStr::new("1"))));
        }
        args.extend(
            [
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
                if resume { "--resume" } else { "--session-id" },
                id,
            ]
            .map(OsStr::new),
        );
        let spec = SpawnSpec { args: &args, env: &env, current_dir: Some(cwd), stdin: Pipe::Piped, stdout: Pipe::Piped, lease: launch.lease.as_ref(), ..SpawnSpec::default() };
        let mut child = launch.anchor.spawn(&spec).map_err(|e| invalid(format!("Cannot start {}: {e}", launch.path.display())))?;
        // The lease is held until the child is reaped.
        let lease = launch.lease;
        let writer = Writer(Arc::new(AsyncMutex::new(child.stdin.take())));
        let stdout = child.stdout.take().expect("piped stdout");
        let state = Arc::new(Mutex::new(Dispatch::default()));
        tokio::spawn(read(stdout, id.to_owned(), state.clone(), writer.clone()));
        let (stop, mut stopping) = watch::channel(false);
        let (finished, reaped) = watch::channel(false);
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait()=>{},
                _ = stopping.changed()=>{let _=child.start_kill(); let _=child.wait().await;}
            }
            drop(lease);
            finished.send_replace(true);
        });
        Ok(Self {
            state,
            stop,
            reaped,
            writer,
        })
    }
    /// Resolves once the child has been reaped.
    pub fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        let mut reaped = self.reaped.clone();
        Box::pin(async move {
            let _ = reaped.wait_for(|done| *done).await;
        })
    }

    pub fn alive(&self) -> bool {
        self.state.lock().unwrap().ended.is_none() && !*self.reaped.borrow() && !*self.stop.borrow()
    }
    pub async fn close(&self) {
        let mut reaped = self.reaped.clone();
        let graceful = async {
            self.writer.0.lock().await.take();
            let _ = reaped.wait_for(|done| *done).await;
        };
        if tokio::time::timeout(Duration::from_secs(2), graceful).await.is_err() {
            self.stop.send_replace(true);
            let _ = reaped.wait_for(|done| *done).await;
        }
    }

    pub fn turn(&self, prompt: &str) -> Result<mpsc::Receiver<Result<TurnFrame>>> {
        let mut state = self.state.lock().unwrap();
        if let Some(error) = &state.ended {
            return Err(error.clone());
        }
        if state.turn.is_some() {
            return Err(invalid("Claude Code is already running a turn."));
        }
        let (tx, rx) = mpsc::channel(32);
        state.turn = Some(ActiveTurn {
            prompt: prompt.to_owned(),
            channel: tx,
        });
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
            self.conn.stop.send_replace(true);
        }
    }
}

async fn read(stdout: ChildStdout, session: String, state: Arc<Mutex<Dispatch>>, writer: Writer) {
    let mut input = BufReader::new(stdout);
    let mut line = Vec::new();
    let error = loop {
        const MAX: u64 = 16 * 1024 * 1024;
        line.clear();
        match (&mut input).take(MAX + 1).read_until(b'\n', &mut line).await {
            Ok(0) => break invalid("Claude Code has stopped."),
            Ok(n) if n as u64 > MAX => break invalid("Claude Code sent an oversized message."),
            Ok(_) => {}
            Err(e) => break invalid(e),
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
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
                            if let Some(turn) = &state.turn
                                && reply.response["cancelled"]
                                    .as_array()
                                    .is_some_and(|list| list.iter().any(|id| id.as_str() == Some(&turn.prompt)))
                            {
                                cancelled = state.turn.take();
                            }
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
        let tx = {
            let mut state = state.lock().unwrap();
            if frame.kind == "result" {
                state.turn.take().map(|turn| turn.channel)
            } else {
                state.turn.as_ref().map(|turn| turn.channel.clone())
            }
        };
        let orphan = match tx {
            Some(tx) => tx.send(Ok(TurnFrame::Message(frame))).await.err().and_then(|e| match e.0 {
                Ok(TurnFrame::Message(frame)) => Some(frame),
                _ => None,
            }),
            None => Some(frame),
        };
        if let Some(frame) = orphan
            && frame.kind == "control_request"
            && let Some(id) = frame.request_id
        {
            if let Err(e) = writer.reply(&id, Err(invalid("No active Claude Code turn."))).await {
                break e;
            }
        }
    };
    let tx = {
        let mut state = state.lock().unwrap();
        state.ended = Some(error.clone());
        for (_, request) in state.controls.drain() {
            let _ = request.answer.send(Err(error.clone()));
        }
        state.turn.take()
    };
    if let Some(tx) = tx {
        let _ = tx.channel.send(Err(error)).await;
    }
}
