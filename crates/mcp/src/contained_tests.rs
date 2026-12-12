use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;
use tokio::sync::Notify;

use super::*;
use crate::Attribution;
use crate::tests::{address, begin, call_by, example, path, post, post_at, rpc};

type Told = Arc<Mutex<Vec<Refusal>>>;

fn contained(told: &Told, calls: usize) -> Contained {
    let told = told.clone();
    Contained { connections: 2, calls, catalog_bytes: 4096, refused: Arc::new(move |refusal| told.lock().unwrap().push(refusal)) }
}

async fn endpoint(limits: Limits, calls: usize) -> (Bridge, Told) {
    let told = Told::default();
    let bridge = Bridge::start_contained(&example()[0], limits, contained(&told, calls), |call: RawToolCall| async move {
        match call.arguments.get() {
            r#"{"big":true}"# => ToolOutput::text("x".repeat(4096)),
            _ => ToolOutput::text("ok"),
        }
    })
    .await
    .unwrap();
    (bridge, told)
}

fn taken(told: &Told) -> Vec<Refusal> {
    std::mem::take(&mut *told.lock().unwrap())
}

/// Every refusal of a request bearing the endpoint's bearer reaches the
/// reporter with its kind, after its answer is decided; nothing else does.
#[tokio::test]
async fn each_refusal_of_the_sessions_own_requests_is_told_with_its_kind() {
    let limits = Limits { argument_bytes: 64, response_bytes: 1024, calls_per_turn: 2, concurrent_calls: 1, ..Limits::default() };
    let (b, told) = endpoint(limits, 16).await;
    let ep = b.endpoint().clone();
    assert_eq!(rpc(&ep, 1, "tools/list", json!({})).await["result"]["tools"][0]["name"], "check");
    assert_eq!(rpc(&ep, 2, "resources/list", json!({})).await["error"]["code"], -32601);
    assert_eq!(taken(&told), [Refusal::UnknownMethod], "discovery is no refusal; a resource method is");
    assert_eq!(call_by(&ep, 3, None).await["error"]["code"], -32000);
    assert_eq!(taken(&told), [Refusal::NoActiveTurn]);
    b.hold(ThreadId("t".into())).unwrap();
    let lease = begin(&b, "t", "1", "p");
    assert_eq!(rpc(&ep, 4, "tools/call", json!({"name":"other","arguments":{}})).await["error"]["code"], -32602);
    assert_eq!(rpc(&ep, 5, "tools/call", json!({"name":"check","arguments":[]})).await["error"]["code"], -32602);
    assert_eq!(rpc(&ep, 6, "tools/call", json!({"name":"check","arguments":{"a":"x".repeat(64)}})).await["error"]["code"], -32602);
    assert_eq!(rpc(&ep, 7, "tools/call", json!({"arguments":{}})).await["error"]["code"], -32602);
    assert_eq!(taken(&told), [Refusal::UnknownTool, Refusal::InvalidArguments, Refusal::InvalidArguments, Refusal::InvalidArguments]);
    assert_eq!(call_by(&ep, 8, None).await["result"]["content"][0]["text"], "ok");
    assert_eq!(call_by(&ep, 8, None).await["error"]["code"], -32602);
    assert_eq!(taken(&told), [Refusal::RepeatedRequestId], "an admitted call is no refusal");
    assert_eq!(rpc(&ep, 9, "tools/call", json!({"name":"check","arguments":{"big":true}})).await["error"]["code"], -32000);
    assert_eq!(call_by(&ep, 10, None).await["error"]["code"], -32000);
    assert_eq!(taken(&told), [Refusal::InvalidResponse, Refusal::CallLimit]);
    drop(lease);
    let (auth, host) = (ep.authorization().to_owned(), address(&ep).to_owned());
    assert_eq!(post(&ep, "{", &host, &auth, "").await.0, 200);
    assert_eq!(post(&ep, &"x".repeat(limits.body_bytes() + 1), &host, &auth, "").await.0, 413);
    assert_eq!(taken(&told), [Refusal::InvalidRequest, Refusal::TooLarge]);
    // Another bearer, another host or another path: refused before it is read, and not told.
    assert_eq!(post(&ep, "{", &host, "Bearer other", "").await.0, 401);
    assert_eq!(post(&ep, "{", "localhost:1", &auth, "").await.0, 403);
    assert_eq!(post_at(&ep, "/mcp/other", "{", &host, &auth, "").await.0, 404);
    assert_eq!(taken(&told), []);
    assert_eq!(path(&ep, 0), "/mcp/example");
    b.close().await;
}

/// A call cancelled by its lease's end is the host's own doing, not a refusal.
#[tokio::test]
async fn a_call_cancelled_by_the_end_of_its_turn_is_not_told() {
    let told = Told::default();
    let started = Arc::new(Notify::new());
    let notify = started.clone();
    let b = Bridge::start_contained(&example()[0], Limits::default(), contained(&told, 4), move |_| {
        let notify = notify.clone();
        async move {
            notify.notify_one();
            std::future::pending::<ToolOutput>().await
        }
    })
    .await
    .unwrap();
    let lease = begin(&b, "t", "1", "p");
    let ep = b.endpoint().clone();
    let outstanding = tokio::spawn(async move { call_by(&ep, 1, None).await });
    tokio::time::timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    drop(lease);
    assert_eq!(crate::tests::cancelled_reply(outstanding).await["error"]["code"], -32000);
    assert_eq!(taken(&told), []);
    b.close().await;
}

/// The record holds `calls` request IDs; the next call is refused, whatever its turn.
#[tokio::test]
async fn the_record_admits_its_reserved_calls_and_no_more() {
    let (b, told) = endpoint(Limits::default(), 2).await;
    let ep = b.endpoint().clone();
    for (turn, id) in [("1", 1), ("2", 2)] {
        let _lease = begin(&b, "t", turn, "p");
        assert_eq!(call_by(&ep, id, None).await["result"]["content"][0]["text"], "ok");
    }
    let _lease = begin(&b, "t", "3", "p");
    assert_eq!(call_by(&ep, 3, None).await["error"]["code"], -32000);
    assert_eq!(taken(&told), [Refusal::CallLimit]);
    b.close().await;
}

#[tokio::test]
async fn a_contained_endpoint_takes_bounds_in_range_and_one_thread() {
    let told = Told::default();
    let handler = |_: RawToolCall| async { ToolOutput::text("ok") };
    for (connections, calls, catalog_bytes) in [(0, 1, 1024), (33, 1, 1024), (1, 0, 1024), (1, 65_537, 1024), (1, 1, 1023), (1, 1, 1024 * 1024 + 1)] {
        let bounds = Contained { connections, calls, catalog_bytes, ..contained(&told, 1) };
        assert!(Bridge::start_contained(&example()[0], Limits::default(), bounds, handler).await.is_err(), "{connections} {calls} {catalog_bytes}");
    }
    let mut large = example()[0].clone();
    large.tools[0].description = "d".repeat(2048);
    let small = Contained { catalog_bytes: 1024, ..contained(&told, 1) };
    assert!(Bridge::start_contained(&large, Limits::default(), small, handler).await.is_err(), "a catalog over its bytes");
    let mut engines = example()[0].clone();
    engines.name = "chirality".into();
    assert!(Bridge::start_contained(&engines, Limits::default(), contained(&told, 1), handler).await.is_err(), "never the engine's namespace");
    assert!(Bridge::start_contained(&example()[0], Limits { concurrent_calls: 0, ..Limits::default() }, contained(&told, 1), handler).await.is_err());
    let b = Bridge::start_contained(&example()[0], Limits::default(), contained(&told, 1), handler).await.unwrap();
    b.hold(ThreadId("t".into())).unwrap();
    b.hold(ThreadId("t".into())).expect("the same thread can be held again");
    assert!(b.hold(ThreadId("u".into())).is_err(), "one thread");
    assert!(b.begin(ThreadId("u".into()), TurnId("1".into()), ProjectId("p".into())).is_err());
    b.close().await;
    let shared = Bridge::start(Arc::new(AppTools { namespaces: example(), handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }) }), Attribution::SharedProcess).await.unwrap();
    assert!(shared.hold(ThreadId("t".into())).is_err(), "a shared-process endpoint holds no one thread");
    shared.close().await;
    assert_eq!(taken(&told), []);
}

#[test]
fn the_contained_reservation_is_each_connections_request_with_the_catalogs_list() {
    // Each buffer at the class it is allocated at: the body, the arguments, and the larger of the response and the list.
    let limits = Limits { argument_bytes: 1000, response_bytes: 3000, ..Limits::default() };
    assert_eq!(limits.contained_reservation(2, 1024), 2 * (CONNECTION_BYTES + 128 * 1024 + 1024 + 4096));
    assert_eq!(limits.contained_reservation(1, 512), CONNECTION_BYTES + 128 * 1024 + 1024 + 4096);
    let larger = Limits { argument_bytes: 1000, response_bytes: 5000, ..Limits::default() };
    assert_eq!(larger.contained_reservation(1, 512), CONNECTION_BYTES + 128 * 1024 + 1024 + 8192);
}

#[test]
fn a_record_is_its_one_table_at_its_class() {
    let entry = std::mem::size_of::<super::super::leases::Recorded>();
    assert_eq!(entry, 56, "a text ID is kept by its key, not its text");
    assert_eq!(ENDPOINT_BYTES, 32_768);
    for calls in 0..=super::super::leases::CALLS_PER_PROCESS {
        let buckets = (calls * 8 / 7 + 1).max(4).next_power_of_two();
        // One control byte per bucket and a trailing group of sixteen.
        let allocation = buckets * (entry + 1) + 16;
        assert_eq!(record_bytes(calls), allocation.next_power_of_two(), "{calls} calls");
    }
}

#[test]
fn its_bounds_show_and_its_reporter_does_not() {
    let shown = format!("{:?}", contained(&Told::default(), 3));
    assert_eq!(shown, "Contained { connections: 2, calls: 3, catalog_bytes: 4096, .. }");
}

const DISCOVER: &str = "Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2026-07-28\r\n";
const SSE: &str = "Accept: text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\n";

fn probe() -> serde_json::Value {
    json!({"jsonrpc":"2.0","method":"server/discover","id":123,"params":{"_meta":{
        "io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientInfo":{"name":"another client","version":"1"},
        "io.modelcontextprotocol/clientCapabilities":{"roots":{"listChanged":true},"elicitation":{"form":{},"url":{}}}
    }}})
}

async fn get(ep: &crate::Endpoint, method: &str, headers: &str) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(address(ep)).await.unwrap();
    let request = format!("{method} {} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\n{headers}", path(ep, 0), address(ep), ep.authorization());
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 405 "));
    assert!(reply.lines().any(|l| l.eq_ignore_ascii_case("allow: POST")));
    assert!(reply.ends_with("\r\n\r\n"));
}

#[tokio::test]
async fn negotiation_permits_fallback_without_registering_a_catalog_or_admitting_work() {
    let (bridge, told) = endpoint(Limits::default(), 1).await;
    let ep = bridge.endpoint();
    let (status, response) = post(ep, &probe().to_string(), address(ep), ep.authorization(), DISCOVER).await;
    assert_eq!((status, response), (200, json!({"jsonrpc":"2.0","id":123,"error":{"code":-32601,"message":"Method not found."}})));
    get(ep, "GET", &format!("{SSE}\r\n")).await;
    assert_eq!(taken(&told), []);
    assert_eq!(rpc(ep, 1, "initialize", json!({"protocolVersion":"2026-07-28"})).await["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(*ep.registration.borrow(), crate::Registration::Waiting);
    assert_eq!(call_by(ep, 2, None).await["error"]["code"], -32000);
    assert_eq!(taken(&told), [Refusal::NoActiveTurn]);
    rpc(ep, 3, "tools/list", json!({})).await;
    assert_eq!(*ep.registration.borrow(), crate::Registration::Discovered);
    let _lease = begin(&bridge, "t", "1", "p");
    assert_eq!(call_by(ep, 123, None).await["result"]["content"][0]["text"], "ok");
    bridge.close().await;
}

#[tokio::test]
async fn only_a_bodyless_event_stream_get_negotiates() {
    let (bridge, told) = endpoint(Limits::default(), 1).await;
    let ep = bridge.endpoint();
    for (method, headers) in [
        ("GET", format!("{SSE}Content-Length: 2\r\n\r\n{{}}")),
        ("GET", format!("{SSE}Transfer-Encoding: chunked\r\n\r\n2\r\n{{}}\r\n0\r\n\r\n")),
        ("GET", format!("{SSE}Accept: text/event-stream\r\n\r\n")),
        ("GET", format!("{}\r\n", SSE.replace("text/event-stream", "application/json"))),
        ("GET", format!("{}\r\n", SSE.replace("2025-11-25", "invalid"))),
        ("GET", "\r\n".into()),
        ("PUT", format!("{SSE}\r\n")),
    ] {
        get(ep, method, &headers).await;
        assert_eq!(taken(&told), [Refusal::InvalidRequest], "{method} {headers}");
    }
    bridge.close().await;
}

#[tokio::test]
async fn malformed_discovery_and_other_methods_reach_the_reporter() {
    let (bridge, told) = endpoint(Limits::default(), 1).await;
    let ep = bridge.endpoint();
    let send = |body: String, headers: &'static str| async move { post(ep, &body, address(ep), ep.authorization(), headers).await };
    let request = probe();
    let mut malformed = Vec::new();
    for (pointer, value) in [
        ("/params", json!({})), ("/params/_meta", json!([])),
        ("/params/_meta/io.modelcontextprotocol~1clientInfo", json!({"name":"a"})),
        ("/params/_meta/io.modelcontextprotocol~1clientInfo/name", json!("")),
        ("/params/_meta/io.modelcontextprotocol~1clientInfo/version", json!("")),
        ("/params/_meta/io.modelcontextprotocol~1protocolVersion", json!("2025-11-25")),
        ("/params/_meta/io.modelcontextprotocol~1clientCapabilities", json!(false)),
        ("/params/_meta/io.modelcontextprotocol~1clientCapabilities/roots", json!({})),
        ("/params/_meta/io.modelcontextprotocol~1clientCapabilities/elicitation", json!([])),
        ("/params/_meta/io.modelcontextprotocol~1clientCapabilities/elicitation/form", json!(false)),
        ("/params/_meta/io.modelcontextprotocol~1clientCapabilities/elicitation/url", json!([])),
        ("/method", json!("resources/list")), ("/method", json!("server/other")),
    ] {
        let mut wrong = request.clone();
        *wrong.pointer_mut(pointer).unwrap() = value;
        malformed.push(wrong);
    }
    let mut extra = request.clone();
    extra["params"]["arguments"] = json!({});
    malformed.push(extra);
    for wrong in malformed {
        assert_eq!(send(wrong.to_string(), DISCOVER).await.1["error"]["code"], -32601);
        assert_eq!(taken(&told), [Refusal::UnknownMethod], "{wrong}");
    }
    for headers in ["", "MCP-Protocol-Version: 2026-07-28\r\n", "Accept: application/json, text/event-stream\r\n"] {
        send(request.to_string(), headers).await;
        assert_eq!(taken(&told), [Refusal::UnknownMethod]);
    }
    let array = json!(["2.0", "server/discover", 123, request["params"]]);
    send(array.to_string(), DISCOVER).await;
    assert_eq!(taken(&told), [Refusal::UnknownMethod]);
    let mut missing = request.clone();
    missing.as_object_mut().unwrap().remove("id");
    assert_eq!(send(missing.to_string(), DISCOVER).await.0, 202);
    assert_eq!(taken(&told), [Refusal::InvalidRequest]);
    send(json!({"jsonrpc":"2.0","id":123,"method":"tools/call","params":{"name":"outside"}}).to_string(), DISCOVER).await;
    assert_eq!(taken(&told), [Refusal::UnknownTool]);
    bridge.close().await;
}
