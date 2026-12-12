//! The host side of a contained ACP session. Capture and replay use the same
//! supplier launch definition and the same assertions on calls and causes.
mod contained_support;
#[path = "contained_support/antigravity_live.rs"]
mod live_acp;

use chirality_engine_adapters::contained::{antigravity::ContainedAntigravity, *};
use chirality_engine_adapters::mcp::{RawToolCall, Refusal};
use chirality_engine_core::api::{ProjectId, ThreadId, ToolOutput, TurnId};
use contained_support::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const ID: &str = "00000000-0000-0000-0000-000000000001";

fn response(id: i64, result: Value) -> String {
    json!({"jsonrpc":"2.0","id":id,"result":result}).to_string()
}

fn registration(start: &Value) -> Plane {
    assert_eq!(start["method"], "session/new");
    let servers = start["params"]["mcpServers"].as_array().unwrap();
    assert_eq!(servers.len(), 1);
    let server = &servers[0];
    assert_eq!(server["name"], NAMESPACE);
    assert_eq!(server["type"], "http");
    assert_eq!(server["headers"].as_array().unwrap().len(), 1);
    assert_eq!(server["headers"][0]["name"], "Authorization");
    let url = server["url"].as_str().unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/mcp/contained"));
    let authorization = server["headers"][0]["value"].as_str().unwrap();
    assert!(authorization.starts_with("Bearer "));
    Plane { url: url.into(), authorization: authorization.into() }
}

async fn setup(host: &mut Host) -> Plane {
    let init = host.written().await;
    assert_eq!(init["method"], "initialize");
    assert_eq!(init["params"]["protocolVersion"], 1);
    host.feed(response(1, json!({"protocolVersion":1}))).await;
    let new = host.written().await;
    assert_eq!(new["params"]["cwd"], "/scratch/work");
    let plane = registration(&new);
    let tools = plane.rpc(1, "tools/list", json!({})).await;
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 2);
    host.feed(response(2, json!({"sessionId":ID}))).await;
    plane
}

async fn open(transport: chirality_engine_adapters::frames::Frames, mut host: Host) -> (ContainedAntigravity, NativeEvents, Host, Plane) {
    let (session, events) = ContainedAntigravity::new(config(transport, catalog())).unwrap();
    let (result, plane) = bounded("ACP setup", async { tokio::join!(session.connect(), setup(&mut host)) }).await;
    result.unwrap();
    (session, events, host, plane)
}

async fn ready() -> (ContainedAntigravity, NativeEvents, Host, Plane) {
    let (transport, host) = frames();
    open(transport, host).await
}
