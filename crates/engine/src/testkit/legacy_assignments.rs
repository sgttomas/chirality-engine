//! Assignments made before the routing index kept them, found from each
//! thread's first message: held in memory until whether the assigner closed
//! it is read, so the index gains nothing of them until then, and after a
//! restart before that they are found again.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::fake::{FakeCodex, Wire, thread, turn};
use crate::Engine;
use crate::Reach;
use crate::api::*;

const BRIEF: &str = r#"<thread-message from="a"/>Check the piles."#;

fn config(root: &Path) -> EngineConfig {
    EngineConfig { harnesses: super::harness::harnesses(root, None, None, None), state_dir: root.join("state"), workflow_roots: Vec::new(), tools: None, external: Vec::new() }
}

/// An engine over the scripted Codex with the run's state in `root`,
/// connecting; it lists the projects it has as it does, which the test answers.
async fn over(root: &Path) -> (Engine, Wire, tokio::task::JoinHandle<Result<()>>) {
    let (codex, mut wires) = FakeCodex::new();
    codex.hold("thread/list");
    let engine = Engine::made_with(config(root), codex, None).expect("the engine is made");
    let connecting = tokio::spawn({
        let engine = engine.clone();
        async move { engine.connect().await }
    });
    let wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.expect("connected in time").expect("a connection");
    (engine, wire, connecting)
}

/// `a`, and `b` and `c` whose first message is `a`'s brief, as Codex lists and reads them.
fn rows(cwd: &str) -> Vec<Value> {
    vec![thread("a", cwd, "lead"), thread("b", cwd, BRIEF), thread("c", cwd, BRIEF)]
}

/// Answers Codex's listings and reads of the threads until `done`.
async fn listed(engine: &Engine, wire: &mut Wire, cwd: &str, done: impl Fn(&Engine) -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !done(engine) {
        assert!(tokio::time::Instant::now() < deadline, "not listed: {:?}", engine.snapshot().threads);
        let Ok(frame) = tokio::time::timeout(Duration::from_millis(100), wire.next()).await else { continue };
        let result = match frame["method"].as_str() {
            Some("thread/list") if frame["params"]["ancestorThreadId"].is_string() => json!({"data": [], "nextCursor": null}),
            Some("thread/list") => json!({"data": rows(cwd), "nextCursor": null}),
            Some("thread/read") => json!({"thread": rows(cwd).into_iter().find(|t| t["id"] == frame["params"]["threadId"]).unwrap()}),
            _ => panic!("unexpected {frame}"),
        };
        wire.send(json!({"id": frame["id"], "result": result}));
    }
}

fn relation(engine: &Engine, t: &str) -> Option<ThreadId> {
    engine.snapshot().threads.into_iter().find(|s| s.id.0 == t).and_then(|s| s.assigned_by)
}

fn route(root: &Path, t: &str) -> Value {
    let index: Value = serde_json::from_str(&std::fs::read_to_string(root.join("state/routing.json")).unwrap()).unwrap();
    index["threads"].as_array().unwrap().iter().find(|r| r["native"] == t).cloned().unwrap_or(Value::Null)
}

/// Answers what a report needs (the reads of `b`'s, `c`'s and `a`'s turns,
/// in which `a` closed `b`) until a turn starts, within `limit`.
async fn until_start(wire: &mut Wire, cwd: &str, limit: Duration) -> Option<Value> {
    let closed = json!({"id": "tclose", "status": "completed", "error": null, "items": [{"type": "dynamicToolCall", "id": "call_close", "namespace": "chirality", "tool": "close", "arguments": {"thread": "b"}, "status": "completed", "success": true, "contentItems": [{"type": "inputText", "text": "{\"closed\":true,\"thread\":\"b\"}"}]}]});
    let end = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < end {
        let Ok(frame) = tokio::time::timeout(Duration::from_millis(300), wire.next()).await else { continue };
        let who = frame["params"]["threadId"].as_str().unwrap_or_default().to_string();
        let marked = crate::assignment::mark::marked(&MessageFrom { thread: ThreadId("a".into()), title: None, report: None }, "A message.");
        let kept = turn("t2", "completed", json!([{"type": "userMessage", "id": "u", "content": [{"type": "text", "text": marked}]}, {"type": "agentMessage", "id": "m", "text": "Finished."}]));
        let result = match frame["method"].as_str() {
            Some("thread/read") => json!({"thread": rows(cwd).into_iter().find(|t| t["id"] == who.as_str()).unwrap()}),
            Some("thread/turns/list") if who == "a" => json!({"data": [closed.clone()], "nextCursor": null}),
            Some("thread/turns/list") => json!({"data": [kept], "nextCursor": null}),
            Some("thread/resume") => json!({"thread": thread(&who, cwd, "lead"), "sandbox": {"type": "readOnly"}}),
            Some("turn/start") => return Some(frame),
            _ => panic!("unexpected {frame}"),
        };
        wire.send(json!({"id": frame["id"], "result": result}));
    }
    None
}

fn ended(wire: &Wire, t: &str) {
    for (method, status) in [("turn/started", "inProgress"), ("turn/completed", "completed")] {
        wire.send(json!({"method": method, "params": {"threadId": t, "turn": turn("t2", status, json!([]))}}));
    }
}

/// Found and not yet read: the index holds no word of the assignment. A
/// restart then finds it again, and its first report reads whether it was closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_found_assignment_is_written_only_once_its_close_is_read_and_is_found_again_after_a_restart() {
    let root = super::harness::Run::new(&super::harness::scratch(), "legacy-restart").root;
    let folder = root.join("project");
    let cwd = folder.canonicalize().unwrap().display().to_string();
    let (engine, mut wire, connecting) = over(&root).await;
    connecting.await.unwrap().expect("Codex starts");
    // As an earlier engine routed them, before it kept who assigned whom.
    super::fake::routed(&engine, &folder, &rows(&cwd));
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    listed(&engine, &mut wire, &cwd, |e| relation(e, "b").is_some() && relation(e, "c").is_some() && adding.is_finished()).await;
    adding.await.unwrap().expect("the project is added");
    assert_eq!((relation(&engine, "b"), relation(&engine, "c")), (Some(ThreadId("a".into())), Some(ThreadId("a".into()))), "seen as assigned now");
    engine.shutdown().await;
    for t in ["b", "c"] {
        let route = route(&root, t);
        assert!(route.is_object(), "{t} is routed");
        assert_eq!((route.get("assignedBy"), route.get("closed"), route.get("unconfirmed")), (None, None, None), "{t}: {route}");
    }

    let (engine, mut wire, connecting) = over(&root).await;
    listed(&engine, &mut wire, &cwd, |e| relation(e, "b").is_some() && relation(e, "c").is_some() && connecting.is_finished()).await;
    connecting.await.unwrap().expect("Codex starts");
    ended(&wire, "b");
    assert_eq!(until_start(&mut wire, &cwd, Duration::from_secs(3)).await, None, "the closed assignment reported");
    ended(&wire, "c");
    let report = until_start(&mut wire, &cwd, Duration::from_secs(5)).await.expect("the open assignment reports");
    assert_eq!(report["params"]["threadId"], "a");
    engine.shutdown().await;
    assert_eq!((route(&root, "b")["assignedBy"].clone(), route(&root, "b")["closed"].clone()), (json!("a"), json!(true)));
    assert_eq!((route(&root, "c")["assignedBy"].clone(), route(&root, "c").get("closed")), (json!("a"), None));
    let _ = std::fs::remove_dir_all(root);
}
