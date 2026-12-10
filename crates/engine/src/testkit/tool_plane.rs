//! The Codex adapter's shared-process endpoint, against the scripted Codex:
//! one endpoint per app-server process, a lease for each thread's running
//! turn, and a restarted Codex's endpoint admitting under its own leases while
//! the one before admits nothing.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::fake::Wire;
use crate::Reach;
use crate::api::*;
use crate::mcp::Endpoint;

fn tools() -> AppTools {
    let tool = AppTool { name: "check".into(), description: "Check.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask };
    AppTools {
        namespaces: vec![ToolNamespace { name: "estimate".into(), description: "Estimate tools.".into(), tools: vec![tool] }],
        handler: Arc::new(|call: ToolCall| async move { ToolOutput::text(format!("{} {} {}", call.thread.0, call.turn.0, call.project.0)) }),
    }
}

/// A call of `check` by `thread`, as Codex names it; `None` once nothing listens.
async fn call(endpoint: &Endpoint, id: u64, thread: &str) -> Option<Value> {
    let url = endpoint.servers().iter().find(|s| s.name() == "estimate").unwrap().url().strip_prefix("http://").unwrap();
    let (addr, path) = url.split_at(url.find('/').unwrap());
    let mut stream = tokio::net::TcpStream::connect(addr).await.ok()?;
    let body = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"check","arguments":{},"_meta":{"threadId":thread}}}).to_string();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        endpoint.authorization(),
        body.len()
    );
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await.ok()?;
    serde_json::from_str(response.split_once("\r\n\r\n")?.1).ok()
}

/// The answer to `thread`'s call once its turn is admitted, within a few seconds.
async fn admitted(endpoint: &Endpoint, first_id: u64, thread: &str) -> String {
    for id in first_id..first_id + 100 {
        if let Some(text) = call(endpoint, id, thread).await.and_then(|r| r["result"]["content"][0]["text"].as_str().map(str::to_owned)) {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("{thread}'s call was never admitted");
}

fn turn(method: &str, thread: &str, turn: &str) -> Value {
    json!({"method": method, "params": {"threadId": thread, "turn": {"id": turn, "status": if method == "turn/started" { "inProgress" } else { "completed" }, "items": []}}})
}

async fn refused(endpoint: &Endpoint, id: u64, thread: &str) -> bool {
    call(endpoint, id, thread).await.is_none_or(|reply| reply["error"].is_object())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_codex_process_has_an_endpoint_admitting_each_thread_under_its_own_turn() {
    let (engine, mut wires, wire, _, _): (_, _, Wire, _, _) = super::fake::start_engine("tool-plane", Some(tools())).await;
    place(&engine, &["a", "b"]);
    let old = engine.inner().plane.endpoint().expect("an endpoint for the running Codex");
    assert!(refused(&old, 1, "a").await, "no turn runs");
    wire.send(turn("turn/started", "a", "t1"));
    assert_eq!(admitted(&old, 2, "a").await, "a t1 scripted");
    assert!(refused(&old, 200, "b").await, "b's turn is not a's");
    assert!(refused(&old, 201, "stranger").await);
    wire.send(turn("turn/completed", "a", "t1"));
    for id in 300.. {
        if refused(&old, id, "a").await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    wire.send(turn("turn/started", "a", "t2"));
    assert_eq!(admitted(&old, 400, "a").await, "a t2 scripted");

    // Codex dies and is started again: its endpoint ends with it.
    wire.kill();
    let next = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.unwrap().expect("Codex is started again");
    for _ in 0..250 {
        if super::harness::codex_state(&engine.snapshot()).runtime == HarnessRuntime::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let new = engine.inner().plane.endpoint().expect("an endpoint for the new Codex");
    assert_ne!(new.authorization(), old.authorization());
    assert_ne!(new.servers()[0].url(), old.servers()[0].url());
    assert!(refused(&old, 500, "a").await, "the old endpoint admits nothing");
    assert!(refused(&new, 501, "a").await, "no lease carries over to the new process");
    next.send(turn("turn/started", "a", "t3"));
    assert_eq!(admitted(&new, 600, "a").await, "a t3 scripted");
    engine.shutdown().await;
    assert!(engine.inner().plane.endpoint().is_none());
    assert!(refused(&new, 700, "a").await, "nor after shutdown");
}

/// Whenever the engine shows no turn of a thread running, the thread holds no lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_status_saying_no_turn_runs_withdraws_the_threads_lease() {
    let (engine, _wires, wire, _, _): (_, _, Wire, _, _) = super::fake::start_engine("tool-plane-status", Some(tools())).await;
    place(&engine, &["a"]);
    let endpoint = engine.inner().plane.endpoint().unwrap();
    for (n, status) in ["idle", "systemError", "notLoaded"].into_iter().enumerate() {
        let started = format!("t{n}");
        wire.send(turn("turn/started", "a", &started));
        assert_eq!(admitted(&endpoint, 1000 * n as u64, "a").await, format!("a {started} scripted"));
        assert_eq!(engine.inner().plane.leases(), 1);
        wire.send(json!({"method": "thread/status/changed", "params": {"threadId": "a", "status": {"type": status}}}));
        for _ in 0..100 {
            if engine.inner().plane.leases() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(engine.inner().plane.leases(), 0, "{status}");
        assert_eq!(engine.inner().store.thread(&ThreadId("a".into())).unwrap().active_turn, None, "{status}");
        assert!(refused(&endpoint, 1000 * n as u64 + 500, "a").await, "{status}");
    }
    engine.shutdown().await;
}

/// A subagent the engine has not taken in holds a lease in its parent's
/// project; stopping it through the person's answer withdraws that lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopping_answer_withdraws_the_asking_subagents_lease() {
    let (engine, _wires, mut wire, _, _): (_, _, Wire, _, _) = super::fake::start_engine("tool-plane-stop", Some(tools())).await;
    place(&engine, &["a"]);
    engine.inner().store.set_parent(ThreadId("sub".into()), ThreadId("a".into()));
    let endpoint = engine.inner().plane.endpoint().unwrap();
    wire.send(turn("turn/started", "sub", "s1"));
    assert_eq!(admitted(&endpoint, 1, "sub").await, "sub s1 scripted");
    let question = json!({"questions": [{"header": "", "id": "q", "isOther": true, "question": "Which?"}], "threadId": "sub", "turnId": "s1", "itemId": "ask"});
    wire.send(json!({"id": 50, "method": "item/tool/requestUserInput", "params": question}));
    let mut pending = None;
    for _ in 0..100 {
        pending = engine.snapshot().pending.into_iter().next();
        if pending.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let request = pending.expect("the question reaches the person").id;
    let answering = tokio::spawn({
        let engine = engine.clone();
        async move { engine.answer(&request, Answer::Cancel).await }
    });
    assert_eq!(wire.next().await, json!({"id": 50, "result": {"answers": {}}}));
    wire.answer("turn/interrupt", json!({})).await;
    answering.await.unwrap().unwrap();
    assert_eq!(engine.inner().plane.leases(), 0);
    assert!(refused(&endpoint, 2, "sub").await);
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_application_tools_codex_is_served_the_engines_own_namespace_alone() {
    let served = |engine: &crate::Engine| engine.inner().plane.endpoint().expect("an endpoint").servers().iter().map(|s| s.name().to_owned()).collect::<Vec<_>>();
    let (engine, _wires, _wire, _, _) = super::fake::start_engine("tool-plane-none", None).await;
    assert_eq!(served(&engine), ["chirality"]);
    let empty = AppTools { namespaces: vec![], ..tools() };
    engine.shutdown().await;
    let (engine, _wires, wire, _, _) = super::fake::start_engine("tool-plane-empty", Some(empty)).await;
    place(&engine, &["a"]);
    wire.send(turn("turn/started", "a", "t1"));
    assert_eq!(served(&engine), ["chirality"], "no namespace is no application tools");
    engine.shutdown().await;
}

/// The scripted threads, each in a project of the engine's: only such a thread's call reaches the handler.
pub(super) fn place(engine: &crate::Engine, threads: &[&str]) {
    use chirality_engine_adapters::codex::codex_store::ThreadEntry;
    for thread in threads {
        engine.inner().store.upsert_thread(ThreadId((*thread).into()), None, false, |_| ThreadEntry {
            project: ProjectId("scripted".into()),
            cwd: "/scripted".into(),
            title: None,
            forked_from: None,
            updated_at: 0,
            settings: None,
            access_known: false,
            starting: None,
            active_turn: None,
            last_ended: None,
            unsettled: None,
            failed: None,
            unread: false,
            subagent: None,
        });
    }
}

#[tokio::test]
async fn an_application_cannot_take_the_engines_own_namespace() {
    let state = std::env::temp_dir().join(format!("chirality-reserved-{}", std::process::id()));
    let config = |tools: Option<AppTools>, external: Vec<ExternalServer>| EngineConfig { harnesses: HarnessesConfig { managed_dir: Some(state.join("managed")), ..HarnessesConfig::default() }, state_dir: state.clone(), workflow_roots: Vec::new(), tools, external };
    // Even declared exactly as the engine serves it.
    let own = chirality_engine_core::assignment::Binding::new().served(None);
    let as_served = AppTools { namespaces: own.tools().namespaces.clone(), ..tools() };
    let renamed = AppTools { namespaces: vec![ToolNamespace { name: "Chirality".into(), ..tools().namespaces[0].clone() }], ..tools() };
    for refused in [config(Some(as_served), Vec::new()), config(Some(renamed), Vec::new()), config(None, vec![ExternalServer { namespace: "chirality".into(), url: "http://127.0.0.1:9/mcp".into(), auth: None }])] {
        let Err(EngineError::Invalid { message }) = crate::new(refused) else { panic!("the engine's own namespace was taken") };
        assert!(message.contains("engine's own"), "{message}");
    }
    let _ = std::fs::remove_dir_all(state);
}
