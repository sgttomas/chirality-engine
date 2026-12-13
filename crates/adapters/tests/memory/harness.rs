//! The host of a measured contained session: its frames as channels, made
//! and read as the host; Codex's MCP client on a host thread of its own; the
//! session's own methods run on the runtime's workers, where they count.

use std::future::Future;
use std::pin::Pin;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::task::Poll;

use chirality_engine_adapters::codex::contained::{ApprovalPolicy, ContainedCodex, ContainedConfig, SandboxMode, ThreadOptions, ThreadPolicy};
use chirality_engine_adapters::contained::{Catalog, ContainedError, ContainedEvent, ContainedLimits, RemoteControl, TerminationCause};
use chirality_engine_adapters::frames::{FrameError, FrameSink, FrameSource, Frames, Supplier};
use chirality_engine_adapters::mcp::RawToolCall;
use chirality_engine_core::api::{AppTool, ToolApproval, ToolFuture, ToolNamespace, ToolOutput};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};

use super::meter::{self, adopt, host};

pub const THREAD: &str = "thread-1";
pub const NAMESPACE: &str = "contained";

pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The longest a scenario waits on the session: one that never answers fails, not hangs.
const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// `future`'s output, or a failure naming `what` once [`WAIT`] has passed.
pub async fn bounded<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(WAIT, future).await.unwrap_or_else(|_| host(|| panic!("{what}: nothing within {WAIT:?}")))
}

/// The host's source: each frame the session's once it takes it. Frames put
/// [`Host::behind`] wake no one: only a poll that does not wait (the drain)
/// finds them, first.
struct Source(mpsc::Receiver<Vec<u8>>, Arc<Mutex<VecDeque<Vec<u8>>>>);

impl FrameSource for Source {
    fn next<'a, 'b>(&'a mut self) -> Fut<'b, Result<Vec<u8>, FrameError>>
    where
        'a: 'b,
        Self: 'b,
    {
        host(|| {
            Box::pin(std::future::poll_fn(move |cx| {
                let behind = host(|| self.1.lock().unwrap().pop_front());
                let frame = match behind {
                    Some(frame) => frame,
                    None => match self.0.poll_recv(cx) {
                        Poll::Ready(Some(frame)) => frame,
                        Poll::Ready(None) => return Poll::Ready(Err(FrameError::Ended)),
                        Poll::Pending => return Poll::Pending,
                    },
                };
                adopt(frame.as_ptr(), frame.capacity());
                Poll::Ready(Ok(frame))
            }))
        })
    }
}

/// The host's sink: each frame copied as the host; the frames it could not
/// take, counted.
struct Sink(Mutex<Option<mpsc::Sender<Vec<u8>>>>, Arc<AtomicUsize>);

impl FrameSink for Sink {
    fn send<'a, 'b, 'c>(&'a self, frame: &'b [u8]) -> Fut<'c, Result<(), FrameError>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        host(|| {
            let sent = self.0.lock().unwrap().as_ref().map(|to| to.try_send(frame.to_vec()).is_ok());
            if sent != Some(true) {
                self.1.fetch_add(1, SeqCst);
            }
            Box::pin(async move {
                match sent {
                    Some(true) => Ok(()),
                    _ => Err(FrameError::Ended),
                }
            })
        })
    }

    fn close<'a, 'b>(&'a self) -> Fut<'b, ()>
    where
        'a: 'b,
        Self: 'b,
    {
        host(|| {
            let taken = self.0.lock().unwrap().take();
            Box::pin(async move { drop(taken) })
        })
    }
}

pub struct Host {
    pub to_session: mpsc::Sender<Vec<u8>>,
    pub from_session: mpsc::Receiver<Vec<u8>>,
    behind: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// Frames the session asked the sink to send that it could not take.
    pub refused: Arc<AtomicUsize>,
}

pub struct Session {
    pub session: Arc<ContainedCodex>,
    pub events: chirality_engine_adapters::codex::contained::ContainedEvents,
    pub host: Host,
    pub plane: Option<Plane>,
    /// `Closed`, when a drain read it.
    ended: Option<TerminationCause>,
}

/// What the host answers a call with; `None` answers never.
pub type Answer = Arc<dyn Fn(&RawToolCall) -> Option<String> + Send + Sync>;

/// A catalog of `solve` and `observe` whose handler answers each call with
/// `answer`'s text, made as the host.
pub fn catalog(answer: Answer, description: usize) -> Catalog {
    host(|| {
        let tool = |name: &str| AppTool { name: name.into(), description: "d".repeat(description), input_schema: json!({"type": "object"}), approval: ToolApproval::PreApproved };
        let namespace = ToolNamespace { name: NAMESPACE.into(), description: "Contained tools.".into(), tools: vec![tool("solve"), tool("observe")] };
        let handler = Arc::new(move |call: RawToolCall| -> ToolFuture {
            let answer = host(|| answer(&call));
            Box::pin(async move {
                match answer {
                    Some(text) => host(|| ToolOutput::text(text)),
                    None => std::future::pending().await,
                }
            })
        });
        Catalog { namespace, handler }
    })
}

pub fn answering() -> Answer {
    Arc::new(|call| Some(format!("{} answered", call.tool)))
}

/// A configuration over channels in `work_dir`, its supplier `supplier`, made as the host.
pub fn config(limits: ContainedLimits, catalog: Catalog, supplier: &Supplier, work_dir: &str) -> (ContainedConfig, Host) {
    host(|| {
        let (to_session, from_host) = mpsc::channel(512);
        let (to_host, from_session) = mpsc::channel(512);
        let (behind, refused) = (Arc::<Mutex<VecDeque<Vec<u8>>>>::default(), Arc::new(AtomicUsize::new(0)));
        let frames = Frames { source: Box::new(Source(from_host, behind.clone())), sink: Arc::new(Sink(Mutex::new(Some(to_host)), refused.clone())), supplier: supplier.clone() };
        (ContainedConfig { frames, work_dir: work_dir.into(), catalog, limits, project: chirality_engine_core::api::ProjectId("project".into()) }, Host { to_session, from_session, behind, refused })
    })
}

/// A session over channels, its supplier `supplier`, made as the session.
pub fn session(limits: ContainedLimits, catalog: Catalog, supplier: &Supplier) -> Session {
    let (config, host_side) = config(limits, catalog, supplier, "/scratch/work");
    session_of(config, host_side)
}

/// The session `config` makes, with the host's side of its frames.
pub fn session_of(config: ContainedConfig, host_side: Host) -> Session {
    let (session, events) = meter::session(|| ContainedCodex::new(config)).unwrap();
    Session { session: host(|| Arc::new(session)), events, host: host_side, plane: None, ended: None }
}

pub fn options() -> ThreadOptions {
    host(|| ThreadOptions { model: None, provider: None, base_instructions: None, policy: ThreadPolicy { sandbox: SandboxMode::ReadOnly, approval: ApprovalPolicy::Never } })
}

/// Runs the session's method `f` on a worker, where it counts.
pub fn run<S: Send + Sync + 'static, T: Send + 'static>(session: &Arc<S>, f: impl FnOnce(Arc<S>) -> Fut<'static, T> + Send + 'static) -> tokio::task::JoinHandle<T> {
    let session = session.clone();
    host(|| tokio::spawn(async move { f(session).await }))
}

impl Host {
    /// Puts a frame where only a poll that does not wait finds it.
    pub fn behind(&self, frame: impl FnOnce() -> String) {
        host(|| self.behind.lock().unwrap().push_back(frame().into_bytes().into_boxed_slice().into_vec()));
    }

    /// How many frames put behind are still unread.
    pub fn unread(&self) -> usize {
        host(|| self.behind.lock().unwrap().len())
    }

    /// Feeds a frame made as the host, and returns once the session has taken it.
    pub async fn feed(&self, frame: impl FnOnce() -> String) -> bool {
        // Its capacity its length, as the host's framing gives it.
        let sent = host(|| self.to_session.try_send(frame().into_bytes().into_boxed_slice().into_vec()).is_ok());
        bounded("the session takes the frame fed", async {
            while sent && self.to_session.capacity() < self.to_session.max_capacity() && !self.to_session.is_closed() {
                tokio::task::yield_now().await;
            }
        })
        .await;
        sent
    }

    /// Queues a frame without waiting for the session to take it.
    pub fn queue(&self, frame: impl FnOnce() -> String) {
        host(|| self.to_session.try_send(frame().into_bytes().into_boxed_slice().into_vec()).unwrap());
    }

    pub async fn note(&self, method: &'static str, params: impl FnOnce() -> Value) -> bool {
        self.feed(|| json!({"method": method, "params": params()}).to_string()).await
    }

    /// The next frame the session wrote, read as the host.
    pub async fn written(&mut self) -> Value {
        let frame = bounded("a frame from the session", self.from_session.recv()).await.expect("a frame");
        host(|| serde_json::from_slice(&frame).unwrap())
    }

    /// Replies to the next request with `result`.
    pub async fn reply(&mut self, result: impl FnOnce() -> Value) -> Value {
        let request = self.written().await;
        let id = host(|| request["id"].clone());
        self.feed(|| json!({"id": id, "result": result()}).to_string()).await;
        request
    }
}

impl Session {
    /// Connected, remote control `Disabled`, the thread held, and Codex's
    /// discovery of the catalog done: the session's startup.
    pub async fn open(mut self, codex: &Codex) -> Session {
        let connect = run(&self.session, |s| Box::pin(async move { s.connect().await }));
        self.host.reply(|| json!({})).await;
        connect.await.unwrap().unwrap();
        assert_eq!(self.host.written().await, json!({"method": "initialized"}));
        self.host.note("remoteControl/status/changed", || json!({"status": "disabled"})).await;
        let options = options();
        let open = run(&self.session, move |s| Box::pin(async move { s.open_thread(&options).await.map(drop) }));
        let start = self.host.written().await;
        let plane = host(|| Plane::of(&start));
        let id = host(|| start["id"].clone());
        self.host.feed(|| json!({"id": id, "result": {"thread": {"id": THREAD, "ephemeral": true, "environments": []}, "cwd": "/scratch/work"}}).to_string()).await;
        open.await.unwrap().unwrap();
        for (id, method) in [(0, "initialize"), (1, "tools/list")] {
            let params = host(|| if method == "initialize" { json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "codex-mcp-client", "version": "0.174.0"}}) } else { json!({}) });
            let (status, _) = codex.rpc(&plane, id, method, params).await;
            assert_eq!(status, 200);
        }
        assert_eq!(bounded("remote control's status", self.events.recv()).await, Some(ContainedEvent::RemoteControl { status: RemoteControl::Disabled }));
        self.plane = Some(plane);
        self
    }

    /// Starts turn `turn`; its calls are admitted until it ends.
    pub async fn turn(&mut self, turn: &'static str) {
        self.turn_with(turn, 2).await;
    }

    /// Starts turn `turn` with a text of `length` bytes, made as the host.
    pub async fn turn_with(&mut self, turn: &'static str, length: usize) {
        let text = host(|| "x".repeat(length));
        let send = run(&self.session, move |s| Box::pin(async move { s.send_text(&text).await.map(drop) }));
        self.host.reply(|| json!({"turn": {"id": turn, "status": "inProgress", "items": []}})).await;
        send.await.unwrap().unwrap();
    }

    /// The events ready now, read and dropped as the host.
    pub fn drain(&mut self) -> usize {
        let mut n = 0;
        while let Ok(Some(event)) = self.events.try_recv() {
            if let ContainedEvent::Closed { cause } = event {
                self.ended = Some(cause);
                break;
            }
            host(|| drop(event));
            n += 1;
        }
        n
    }

    pub async fn closed(&mut self) -> TerminationCause {
        if let Some(cause) = self.ended {
            return cause;
        }
        bounded("the session closed", async {
            loop {
                match self.events.recv().await {
                    Some(ContainedEvent::Closed { cause }) => return cause,
                    Some(event) => host(|| drop(event)),
                    None => panic!("no Closed"),
                }
            }
        })
        .await
    }

    /// The host closes, the session finishes, and every handle goes.
    pub async fn finish(self) {
        let Session { session, events, host, plane, .. } = self;
        session.close();
        let finished = host_finished(&session);
        bounded("the session finishes", finished).await;
        // Finished, with its handles still held: only the fixed row remains.
        if meter::measured() {
            let held = meter::settled().await;
            assert!(held <= 64 * 1024, "a finished session holds {held} bytes, over its fixed row");
        }
        meter::host(|| drop((host, plane)));
        drop(events);
        drop(session);
    }
}

fn host_finished(session: &ContainedCodex) -> impl Future<Output = ()> + use<> {
    host(|| session.finished())
}

/// The error a method met.
pub fn closed_with(result: Result<(), ContainedError>) -> TerminationCause {
    match result {
        Err(ContainedError::Closed { cause }) => cause,
        other => panic!("{other:?}"),
    }
}

// ---------- Codex's MCP client, on a host thread of its own ----------

#[derive(Clone)]
pub struct Plane {
    url: String,
    authorization: String,
}

impl Plane {
    pub fn antigravity(new: &Value) -> Plane {
        let server = &new["params"]["mcpServers"][0];
        Plane { url: server["url"].as_str().unwrap().into(), authorization: server["headers"][0]["value"].as_str().unwrap().into() }
    }

    pub fn claude(init: &Value) -> Plane {
        let server = &init["request"]["mcpServers"][NAMESPACE];
        Plane { url: server["url"].as_str().unwrap().into(), authorization: server["headers"]["Authorization"].as_str().unwrap().into() }
    }

    fn of(start: &Value) -> Plane {
        let server = &start["params"]["config"]["mcp_servers"][NAMESPACE];
        Plane { url: server["url"].as_str().unwrap().into(), authorization: server["http_headers"]["Authorization"].as_str().unwrap().into() }
    }
}

type Order = (Plane, String, Option<Value>, oneshot::Sender<(u16, Value)>);

pub struct Codex {
    orders: mpsc::UnboundedSender<Order>,
}

impl Codex {
    pub fn start() -> Codex {
        let (orders, mut taken) = mpsc::unbounded_channel::<Order>();
        std::thread::spawn(move || {
            meter::host_thread();
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async move {
                while let Some((plane, body, negotiation, answer)) = taken.recv().await {
                    tokio::spawn(async move {
                        let _ = answer.send(post(&plane, &body, negotiation).await.unwrap_or_else(|error| (0, Value::String(format!("{error} ({body})")))));
                    });
                }
            });
        });
        Codex { orders }
    }

    /// Posts `body` as Codex does, at once; its answer, status 0 when the connection fails.
    pub fn post(&self, plane: &Plane, body: impl FnOnce() -> String) -> Fut<'static, (u16, Value)> {
        self.exchange(plane, body, None)
    }

    pub fn recorded(&self, plane: &Plane, entry: &Value) -> Fut<'static, (u16, Value)> {
        self.exchange(plane, || if entry["method"] == "GET" { String::new() } else { entry["request"].to_string() }, Some(entry.clone()))
    }

    fn exchange(&self, plane: &Plane, body: impl FnOnce() -> String, negotiation: Option<Value>) -> Fut<'static, (u16, Value)> {
        host(|| {
            let (answer, answered) = oneshot::channel();
            self.orders.send((plane.clone(), body(), negotiation, answer)).unwrap();
            Box::pin(async move { bounded("the tool plane's answer", answered).await.unwrap() })
        })
    }

    pub fn rpc(&self, plane: &Plane, id: i64, method: &'static str, params: Value) -> Fut<'static, (u16, Value)> {
        self.post(plane, move || json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string())
    }

    /// A call of `tool` with `arguments`, as Codex 0.174.0 makes it, at once.
    pub fn call(&self, plane: &Plane, id: i64, tool: &'static str, arguments: impl FnOnce() -> Value) -> Fut<'static, (u16, Value)> {
        self.post(plane, move || json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": arguments(), "_meta": {"progressToken": id}}}).to_string())
    }
}

async fn post(plane: &Plane, body: &str, negotiation: Option<Value>) -> std::io::Result<(u16, Value)> {
    let rest = plane.url.strip_prefix("http://").unwrap();
    let (address, path) = rest.split_at(rest.find('/').unwrap());
    let mut stream = TcpStream::connect(address).await?;
    let entry = negotiation.unwrap_or(Value::Null);
    let method = entry["method"].as_str().unwrap_or("POST");
    let headers: String = entry["headers"].as_array().into_iter().flatten().map(|h| format!("{}\r\n", h.as_str().unwrap())).collect();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: {}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        plane.authorization,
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
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await?;
    Ok((status, if length == 0 { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) }))
}

/// Replays a recording of `tests/fixtures/contained` through a measured
/// session as its live host drove it, then the host closes.
pub async fn replay(world_supplier: &Supplier, codex: &Codex, scenario: &str, catalog: Catalog) {
    let entries: Vec<Value> = host(|| {
        let path = format!("{}/tests/fixtures/contained/{scenario}.ndjson", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    });
    // A call reaches the handler before Codex goes on, as it did live.
    let reached = host(|| Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    let catalog = host(|| {
        let (inner, reached) = (catalog.handler.clone(), reached.clone());
        Catalog {
            namespace: catalog.namespace,
            handler: Arc::new(move |call: RawToolCall| -> ToolFuture {
                reached.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                inner(call)
            }),
        }
    });
    let mut s = session(super::LIMITS, catalog, world_supplier);
    let mut driven = host(Vec::new);
    let mut requests = host(Vec::new);
    for entry in &entries[1..] {
        let kind = host(|| entry["type"].as_str().unwrap().to_owned());
        match kind.as_str() {
            "outbound" => {
                let frame: Value = host(|| serde_json::from_str(entry["line"].as_str().unwrap()).unwrap());
                let method = host(|| frame["method"].as_str().filter(|_| frame.get("id").is_some()).map(str::to_owned));
                if let Some(method) = method {
                    let text = host(|| frame["params"]["input"][0]["text"].as_str().map(str::to_owned));
                    let options = options();
                    let call = run(&s.session, move |s| {
                        Box::pin(async move {
                            match method.as_str() {
                                "initialize" => s.connect().await,
                                "thread/start" => s.open_thread(&options).await.map(drop),
                                "turn/start" => s.send_text(&text.unwrap()).await.map(drop),
                                _ => s.interrupt().await,
                            }
                        })
                    });
                    host(|| driven.push(call));
                }
                let sent = s.host.written().await;
                if host(|| sent["method"] == "thread/start") {
                    s.plane = Some(host(|| Plane::of(&sent)));
                }
                host(|| drop((sent, frame)));
            }
            "inbound" => {
                s.host.feed(|| entry["line"].as_str().unwrap().to_owned()).await;
            }
            "mcp_request" => {
                let plane = s.plane.clone().unwrap();
                let before = reached.load(std::sync::atomic::Ordering::SeqCst);
                let posted = codex.post(&plane, || entry["request"].to_string());
                host(|| requests.push((entry["seq"].clone(), posted)));
                if host(|| entry["request"]["method"] == "tools/call") {
                    while reached.load(std::sync::atomic::Ordering::SeqCst) == before {
                        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                    }
                }
            }
            "mcp_response" => {
                let at = host(|| requests.iter().position(|(seq, _)| *seq == entry["seq"]).unwrap());
                let (_, posted) = host(|| requests.remove(at));
                let (status, answer) = posted.await;
                // A cancellation's connection may be reset, as it was live: Codex reads no answer to it.
                let cancel = host(|| answer.as_str().is_some_and(|a| a.contains("notifications/cancelled")));
                assert!(status as u64 == host(|| entry["status"].as_u64().unwrap()) || cancel && status == 0, "{answer}");
                host(|| drop(answer));
            }
            _ => {}
        }
        s.drain();
    }
    for call in host(|| std::mem::take(&mut driven)) {
        call.await.unwrap().unwrap();
    }
    s.session.close();
    assert_eq!(s.closed().await, TerminationCause::HostClosed);
    host(|| drop((entries, driven, requests)));
    s.finish().await;
}
