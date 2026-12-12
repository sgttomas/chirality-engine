//! Per-caller leases on both kinds of endpoint: who a call is admitted as,
//! under which lease, and when it is refused.
use std::sync::atomic::Ordering;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::tests::{address, begin, call_by, example, namespace, path, pending_bridge, read_response, rpc_to};
use super::*;

/// A bridge whose handler tells each call it receives, and answers with its thread.
async fn telling(namespaces: &[ToolNamespace], attribution: Attribution) -> (Bridge, mpsc::UnboundedReceiver<RawToolCall>) {
    let (tx, seen) = mpsc::unbounded_channel();
    let bridge = Bridge::start_raw(namespaces, attribution, Limits::default(), move |call: RawToolCall| {
        let thread = call.thread.0.clone();
        tx.send(call).unwrap();
        async move { ToolOutput::text(thread) }
    })
    .await
    .unwrap();
    (bridge, seen)
}

fn refused(reply: &Value) -> bool {
    reply["error"].is_object()
}

fn answered_as(reply: &Value) -> &str {
    reply["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("an answer: {reply}"))
}

#[tokio::test]
async fn a_shared_process_endpoint_admits_each_thread_under_its_own_lease_only() {
    let (b, mut seen) = telling(&example(), Attribution::SharedProcess).await;
    assert_eq!(b.attribution(), Attribution::SharedProcess);
    let ep = b.endpoint().clone();
    let north = begin(&b, "north", "n1", "bridge-project");
    let _south = begin(&b, "south", "s1", "tunnel-project");
    assert!(b.begin(ThreadId("north".into()), TurnId("n2".into()), ProjectId("bridge-project".into())).is_err(), "one lease per thread");

    let (a, z) = tokio::join!(call_by(&ep, 1, Some("north")), call_by(&ep, 2, Some("south")));
    assert_eq!((answered_as(&a), answered_as(&z)), ("north", "south"));
    let mut calls: Vec<_> = [seen.recv().await.unwrap(), seen.recv().await.unwrap()].into_iter().map(|c| (c.thread.0, c.turn.0, c.project.0)).collect();
    calls.sort();
    assert_eq!(calls, [("north".into(), "n1".into(), "bridge-project".into()), ("south".into(), "s1".into(), "tunnel-project".into())]);

    assert!(refused(&call_by(&ep, 3, None).await), "a call naming no thread is never given a default one");
    assert!(refused(&call_by(&ep, 4, Some("stranger")).await), "nor one naming a thread with no lease");
    drop(north);
    assert!(refused(&call_by(&ep, 5, Some("north")).await), "an idle thread is refused while another's turn runs");
    assert!(seen.try_recv().is_err());

    // A subagent's lease outlives its parent's turn.
    let _subagent = begin(&b, "north-subagent", "c1", "bridge-project");
    let reply = call_by(&ep, 6, Some("north-subagent")).await;
    assert_eq!(answered_as(&reply), "north-subagent");
    assert_eq!(seen.recv().await.unwrap().turn, TurnId("c1".into()));
    b.close().await;
}

#[tokio::test]
async fn only_the_admitted_thread_turn_and_project_remain_active_until_withdrawn() {
    let (bridge, _) = telling(&example(), Attribution::SessionBound).await;
    let active = |thread: &str, turn: &str, project: &str| bridge.active(&ThreadId(thread.into()), &TurnId(turn.into()), &ProjectId(project.into()));
    let first = begin(&bridge, "a", "1", "p");
    assert!(active("a", "1", "p"));
    assert!(!active("foreign", "1", "p"));
    assert!(!active("a", "1", "q"));
    drop(first);
    assert!(!active("a", "1", "p"));
    let _second = begin(&bridge, "a", "2", "p");
    assert!(!active("a", "1", "p"));
    assert!(active("a", "2", "p"));
    bridge.deactivate();
    assert!(!active("a", "2", "p"));
    bridge.close().await;
}

#[tokio::test]
async fn a_session_bound_endpoint_attributes_every_call_to_its_sessions_thread() {
    let (b, mut seen) = telling(&example(), Attribution::SessionBound).await;
    let ep = b.endpoint().clone();
    assert!(refused(&call_by(&ep, 1, None).await), "no lease yet");
    let _turn = begin(&b, "parent", "p1", "project");
    assert!(b.begin(ThreadId("other".into()), TurnId("o1".into()), ProjectId("project".into())).is_err(), "one thread per session");
    // A subagent's call carries no identity, or a supplier's own metadata; either is the session's.
    let unnamed = rpc_to(&ep, 0, 2, "tools/call", json!({"name":"check","arguments":{}})).await;
    let claude = rpc_to(&ep, 0, 3, "tools/call", json!({"name":"check","arguments":{},"_meta":{"claudecode/toolUseId":"toolu_1"}})).await;
    let named = call_by(&ep, 4, Some("some-subagent")).await;
    for reply in [&unnamed, &claude, &named] {
        assert_eq!(answered_as(reply), "parent");
    }
    for _ in 0..3 {
        let call = seen.recv().await.unwrap();
        assert_eq!((call.thread.0.as_str(), call.turn.0.as_str(), call.project.0.as_str()), ("parent", "p1", "project"));
    }
    b.close().await;
}

#[tokio::test]
async fn a_body_held_past_stop_is_refused_in_the_threads_next_turn() {
    for attribution in [Attribution::SessionBound, Attribution::SharedProcess] {
        let (b, mut seen) = telling(&example(), attribution).await;
        let ep = b.endpoint().clone();
        let first = begin(&b, "t", "turn-1", "p");
        let body = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"check","arguments":{},"_meta":{"threadId":"t"}}}"#;
        let mut stream = TcpStream::connect(address(&ep)).await.unwrap();
        let head = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            path(&ep, 0),
            address(&ep),
            ep.authorization(),
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&body.as_bytes()[..10]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(first); // Stop
        let _next = begin(&b, "t", "turn-2", "p");
        stream.write_all(&body.as_bytes()[10..]).await.unwrap();
        let (status, reply) = read_response(stream).await;
        assert_eq!(status, 200);
        assert!(refused(&reply), "{attribution:?}: {reply}");
        assert!(seen.try_recv().is_err(), "the handler never saw it");
        // The same thread's call made in its new turn is admitted.
        let reply = call_by(&ep, 8, Some("t")).await;
        assert_eq!(answered_as(&reply), "t");
        assert_eq!(seen.recv().await.unwrap().turn, TurnId("turn-2".into()));
        b.close().await;
    }
}

#[tokio::test]
async fn request_ids_are_unique_per_caller_not_per_endpoint() {
    let (b, mut seen) = telling(&example(), Attribution::SharedProcess).await;
    let ep = b.endpoint().clone();
    let _a = begin(&b, "a", "1", "p");
    let _b = begin(&b, "b", "1", "q");
    assert_eq!(answered_as(&call_by(&ep, 1, Some("a")).await), "a");
    assert_eq!(answered_as(&call_by(&ep, 1, Some("b")).await), "b", "another caller's equal ID");
    let repeat = call_by(&ep, 1, Some("a")).await;
    assert_eq!(repeat["error"]["code"], -32602, "the same caller's repeat: {repeat}");
    assert_eq!([seen.recv().await.unwrap().thread.0, seen.recv().await.unwrap().thread.0], ["a", "b"]);
    assert!(seen.try_recv().is_err());
    b.close().await;
}

#[tokio::test]
async fn revocation_drops_the_bridges_future_and_leaves_the_applications_work_to_finish() {
    let (b, started, dropped) = pending_bridge(Attribution::SharedProcess).await;
    let lease = begin(&b, "t", "1", "p");
    let ep = b.endpoint().clone();
    let outstanding = tokio::spawn(async move { call_by(&ep, 1, Some("t")).await });
    timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    drop(lease);
    assert!(refused(&super::tests::cancelled_reply(outstanding).await), "a withdrawn lease's pending call is refused");
    assert!(dropped.load(Ordering::SeqCst));
    b.close().await;

    // The application's own work, spawned by a call, is not the bridge's to end.
    let (done_tx, mut done) = mpsc::unbounded_channel();
    let (began_tx, mut began) = mpsc::unbounded_channel();
    let b = Bridge::start_raw(&example(), Attribution::SessionBound, Limits::default(), move |call: RawToolCall| {
        let (done_tx, began_tx) = (done_tx.clone(), began_tx.clone());
        async move {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                done_tx.send(call.arguments.get().to_owned()).unwrap();
            });
            began_tx.send(()).unwrap();
            std::future::pending::<ToolOutput>().await
        }
    })
    .await
    .unwrap();
    let _turn = begin(&b, "t", "1", "p");
    let ep = b.endpoint().clone();
    let outstanding = tokio::spawn(async move { rpc_to(&ep, 0, 2, "tools/call", json!({"name":"check","arguments":{"keep":1}})).await });
    timeout(Duration::from_secs(10), began.recv()).await.expect("the handler starts its work").unwrap();
    timeout(Duration::from_secs(2), b.close()).await.expect("close returns once the bridge's futures are dropped");
    outstanding.abort();
    assert_eq!(timeout(Duration::from_secs(2), done.recv()).await.unwrap().as_deref(), Some(r#"{"keep":1}"#));
}

#[tokio::test]
async fn one_endpoint_serves_several_namespaces_or_none_and_never_the_engines() {
    let namespaces = [namespace("estimate", &["check", "price"]), namespace("survey", &["check", "plot"])];
    let (b, mut seen) = telling(&namespaces, Attribution::SessionBound).await;
    let ep = b.endpoint().clone();
    let names: Vec<_> = ep.servers().iter().map(|s| (s.name(), s.tool_names().join(","))).collect();
    assert_eq!(names, [("estimate", "check,price".into()), ("survey", "check,plot".into())]);
    assert_eq!(address(&ep), &ep.servers()[1].url()["http://".len()..ep.servers()[1].url().find("/mcp/").unwrap()], "one listener");
    assert!(format!("{ep:?}").contains("survey"));
    let first = rpc_to(&ep, 0, 1, "tools/list", json!({})).await;
    assert!(timeout(Duration::from_millis(20), ep.wait_for_discovery()).await.is_err(), "discovery waits for every namespace");
    let second = rpc_to(&ep, 1, 2, "tools/list", json!({})).await;
    rpc_to(&ep, 1, 3, "tools/list", json!({})).await;
    ep.wait_for_discovery().await.unwrap();
    let listed = |reply: &Value| reply["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!((listed(&first), listed(&second)), (vec!["check".to_owned(), "price".into()], vec!["check".to_owned(), "plot".into()]));
    let _turn = begin(&b, "t", "1", "p");
    let plot = rpc_to(&ep, 1, 4, "tools/call", json!({"name":"plot","arguments":{}})).await;
    let check = rpc_to(&ep, 0, 5, "tools/call", json!({"name":"check","arguments":{}})).await;
    assert_eq!((answered_as(&plot), answered_as(&check)), ("t", "t"));
    assert!(refused(&rpc_to(&ep, 0, 6, "tools/call", json!({"name":"plot","arguments":{}})).await), "each namespace offers its own tools");
    let calls = [seen.try_recv().unwrap(), seen.try_recv().unwrap()];
    assert_eq!(calls.map(|c| (c.namespace, c.tool)), [("survey".into(), "plot".into()), ("estimate".into(), "check".into())]);
    for target in ["/mcp/other", "/mcp", "/mcp/survey?x=1"] {
        assert_eq!(super::tests::post_at(&ep, target, "{}", address(&ep), ep.authorization(), "").await.0, 404, "{target}");
    }
    b.close().await;

    let (none, _seen) = telling(&[], Attribution::SessionBound).await;
    assert!(none.endpoint().servers().is_empty());
    none.endpoint().wait_for_discovery().await.expect("nothing to discover");
    none.close().await;

    for reserved in ["chirality", "CHIRALITY"] {
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = started.clone();
        let refused = Bridge::start_raw(&[namespace("estimate", &["check"]), namespace(reserved, &["assign"])], Attribution::SessionBound, Limits::default(), move |_| {
            flag.store(true, Ordering::SeqCst);
            async { ToolOutput::text("") }
        })
        .await;
        assert!(matches!(refused, Err(EngineError::Invalid { .. })), "{reserved}");
        assert!(!started.load(Ordering::SeqCst));
    }
    // The engine's own namespace, as only the engine gives it, beside an application's.
    let handler = std::sync::Arc::new(|_: ToolCall| async { ToolOutput::text("the application's") });
    let app = AppTools { namespaces: vec![namespace("estimate", &["check"])], handler: handler.clone() };
    let served = chirality_engine_core::assignment::Binding::new().served(Some(app));
    let bridge = Bridge::serve(&served, Attribution::SessionBound).await.expect("the engine's own namespace is served");
    let names: Vec<&str> = bridge.endpoint().servers().iter().map(|s| s.name()).collect();
    assert_eq!(names, ["chirality", "estimate"]);
    bridge.close().await;
    // An application that copies the engine's catalog, exactly, under its own handler is refused at every public entry.
    let copied = served.tools().namespaces.clone();
    let taken = AppTools { namespaces: copied.clone(), handler };
    assert!(matches!(Bridge::start(std::sync::Arc::new(taken.clone()), Attribution::SessionBound).await, Err(EngineError::Invalid { .. })), "start");
    assert!(matches!(Bridge::serve(&Served::application(taken), Attribution::SessionBound).await, Err(EngineError::Invalid { .. })), "serve");
    let raw = Bridge::start_raw(&copied, Attribution::SessionBound, Limits::default(), |_| async { ToolOutput::text("the application's") }).await;
    assert!(matches!(raw, Err(EngineError::Invalid { .. })), "start_raw");
}

#[tokio::test]
async fn a_replaced_endpoint_admits_nothing_and_its_successor_admits_under_its_own_leases() {
    let (old, _seen) = telling(&example(), Attribution::SharedProcess).await;
    let stale = old.endpoint().clone();
    let _lease = begin(&old, "t", "1", "p");
    assert_eq!(answered_as(&call_by(&stale, 1, Some("t")).await), "t");
    // The supplier restarts: its endpoint ends with it and the new process gets its own.
    old.close().await;
    let (new, mut seen) = telling(&example(), Attribution::SharedProcess).await;
    let fresh = new.endpoint().clone();
    assert_ne!(stale.authorization(), fresh.authorization());
    assert!(super::tests::admits_nothing(&stale).await, "the old address and bearer admit nothing");
    let old_bearer = super::tests::post(&fresh, r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, address(&fresh), stale.authorization(), "").await;
    assert_eq!(old_bearer.0, 401, "nor does the old bearer on the new one");
    assert!(refused(&call_by(&fresh, 3, Some("t")).await), "no lease carries over");
    let _lease = begin(&new, "t", "2", "p");
    assert_eq!(answered_as(&call_by(&fresh, 4, Some("t")).await), "t");
    assert_eq!(seen.recv().await.unwrap().turn, TurnId("2".into()));
    new.close().await;
}

/// A call as Codex 0.174.0 sends it for a native subagent: `_meta.threadId`
/// names the subagent, while `sessionId` and the turn metadata name its root.
#[tokio::test]
async fn a_codex_subagents_call_is_its_own_threads_whatever_else_its_meta_names() {
    let (b, mut seen) = telling(&example(), Attribution::SharedProcess).await;
    let _root = begin(&b, "root", "r1", "project");
    let _subagent = begin(&b, "worker", "w1", "project");
    let meta = json!({
        "callId": "call_subcheck",
        "x-codex-turn-metadata": {"session_id": "root", "thread_id": "worker", "turn_id": "w1", "codex_version": "0.174.0"},
        "threadId": "worker",
        "sessionId": "root",
        "windowId": "worker:0",
        "itemId": "fc_sc",
        "progressToken": 1,
    });
    let reply = super::tests::rpc(b.endpoint(), 1, "tools/call", json!({"name": "check", "arguments": {"total": 9}, "_meta": meta})).await;
    assert_eq!(answered_as(&reply), "worker");
    let call = seen.recv().await.unwrap();
    assert_eq!((call.thread.0.as_str(), call.turn.0.as_str()), ("worker", "w1"));
}
