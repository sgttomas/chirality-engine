//! Claude Code given the application's tools: one MCP server per namespace,
//! registered at initialize, and the session opened once Claude reports every
//! one connected with its catalog.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use chirality_engine_adapters::harness::claude;
use chirality_engine_adapters::mcp::{Attribution, Bridge, Endpoint};
use crate::api::*;
use crate::testkit::frames::{StandIn, stand_in};

async fn two_namespaces() -> Bridge {
    let tool = |name: &str| AppTool { name: name.into(), description: "Does it.".into(), input_schema: json!({"type": "object"}) };
    let namespaces = vec![
        ToolNamespace { name: "estimate".into(), description: "Estimate tools".into(), tools: vec![tool("read_label")] },
        ToolNamespace { name: "survey".into(), description: "Survey tools".into(), tools: vec![tool("plot"), tool("level")] },
    ];
    let handler: Arc<dyn ToolHandler> = Arc::new(|_: ToolCall| async { ToolOutput::text("ok") });
    Bridge::start(Arc::new(AppTools { namespaces, handler }), Attribution::SessionBound).await.unwrap()
}

/// Claude's answer to the engine's initialize, as recorded, its servers applied.
fn initialized() -> Value {
    let recorded = include_str!("../../../fixtures/claude/text_turn.ndjson").lines().nth(2).unwrap();
    let mut response = serde_json::from_str::<Value>(recorded).unwrap()["frame"]["response"]["response"].clone();
    response["mcp_servers_applied"] = json!(true);
    response
}

fn reply(request: &Value, response: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": request["request_id"], "response": response}})
}

fn server(endpoint: &Endpoint, index: usize, status: &str, source: &str) -> Value {
    let server = &endpoint.servers()[index];
    json!({"name": server.name(), "status": status, "source": source, "tools": server.tool_names().iter().map(|n| json!({"name": n})).collect::<Vec<_>>()})
}

/// Opens a session on `endpoint`, answering each status request with the next of `statuses`.
async fn open(endpoint: &Endpoint, statuses: Vec<Value>) -> (Result<()>, Value, StandIn) {
    let (frames, mut claude) = stand_in();
    let opening = tokio::spawn({
        let endpoint = endpoint.clone();
        async move { claude::over(frames, "session-1".into(), Vec::new(), true, Some(&endpoint), ToolPolicy::Standard).await.map(|_| ()) }
    });
    let initialize = claude.next().await.expect("the initialize request");
    claude.say(&reply(&initialize, initialized()));
    for servers in statuses {
        let status = claude.next().await.expect("a status request");
        assert_eq!(status["request"]["subtype"], "mcp_status");
        claude.say(&reply(&status, json!({"mcpServers": servers})));
    }
    let opened = tokio::time::timeout(Duration::from_secs(5), opening).await.expect("the open ends").unwrap();
    (opened, initialize, claude)
}

#[tokio::test]
async fn every_namespace_is_registered_and_awaited_until_each_is_connected() {
    let bridge = two_namespaces().await;
    let ep = bridge.endpoint().clone();
    let pending = json!([server(&ep, 0, "pending", "dynamic")]);
    let half = json!([server(&ep, 0, "connected", "dynamic"), server(&ep, 1, "pending", "dynamic")]);
    let both = json!([server(&ep, 0, "connected", "dynamic"), server(&ep, 1, "connected", "dynamic"), {"name": "elsewhere", "status": "connected"}]);
    let (opened, initialize, _claude) = open(&ep, vec![pending, half, both]).await;
    opened.expect("opened once both are connected");
    let registered = &initialize["request"]["mcpServers"];
    for server in ep.servers() {
        let entry = &registered[server.name()];
        assert_eq!((entry["type"].as_str(), entry["url"].as_str()), (Some("http"), Some(server.url())));
        assert_eq!(entry["headers"]["Authorization"], ep.authorization(), "one bearer for every namespace");
    }
    assert_eq!(registered.as_object().unwrap().len(), 2);
    bridge.close().await;
}

#[tokio::test]
async fn a_namespace_claude_loads_differently_or_cannot_reach_is_refused() {
    let bridge = two_namespaces().await;
    let ep = bridge.endpoint().clone();
    let mut other = server(&ep, 1, "connected", "dynamic");
    other["tools"] = json!([{"name": "plot"}]);
    for (servers, refusal) in [
        (json!([server(&ep, 0, "connected", "dynamic"), other]), "Claude Code loaded a different application tool catalog."),
        (json!([server(&ep, 0, "connected", "project")]), "Claude Code found a conflicting application tool server."),
        (json!([server(&ep, 0, "connected", "dynamic"), server(&ep, 0, "connected", "dynamic")]), "Claude Code found a conflicting application tool server."),
        (json!([server(&ep, 1, "failed", "dynamic")]), "Claude Code could not connect to the application's tool server."),
    ] {
        let (opened, _, _claude) = open(&ep, vec![servers]).await;
        assert_eq!(opened.err().map(|e| e.to_string()), Some(refusal.to_owned()));
    }
    bridge.close().await;
}

/// What the stand-in Claude Code is to the session manager: its frames, once.
struct Given(std::sync::Mutex<Option<chirality_engine_adapters::frames::Frames>>);

impl chirality_engine_adapters::harness::supplied::Suppliers for Given {
    fn instead(&self, _: Harness) -> Option<chirality_engine_adapters::frames::Frames> {
        self.0.lock().unwrap().take()
    }
    fn launched(&self, _: Harness, frames: chirality_engine_adapters::frames::Frames) -> chirality_engine_adapters::frames::Frames {
        frames
    }
    fn new_session(&self) -> Option<String> {
        Some("00000000-0000-0000-0000-000000000002".into())
    }
}

#[tokio::test]
async fn a_native_session_opens_with_a_session_bound_endpoint_for_every_namespace() {
    let dir = std::env::temp_dir().join(format!("chirality-claude-tool-servers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = crate::projects::project_for(&dir).unwrap();
    let (_store, native) = super::native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = super::install::Installs::alone(&crate::testkit::harness::harnesses(&dir, None, None, None));
    installs.publish(Harness::ClaudeCode, InstallState::Ready { version: "2.1.337".into(), path: "/work/claude-code".into(), update_available: None, rollback_version: None });
    installs.mark_checked(Harness::ClaudeCode);
    let tool = |name: &str| AppTool { name: name.into(), description: "Does it.".into(), input_schema: json!({"type": "object"}) };
    let app = AppTools {
        namespaces: vec![
            ToolNamespace { name: "estimate".into(), description: "Estimate tools".into(), tools: vec![tool("read_label")] },
            ToolNamespace { name: "survey".into(), description: "Survey tools".into(), tools: vec![tool("plot"), tool("level")] },
        ],
        handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }),
    };
    let hub = Arc::new(super::over_installs(installs, Default::default(), Some(Arc::new(app)), native));
    let (frames, mut claude) = stand_in();
    let _ = hub.suppliers.set(Arc::new(Given(std::sync::Mutex::new(Some(frames)))));
    let message = Message { text: "Go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let sending = tokio::spawn({
        let (hub, project) = (hub.clone(), project.id.clone());
        async move { hub.send(project, Harness::ClaudeCode, None, message, Default::default(), "Go".into()).await }
    });
    let initialize = claude.next().await.expect("the initialize request");
    let registered = initialize["request"]["mcpServers"].as_object().expect("the application's servers").clone();
    assert_eq!(registered.len(), 2, "one server per namespace");
    claude.say(&reply(&initialize, initialized()));
    let status = claude.next().await.expect("the tool servers' status request");
    let connected: Vec<_> = registered
        .iter()
        .map(|(name, entry)| {
            let tools = if name == "estimate" { json!([{"name": "read_label"}]) } else { json!([{"name": "plot"}, {"name": "level"}]) };
            assert!(entry["url"].as_str().unwrap().ends_with(&format!("/mcp/{name}")));
            json!({"name": name, "status": "connected", "source": "dynamic", "tools": tools})
        })
        .collect();
    claude.say(&reply(&status, json!({"mcpServers": connected})));
    // Opened: the prompt goes to the supplier.
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), claude.next()).await.expect("the session goes on").expect("a frame");
        if frame["type"] == "user" {
            break;
        }
        claude.say(&reply(&frame, json!({})));
    }
    sending.abort();
    hub.close(None).await;
    let _ = std::fs::remove_dir_all(&dir);
}
