//! What the endpoint refuses before a call runs: a listener off loopback, a
//! request past a bound, a malformed request; and the bearer kept out of its
//! formatting.
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::tests::{address, begin, call_by, example, path, pending_bridge, post, read_response, rpc};
use super::*;

async fn quiet(limits: Limits) -> Bridge {
    Bridge::start_raw(&example(), Attribution::SessionBound, limits, |_| async { ToolOutput::text("ok") }).await.unwrap()
}

/// Sends `request` as written, then reads the response.
async fn raw(ep: &Endpoint, request: String) -> (u16, Value) {
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    read_response(stream).await
}

fn head(ep: &Endpoint, method: &str, content_type: &str, framing: &str) -> String {
    format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nContent-Type: {content_type}\r\n{framing}\r\n",
        path(ep, 0),
        address(ep),
        ep.authorization()
    )
}

#[tokio::test]
async fn the_endpoint_listens_on_loopback_only_and_never_shows_its_bearer() {
    for addr in ["0.0.0.0:0", "192.0.2.1:0", "[::]:0"] {
        assert!(http::listen(addr.parse().unwrap()).await.is_err(), "{addr}");
    }
    let bridge = quiet(Limits::default()).await;
    let ep = bridge.endpoint();
    assert!(ep.servers()[0].url().starts_with("http://127.0.0.1:"));
    let bearer = ep.authorization().strip_prefix("Bearer ").unwrap();
    assert_eq!(bearer.len(), 32);
    for shown in [format!("{ep:?}"), format!("{bridge:?}"), format!("{:?}", ep.servers()), format!("{:#?}", bridge)] {
        assert!(!shown.contains(bearer), "{shown}");
        assert!(shown.contains("/mcp/example"), "{shown}");
    }
    let other = quiet(Limits::default()).await;
    assert_ne!(other.endpoint().authorization(), ep.authorization(), "each endpoint its own bearer");
    let refused = post(other.endpoint(), r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#, address(other.endpoint()), ep.authorization(), "").await;
    assert_eq!(refused, (401, Value::Null), "nothing echoed");
    bridge.close().await;
    other.close().await;
}

#[tokio::test]
async fn limits_out_of_range_are_refused_before_anything_listens() {
    let base = Limits::default();
    for limits in [
        Limits { argument_bytes: 0, ..base },
        Limits { response_bytes: 1023, ..base },
        Limits { concurrent_calls: 17, ..base },
        Limits { calls_per_turn: 15, ..base },
        Limits { call_timeout: Duration::ZERO, ..base },
        Limits { call_timeout: Duration::from_secs(86401), ..base },
    ] {
        assert!(Bridge::start_raw(&example(), Attribution::SessionBound, limits, |_| async { ToolOutput::text("") }).await.is_err(), "{limits:?}");
    }
    let mut huge = example();
    huge[0].tools = (0..1025).map(|n| AppTool { name: format!("t{n}"), description: String::new(), input_schema: json!({}) }).collect();
    assert!(Bridge::start_raw(&huge, Attribution::SessionBound, base, |_| async { ToolOutput::text("") }).await.is_err(), "too many tools");
    huge[0].tools.truncate(2);
    huge[0].tools[0].description = "d".repeat(catalog::CATALOG_BYTES);
    assert!(Bridge::start_raw(&huge, Attribution::SessionBound, base, |_| async { ToolOutput::text("") }).await.is_err(), "too large a catalog");
    assert_eq!(base.body_bytes(), 1024 * 1024 + ENVELOPE_BYTES);
    assert_eq!(base.request_reservation(), CONNECTION_BYTES + base.body_bytes() + 1024 * 1024 + 8 * 1024 * 1024);
    let small = Limits { argument_bytes: 1024, response_bytes: 1024, ..base };
    assert_eq!(small.request_reservation(), CONNECTION_BYTES + 1024 + ENVELOPE_BYTES + 1024 + LIST_BYTES, "a catalog's list may be the largest response");
    assert_eq!(base.encoding_reservation(), CONNECTIONS * base.request_reservation());
}

#[tokio::test]
async fn oversized_bodies_are_refused_with_or_without_a_declared_length() {
    let bridge = quiet(Limits { argument_bytes: 16, ..Default::default() }).await;
    let ep = bridge.endpoint();
    let max = bridge.session.limits.body_bytes();
    let over = format!("{}{}", head(ep, "POST", "application/json", &format!("Content-Length: {}\r\n", max + 1)), " ".repeat(max + 1));
    assert_eq!(raw(ep, over).await.0, 413);
    let chunk = " ".repeat(max / 2 + 1);
    let chunked = format!("{}{:x}\r\n{chunk}\r\n{:x}\r\n{chunk}\r\n0\r\n\r\n", head(ep, "POST", "application/json", "Transfer-Encoding: chunked\r\n"), chunk.len(), chunk.len());
    assert_eq!(raw(ep, chunked).await.0, 413);
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let fine = format!("{}{:x}\r\n{body}\r\n0\r\n\r\n", head(ep, "POST", "application/json", "Transfer-Encoding: chunked\r\n"), body.len());
    assert_eq!(raw(ep, fine).await, (200, json!({"jsonrpc":"2.0","id":1,"result":{}})), "a chunked body within the bound");
    let broken = format!("{}zz\r\n{body}\r\n0\r\n\r\n", head(ep, "POST", "application/json", "Transfer-Encoding: chunked\r\n"));
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    stream.write_all(broken.as_bytes()).await.unwrap();
    let (status, _) = read_response(stream).await;
    assert_eq!(status, 400);
    bridge.close().await;
}

#[tokio::test(start_paused = true)]
async fn a_body_that_never_arrives_is_refused_in_time() {
    let bridge = quiet(Limits::default()).await;
    let ep = bridge.endpoint();
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    stream.write_all(head(ep, "POST", "application/json", "Content-Length: 100\r\n").as_bytes()).await.unwrap();
    assert_eq!(read_response(stream).await.0, 408);
    bridge.close().await;
}

#[tokio::test]
async fn requests_other_than_json_posts_of_json_rpc_are_refused() {
    let bridge = quiet(Limits::default()).await;
    let ep = bridge.endpoint();
    let (status, _) = raw(ep, head(ep, "GET", "application/json", "")).await;
    assert_eq!(status, 405);
    assert_eq!(raw(ep, head(ep, "POST", "text/plain", "Content-Length: 0\r\n")).await.0, 415);
    let ok = |body: &str| format!("{}{body}", head(ep, "POST", "application/json; charset=utf-8", &format!("Content-Length: {}\r\n", body.len())));
    assert_eq!(raw(ep, ok("{")).await.1["error"]["code"], -32700);
    assert_eq!(raw(ep, ok(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#)).await.1["error"]["code"], -32600);
    assert_eq!(raw(ep, ok(&format!(r#"{{"jsonrpc":"2.0","id":"{}","method":"ping"}}"#, "i".repeat(257)))).await.1["error"]["code"], -32600);
    assert_eq!(raw(ep, ok(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)).await.0, 202);
    assert_eq!(raw(ep, ok(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{}}"#)).await.0, 202);
    assert_eq!(rpc(ep, 1, "ping", json!({})).await["result"], json!({}));
    assert_eq!(rpc(ep, 2, "resources/list", json!({})).await["error"]["code"], -32601);
    assert_eq!(rpc(ep, 3, "initialize", json!({})).await["error"]["code"], -32602);
    assert_eq!(rpc(ep, 4, "initialize", json!({"protocolVersion":"1999-01-01"})).await["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(rpc(ep, 5, "tools/call", json!({"arguments":{}})).await["error"]["code"], -32602);
    let text_id = raw(ep, ok(r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#)).await.1;
    assert_eq!(text_id["id"], "a");
    bridge.close().await;
}

#[tokio::test]
async fn calls_past_the_concurrency_or_time_bound_are_refused() {
    let (bridge, started, _) = pending_bridge(Attribution::SharedProcess).await;
    let ep = bridge.endpoint().clone();
    let leases: Vec<_> = (0..17).map(|n| begin(&bridge, &format!("t{n}"), "1", "p")).collect();
    let mut running = Vec::new();
    for n in 0..16 {
        let ep = ep.clone();
        running.push(tokio::spawn(async move { call_by(&ep, n, Some(&format!("t{n}"))).await }));
        timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    }
    let over = call_by(&ep, 16, Some("t16")).await;
    assert_eq!(over["error"]["code"], -32000, "sixteen run at once across every caller: {over}");
    drop(leases);
    for call in running {
        assert!(call.await.unwrap()["error"].is_object());
    }
    bridge.close().await;

    let limits = Limits { call_timeout: Duration::from_millis(50), ..Default::default() };
    let slow = Bridge::start_raw(&example(), Attribution::SessionBound, limits, |_| std::future::pending::<ToolOutput>()).await.unwrap();
    let _turn = begin(&slow, "t", "1", "p");
    let late = call_by(slow.endpoint(), 1, None).await;
    assert_eq!(late["result"]["isError"], true);
    assert_eq!(late["result"]["content"][0]["text"], "The application tool did not answer in time.");
    slow.close().await;
}
