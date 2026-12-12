use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::time::timeout;

use super::*;

pub(crate) fn namespace(name: &str, tools: &[&str]) -> ToolNamespace {
    ToolNamespace {
        name: name.into(),
        description: "Tools offered by this host.".into(),
        tools: tools
            .iter()
            .map(|t| AppTool {
                name: (*t).into(),
                description: "Inspect the project.".into(),
                input_schema: json!({"type":"object"}),
                approval: ToolApproval::Ask,
            })
            .collect(),
    }
}

pub(crate) fn example() -> Vec<ToolNamespace> {
    vec![namespace("example", &["check"])]
}

pub(crate) fn begin(bridge: &Bridge, thread: &str, turn: &str, project: &str) -> TurnLease {
    bridge.begin(ThreadId(thread.into()), TurnId(turn.into()), ProjectId(project.into())).unwrap()
}

fn activate(bridge: &Bridge, turn: &str) -> TurnLease {
    begin(bridge, "example-thread", turn, "project")
}

/// `host:port` of the endpoint.
pub(crate) fn address(ep: &Endpoint) -> &str {
    let url = ep.servers()[0].url();
    &url["http://".len()..url.find("/mcp/").unwrap()]
}

/// The path of namespace `index`'s server.
pub(crate) fn path(ep: &Endpoint, index: usize) -> &str {
    let url = ep.servers()[index].url();
    &url[url.find("/mcp/").unwrap()..]
}

pub(crate) async fn read_response(stream: TcpStream) -> (u16, Value) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    let status = line.split_ascii_whitespace().nth(1).unwrap().parse().unwrap();
    let mut length = 0;
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).await.unwrap(), 0, "incomplete HTTP response");
        if line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await.unwrap();
    (status, if length == 0 { Value::Null } else { serde_json::from_slice(&bytes).unwrap() })
}

/// Whether a closed endpoint's address and bearer admit nothing: nothing
/// listens there, or what took the port since refuses its bearer.
pub(crate) async fn admits_nothing(ep: &Endpoint) -> bool {
    let Ok(mut stream) = TcpStream::connect(address(ep)).await else { return true };
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let request = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        path(ep, 0),
        address(ep),
        ep.authorization(),
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response).await;
    !response.starts_with("HTTP/1.1 200")
}

pub(crate) async fn post_at(ep: &Endpoint, target: &str, body: &str, host: &str, auth: &str, extra: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    let request = format!(
        "POST {target} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    read_response(stream).await
}

pub(crate) async fn post(ep: &Endpoint, body: &str, host: &str, auth: &str, extra: &str) -> (u16, Value) {
    post_at(ep, path(ep, 0), body, host, auth, extra).await
}

/// A request to namespace `index`, answered with JSON.
pub(crate) async fn rpc_to(ep: &Endpoint, index: usize, id: i64, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
    let (status, value) = post_at(ep, path(ep, index), &body, address(ep), ep.authorization(), "").await;
    assert_eq!(status, 200);
    assert_eq!(value["id"], id);
    value
}

pub(crate) async fn rpc(ep: &Endpoint, id: i64, method: &str, params: Value) -> Value {
    rpc_to(ep, 0, id, method, params).await
}

/// A call of `check` by `thread` (a shared-process endpoint's caller), or by no one named.
pub(crate) async fn call_by(ep: &Endpoint, id: i64, thread: Option<&str>) -> Value {
    let params = match thread {
        Some(thread) => json!({"name":"check","arguments":{},"_meta":{"threadId":thread}}),
        None => json!({"name":"check","arguments":{}}),
    };
    rpc(ep, id, "tools/call", params).await
}

async fn call(ep: &Endpoint, id: i64) -> Value {
    call_by(ep, id, None).await
}

#[tokio::test]
async fn discovery_authentication_and_hosted_tool_result() {
    let (tx, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let app = AppTools {
        namespaces: example(),
        handler: Arc::new(move |input: ToolCall| {
            tx.send(input).unwrap();
            async {
                ToolOutput {
                    success: false,
                    content: vec![
                        ToolContent::Text("refused".into()),
                        ToolContent::Image("data:image/png;base64,AA==".into()),
                    ],
                }
            }
        }),
    };
    let b = Bridge::start(Arc::new(app), Attribution::SessionBound).await.unwrap();
    let ep = b.endpoint();
    let body = r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#;
    for (host, auth, extra, expected) in [
        (address(ep), "Bearer different", "", 401),
        (address(ep), ep.authorization(), "Origin: https://other.invalid\r\n", 403),
        ("invalid", ep.authorization(), "", 403),
        (address(ep), ep.authorization(), "Authorization: Bearer ambiguous\r\n", 401),
    ] {
        assert_eq!(post(ep, body, host, auth, extra).await.0, expected);
    }
    let init = rpc(ep, 1, "initialize", json!({"protocolVersion":"2025-06-18"})).await;
    assert_eq!(init["result"]["capabilities"], json!({"tools":{}}));
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "example");
    assert!(
        timeout(Duration::from_millis(20), ep.wait_for_discovery()).await.is_err(),
        "neither an unauthorized list nor initialize acknowledges a catalog"
    );
    let list = rpc(ep, 2, "tools/list", json!({})).await;
    ep.wait_for_discovery().await.unwrap();
    assert_eq!(list["result"]["tools"][0]["inputSchema"], json!({"type":"object"}));
    assert!(call(ep, 4).await["error"].is_object(), "idle is discovery-only");
    let turn = activate(&b, "turn-1");
    assert!(rpc(ep, 5, "tools/call", json!({"name":"unknown"})).await["error"].is_object());
    let result = rpc(
        ep,
        6,
        "tools/call",
        json!({"name":"check","arguments":{"n":4},"_meta":{"threadId":"other thread"}}),
    )
    .await;
    assert_eq!(
        result["result"],
        json!({"isError":true, "content":[{"type":"text","text":"refused"},{"type":"image","mimeType":"image/png","data":"AA=="}]})
    );
    let input = seen.recv().await.unwrap();
    assert_eq!(input.project, ProjectId("project".into()));
    assert_eq!(input.thread, ThreadId("example-thread".into()), "a session-bound endpoint takes no caller from the client");
    assert_eq!(input.turn, TurnId("turn-1".into()));
    assert_eq!(input.namespace.as_deref(), Some("example"));
    assert_eq!(input.arguments, r#"{"n":4}"#);
    assert_eq!(input.arguments_json().unwrap(), json!({"n":4}));
    assert!(input.item.0.starts_with("mcp-"));
    // The hosted path hands over the exact text too: nothing is parsed or re-encoded on the way.
    let args = r#"{ "n": 1e400, "n": 2, "\u0061":42 }"#;
    let exact = format!(r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"check","arguments":{args}}}}}"#);
    let (_, reply) = post(ep, &exact, address(ep), ep.authorization(), "").await;
    assert!(reply["result"].is_object(), "{reply}");
    assert_eq!(seen.recv().await.unwrap().arguments, args, "duplicate keys and all");
    drop(turn);
    let _next = activate(&b, "turn-2");
    assert!(
        call(ep, 6).await["error"].is_object(),
        "a retried RPC ID cannot repeat an operation in a later turn"
    );
    assert!(seen.try_recv().is_err());
    b.close().await;
    assert!(b.begin(ThreadId("example-thread".into()), TurnId("t".into()), ProjectId("p".into())).is_err(), "closed, even to its own thread");
    assert!(admits_nothing(ep).await);
    assert!(ep.wait_for_discovery().await.is_err());
}

#[tokio::test]
async fn raw_calls_preserve_argument_bytes_and_enforce_host_limits() {
    let (tx, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let limits = Limits { argument_bytes: 64, calls_per_turn: 1, concurrent_calls: 1, ..Default::default() };
    let b = Bridge::start_raw(&example(), Attribution::SessionBound, limits, move |call| {
        tx.send(call.arguments.get().to_owned()).unwrap();
        async { ToolOutput::text("received") }
    })
    .await
    .unwrap();
    let ep = b.endpoint();
    let _turn = activate(&b, "t");
    assert!(rpc(ep, 10, "tools/call", json!({"name":"check","arguments":{"a":"x".repeat(64)}})).await["error"].is_object());
    assert!(rpc(ep, 44, "tools/call", json!({"name":"check","arguments":null})).await["error"].is_object());
    let args = r#"{ "n": 1.0000000000000000100, "n": 2, "a":42 }"#;
    let body = format!(r#"{{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{{"name":"check","arguments":{args}}}}}"#);
    assert_eq!(post(ep, &body, address(ep), ep.authorization(), "").await.1["result"]["isError"], false);
    assert_eq!(seen.recv().await.as_deref(), Some(args), "the arguments' bytes, duplicate keys and all");
    assert!(call(ep, 9).await["error"].is_object(), "one call per turn");
    assert!(seen.try_recv().is_err());
    b.close().await;
}

struct Dropped(Arc<AtomicBool>);
impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A bridge whose handler signals `started` and never answers, setting `dropped` when its future is dropped.
pub(crate) async fn pending_bridge(attribution: Attribution) -> (Bridge, Arc<Notify>, Arc<AtomicBool>) {
    let started = Arc::new(Notify::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let (signal, flag) = (started.clone(), dropped.clone());
    let b = Bridge::start_raw(&example(), attribution, Limits::default(), move |_| {
        let (signal, flag) = (signal.clone(), flag.clone());
        async move {
            let _guard = Dropped(flag);
            signal.notify_one();
            std::future::pending::<ToolOutput>().await
        }
    })
    .await
    .unwrap();
    (b, started, dropped)
}

pub(crate) async fn cancelled_reply(call: tokio::task::JoinHandle<Value>) -> Value {
    timeout(Duration::from_secs(10), call).await.expect("the cancelled call returns").unwrap()
}

#[tokio::test]
async fn cancellation_and_lease_generation_stop_pending_handlers() {
    let (b, started, dropped) = pending_bridge(Attribution::SessionBound).await;
    let first = activate(&b, "1");
    let issued_then = b.session.issued();
    let ep = b.endpoint().clone();
    let outstanding = tokio::spawn(async move { call(&ep, 10).await });
    timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    let ep = b.endpoint();
    let notification = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":10}}"#;
    assert_eq!(post(ep, notification, address(ep), ep.authorization(), "").await.0, 202);
    assert!(cancelled_reply(outstanding).await["error"].is_object());
    assert!(dropped.swap(false, Ordering::SeqCst));

    b.deactivate();
    let second = activate(&b, "2");
    drop(first); // must not withdraw the second lease
    let Ok(request) = protocol::parse(br#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"check"}}"#, false) else { panic!() };
    let protocol::Reply::Refused(reply, Refusal::NoActiveTurn) = protocol::run(&b.session, 0, issued_then, request).await else { panic!() };
    assert!(serde_json::from_slice::<Value>(&reply).unwrap()["error"].is_object(), "late body from prior turn");
    let ep = ep.clone();
    let outstanding = tokio::spawn(async move { call(&ep, 12).await });
    timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    drop(second);
    assert!(cancelled_reply(outstanding).await["error"].is_object());
    assert!(dropped.load(Ordering::SeqCst));
    assert!(b.begin(ThreadId("different".into()), TurnId("3".into()), ProjectId("p".into())).is_err());
    b.close().await;
}

#[tokio::test]
async fn handler_failure_does_not_end_the_listener_and_response_is_bounded() {
    let invocation = Arc::new(AtomicUsize::new(0));
    let limits = Limits { response_bytes: 1024, ..Default::default() };
    let b = Bridge::start_raw(&example(), Attribution::SessionBound, limits, move |_| {
        let n = invocation.fetch_add(1, Ordering::SeqCst);
        async move {
            match n {
                0 => panic!("handler panic"),
                1 => ToolOutput::text("x".repeat(1024)),
                2 => ToolOutput::text("x".repeat(1000)),
                3 => ToolOutput { success: true, content: vec![ToolContent::Image("https://remote.invalid/a.png".into())] },
                _ => ToolOutput::text("ok"),
            }
        }
    })
    .await
    .unwrap();
    let _turn = activate(&b, "1");
    assert_eq!(call(b.endpoint(), 10).await["result"]["isError"], true);
    assert!(call(b.endpoint(), 11).await["error"].is_object(), "over the limit by its parts");
    assert!(call(b.endpoint(), 12).await["error"].is_object(), "over the limit once encoded");
    assert!(call(b.endpoint(), 13).await["error"].is_object(), "no remote image");
    assert_eq!(call(b.endpoint(), 14).await["result"]["content"][0]["text"], "ok");
    b.close().await;
}

#[tokio::test]
async fn catalog_schema_retains_object_constraints_when_its_input_type_is_implicit_or_a_union() {
    let mut offered = example();
    offered[0].tools[0].input_schema = json!({"properties": {"n":{"type":"integer"}}});
    offered[0].tools.push(AppTool {
        name: "other".into(),
        description: "".into(),
        input_schema: json!({"type":["object","null"],"additionalProperties":false}),
        approval: ToolApproval::Ask,
    });
    let bridge = Bridge::start_raw(&offered, Attribution::SessionBound, Limits::default(), |_| async { ToolOutput::text("") }).await.unwrap();
    let list = rpc(bridge.endpoint(), 1, "tools/list", json!({})).await;
    assert_eq!(list["result"]["tools"][0]["inputSchema"], json!({"type":"object","properties":{"n":{"type":"integer"}}}));
    assert_eq!(list["result"]["tools"][1]["inputSchema"], json!({"type":"object","additionalProperties":false}));
    bridge.close().await;
}

#[tokio::test]
async fn outstanding_handlers_are_dropped_before_close_returns() {
    let (b, started, dropped) = pending_bridge(Attribution::SessionBound).await;
    let _turn = activate(&b, "1");
    let ep = b.endpoint();
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    let body = r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"check"}}"#;
    let wire = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        path(ep, 0),
        address(ep),
        ep.authorization(),
        body.len()
    );
    stream.write_all(wire.as_bytes()).await.unwrap();
    timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    timeout(Duration::from_secs(2), b.close()).await.expect("close cannot wait for an unresponsive host operation");
    assert!(dropped.load(Ordering::SeqCst));
}

/// Panics on its first call before returning any future, then answers.
struct PanicsFirst(AtomicUsize);

impl ToolHandler for PanicsFirst {
    fn call(&self, _: ToolCall) -> ToolFuture {
        if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("the handler panics before returning its future");
        }
        Box::pin(async { ToolOutput::text("ok") })
    }
}

#[tokio::test]
async fn a_handler_that_panics_before_returning_its_future_answers_its_call_as_failed() {
    let app = AppTools { namespaces: example(), handler: Arc::new(PanicsFirst(AtomicUsize::new(0))) };
    let hosted = Bridge::start(Arc::new(app), Attribution::SessionBound).await.unwrap();
    let raw_calls = Arc::new(AtomicUsize::new(0));
    let counted = raw_calls.clone();
    let raw = Bridge::start_raw(&example(), Attribution::SessionBound, Limits::default(), move |_| {
        assert_ne!(counted.fetch_add(1, Ordering::SeqCst), 0, "the raw handler panics before returning its future");
        async { ToolOutput::text("ok") }
    })
    .await
    .unwrap();
    for b in [&hosted, &raw] {
        let _turn = activate(b, "1");
        let failed = call(b.endpoint(), 1).await;
        assert_eq!(failed["result"]["isError"], true, "{failed}");
        assert_eq!(failed["result"]["content"][0]["text"], "The application tool handler panicked.");
        assert_eq!(call(b.endpoint(), 2).await["result"]["content"][0]["text"], "ok", "the bridge goes on");
        b.close().await;
    }
}
