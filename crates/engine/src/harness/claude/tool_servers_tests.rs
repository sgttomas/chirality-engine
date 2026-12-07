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
