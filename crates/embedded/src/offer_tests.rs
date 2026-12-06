//! The namespace offer: under SWBPIPE's recorded configuration
//! (`fixtures/codex/swbpipe-namespace-offer.json`), the provider request
//! Codex makes for the embedded engine's thread offers the namespace only,
//! with exactly its declared tools. The request recorded from Codex at its
//! Tested Version (`swbpipe-namespace-request.json`) is checked offline; with
//! `CHIRALITY_TEST_CODEX` set, a fresh one is made and compared with it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::*;

fn codex() -> Option<PathBuf> {
    std::env::var_os("CHIRALITY_TEST_CODEX").map(PathBuf::from).filter(|p| p.is_file())
}

fn scratch() -> PathBuf {
    std::env::var_os("CHIRALITY_TEST_SCRATCH").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("chirality-engine-tests"))
}

fn run_root(base: &Path, name: &str) -> PathBuf {
    let root = base.join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["project", "home", "userhome", "tmp"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    root.canonicalize().unwrap()
}

/// A loopback Responses API stub: records every request body and answers with
/// one canned assistant message.
struct OfferStub {
    port: u16,
    bodies: Arc<Mutex<Vec<Value>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for OfferStub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl OfferStub {
    async fn start() -> OfferStub {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("loopback listener");
        let port = listener.local_addr().unwrap().port();
        let bodies: Arc<Mutex<Vec<Value>>> = Arc::default();
        let task = tokio::spawn({
            let bodies = bodies.clone();
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serve_offer(stream, bodies.clone()));
                }
            }
        });
        OfferStub { port, bodies, task }
    }
}

async fn serve_offer(mut stream: TcpStream, bodies: Arc<Mutex<Vec<Value>>>) {
    let Some((head, body)) = read_http_request(&mut stream).await else { return };
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or_default().to_string();
    let has_upgrade = lines.filter_map(|l| l.split_once(':')).any(|(k, _)| k.trim().eq_ignore_ascii_case("upgrade"));
    let mut parts = request_line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default().split('?').next().unwrap_or_default());
    if method == "GET" && path.ends_with("/responses") && has_upgrade {
        return write_status(&mut stream, 426).await;
    }
    if method != "POST" || !path.ends_with("/responses") {
        return write_status(&mut stream, 404).await;
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else { return write_status(&mut stream, 400).await };
    bodies.lock().unwrap().push(body);
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if stream.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    let opening = json!({"type": "message", "role": "assistant", "id": "msg_offer", "content": [{"type": "output_text", "text": "", "annotations": []}]});
    let done = json!({"type": "message", "role": "assistant", "id": "msg_offer", "content": [{"type": "output_text", "text": "Done.", "annotations": []}]});
    let usage = json!({"input_tokens": 1, "input_tokens_details": {"cached_tokens": 0}, "output_tokens": 1, "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 2});
    for (event, data) in [
        ("response.created", json!({"type": "response.created", "response": {"id": "resp_offer"}})),
        ("response.output_item.added", json!({"type": "response.output_item.added", "output_index": 0, "item": opening})),
        ("response.output_text.delta", json!({"type": "response.output_text.delta", "output_index": 0, "content_index": 0, "delta": "Done.", "item_id": "msg_offer"})),
        ("response.output_item.done", json!({"type": "response.output_item.done", "output_index": 0, "item": done})),
        ("response.completed", json!({"type": "response.completed", "response": {"id": "resp_offer", "usage": usage}})),
    ] {
        let _ = stream.write_all(format!("event: {event}\ndata: {data}\n\n").as_bytes()).await;
    }
    let _ = stream.flush().await;
}

async fn read_http_request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let head_end = loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let length = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = buffer[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Some((head, body))
}

async fn write_status(stream: &mut TcpStream, status: u16) {
    let response = format!("HTTP/1.1 {status} Stub\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
    let _ = stream.write_all(response.as_bytes()).await;
}

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/codex").join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A provider request's `tools` offer the namespace only: no built-in, and
/// the namespace's declared tools exactly, in order. Any addition fails.
fn offers_the_namespace_only(tools: &Value, offer: &Value) {
    assert_eq!(offer["builtIns"], json!([]));
    let tools = tools.as_array().expect("tools");
    assert_eq!(tools.len(), 1, "one tool, the namespace: {tools:?}");
    let namespace = &tools[0];
    assert_eq!((&namespace["type"], &namespace["name"]), (&json!("namespace"), &offer["namespace"]));
    let declared: Vec<_> = namespace["tools"].as_array().expect("its tools").iter().map(|t| (t["type"].clone(), t["name"].clone())).collect();
    let expected: Vec<_> = offer["declaredTools"].as_array().unwrap().iter().map(|n| (json!("function"), n.clone())).collect();
    assert_eq!(declared, expected);
}

#[test]
fn the_recorded_request_offers_the_namespace_only() {
    offers_the_namespace_only(&fixture("swbpipe-namespace-request.json"), &fixture("swbpipe-namespace-offer.json"));
}

#[test]
fn any_addition_fails() {
    let offer = fixture("swbpipe-namespace-offer.json");
    let request = fixture("swbpipe-namespace-request.json");
    let mut built_in = request.clone();
    built_in.as_array_mut().unwrap().push(json!({"type": "function", "name": "exec_command"}));
    let mut tool = request.clone();
    tool[0]["tools"].as_array_mut().unwrap().push(json!({"type": "function", "name": "swbpipe_extra"}));
    let mut search = request;
    search.as_array_mut().unwrap().insert(0, json!({"type": "web_search"}));
    for added in [built_in, tool, search] {
        assert!(std::panic::catch_unwind(|| offers_the_namespace_only(&added, &offer)).is_err(), "{added}");
    }
}

const MODEL: &str = "gpt-6.2-sol";
const INSTRUCTIONS: &str = "You are the embedded agent.";

/// The stand-in tools the recording was made with: SWBPIPE's names.
fn stand_ins(offer: &Value) -> String {
    let tools: Vec<_> = offer["declaredTools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| {
            let name = name.as_str().unwrap();
            json!({"type": "function", "name": name, "description": format!("Stand-in for {name}."),
                   "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}})
        })
        .collect();
    Value::from(tools).to_string()
}

/// The session's root: the scratch Codex home with SWBPIPE's `config.toml`,
/// the catalogue, and the work folder.
fn session(root: &Path, offer: &Value, port: u16) -> (std::path::PathBuf, std::path::PathBuf) {
    let fill = |text: &str| {
        let pairs = [("<root>", root.to_str().unwrap()), ("<port>", &port.to_string()), ("<model>", MODEL), ("<window>", "128000"), ("<text>", INSTRUCTIONS)];
        pairs.iter().fold(text.to_owned(), |text, (key, value)| text.replace(key, value))
    };
    let entry: Value = serde_json::from_str(&fill(&offer["catalogueEntry"].to_string())).unwrap();
    std::fs::write(root.join("catalog.json"), json!({"models": [entry]}).to_string()).unwrap();
    std::fs::write(root.join("home/config.toml"), fill(offer["config"].as_str().unwrap())).unwrap();
    (root.join("home"), root.join("project"))
}

/// SWBPIPE's rule (as in `tests/support`): whether an event ends the session.
fn ends_session(event: &EmbeddedEvent) -> bool {
    match event {
        EmbeddedEvent::RemoteControl { status } => *status != RemoteControl::Disabled,
        EmbeddedEvent::Notification { method, item, status, .. } => match method {
            Method::ThreadStarted | Method::TurnStarted | Method::TurnCompleted => false,
            Method::ThreadStatus => !matches!(status.as_deref(), Some("active" | "idle")),
            Method::ItemStarted | Method::ItemCompleted => {
                !matches!(item.as_ref().and_then(|i| i.item_type.as_deref()), Some("userMessage" | "agentMessage" | "reasoning" | "dynamicToolCall"))
            }
            Method::AgentMessageDelta | Method::ReasoningSummaryDelta | Method::ReasoningSummaryPart | Method::ReasoningDelta => false,
            Method::TokenUsage | Method::RateLimits | Method::Retrying => false,
            Method::ThreadClosed | Method::Error | Method::Warning | Method::ConfigWarning => true,
        },
        EmbeddedEvent::Call { .. } => false,
        EmbeddedEvent::Refused { .. } | EmbeddedEvent::Unheld { .. } | EmbeddedEvent::Unmapped { .. } | EmbeddedEvent::Closed { .. } => true,
    }
}

/// The next event, failing on one that ends the session.
async fn next(events: &mut EmbeddedEvents) -> EmbeddedEvent {
    let event = events.recv().await.expect("an event");
    assert!(!ends_session(&event), "an ending event: {event:?}");
    event
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fresh_request_offers_what_was_recorded() {
    let Some(codex) = codex() else { return };
    let offer = fixture("swbpipe-namespace-offer.json");
    let stub = OfferStub::start().await;
    let root = run_root(&scratch(), "embedded-offer");
    let (codex_home, work) = session(&root, &offer, stub.port);
    let dir = |name: &str| root.join(name);
    let env: Vec<(&OsStr, PathBuf)> = [("HOME", dir("userhome")), ("CODEX_HOME", codex_home), ("TMPDIR", dir("tmp")), ("PATH", "/usr/bin:/bin".into()), ("LANG", "en_US.UTF-8".into())]
        .into_iter()
        .chain([("SWBPIPE_AGENT_RELAY_CAPABILITY", "stub-capability".into()), ("CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED", "1".into())])
        .map(|(name, value)| (OsStr::new(name), value))
        .collect();
    let env: Vec<(&OsStr, Option<&OsStr>)> = env.iter().map(|(name, value)| (*name, Some(value.as_os_str()))).collect();
    let args = ["app-server", "--strict-config", "--listen", "stdio://"].map(OsStr::new);
    let spec = SpawnSpec { args: &args, env: &env, env_clear: true, current_dir: Some(&work), stdin: Pipe::Piped, stdout: Pipe::Piped, ..SpawnSpec::default() };
    // Launched as a host launches it: through the anchor, whose supervisor ends and reaps it.
    let mut child = Anchor::open(&codex, None).expect("Codex at its Tested Version").spawn(&spec).expect("Codex at its Tested Version");
    let (to_engine, from_codex) = mpsc::channel(64);
    let (to_codex, mut from_engine) = mpsc::channel::<String>(64);
    let (mut stdin, stdout, codex) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stop_handle());
    let reader = tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if to_engine.send(line).await.is_err() {
                break;
            }
        }
    });
    let writer = tokio::spawn(async move {
        while let Some(frame) = from_engine.recv().await {
            if stdin.write_all(format!("{frame}\n").as_bytes()).await.is_err() {
                break;
            }
        }
    });
    let config = EmbeddedConfig {
        transport: HostTransport { from_codex, to_codex },
        work_dir: work.clone(),
        namespace: offer["namespace"].as_str().unwrap().into(),
        namespace_description: "SWBPIPE tools.".into(),
        tools: stand_ins(&offer),
        limits: tests::LIMITS,
        policy: EmbeddedPolicy::StrictCatalogOnly { require_remote_control_disabled: true },
    };
    let (engine, mut events) = EmbeddedEngine::new(config).unwrap();
    let options = ThreadOptions {
        model: Some(MODEL.into()),
        provider: Some("swbpipe_relay".into()),
        base_instructions: Some(INSTRUCTIONS.into()),
        policy: ThreadPolicy { sandbox: SandboxMode::ReadOnly, approval: ApprovalPolicy::Never },
    };
    let turn = tokio::time::timeout(Duration::from_secs(60), async {
        engine.connect().await.unwrap();
        while next(&mut events).await != (EmbeddedEvent::RemoteControl { status: RemoteControl::Disabled }) {}
        engine.open_thread(&options).await.unwrap();
        engine.send_text("STUB[offer]").await.unwrap();
        loop {
            if let EmbeddedEvent::Notification { method: Method::TurnCompleted, status, .. } = next(&mut events).await {
                return status;
            }
        }
    })
    .await;
    engine.close();
    writer.abort();
    reader.abort();
    if tokio::time::timeout(Duration::from_secs(10), codex.exited()).await.is_err() {
        codex.stop();
        codex.exited().await;
    }
    assert_eq!(turn.expect("the turn ended in time").as_deref(), Some("completed"));
    // Every request the model saw, retries included.
    let bodies = std::mem::take(&mut *stub.bodies.lock().unwrap());
    assert!(!bodies.is_empty(), "a provider request");
    for body in &bodies {
        assert_eq!(body["tools"], fixture("swbpipe-namespace-request.json"), "the recorded request");
        offers_the_namespace_only(&body["tools"], &offer);
    }
    let _ = std::fs::remove_dir_all(&root);
}
