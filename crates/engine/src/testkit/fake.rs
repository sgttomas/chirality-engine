//! A scripted Codex for what the real one cannot be made to do on demand:
//! the test sends Codex's frames itself and reads what the engine answers.
//! The handshake, account and models are answered for it, unless held.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::Reach;
use crate::Engine;
use crate::api::{AppTools, EngineConfig, Harness, ThreadId, ThreadStatus, ThreadSummary};
use crate::transport::{ConnectFuture, Connection, Connector, Ended, Stopper};

/// The fake's end of the connection, and the mark that it has ended.
#[derive(Clone)]
struct Line {
    tx: Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>,
    ended: Ended,
}

impl Line {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<mpsc::UnboundedSender<String>>> {
        self.tx.lock().unwrap()
    }

    /// Ends it as a transport would: marked first, while what was sent may still wait.
    fn end(&self) {
        self.ended.mark();
        self.lock().take();
    }
}

/// One connection, as the test drives it.
pub struct Wire {
    line: Line,
    from_engine: mpsc::UnboundedReceiver<Value>,
}

impl Wire {
    pub fn send(&self, frame: Value) {
        if let Some(line) = self.line.lock().as_ref() {
            let _ = line.send(frame.to_string());
        }
    }

    /// Ends the connection as if Codex died.
    pub fn kill(&self) {
        self.line.end();
    }

    /// Whether the engine has ended this Codex, or it died.
    pub fn is_ended(&self) -> bool {
        self.line.lock().is_none()
    }

    /// Reads the engine's next frame, which must be a `method` request, and answers it.
    pub async fn answer(&mut self, method: &str, result: Value) {
        let frame = self.next().await;
        assert_eq!(frame["method"], method, "{frame}");
        self.send(json!({ "id": frame["id"], "result": result }));
    }

    /// The next frame the engine sends, within a few seconds.
    pub async fn next(&mut self) -> Value {
        tokio::time::timeout(Duration::from_secs(5), self.from_engine.recv()).await.expect("a frame from the engine").expect("the connection is open")
    }

    /// Nothing more from the engine for a moment.
    pub async fn quiet(&mut self) {
        if let Ok(Some(frame)) = tokio::time::timeout(Duration::from_millis(300), self.from_engine.recv()).await {
            panic!("the engine sent {frame}");
        }
    }
}

pub struct FakeCodex {
    wires: mpsc::UnboundedSender<Wire>,
    /// Methods given to the test to answer instead.
    held: Arc<Mutex<HashSet<String>>>,
    /// How long a stopped connection's process takes to be reaped.
    reaping: Arc<Mutex<Duration>>,
    /// The next connection panics, as an engine fault would, in place of connecting.
    faults: std::sync::atomic::AtomicBool,
}

impl FakeCodex {
    /// The connector, and each connection it makes, in order.
    pub fn new() -> (Arc<FakeCodex>, mpsc::UnboundedReceiver<Wire>) {
        let (wires, rx) = mpsc::unbounded_channel();
        (Arc::new(FakeCodex { wires, held: Arc::default(), reaping: Arc::default(), faults: Default::default() }), rx)
    }

    /// From now on the test answers `method`, on every connection.
    pub fn hold(&self, method: &str) {
        self.held.lock().unwrap().insert(method.to_string());
    }

    /// The next connection panics in place of connecting.
    pub fn fault_next(&self) {
        self.faults.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on a stopped process takes `delay` to be reaped, on every connection.
    pub fn reap_after(&self, delay: Duration) {
        *self.reaping.lock().unwrap() = delay;
    }
}

struct Stop(Line, Arc<Mutex<Duration>>);

impl Stopper for Stop {
    fn stop(&self) {
        self.0.end();
    }
    fn kill(&self) {
        self.0.end();
    }
    fn reaped(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(tokio::time::sleep(*self.1.lock().unwrap()))
    }
}

impl Connector for FakeCodex {
    fn connect(&self, _prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        assert!(!self.faults.swap(false, std::sync::atomic::Ordering::SeqCst), "a fault in the engine's connection");
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (in_tx, in_rx) = mpsc::unbounded_channel::<String>();
        let (test_tx, test_rx) = mpsc::unbounded_channel::<Value>();
        let line = Line { tx: Arc::new(Mutex::new(Some(in_tx))), ended: Ended::default() };
        let _ = self.wires.send(Wire { line: line.clone(), from_engine: test_rx });
        let answering = line.clone();
        let held = self.held.clone();
        tokio::spawn(async move {
            while let Some(text) = out_rx.recv().await {
                let frame: Value = serde_json::from_str(&text).expect("the engine sends JSON");
                let method = frame["method"].as_str().unwrap_or_default();
                let result = match method {
                    _ if held.lock().unwrap().contains(method) => None,
                    "initialize" => Some(json!({ "userAgent": "chirality/0.174.0 (fake)" })),
                    "account/read" => Some(json!({ "account": null })),
                    "model/list" => Some(json!({ "data": [], "nextCursor": null })),
                    // A thread's subagents, which these threads have none of.
                    "thread/list" if frame["params"]["ancestorThreadId"].is_string() => Some(json!({ "data": [], "nextCursor": null })),
                    "initialized" => continue,
                    _ => None,
                };
                match result {
                    Some(result) => {
                        if let Some(line) = answering.lock().as_ref() {
                            let _ = line.send(json!({ "id": frame["id"], "result": result }).to_string());
                        }
                    }
                    None => {
                        let _ = test_tx.send(frame);
                    }
                }
            }
        });
        let ended = line.ended.clone();
        let reaping = self.reaping.clone();
        Box::pin(async move { Ok(Connection { outgoing: out_tx, incoming: in_rx, stopper: Box::new(Stop(line, reaping)), ended }) })
    }
}

/// Claim a new directory even if a previous process had this PID and left
/// its projects or startup signals behind. Never open or clear an old run.
pub(super) fn fresh_root(name: &str) -> PathBuf {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let mut n = 0_u64;
    loop {
        let root = base.join(format!("chirality-{name}-{pid}-{n}"));
        match std::fs::create_dir(&root) {
            Ok(()) => return root,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(error) => panic!("cannot create {}: {error}", root.display()),
        }
    }
}

#[test]
fn a_reused_pid_neither_inherits_nor_removes_an_earlier_runs_state() {
    let name = format!("pid-reuse-{}", uuid::Uuid::new_v4());
    let old = std::env::temp_dir().join(format!("chirality-{name}-{}-0", std::process::id()));
    std::fs::create_dir(&old).unwrap();
    std::fs::create_dir(old.join("state")).unwrap();
    let state = old.join("state/projects.json");
    std::fs::write(&state, b"earlier run").unwrap();

    let new = fresh_root(&name);
    assert_ne!(old, new);
    assert!(new.read_dir().unwrap().next().is_none());
    assert_eq!(std::fs::read(&state).unwrap(), b"earlier run");
    std::fs::remove_dir(new).unwrap();
    std::fs::remove_dir_all(old).unwrap();
}

/// An engine on the scripted Codex: the engine, the later connections, the
/// first one, the scripted Codex itself, and a project folder the engine
/// knows nothing of yet.
pub async fn start_engine(name: &str, tools: Option<AppTools>) -> (Engine, mpsc::UnboundedReceiver<Wire>, Wire, Arc<FakeCodex>, std::path::PathBuf) {
    start_engine_on(name, tools, |_| None).await
}

/// [`start_engine`], with Codex's `path_override` the path `codex` gives for
/// the run's folder (the project's parent), if any.
pub async fn start_engine_on(name: &str, tools: Option<AppTools>, codex: impl FnOnce(&std::path::Path) -> Option<std::path::PathBuf>) -> (Engine, mpsc::UnboundedReceiver<Wire>, Wire, Arc<FakeCodex>, std::path::PathBuf) {
    let root = fresh_root(name);
    let config = EngineConfig {
        harnesses: super::harness::harnesses(&root, codex(&root), None, None),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools,
        external: Vec::new(),
    };
    let (connector, mut wires) = FakeCodex::new();
    let engine = Engine::start_with(config, connector.clone(), None).await.expect("the engine starts");
    let wire = wires.recv().await.expect("a connection");
    std::fs::create_dir_all(root.join("project")).unwrap();
    (engine, wires, wire, connector, root.join("project").canonicalize().unwrap())
}

/// Records Codex's top-level `threads` (as `thread/list` gives them) in the
/// routing index, as the engine would have routed them in an earlier run, in
/// the project at `folder`: the engine takes them in when that project is added.
pub fn routed(engine: &Engine, folder: &std::path::Path, threads: &[serde_json::Value]) {
    let project = crate::projects::project_for(folder).expect("the project's folder").id;
    for thread in threads.iter().filter(|t| t["parentThreadId"].is_null()) {
        engine.record_route(Harness::Codex, ThreadSummary {
            harness: Harness::Codex,
            id: ThreadId(thread["id"].as_str().expect("an id").into()),
            project: project.clone(),
            title: thread["name"].as_str().map(str::to_string),
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: None,
            subagent: None,
            assigned_by: None,
            updated_at: thread["updatedAt"].as_i64().unwrap_or(0),
            settings: None,
        });
    }
}

pub(super) fn thread(id: &str, cwd: &str, preview: &str) -> serde_json::Value {
    serde_json::json!({"id": id, "status": {"type": "idle"}, "cwd": cwd, "preview": preview})
}

pub(super) fn turn(id: &str, status: &str, items: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"id": id, "status": status, "error": null, "items": items})
}

/// Adds the project at `folder`, which Codex lists with `threads`.
pub(super) async fn add_listing(engine: &Engine, wire: &mut Wire, folder: &std::path::Path, threads: Vec<serde_json::Value>) -> crate::api::Project {
    use serde_json::json;
    let cwd = folder.display().to_string();
    let threads: Vec<serde_json::Value> = threads.into_iter().map(|mut t| {
        t["cwd"] = json!(cwd);
        t
    }).collect();
    routed(engine, folder, &threads);
    let mut adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.to_path_buf());
        async move { engine.add_project(folder).await }
    });
    wire.answer("thread/list", json!({"data": threads, "nextCursor": null})).await;
    let added = loop {
        tokio::select! {
            added = &mut adding => break added,
            frame = wire.next() => match frame["method"].as_str() {
                // A thread whose first message names an assigner, read to learn whether it is a fork.
                Some("thread/read") => {
                    let t = threads.iter().find(|t| t["id"] == frame["params"]["threadId"]).unwrap().clone();
                    wire.send(json!({"id": frame["id"], "result": {"thread": t}}));
                }
                // A thread's subagents, which these have none of.
                Some("thread/list") => wire.send(json!({"id": frame["id"], "result": {"data": [], "nextCursor": null}})),
                _ => panic!("unexpected {frame}"),
            },
        }
    };
    added.unwrap().expect("the project is added")
}
