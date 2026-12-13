//! Codex at its Tested Version run contained, as a host runs it: launched
//! through `Anchor` from `CHIRALITY_TEST_CODEX` with a scratch home and the
//! recorded configuration, its frames read and written by the host's own
//! line framing (which sees each raw frame first, and records it), its model
//! a loopback stub, and the tool plane reached through a recording proxy.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chirality_engine_adapters::frames::{FrameError, FrameSink, FrameSource, Frames, Supplier};
use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec, SupervisedChild};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{ChildStdin, ChildStdout};

/// The recorded configuration: Codex's features off, as a contained host sets them.
pub fn configuration() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/contained/configuration.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// What the recording keeps, in order.
#[derive(Default)]
pub struct Tape {
    pub entries: Vec<Value>,
    /// Text a recording must not keep, and what stands for it.
    pub redactions: Vec<(String, String)>,
}

impl Tape {
    fn push(&mut self, entry: Value) {
        self.entries.push(entry);
    }

    /// The recording as ndjson, each redaction applied.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for entry in &self.entries {
            let mut line = entry.to_string();
            for (private, public) in &self.redactions {
                line = line.replace(private.as_str(), public);
            }
            text.push_str(&line);
            text.push('\n');
        }
        text
    }
}

pub type Shared = Arc<Mutex<Tape>>;

// ---------- the stub model ----------

/// A turn's script: the outputs Codex returned for the stub's calls, by call
/// id, to the items of the next response.
pub type Script = Arc<dyn Fn(&HashMap<String, String>) -> Vec<Value> + Send + Sync>;

pub struct Model {
    pub port: u16,
    pub scripts: Arc<Mutex<HashMap<String, Script>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Model {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn message(id: &str, text: &str) -> Value {
    json!({"type": "message", "role": "assistant", "id": id, "content": [{"type": "output_text", "text": text, "annotations": []}]})
}

pub fn function(call_id: &str, namespace: Option<&str>, name: &str, arguments: Value) -> Value {
    let mut item = json!({"type": "function_call", "name": name, "call_id": call_id, "id": format!("fc_{call_id}"), "arguments": arguments.to_string()});
    if let Some(namespace) = namespace {
        item["namespace"] = json!(namespace);
    }
    item
}

/// One call, then once its output is back, `Done.`.
pub fn calls(call: Value) -> Script {
    Arc::new(move |outputs| match outputs.get(call["call_id"].as_str().unwrap()) {
        None => vec![call.clone()],
        Some(_) => vec![message("msg_done", "Done.")],
    })
}

impl Model {
    pub async fn start(tape: Shared) -> Model {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let scripts: Arc<Mutex<HashMap<String, Script>>> = Arc::default();
        let task = tokio::spawn({
            let scripts = scripts.clone();
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serve(stream, scripts.clone(), tape.clone()));
                }
            }
        });
        Model { port, scripts, task }
    }

    pub fn script(&self, key: &str, script: Script) {
        self.scripts.lock().unwrap().insert(key.into(), script);
    }
}

pub(crate) async fn read_http(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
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
    let length = head.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok()).unwrap_or(0);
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

async fn serve(mut stream: TcpStream, scripts: Arc<Mutex<HashMap<String, Script>>>, tape: Shared) {
    let Some((head, body)) = read_http(&mut stream).await else { return };
    let line = head.lines().next().unwrap_or_default().to_owned();
    if !line.starts_with("POST") || !line.contains("/responses") {
        let _ = stream.write_all(b"HTTP/1.1 426 Stub\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        return;
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else { return };
    let input = body["input"].as_array().cloned().unwrap_or_default();
    let last_user = input.iter().rposition(|e| e["role"] == "user").unwrap_or(0);
    let text = input.get(last_user).map(|e| e["content"].to_string()).unwrap_or_default();
    let outputs: HashMap<String, String> = input[last_user..]
        .iter()
        .filter(|e| e["type"].as_str().is_some_and(|t| t.ends_with("_output")))
        .filter_map(|e| Some((e["call_id"].as_str()?.to_owned(), e["output"].to_string())))
        .collect();
    // The whole offer the model was given, in order.
    let offer: Vec<Value> = body["tools"].as_array().cloned().unwrap_or_default();
    tape.lock().unwrap().push(json!({"type": "model_request", "tools": offer, "outputs": outputs}));
    let key = text.split_once("STUB[").and_then(|(_, rest)| rest.split_once(']')).map(|(k, _)| k.to_owned());
    let script = key.as_ref().and_then(|k| scripts.lock().unwrap().get(k).cloned());
    let items = script.map_or_else(|| vec![message("msg_unscripted", "No script for this turn.")], |s| s(&outputs));
    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n").await;
    let sse = |event: &str, data: Value| format!("event: {event}\ndata: {data}\n\n").into_bytes();
    let _ = stream.write_all(&sse("response.created", json!({"type": "response.created", "response": {"id": "resp_stub"}}))).await;
    if items.first().is_some_and(|i| i["type"] == "cut") {
        // A stream cut short: Codex retries it.
        return;
    }
    for (index, item) in items.iter().enumerate() {
        let _ = stream.write_all(&sse("response.output_item.added", json!({"type": "response.output_item.added", "output_index": index, "item": item}))).await;
        let _ = stream.write_all(&sse("response.output_item.done", json!({"type": "response.output_item.done", "output_index": index, "item": item}))).await;
    }
    let usage = json!({"input_tokens": 1, "input_tokens_details": {"cached_tokens": 0}, "output_tokens": 1, "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 2});
    let _ = stream.write_all(&sse("response.completed", json!({"type": "response.completed", "response": {"id": "resp_stub", "usage": usage}}))).await;
}

// ---------- the host's launch and framing ----------

/// A scratch root: Codex's home and the work folder.
pub fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("chirality-contained-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    root
}

/// Writes the recorded configuration and its model catalog for the stub on `port`.
pub fn configure(root: &Path, port: u16) {
    let recorded = configuration();
    let model = recorded["model"].as_str().unwrap();
    let mut entry = recorded["catalogueEntry"].clone();
    entry["slug"] = json!(model);
    entry["display_name"] = json!(model);
    std::fs::write(root.join("catalog.json"), json!({"models": [entry]}).to_string()).unwrap();
    let config = recorded["config"].as_str().unwrap().replace("<root>", root.to_str().unwrap()).replace("<port>", &port.to_string()).replace("<model>", model);
    std::fs::write(root.join("home/config.toml"), config).unwrap();
}

struct Lines {
    reader: BufReader<ChildStdout>,
    tape: Shared,
}

#[async_trait::async_trait]
impl FrameSource for Lines {
    async fn next(&mut self) -> Result<Vec<u8>, FrameError> {
        let mut line = Vec::new();
        loop {
            line.clear();
            if self.reader.read_until(b'\n', &mut line).await.map_err(FrameError::Io)? == 0 {
                return Err(FrameError::Ended);
            }
            line.pop_if(|b| *b == b'\n');
            if line.is_empty() {
                continue;
            }
            // The host sees the raw frame before the session reads it, and
            // records it without the machine's name or installation.
            let mut text = String::from_utf8_lossy(&line).into_owned();
            if let Ok(mut frame) = serde_json::from_str::<Value>(&text)
                && frame["method"] == "remoteControl/status/changed"
            {
                frame["params"]["serverName"] = json!("host");
                frame["params"]["installationId"] = json!("00000000-0000-0000-0000-000000000000");
                text = frame.to_string();
            }
            if let Ok(mut frame) = serde_json::from_str::<Value>(&text) {
                if frame["type"] == "control_response" {
                    if let Some(body) = frame.pointer_mut("/response/response").and_then(Value::as_object_mut) {
                        body.retain(|key, _| matches!(key.as_str(), "mcp_servers_applied" | "mcpServers"));
                        if let Some(servers) = body.get_mut("mcpServers").and_then(Value::as_array_mut) {
                            for server in servers {
                                server.as_object_mut().unwrap().retain(|key, _| matches!(key.as_str(), "name" | "source" | "status" | "tools"));
                            }
                        }
                    }
                    text = frame.to_string();
                } else if frame["type"] == "system" && frame["subtype"] == "init" {
                    frame.as_object_mut().unwrap().retain(|key, _| matches!(key.as_str(), "type" | "subtype" | "session_id" | "tools" | "mcp_servers" | "claude_code_version" | "user_message_uuids"));
                    text = frame.to_string();
                }
            }
            self.tape.lock().unwrap().push(json!({"type": "inbound", "line": text}));
            return Ok(line);
        }
    }
}

/// The host's side of Codex's input: records each frame, and points Codex's
/// MCP server at the recording proxy.
struct Input {
    stdin: tokio::sync::Mutex<Option<ChildStdin>>,
    tape: Shared,
    proxy: Arc<Proxy>,
}

#[async_trait::async_trait]
impl FrameSink for Input {
    async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
        let text = String::from_utf8_lossy(frame).into_owned();
        self.tape.lock().unwrap().push(json!({"type": "outbound", "line": text}));
        let mut line = match serde_json::from_str::<Value>(&text) {
            Ok(mut start) if start["method"] == "session/new" => {
                let servers = start["params"]["mcpServers"].as_array_mut().unwrap();
                assert_eq!(servers.len(), 1);
                let server = &mut servers[0];
                let url = server["url"].as_str().unwrap().strip_prefix("http://127.0.0.1:").unwrap();
                let (port, path) = url.split_once('/').unwrap();
                *self.proxy.target.lock().unwrap() = Some(port.parse().unwrap());
                let mut tape = self.tape.lock().unwrap();
                tape.redactions.push((format!("127.0.0.1:{port}"), "127.0.0.1:<port>".into()));
                tape.redactions.push((server["headers"][0]["value"].as_str().unwrap().to_owned(), "Bearer <bearer>".into()));
                server["url"] = json!(format!("http://127.0.0.1:{}/{path}", self.proxy.port));
                start.to_string().into_bytes()
            }
            Ok(mut start) if start["method"] == "thread/start" || start["request"]["subtype"] == "initialize" => {
                let (servers, headers) = if start["method"] == "thread/start" {
                    (&mut start["params"]["config"]["mcp_servers"], "http_headers")
                } else {
                    (&mut start["request"]["mcpServers"], "headers")
                };
                let servers = servers.as_object_mut().unwrap();
                for server in servers.values_mut() {
                    let url = server["url"].as_str().unwrap();
                    let (address, path) = url["http://".len()..].split_at(url["http://".len()..].find('/').unwrap());
                    let port: u16 = address.rsplit(':').next().unwrap().parse().unwrap();
                    *self.proxy.target.lock().unwrap() = Some(port);
                    let mut tape = self.tape.lock().unwrap();
                    tape.redactions.push((format!("127.0.0.1:{port}"), "127.0.0.1:<port>".into()));
                    tape.redactions.push((server[headers]["Authorization"].as_str().unwrap().to_owned(), "Bearer <bearer>".into()));
                    drop(tape);
                    server["url"] = json!(format!("http://127.0.0.1:{}{path}", self.proxy.port));
                }
                start.to_string().into_bytes()
            }
            _ => frame.to_vec(),
        };
        line.push(b'\n');
        let mut stdin = self.stdin.lock().await;
        let stdin = stdin.as_mut().ok_or(FrameError::Ended)?;
        stdin.write_all(&line).await.map_err(FrameError::Io)?;
        stdin.flush().await.map_err(FrameError::Io)
    }

    async fn close(&self) {
        self.stdin.lock().await.take();
    }
}

/// Codex launched through `Anchor` from `codex`, its frames recorded.
pub fn launch(codex: &Path, root: &Path, tape: Shared, proxy: Arc<Proxy>) -> Frames {
    let anchor = Anchor::open(codex, None).expect("Codex opens");
    let home = root.join("home");
    let env = [
        (OsStr::new("CODEX_HOME"), Some(home.as_os_str())),
        (OsStr::new("HOME"), Some(home.as_os_str())),
        (OsStr::new("PATH"), Some(OsStr::new("/usr/bin:/bin"))),
        (OsStr::new("CONTAINED_RELAY_CAPABILITY"), Some(OsStr::new("stand-in"))),
    ];
    let args = [OsStr::new("--strict-config"), OsStr::new("app-server")];
    let spec = SpawnSpec { args: &args, env: &env, env_clear: true, current_dir: Some(&root.join("work")), stdin: Pipe::Piped, stdout: Pipe::Piped, stderr: Pipe::Null, lease: None, wrapper: None };
    record(anchor.spawn(&spec).expect("Codex launches"), tape, proxy)
}

pub fn record(mut child: SupervisedChild, tape: Shared, proxy: Arc<Proxy>) -> Frames {
    let source = Lines { reader: BufReader::new(child.stdout.take().unwrap()), tape: tape.clone() };
    let sink = Input { stdin: tokio::sync::Mutex::new(child.stdin.take()), tape, proxy };
    Frames { source: Box::new(source), sink: Arc::new(sink), supplier: Supplier::new(child.stop_handle(), None) }
}

// ---------- the recording proxy before the tool plane ----------

/// Listens for Codex's MCP requests and passes each to the tool plane's port,
/// once it is known, recording the body and the answer.
pub struct Proxy {
    pub port: u16,
    pub target: Arc<Mutex<Option<u16>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Proxy {
    pub async fn start(tape: Shared) -> Proxy {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let target: Arc<Mutex<Option<u16>>> = Arc::default();
        let task = tokio::spawn({
            let target = target.clone();
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let (target, tape) = (*target.lock().unwrap(), tape.clone());
                    tokio::spawn(async move {
                        if let Some(target) = target {
                            pass(stream, target, port, tape).await;
                        }
                    });
                }
            }
        });
        Proxy { port, target, task }
    }
}

async fn pass(mut client: TcpStream, target: u16, own: u16, tape: Shared) {
    let Some((head, body)) = read_http(&mut client).await else { return };
    let head = head.replace(&format!("127.0.0.1:{own}"), &format!("127.0.0.1:{target}"));
    let method = head.lines().next().unwrap_or_default().split_whitespace().next().unwrap_or_default().to_owned();
    let negotiation = head.lines().filter(|line| {
        line.split_once(':').is_some_and(|(key, _)| key.eq_ignore_ascii_case("accept") || key.eq_ignore_ascii_case("mcp-protocol-version"))
    }).collect::<Vec<_>>();
    let request = serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null);
    // Recorded as it arrives, so a replay makes it where Codex did.
    let seq = {
        let mut tape = tape.lock().unwrap();
        let seq = tape.entries.iter().filter(|e| e["type"] == "mcp_request").count();
        let mut entry = json!({"type": "mcp_request", "seq": seq, "method": method, "request": request});
        if method == "GET" {
            let path = head.split_whitespace().nth(1).unwrap();
            if path.starts_with("/.well-known/") {
                entry["path"] = json!(path);
            }
        }
        if method == "GET" || request["method"] == "server/discover" {
            entry["headers"] = json!(negotiation);
            entry["body_bytes"] = json!(body.len());
        }
        tape.push(entry);
        seq
    };
    let Ok(mut plane) = TcpStream::connect(("127.0.0.1", target)).await else { return };
    let _ = plane.write_all(format!("{head}\r\n\r\n").as_bytes()).await;
    let _ = plane.write_all(&body).await;
    let mut answer = Vec::new();
    let _ = plane.read_to_end(&mut answer).await;
    let text = String::from_utf8_lossy(&answer);
    let status: u16 = text.split_ascii_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let response = text.split_once("\r\n\r\n").map(|(_, b)| b).filter(|b| !b.is_empty()).and_then(|b| serde_json::from_str::<Value>(b).ok());
    tape.lock().unwrap().push(json!({"type": "mcp_response", "seq": seq, "status": status, "response": response}));
    let _ = client.write_all(&answer).await;
}
