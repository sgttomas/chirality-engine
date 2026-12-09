//! Antigravity given the application's tools: one MCP server per namespace in
//! `session/new`, and the session opened once each has been listed.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use chirality_engine_adapters::harness::antigravity;
use chirality_engine_adapters::mcp::{Attribution, Bridge, Server};
use crate::api::*;
use crate::testkit::frames::stand_in;

/// Antigravity's recorded answer to frame `index` of its `text_turn`.
fn recorded(index: usize) -> Value {
    let line = include_str!("../../../fixtures/antigravity/text_turn.ndjson").lines().nth(index).unwrap();
    serde_json::from_str::<Value>(line).unwrap()["frame"]["result"].clone()
}

/// Lists `server`'s tools as Antigravity does on connecting to it.
async fn list(server: &Server, authorization: &str) {
    let url = server.url().strip_prefix("http://").unwrap();
    let (addr, path) = url.split_at(url.find('/').unwrap());
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let request = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {authorization}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
}

#[tokio::test]
async fn every_namespace_is_given_to_the_session_and_listed_before_it_opens() {
    let dir = std::env::temp_dir().join(format!("chirality-agy-tool-servers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = crate::projects::project_for(&dir).unwrap();
    let tool = |name: &str| AppTool { name: name.into(), description: "Does it.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask };
    let namespaces = vec![
        ToolNamespace { name: "domain".into(), description: "Measurements.".into(), tools: vec![tool("measure")] },
        ToolNamespace { name: "survey".into(), description: "Surveys.".into(), tools: vec![tool("plot")] },
    ];
    let handler: Arc<dyn ToolHandler> = Arc::new(|_: ToolCall| async { ToolOutput::text("ok") });
    let bridge = Bridge::start(Arc::new(AppTools { namespaces, handler }), Attribution::SessionBound).await.unwrap();
    let ep = bridge.endpoint().clone();
    let (frames, mut agy) = stand_in();
    let opening = tokio::spawn({
        let (ep, project) = (ep.clone(), project.clone());
        async move { antigravity::over(frames, &project, None, Some(&ep), &[]).await.map(|_| ()) }
    });
    let initialize = agy.next().await.expect("initialize");
    agy.say(&json!({"jsonrpc": "2.0", "id": initialize["id"], "result": recorded(2)}));
    let new = agy.next().await.expect("session/new");
    assert_eq!(new["method"], "session/new");
    let servers = new["params"]["mcpServers"].as_array().unwrap();
    assert_eq!(servers.len(), 2);
    for (given, server) in servers.iter().zip(ep.servers()) {
        assert_eq!((given["name"].as_str(), given["url"].as_str()), (Some(server.name()), Some(server.url())));
        assert_eq!(given["headers"], json!([{"name": "Authorization", "value": ep.authorization()}]));
    }
    agy.say(&json!({"jsonrpc": "2.0", "id": new["id"], "result": recorded(4)}));
    for server in ep.servers() {
        list(server, ep.authorization()).await;
    }
    tokio::time::timeout(Duration::from_secs(5), opening).await.expect("the open ends").unwrap().expect("opened once every namespace is listed");
    bridge.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_native_session_has_a_session_bound_endpoint_until_its_process_ends() {
    use super::claude_tool_servers_tests::{Given, endpoint_address, idle_once_ended, listed};
    let dir = std::env::temp_dir().join(format!("chirality-agy-session-tools-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = crate::projects::project_for(&dir).unwrap();
    let (observed, native) = super::native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = super::install::Installs::alone(&crate::testkit::harness::harnesses(&dir, None, None, None));
    installs.publish(Harness::Antigravity, InstallState::Ready { version: "1.5.22".into(), path: "/work/antigravity".into(), update_available: None, rollback_version: None });
    installs.mark_checked(Harness::Antigravity);
    let tool = AppTool { name: "measure".into(), description: "Does it.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask };
    let app = AppTools {
        namespaces: vec![ToolNamespace { name: "domain".into(), description: "Measurements.".into(), tools: vec![tool] }],
        handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }),
    };
    let hub = Arc::new(super::over_installs(installs, Default::default(), Some(Arc::new(app)), native));
    let (frames, mut agy) = stand_in();
    let _ = hub.suppliers.set(Arc::new(Given(std::sync::Mutex::new(Some(frames)))));
    let message = Message { text: "Go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let sending = tokio::spawn({
        let (hub, project) = (hub.clone(), project.id.clone());
        async move { hub.send(project, Harness::Antigravity, None, message, Default::default(), "Go".into()).await }
    });
    let initialize = agy.next().await.expect("initialize");
    agy.say(&json!({"jsonrpc": "2.0", "id": initialize["id"], "result": recorded(2)}));
    let new = agy.next().await.expect("session/new");
    let given = new["params"]["mcpServers"][0].clone();
    let authorization = given["headers"][0]["value"].as_str().unwrap().to_owned();
    agy.say(&json!({"jsonrpc": "2.0", "id": new["id"], "result": recorded(4)}));
    let address = endpoint_address(&given);
    let url = given["url"].as_str().unwrap();
    let path = &url[url.find("/mcp/").unwrap()..];
    let mut stream = tokio::net::TcpStream::connect(&address).await.unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let request = format!("POST {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: {authorization}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    // Opened: the prompt goes to the supplier.
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), agy.next()).await.expect("the session goes on").expect("a frame");
        if frame["method"] == "session/prompt" {
            break;
        }
        agy.say(&json!({"jsonrpc": "2.0", "id": frame["id"], "result": {}}));
    }
    sending.abort();
    agy.process.exit(0);
    idle_once_ended(&observed, Harness::Antigravity).await;
    assert_ne!(listed(&given).await, Some(200), "the ended session's address and bearer admit nothing");
    hub.close(None).await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the stand-in Antigravity is to the session manager: one process's frames for each launch.
struct Launches(std::sync::Mutex<Vec<chirality_engine_adapters::frames::Frames>>);

impl chirality_engine_adapters::harness::supplied::Suppliers for Launches {
    fn instead(&self, _: Harness) -> Option<chirality_engine_adapters::frames::Frames> {
        let mut launches = self.0.lock().unwrap();
        (!launches.is_empty()).then(|| launches.remove(0))
    }
    fn launched(&self, _: Harness, frames: chirality_engine_adapters::frames::Frames) -> chirality_engine_adapters::frames::Frames {
        frames
    }
    fn new_session(&self) -> Option<String> {
        None
    }
}

/// The header an Antigravity session was given, as Antigravity may keep it:
/// once that session is closed and its thread reopened, the closed session's
/// address admits nothing and the reopened session's endpoint refuses it.
#[tokio::test]
async fn a_closed_sessions_header_grants_nothing_after_its_thread_is_reopened() {
    use super::claude_tool_servers_tests::{idle_once_ended, listed};
    let dir = std::env::temp_dir().join(format!("chirality-agy-reopen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = crate::projects::project_for(&dir).unwrap();
    let (observed, native) = super::native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = super::install::Installs::alone(&crate::testkit::harness::harnesses(&dir, None, None, None));
    installs.publish(Harness::Antigravity, InstallState::Ready { version: "1.5.22".into(), path: "/work/antigravity".into(), update_available: None, rollback_version: None });
    installs.mark_checked(Harness::Antigravity);
    let tool = AppTool { name: "measure".into(), description: "Does it.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask };
    let app = AppTools { namespaces: vec![ToolNamespace { name: "domain".into(), description: "Measurements.".into(), tools: vec![tool] }], handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }) };
    let hub = Arc::new(super::over_installs(installs, Default::default(), Some(Arc::new(app)), native));
    let ((first, mut agy), (second, mut reopened)) = (stand_in(), stand_in());
    let _ = hub.suppliers.set(Arc::new(Launches(std::sync::Mutex::new(vec![first, second]))));
    let message = || Message { text: "Go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let sending = tokio::spawn({
        let (hub, project, message) = (hub.clone(), project.id.clone(), message());
        async move { hub.send(project, Harness::Antigravity, None, message, Default::default(), "Go".into()).await }
    });
    let initialize = agy.next().await.expect("initialize");
    agy.say(&json!({"jsonrpc": "2.0", "id": initialize["id"], "result": recorded(2)}));
    let new = agy.next().await.expect("session/new");
    let issued = new["params"]["mcpServers"][0].clone();
    agy.say(&json!({"jsonrpc": "2.0", "id": new["id"], "result": recorded(4)}));
    assert_eq!(listed(&issued).await, Some(200), "the open session's header admits");
    let session = recorded(4)["sessionId"].as_str().unwrap().to_owned();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), agy.next()).await.expect("the session goes on").expect("a frame");
        let done = frame["method"] == "session/prompt";
        agy.say(&json!({"jsonrpc": "2.0", "id": frame["id"], "result": if done { json!({"stopReason": "end_turn"}) } else { json!({}) }}));
        if done {
            break;
        }
    }
    let thread = tokio::time::timeout(Duration::from_secs(5), sending).await.unwrap().unwrap().expect("the turn ran");
    // Antigravity exits: its output ends and its process with it.
    drop(agy);
    idle_once_ended(&observed, Harness::Antigravity).await;
    assert_ne!(listed(&issued).await, Some(200), "the closed session's address admits nothing");

    let sending = tokio::spawn({
        let (hub, project, message) = (hub.clone(), project.id.clone(), message());
        async move { hub.send(project, Harness::Antigravity, Some(thread), message, Default::default(), "Go".into()).await }
    });
    let initialize = reopened.next().await.expect("initialize");
    reopened.say(&json!({"jsonrpc": "2.0", "id": initialize["id"], "result": recorded(2)}));
    let load = reopened.next().await.expect("session/load");
    assert_eq!((load["method"].as_str(), load["params"]["sessionId"].as_str()), (Some("session/load"), Some(session.as_str())));
    let given = load["params"]["mcpServers"][0].clone();
    assert_ne!(given["headers"], issued["headers"], "a reopened session has a header of its own");
    let mut stale = given.clone();
    stale["headers"] = issued["headers"].clone();
    assert_eq!(listed(&stale).await, Some(401), "the reopened session's endpoint refuses the closed session's header");
    assert_eq!(listed(&given).await, Some(200));
    sending.abort();
    drop(reopened);
    hub.close(None).await;
    let _ = std::fs::remove_dir_all(&dir);
}
