//! An unidentified subagent's call of the engine's tools on a Claude Code or
//! Antigravity session (`IF-06`, `VER-004`), at the frames: the session's
//! endpoint served as the native adapter serves it, session-bound, under the
//! lease of its thread's running turn, and the call sent with the `_meta` keys
//! the harness's calls carry at its Tested Version, naming a subagent's own
//! tool use or conversation and no thread of the engine's. It is answered as
//! the parent thread's, in the parent's turn. The recordings of a live
//! subagent (`native_subagents`) see the turn only through an application
//! tool; this sees the thread and turn the engine's own namespace is handed.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::Reach;
use crate::api::*;
use crate::mcp::{Attribution, Bridge, Endpoint};

fn tools() -> AppTools {
    let tool = AppTool { name: "check".into(), description: "Check.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::PreApproved };
    AppTools {
        namespaces: vec![ToolNamespace { name: "estimate".into(), description: "Estimate tools.".into(), tools: vec![tool] }],
        handler: Arc::new(|call: ToolCall| async move { ToolOutput::text(format!("{} {}", call.thread.0, call.turn.0)) }),
    }
}

/// The answer to a call of `server`'s `tool`, sent with `meta`.
async fn call(endpoint: &Endpoint, id: u64, server: &str, tool: &str, arguments: Value, meta: &Value) -> Value {
    let url = endpoint.servers().iter().find(|s| s.name() == server).unwrap().url().strip_prefix("http://").unwrap();
    let (addr, path) = url.split_at(url.find('/').unwrap());
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": arguments, "_meta": meta}}).to_string();
    let request = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", endpoint.authorization(), body.len());
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn text(answer: &Value) -> (bool, &str) {
    (answer["result"]["isError"] == true, answer["result"]["content"][0]["text"].as_str().unwrap_or_default())
}

fn summary(id: &ThreadId, harness: Harness, assigned_by: Option<&ThreadId>) -> ThreadSummary {
    let project = ProjectId("scripted".into());
    ThreadSummary { id: id.clone(), harness, project, title: None, status: ThreadStatus::Working, unread: false, forked_from: None, subagent: None, assigned_by: assigned_by.cloned(), updated_at: 1, settings: None }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unidentified_subagents_call_is_answered_as_its_parent_threads_in_its_turn() {
    let (engine, _wires, _wire, _, _) = super::fake::start_engine("subagent-calls", Some(tools())).await;
    // The `_meta` keys each harness's calls carry at its Tested Version, with a subagent's ids.
    let subagents = [
        (Harness::ClaudeCode, "claudeCode", json!({"claudecode/toolUseId": "toolu_subagent", "progressToken": 7})),
        (Harness::Antigravity, "antigravity", json!({"antigravity.google/conversation_id": "subagent-conversation", "antigravity.google/parent_conversation_id": "parent-conversation", "antigravity.google/root_conversation_id": "parent-conversation", "progressToken": 7})),
    ];
    for (n, (harness, key, meta)) in subagents.into_iter().enumerate() {
        let parent = ThreadId(format!("{key}:00000000-0000-0000-0000-00000000000{n}"));
        let worker = ThreadId(format!("{key}:00000000-0000-0000-0000-00000000001{n}"));
        let store = &engine.inner().harnesses.store;
        store.publish_native(summary(&parent, harness, None));
        store.publish_native(summary(&worker, harness, Some(&parent)));
        // What the engine's own namespace is handed with each call it answers.
        let seen: Arc<std::sync::Mutex<Vec<(String, ThreadId, TurnId)>>> = Arc::default();
        let served = engine.inner().harnesses.served().expect("the engine's tools are served").observed(Arc::new({
            let seen = seen.clone();
            move |call: &ToolCall| {
                if call.namespace.as_deref() == Some(crate::assignment::NAMESPACE) {
                    seen.lock().unwrap().push((call.tool.clone(), call.thread.clone(), call.turn.clone()));
                }
            }
        }));
        let bridge = Bridge::serve(&served, Attribution::SessionBound).await.unwrap();
        let _turn = bridge.begin(parent.clone(), TurnId("parent-turn".into()), ProjectId("scripted".into())).unwrap();
        let endpoint = bridge.endpoint();
        let threads = call(endpoint, 1, crate::assignment::NAMESPACE, "threads", json!({}), &meta).await;
        let (failed, listed) = text(&threads);
        let listed: Value = serde_json::from_str(listed).unwrap_or_else(|_| panic!("{harness:?}: {listed}"));
        let relation = listed["threads"].as_array().unwrap().iter().find(|t| t["id"] == worker.0.as_str()).map(|t| t["relation"].clone());
        assert_eq!((failed, relation), (false, Some(json!("you assigned it"))), "{harness:?}: the parent's view of the threads");
        let read = call(endpoint, 2, crate::assignment::NAMESPACE, "read", json!({"thread": parent.0}), &meta).await;
        assert_eq!(text(&read), (true, "That is this thread."), "{harness:?}: the parent reading itself");
        let turn = TurnId("parent-turn".into());
        assert_eq!(*seen.lock().unwrap(), [("threads".into(), parent.clone(), turn.clone()), ("read".into(), parent.clone(), turn)], "{harness:?}: each chirality call as the parent's, in its turn");
        let app = call(endpoint, 3, "estimate", "check", json!({}), &meta).await;
        assert_eq!(text(&app), (false, format!("{} parent-turn", parent.0).as_str()), "{harness:?}: the parent's thread and turn");
        bridge.close().await;
    }
    engine.shutdown().await;
}
