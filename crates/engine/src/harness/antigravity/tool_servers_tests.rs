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
    let tool = |name: &str| AppTool { name: name.into(), description: "Does it.".into(), input_schema: json!({"type": "object"}) };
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
        async move { antigravity::over(frames, &project, None, Some(&ep)).await.map(|_| ()) }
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
