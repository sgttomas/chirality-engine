use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::time::timeout;

use super::*;
use crate::ToolContent;

fn namespace() -> ToolNamespace {
    ToolNamespace {
        name: "example".into(),
        description: "Tools offered by this host.".into(),
    }
}

fn tools() -> Vec<AppTool> {
    vec![AppTool {
        name: "check".into(),
        description: "Inspect the project.".into(),
        input_schema: json!({"type":"object"}),
    }]
}

fn activate(bridge: &Bridge, turn: &str) -> TurnLease {
    bridge.begin(ThreadId("example-thread".into()), TurnId(turn.into())).unwrap()
}

fn address(ep: &Endpoint) -> &str {
    ep.url().strip_prefix("http://").unwrap().strip_suffix("/mcp").unwrap()
}

async fn post(ep: &Endpoint, body: &str, host: &str, auth: &str, extra: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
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
    (
        status,
        if length == 0 {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

async fn rpc(ep: &Endpoint, id: i32, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
    let (status, value) = post(ep, &body, address(ep), ep.authorization(), "").await;
    assert_eq!(status, 200);
    assert_eq!(value["id"], id);
    value
}

async fn call(ep: &Endpoint, id: i32) -> Value {
    rpc(ep, id, "tools/call", json!({"name":"check","arguments":{}})).await
}

#[tokio::test]
async fn discovery_authentication_and_hosted_tool_result() {
    let (tx, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let app = AppTools {
        namespace: namespace(),
        tools: tools(),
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
    let b = Bridge::start(Arc::new(app), ProjectId("project".into())).await.unwrap();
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
    assert!(
        timeout(Duration::from_millis(20), ep.wait_for_discovery()).await.is_err(),
        "neither an unauthorized list nor initialize acknowledges a catalog"
    );
    let list = rpc(ep, 2, "tools/list", json!({})).await;
    ep.wait_for_discovery().await.unwrap();
    assert_eq!(list["result"]["tools"][0]["inputSchema"], tools()[0].input_schema);
    assert!(call(ep, 4).await["error"].is_object(), "idle is discovery-only");
    let turn = activate(&b, "turn-1");
    assert!(rpc(ep, 5, "tools/call", json!({"name":"unknown"})).await["error"].is_object());
    let result = rpc(
        ep,
        6,
        "tools/call",
        json!({"name":"check","arguments":{"n":4},"_meta":{"thread":"other thread"}}),
    )
    .await;
    assert_eq!(
        result["result"],
        json!({"isError":true, "content":[{"type":"text","text":"refused"},{"type":"image","mimeType":"image/png","data":"AA=="}]})
    );
    let input = seen.recv().await.unwrap();
    assert_eq!(input.project, Some(ProjectId("project".into())));
    assert_eq!(input.thread, ThreadId("example-thread".into()));
    assert_eq!(input.turn, TurnId("turn-1".into()));
    assert_eq!(input.namespace.as_deref(), Some("example"));
    assert_eq!(input.arguments, json!({"n":4}));
    assert!(input.item.0.starts_with("mcp-"));
    drop(turn);
    let _next = activate(&b, "turn-2");
    assert!(
        call(ep, 6).await["error"].is_object(),
        "a retried RPC ID cannot repeat an operation in a later turn"
    );
    assert!(seen.try_recv().is_err());
    b.close().await;
    assert!(b.begin(ThreadId("t".into()), TurnId("t".into())).is_err());
    assert!(TcpStream::connect(address(ep)).await.is_err());
    assert!(ep.wait_for_discovery().await.is_err());
}

#[tokio::test]
async fn raw_calls_preserve_argument_bytes_and_enforce_host_limits() {
    let (tx, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let b = Bridge::start_raw(
        &namespace(),
        &tools(),
        ProjectId("p".into()),
        Limits {
            argument_bytes: 64,
            calls_per_turn: 1,
            concurrent_calls: 1,
            ..Default::default()
        },
        move |call| {
            tx.send(call.arguments.get().to_owned()).unwrap();
            async { ToolOutput::text("received") }
        },
    )
    .await
    .unwrap();
    let ep = b.endpoint();
    let _turn = activate(&b, "t");
    assert!(rpc(ep, 10, "tools/call", json!({"name":"check","arguments":{"a":"x".repeat(64)}})).await["error"].is_object());
    assert!(rpc(ep, 44, "tools/call", json!({"name":"check","arguments":null})).await["error"].is_object());
    let args = r#"{ "n": 1.0000000000000000100, "n": 2, "\u0061":42 }"#;
    let body = format!(r#"{{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{{"name":"check","arguments":{args}}}}}"#);
    assert_eq!(
        post(ep, &body, address(ep), ep.authorization(), "").await.1["result"]["isError"],
        false
    );
    assert_eq!(seen.recv().await.as_deref(), Some(args));
    assert!(call(ep, 9).await["error"].is_object());
    assert!(seen.try_recv().is_err());
    b.close().await;
}

struct Dropped(Arc<AtomicBool>);
impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn cancellation_and_lease_generation_stop_pending_handlers() {
    let started = Arc::new(Notify::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let (signal, flag) = (started.clone(), dropped.clone());
    let b = Bridge::start_raw(&namespace(), &tools(), ProjectId("p".into()), Limits::default(), move |_| {
        let (signal, flag) = (signal.clone(), flag.clone());
        async move {
            let _guard = Dropped(flag);
            signal.notify_one();
            std::future::pending::<ToolOutput>().await
        }
    })
    .await
    .unwrap();
    let first = activate(&b, "1");
    let generation = b.session.generation();
    let ep = b.endpoint().clone();
    let outstanding = tokio::spawn(async move { call(&ep, 10).await });
    timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    let ep = b.endpoint();
    let notification = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":10}}"#;
    assert_eq!(post(ep, notification, address(ep), ep.authorization(), "").await.0, 202);
    assert!(outstanding.await.unwrap()["error"].is_object());
    assert!(dropped.swap(false, Ordering::SeqCst));

    b.deactivate();
    let second = activate(&b, "2");
    drop(first); // must not withdraw the second lease
    let protocol::Reply::Json(reply) = protocol::handle(
        &b.session,
        generation,
        br#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"check"}}"#,
    )
    .await
    else {
        panic!()
    };
    assert!(
        serde_json::from_slice::<Value>(&reply).unwrap()["error"].is_object(),
        "late body from prior turn"
    );
    let ep = ep.clone();
    let outstanding = tokio::spawn(async move { call(&ep, 12).await });
    timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    drop(second);
    assert!(outstanding.await.unwrap()["error"].is_object());
    assert!(dropped.load(Ordering::SeqCst));
    assert!(b.begin(ThreadId("different".into()), TurnId("3".into())).is_err());
    b.close().await;
}

#[tokio::test]
async fn handler_failure_does_not_end_the_listener_and_response_is_bounded() {
    let invocation = Arc::new(AtomicUsize::new(0));
    let b = Bridge::start_raw(
        &namespace(),
        &tools(),
        ProjectId("p".into()),
        Limits {
            response_bytes: 1024,
            ..Default::default()
        },
        move |_| {
            let n = invocation.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    panic!("handler panic")
                }
                if n == 1 {
                    return ToolOutput::text("x".repeat(1024));
                }
                ToolOutput::text("ok")
            }
        },
    )
    .await
    .unwrap();
    let _turn = activate(&b, "1");
    assert_eq!(call(b.endpoint(), 10).await["result"]["isError"], true);
    assert!(call(b.endpoint(), 11).await["error"].is_object());
    assert_eq!(call(b.endpoint(), 12).await["result"]["content"][0]["text"], "ok");
    b.close().await;
}

#[tokio::test]
async fn catalog_schema_retains_object_constraints_when_its_input_type_is_implicit_or_a_union() {
    let mut offered = tools();
    offered[0].input_schema = json!({"properties": {"n":{"type":"integer"}}});
    offered.push(AppTool {
        name: "other".into(),
        description: "".into(),
        input_schema: json!({"type":["object","null"],"additionalProperties":false}),
    });
    let bridge = Bridge::start_raw(&namespace(), &offered, ProjectId("p".into()), Limits::default(), |_| async {
        ToolOutput::text("")
    })
    .await
    .unwrap();
    let list = rpc(bridge.endpoint(), 1, "tools/list", json!({})).await;
    assert_eq!(
        list["result"]["tools"][0]["inputSchema"],
        json!({"type":"object","properties":{"n":{"type":"integer"}}})
    );
    assert_eq!(
        list["result"]["tools"][1]["inputSchema"],
        json!({"type":"object","additionalProperties":false})
    );
    bridge.close().await;
}

#[tokio::test]
async fn outstanding_handlers_are_dropped_before_close_returns() {
    let started = Arc::new(Notify::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let (signal, flag) = (started.clone(), dropped.clone());
    let b = Bridge::start_raw(&namespace(), &tools(), ProjectId("p".into()), Limits::default(), move |_| {
        let (signal, flag) = (signal.clone(), flag.clone());
        async move {
            let _guard = Dropped(flag);
            signal.notify_one();
            std::future::pending::<ToolOutput>().await
        }
    })
    .await
    .unwrap();
    let _turn = activate(&b, "1");
    let ep = b.endpoint();
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    let body = r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"check"}}"#;
    let wire = format!(
        "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        address(ep),
        ep.authorization(),
        body.len()
    );
    stream.write_all(wire.as_bytes()).await.unwrap();
    timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    timeout(Duration::from_secs(2), b.close())
        .await
        .expect("close cannot wait for an unresponsive host operation");
    assert!(dropped.load(Ordering::SeqCst));
}
