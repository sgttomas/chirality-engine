//! A host for contained sessions in tests: the frame transport as channels,
//! a supplier with no process behind it, a catalog, and Codex's MCP client
//! played against the session's tool plane.

#![allow(dead_code, reason = "each test binary that includes this module uses part of it")]

pub mod claude_live;
pub mod live;
pub mod recorded;


use std::sync::{Arc, Mutex};

use chirality_engine_adapters::codex::contained::{ApprovalPolicy, ContainedCodex, ContainedConfig, ContainedEvents, SandboxMode, ThreadOptions, ThreadPolicy};
use chirality_engine_adapters::contained::{Catalog, ContainedEvent, ContainedLimits, TerminationCause};
use chirality_engine_adapters::frames::{FrameError, FrameSink, FrameSource, Frames, Supplier};
use chirality_engine_adapters::mcp::RawToolCall;
use chirality_engine_anchor::{Double, SupervisedChild};
use chirality_engine_core::api::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

/// The longest a test waits on the session: one that never answers fails, not hangs.
pub const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// `future`'s output, or a failure naming `what` once [`WAIT`] has passed.
pub async fn bounded<T>(what: &str, future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(WAIT, future).await.unwrap_or_else(|_| panic!("{what}: nothing within {WAIT:?}"))
}

pub const LIMITS: ContainedLimits = ContainedLimits {
    pending_calls: 16,
    calls_per_turn: 1024,
    calls: 1024,
    argument_bytes: 65_536,
    response_bytes: 65_536,
    event_bytes: 256 * 1024,
    catalog_bytes: 128 * 1024,
    connections: 4,
};

pub const NAMESPACE: &str = "contained";

/// The host's side of the frame transport.
pub struct Host {
    pub to_session: mpsc::Sender<Vec<u8>>,
    pub from_session: mpsc::Receiver<Vec<u8>>,
    pub process: Double,
}

pub struct Source(pub mpsc::Receiver<Vec<u8>>);

#[async_trait::async_trait]
impl FrameSource for Source {
    async fn next(&mut self) -> std::result::Result<Vec<u8>, FrameError> {
        self.0.recv().await.ok_or(FrameError::Ended)
    }

    fn ready_len(&self) -> Option<usize> {
        Some(self.0.len())
    }
}

pub struct Sink(pub Mutex<Option<mpsc::Sender<Vec<u8>>>>);

#[async_trait::async_trait]
impl FrameSink for Sink {
    async fn send(&self, frame: &[u8]) -> std::result::Result<(), FrameError> {
        let sender = self.0.lock().unwrap().clone().ok_or(FrameError::Ended)?;
        sender.send(frame.to_vec()).await.map_err(|_| FrameError::Ended)
    }

    async fn close(&self) {
        self.0.lock().unwrap().take();
    }
}

/// The transport, and the host's ends of it.
pub fn frames() -> (Frames, Host) {
    let (to_session, from_host) = mpsc::channel(256);
    let (to_host, from_session) = mpsc::channel(256);
    let (child, process) = SupervisedChild::double().unwrap();
    let frames = Frames { source: Box::new(Source(from_host)), sink: Arc::new(Sink(Mutex::new(Some(to_host)))), supplier: Supplier::new(child.stop_handle(), None) };
    (frames, Host { to_session, from_session, process })
}

/// The tool each catalog has.
pub fn tool(name: &str) -> AppTool {
    AppTool { name: name.into(), description: format!("{name} the model."), input_schema: json!({"type": "object"}), approval: ToolApproval::PreApproved }
}

/// A catalog of `solve` and `observe`, answering each call with its arguments.
pub fn catalog() -> Catalog {
    let namespace = ToolNamespace { name: NAMESPACE.into(), description: "Contained tools.".into(), tools: vec![tool("solve"), tool("observe")] };
    Catalog { namespace, handler: Arc::new(|call: RawToolCall| Box::pin(async move { ToolOutput::text(format!("{} {}", call.tool, call.arguments.get())) })) }
}

/// The project every scripted session runs under.
pub const PROJECT: &str = "project-7";

pub fn config(frames: Frames, catalog: Catalog) -> ContainedConfig {
    ContainedConfig { frames, work_dir: "/scratch/work".into(), catalog, limits: LIMITS, project: ProjectId(PROJECT.into()) }
}

pub fn options() -> ThreadOptions {
    ThreadOptions { model: None, provider: None, base_instructions: None, policy: ThreadPolicy { sandbox: SandboxMode::ReadOnly, approval: ApprovalPolicy::Never } }
}

impl Host {
    pub async fn written(&mut self) -> Value {
        let frame = bounded("a frame from the session", self.from_session.recv()).await.expect("a frame from the session");
        serde_json::from_slice(&frame).unwrap()
    }

    pub async fn feed(&self, frame: impl Into<String>) {
        bounded("the session takes a frame", self.to_session.send(frame.into().into_bytes())).await.unwrap();
    }

    /// Feeds `frame` and returns once the session has taken it: it handles a
    /// frame under its locks as it takes it, so what the frame did is done.
    pub async fn feed_taken(&self, frame: impl Into<String>) {
        self.feed(frame).await;
        bounded("the session takes the frame fed", async {
            while self.to_session.capacity() < self.to_session.max_capacity() && !self.to_session.is_closed() {
                tokio::task::yield_now().await;
            }
        })
        .await;
    }

    pub async fn note(&self, method: &str, params: Value) {
        self.feed(json!({"method": method, "params": params}).to_string()).await;
    }

    /// Replies to the next request the session writes with `result`.
    pub async fn reply(&mut self, result: Value) -> Value {
        let request = self.written().await;
        self.feed(json!({"id": request["id"], "result": result}).to_string()).await;
        request
    }
}

/// The thread the scripted Codex holds.
pub const THREAD: &str = "thread-1";

/// A session connected, remote control `Disabled`, its thread held; the
/// `thread/start` it wrote.
pub async fn opened(catalog: Catalog) -> (ContainedCodex, ContainedEvents, Host, Value) {
    let (frames, mut host) = frames();
    let (session, mut events) = ContainedCodex::new(config(frames, catalog)).unwrap();
    let connect = async {
        let request = host.reply(json!({})).await;
        assert_eq!(request["method"], "initialize");
        assert_eq!(host.written().await, json!({"method": "initialized"}));
    };
    let (connected, ()) = tokio::join!(session.connect(), connect);
    connected.unwrap();
    host.note("remoteControl/status/changed", json!({"status": "disabled"})).await;
    let open = async {
        let start = host.written().await;
        host.feed(json!({"id": start["id"], "result": {"thread": {"id": THREAD, "ephemeral": true, "environments": []}, "model": "m", "modelProvider": "p", "cwd": "/scratch/work"}}).to_string()).await;
        start
    };
    let options = options();
    let (opened, start) = tokio::join!(session.open_thread(&options), open);
    assert_eq!(opened.unwrap().thread.0, THREAD);
    assert_eq!(bounded("remote control's status", events.recv()).await, Some(ContainedEvent::RemoteControl { status: chirality_engine_adapters::contained::RemoteControl::Disabled }));
    (session, events, host, start)
}

/// Starts turn `turn`.
pub async fn turn(session: &ContainedCodex, host: &mut Host, turn: &str) {
    let reply = async {
        let start = host.written().await;
        assert_eq!(start["method"], "turn/start");
        host.feed(json!({"id": start["id"], "result": {"turn": {"id": turn, "status": "inProgress", "items": []}}}).to_string()).await;
    };
    let (started, ()) = tokio::join!(session.send_text("go"), reply);
    assert_eq!(started.unwrap().0, turn);
}

/// The cause `Closed` carries; a session that never closes fails, not hangs.
pub async fn closed(events: &mut ContainedEvents) -> TerminationCause {
    let closed = async {
        loop {
            match events.recv().await {
                Some(ContainedEvent::Closed { cause }) => return cause,
                Some(_) => {}
                None => panic!("no Closed event"),
            }
        }
    };
    bounded("the session closed", closed).await
}

// ---------- Codex's MCP client ----------

/// The tool plane as a `thread/start` named it.
#[derive(Clone)]
pub struct Plane {
    pub url: String,
    pub authorization: String,
}

impl Plane {
    pub fn of(start: &Value) -> Plane {
        let servers = start["params"]["config"]["mcp_servers"].as_object().unwrap();
        assert_eq!(servers.len(), 1, "one MCP server: {start}");
        let server = &servers[NAMESPACE];
        Plane { url: server["url"].as_str().unwrap().into(), authorization: server["http_headers"]["Authorization"].as_str().unwrap().into() }
    }

    /// Posts `body` as Codex does, and reads the status and JSON answer;
    /// status 0 when the connection fails or ends first.
    pub async fn post(&self, body: &str) -> (u16, Value) {
        bounded("the tool plane's answer", self.exchange("POST", "", body)).await.unwrap_or((0, Value::Null))
    }

    pub fn claude(init: &Value) -> Plane {
        let servers = init["request"]["mcpServers"].as_object().unwrap();
        assert_eq!(servers.len(), 1);
        let server = &servers[NAMESPACE];
        Plane { url: server["url"].as_str().unwrap().into(), authorization: server["headers"]["Authorization"].as_str().unwrap().into() }
    }

    pub async fn recorded(&self, entry: &Value) -> (u16, Value) {
        let headers: String = entry["headers"].as_array().into_iter().flatten().map(|h| format!("{}\r\n", h.as_str().unwrap())).collect();
        let method = entry["method"].as_str().unwrap();
        let body = if method == "GET" {
            assert_eq!(entry["body_bytes"], 0);
            String::new()
        } else {
            entry["request"].to_string()
        };
        bounded("recorded request", self.exchange(method, &headers, &body)).await.unwrap_or((0, Value::Null))
    }

    async fn exchange(&self, method: &str, headers: &str, body: &str) -> std::io::Result<(u16, Value)> {
        let rest = self.url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_at(rest.find('/').unwrap());
        let mut stream = TcpStream::connect(host).await?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            self.authorization,
            body.len()
        );
        stream.write_all(request.as_bytes()).await?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        let status = line.split_ascii_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut length = 0;
        loop {
            line.clear();
            if reader.read_line(&mut line).await? == 0 || line == "\r\n" {
                break;
            }
            if let Some((key, value)) = line.split_once(':')
                && key.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse().unwrap();
            }
        }
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes).await?;
        Ok((status, if length == 0 { Value::Null } else { serde_json::from_slice(&bytes).unwrap() }))
    }

    pub async fn rpc(&self, id: i64, method: &str, params: Value) -> Value {
        let (status, value) = self.post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()).await;
        assert_eq!(status, 200, "{value}");
        value
    }

    /// Codex's own call of `tool`, as 0.174.0 makes it.
    pub async fn call(&self, id: i64, tool: &str, arguments: Value) -> Value {
        self.rpc(id, "tools/call", json!({"name": tool, "arguments": arguments, "_meta": {"progressToken": id}})).await
    }
}

// ---------- transports that fail ----------

/// A source playing what a test gives it, errors included. Frames put
/// [`Scripting::behind`] wake no one: only a poll that does not wait (the
/// drain), or one the next fed frame wakes, finds them, first.
/// What a scripted source has ready that wakes no one.
pub type Behind = Arc<Mutex<std::collections::VecDeque<std::result::Result<Vec<u8>, FrameError>>>>;

/// What a scripted source says it has ready, when a test sets it.
pub type Report = Arc<Mutex<Option<Option<usize>>>>;

pub struct Scripted(pub mpsc::Receiver<std::result::Result<Vec<u8>, FrameError>>, pub Behind, pub Report);

impl FrameSource for Scripted {
    fn next<'a, 'b>(&'a mut self) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::result::Result<Vec<u8>, FrameError>> + Send + 'b>>
    where
        'a: 'b,
        Self: 'b,
    {
        Box::pin(std::future::poll_fn(move |cx| {
            if let Some(frame) = self.1.lock().unwrap().pop_front() {
                return std::task::Poll::Ready(frame);
            }
            self.0.poll_recv(cx).map(|frame| frame.unwrap_or(Err(FrameError::Ended)))
        }))
    }

    /// What is queued, or what the test set.
    fn ready_len(&self) -> Option<usize> {
        let set = *self.2.lock().unwrap();
        set.unwrap_or_else(|| Some(self.1.lock().unwrap().len() + self.0.len()))
    }
}

/// A sink that takes `takes` frames, then fails each, or waits forever when `hangs`.
pub struct Failing {
    pub taken: Mutex<Vec<Vec<u8>>>,
    pub takes: usize,
    pub hangs: bool,
    /// Frames it was asked to send and did not take.
    pub refused: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl FrameSink for Failing {
    async fn send(&self, frame: &[u8]) -> std::result::Result<(), FrameError> {
        let took = {
            let mut taken = self.taken.lock().unwrap();
            let takes = taken.len() < self.takes;
            if takes {
                taken.push(frame.to_vec());
            }
            takes
        };
        if took {
            return Ok(());
        }
        self.refused.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.hangs {
            std::future::pending::<()>().await;
        }
        Err(FrameError::Io(std::io::Error::other("the supplier's input is gone")))
    }

    async fn close(&self) {}
}

pub struct Scripting {
    pub to_session: mpsc::Sender<std::result::Result<Vec<u8>, FrameError>>,
    pub behind: Behind,
    pub report: Report,
    pub sink: Arc<Failing>,
    pub process: Double,
}

/// A transport over [`Scripted`] and [`Failing`].
pub fn scripted(takes: usize, hangs: bool) -> (Frames, Scripting) {
    let (to_session, from_host) = mpsc::channel(256);
    let behind = Behind::default();
    let sink = Arc::new(Failing { taken: Mutex::new(Vec::new()), takes, hangs, refused: Default::default() });
    let (child, process) = SupervisedChild::double().unwrap();
    let report = Report::default();
    let frames = Frames { source: Box::new(Scripted(from_host, behind.clone(), report.clone())), sink: sink.clone(), supplier: Supplier::new(child.stop_handle(), None) };
    (frames, Scripting { to_session, behind, report, sink, process })
}

impl Scripting {
    /// The frames the sink took, as JSON.
    pub fn taken(&self) -> Vec<Value> {
        self.sink.taken.lock().unwrap().iter().map(|f| serde_json::from_slice(f).unwrap()).collect()
    }

    pub async fn feed(&self, frame: impl Into<String>) {
        bounded("the session takes a frame", self.to_session.send(Ok(frame.into().into_bytes()))).await.unwrap();
    }

    /// Puts `frame` where only a poll that does not wait finds it.
    pub fn queue_behind(&self, frame: impl Into<String>) {
        self.behind.lock().unwrap().push_back(Ok(frame.into().into_bytes()));
    }

    /// Puts the source's `error` where only a poll that does not wait finds it.
    pub fn fail_behind(&self, error: FrameError) {
        self.behind.lock().unwrap().push_back(Err(error));
    }

    pub async fn fail(&self, error: FrameError) {
        bounded("the session takes an error", self.to_session.send(Err(error))).await.unwrap();
    }

    /// Waits until the session has asked for `n` frames to be sent.
    pub async fn sent(&self, n: usize) -> Value {
        for _ in 0..2000 {
            if let Some(frame) = self.taken().get(n - 1) {
                return frame.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        panic!("the session sent no frame {n}: {:?}", self.taken());
    }
}
