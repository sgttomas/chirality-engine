//! ACP's newline-delimited JSON-RPC. Responses and preceding updates share one
//! queue, so a fast prompt response cannot overtake its final text or replay.
use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::{Mutex as AsyncMutex, mpsc, watch};

use super::invalid;
use crate::api::{EngineError, Result};
use crate::embedded::probe::{Pipe, SpawnSpec};
use crate::harness::install::Launchable;

const MAX_FRAME: usize = 16 * 1024 * 1024;
pub(super) const SETUP_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
pub(super) struct Frame {
    pub id: Option<Value>,
    pub method: Option<String>,
    #[serde(default)]
    pub params: Value,
    result: Option<Value>,
    error: Option<RpcError>,
}

#[derive(Deserialize)]
struct RpcError {
    code: i64,
    message: String,
}

type Inbox = mpsc::Sender<Result<Frame>>;
#[derive(Default)]
struct Dispatch {
    active: Option<(u64, Inbox)>,
    ended: Option<EngineError>,
}

#[derive(Clone)]
pub(super) struct Writer(Arc<AsyncMutex<Option<ChildStdin>>>);

impl Writer {
    pub async fn send(&self, frame: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&frame).map_err(|e| invalid(e.to_string()))?;
        bytes.push(b'\n');
        let mut out = self.0.lock().await;
        let out = out.as_mut().ok_or_else(|| invalid("Antigravity stopped"))?;
        out.write_all(&bytes).await.map_err(|e| invalid(e.to_string()))?;
        out.flush().await.map_err(|e| invalid(e.to_string()))
    }
    pub async fn cancelled(&self, id: Value) -> Result<()> {
        self.reply(id, json!({"outcome":{"outcome":"cancelled"}})).await
    }
    pub async fn reply(&self, id: Value, result: Value) -> Result<()> {
        self.send(json!({"jsonrpc":"2.0","id":id,"result":result})).await
    }
    pub async fn refuse(&self, id: Value) -> Result<()> {
        self.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unsupported client method"}}))
            .await
    }
}

pub(super) struct Connection {
    stop: watch::Sender<bool>,
    reaped: watch::Receiver<bool>,
    pub writer: Writer,
    state: Arc<Mutex<Dispatch>>,
    next: AtomicU64,
}

impl Connection {
    pub fn start(launch: Launchable, cwd: &Path, agent: Option<&str>) -> Result<Self> {
        let mut args = vec![OsStr::new("acp")];
        if let Some(name) = agent {
            args.extend([OsStr::new("--agent"), OsStr::new(name)]);
        }
        let spec = SpawnSpec { args: &args, current_dir: Some(cwd), stdin: Pipe::Piped, stdout: Pipe::Piped, lease: launch.lease.as_ref(), ..SpawnSpec::default() };
        let mut child = launch.anchor.spawn(&spec).map_err(|e| invalid(format!("Cannot start {}: {e}", launch.path.display())))?;
        // The lease is held until the child is reaped.
        let lease = launch.lease;
        let stdout = child.stdout.take().expect("piped stdout");
        let writer = Writer(Arc::new(AsyncMutex::new(child.stdin.take())));
        let state = Arc::new(Mutex::new(Dispatch::default()));
        tokio::spawn(read(BufReader::new(stdout), state.clone(), writer.clone()));
        let (stop, mut stopping) = watch::channel(false);
        let (finished, reaped) = watch::channel(false);
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {},
                // The last sender also closes when setup is cancelled or times out.
                _ = stopping.changed() => {
                    let _ = child.start_kill();
                    let _ = child.wait().await;
                }
            }
            drop(lease);
            finished.send_replace(true);
        });
        Ok(Self {
            stop,
            reaped,
            writer,
            state,
            next: AtomicU64::new(1),
        })
    }

    /// The engine admits one configuration change, replay or prompt on this
    /// connection at once. Stop and permission responses write independently.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        started: impl FnOnce() + Send,
        mut update: impl FnMut(Frame) -> Result<()> + Send,
    ) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, mut rx) = mpsc::channel(32);
        {
            let mut state = self.state.lock().unwrap();
            if let Some(e) = &state.ended {
                return Err(e.clone());
            }
            if state.active.is_some() {
                return Err(invalid("Antigravity already has a request in progress"));
            }
            state.active = Some((id, tx));
        }
        let _active = Active(&self.state, id);
        self.writer
            .send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await?;
        started();
        while let Some(frame) = rx.recv().await {
            let frame = frame?;
            if frame.method.is_some() {
                if let Err(error) = update(frame) {
                    self.close().await;
                    return Err(error);
                }
            } else if frame.id.as_ref().and_then(Value::as_u64) == Some(id) {
                if let Some(error) = frame.error {
                    return Err(if error.code == -32000 && error.message.to_lowercase().contains("authenticat") {
                        invalid("Sign in with agy acp --login in a terminal, then try again.")
                    } else {
                        invalid(error.message)
                    });
                }
                return frame
                    .result
                    .ok_or_else(|| invalid(format!("Antigravity returned no result for {method}")));
            }
        }
        Err(invalid("Antigravity stopped"))
    }

    pub async fn setup(&self, method: &str, params: Value, update: impl FnMut(Frame) -> Result<()> + Send) -> Result<Value> {
        tokio::time::timeout(SETUP_TIMEOUT, self.call(method, params, || {}, update))
            .await
            .map_err(|_| invalid(format!("Antigravity did not answer {method}")))?
    }

    /// Resolves once the child has been reaped.
    pub fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        let mut reaped = self.reaped.clone();
        Box::pin(async move {
            let _ = reaped.wait_for(|done| *done).await;
        })
    }

    pub fn alive(&self) -> bool {
        self.state.lock().unwrap().ended.is_none()
    }

    pub async fn close(&self) {
        // Give the agent EOF to flush its session. If its input is blocked
        // or it does not exit, the supervisor kills and reaps it.
        let mut reaped = self.reaped.clone();
        let eof = async {
            self.writer.0.lock().await.take();
            let _ = reaped.wait_for(|done| *done).await;
        };
        if tokio::time::timeout(Duration::from_secs(2), eof).await.is_err() {
            self.stop.send_replace(true);
            let _ = reaped.wait_for(|done| *done).await;
        }
    }
}

struct Active<'a>(&'a Mutex<Dispatch>, u64);
impl Drop for Active<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock().unwrap();
        if state.active.as_ref().is_some_and(|(id, _)| *id == self.1) {
            state.active = None;
        }
    }
}

async fn read(mut reader: impl AsyncBufRead + Unpin, state: Arc<Mutex<Dispatch>>, writer: Writer) {
    let error = loop {
        let frame = match next_frame(&mut reader).await {
            Ok(f) => f,
            Err(e) => break e,
        };
        let recipient = {
            let mut state = state.lock().unwrap();
            let target = state.active.as_ref().map(|(_, tx)| tx.clone());
            let complete = state
                .active
                .as_ref()
                .is_some_and(|(id, _)| frame.method.is_none() && frame.id.as_ref().and_then(Value::as_u64) == Some(*id));
            if complete {
                state.active = None;
            }
            target
        };
        let unsent = match recipient {
            Some(tx) => tx.send(Ok(frame)).await.err().and_then(|e| e.0.ok()),
            None => Some(frame),
        };
        // Never grant a request for a turn the engine cannot present.
        if let Some(Frame {
            method: Some(method),
            id: Some(id),
            ..
        }) = unsent
        {
            let answer = if method == "session/request_permission" {
                writer.cancelled(id).await
            } else if method == "elicitation/create" {
                writer.reply(id, json!({"action":"cancel"})).await
            } else {
                writer.refuse(id).await
            };
            if let Err(error) = answer {
                break error;
            }
        }
    };
    let recipient = {
        let mut state = state.lock().unwrap();
        state.ended = Some(error.clone());
        state.active.take()
    };
    if let Some((_, tx)) = recipient {
        let _ = tx.send(Err(error)).await;
    }
}

async fn next_frame(reader: &mut (impl AsyncBufRead + Unpin)) -> Result<Frame> {
    let mut bytes = Vec::new();
    loop {
        let available = reader.fill_buf().await.map_err(|e| invalid(e.to_string()))?;
        if available.is_empty() {
            return Err(invalid("Antigravity stopped"));
        }
        let newline = available.iter().position(|b| *b == b'\n');
        let n = newline.unwrap_or(available.len());
        if bytes.len() + n > MAX_FRAME {
            return Err(invalid("Antigravity sent an oversized ACP frame"));
        }
        bytes.extend_from_slice(&available[..n]);
        reader.consume(n + usize::from(newline.is_some()));
        if newline.is_some() {
            if bytes.iter().all(u8::is_ascii_whitespace) {
                bytes.clear();
                continue;
            }
            if bytes.starts_with(b"Open the following link to authenticate the ACP server:") {
                return Err(invalid("Sign in with agy acp --login in a terminal, then try again."));
            }
            return serde_json::from_slice(&bytes).map_err(|_| invalid("Antigravity sent an invalid ACP frame"));
        }
    }
}
