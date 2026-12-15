//! ACP's newline-delimited JSON-RPC. Responses and preceding updates share one
//! queue, so a fast prompt response cannot overtake its final text or replay.
use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::invalid;
use crate::api::{EngineError, Result};
use crate::frames::{self, FrameError, FrameSink, FrameSource, Frames, Supplier};
use crate::installed::Launchable;
use chirality_engine_anchor::{Pipe, SpawnSpec};

pub const MAX_FRAME: usize = 16 * 1024 * 1024;
pub(super) const SETUP_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
pub struct Frame {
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
pub struct Writer(pub Arc<dyn FrameSink>);

impl Writer {
    pub async fn send(&self, frame: Value) -> Result<()> {
        let bytes = serde_json::to_vec(&frame).map_err(|e| invalid(e.to_string()))?;
        self.0.send(&bytes).await.map_err(|error| match error {
            FrameError::Io(error) => invalid(error.to_string()),
            _ => invalid("Antigravity stopped"),
        })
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

pub struct Connection {
    supplier: Supplier,
    pub writer: Writer,
    state: Arc<Mutex<Dispatch>>,
    next: AtomicU64,
}

/// Launches `agy acp`, and gives its frames.
pub fn launch(launch: Launchable, cwd: &Path, agent: Option<&str>) -> Result<Frames> {
    let mut args = vec![OsStr::new("acp")];
    if let Some(name) = agent {
        args.extend([OsStr::new("--agent"), OsStr::new(name)]);
    }
    let spec = SpawnSpec { args: &args, current_dir: Some(cwd), stdin: Pipe::Piped, stdout: Pipe::Piped, lease: launch.lease.as_ref(), ..SpawnSpec::default() };
    let child = launch.anchor.spawn(&spec).map_err(|e| invalid(format!("Cannot start {}: {e}", launch.path.display())))?;
    Ok(frames::piped(child, launch.lease, MAX_FRAME))
}

impl Connection {
    /// A connection over Antigravity's frames.
    pub fn over(frames: Frames) -> Self {
        let Frames { source, sink, supplier } = frames;
        let writer = Writer(sink);
        let state = Arc::new(Mutex::new(Dispatch::default()));
        tokio::spawn(read(source, state.clone(), writer.clone()));
        Self { supplier, writer, state, next: AtomicU64::new(1) }
    }

    /// The engine admits one configuration change, replay or prompt on this
    /// connection at once. Stop and permission responses write independently.
    /// Each frame is taken in once `room` says the core has room for what it says.
    pub async fn call<R: Future<Output = ()> + Send>(
        &self,
        method: &str,
        params: Value,
        started: impl FnOnce() + Send,
        room: impl Fn() -> R + Send,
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
            room().await;
            let frame = frame?;
            if frame.method.is_some() {
                if let Err(error) = update(frame) {
                    self.close().await;
                    return Err(error);
                }
            } else if frame.id.as_ref().and_then(Value::as_u64) == Some(id) {
                if let Some(error) = frame.error {
                    return Err(if error.code == -32000 && error.message.to_lowercase().contains("authenticat") {
                        invalid("Sign in to Antigravity in Harnesses, then try again.")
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
        tokio::time::timeout(SETUP_TIMEOUT, self.call(method, params, || {}, || std::future::ready(()), update))
            .await
            .map_err(|_| invalid(format!("Antigravity did not answer {method}")))?
    }

    /// Resolves once the child has been reaped.
    pub fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        self.supplier.reaped()
    }

    pub fn alive(&self) -> bool {
        self.state.lock().unwrap().ended.is_none() && !self.supplier.is_reaped()
    }

    /// Gives the agent the end of its input to flush its session. If its
    /// input is blocked or it does not exit, its supervisor ends and reaps it.
    pub async fn close(&self) {
        self.supplier.end(self.writer.0.close()).await;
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

async fn read(mut source: Box<dyn FrameSource>, state: Arc<Mutex<Dispatch>>, writer: Writer) {
    let error = loop {
        let frame = match next_frame(source.as_mut()).await {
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

async fn next_frame(source: &mut dyn FrameSource) -> Result<Frame> {
    let bytes = match source.next().await {
        Ok(bytes) => bytes,
        Err(FrameError::Ended) => return Err(invalid("Antigravity stopped")),
        Err(FrameError::TooLong) => return Err(invalid("Antigravity sent an oversized ACP frame")),
        Err(FrameError::Io(e)) => return Err(invalid(e.to_string())),
    };
    if bytes.starts_with(b"Open the following link to authenticate the ACP server:") {
        return Err(invalid("Sign in to Antigravity in Harnesses, then try again."));
    }
    serde_json::from_slice(&bytes).map_err(|_| invalid("Antigravity sent an invalid ACP frame"))
}

#[cfg(test)]
#[tokio::test]
async fn either_process_exit_or_end_of_output_makes_a_session_unavailable() {
    use crate::port_tests::within;
    use chirality_engine_anchor::SupervisedChild;

    for exit_first in [true, false] {
        let (child, double) = SupervisedChild::double().unwrap();
        let conn = Connection::over(frames::piped(child, None, MAX_FRAME));
        assert!(conn.alive());
        if exit_first {
            double.exit(0);
            within(conn.exited()).await;
            assert!(conn.state.lock().unwrap().ended.is_none(), "the output pipe is still open");
        } else {
            drop(double.stdout);
            within(async {
                while conn.state.lock().unwrap().ended.is_none() {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            assert!(!conn.supplier.is_reaped());
        }
        assert!(!conn.alive());
        conn.supplier.stop();
        within(conn.exited()).await;
    }
}
