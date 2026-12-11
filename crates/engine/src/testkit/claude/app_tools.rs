//! The actual CLI receives its MCP catalog on stdin, calls the app through its
//! loopback MCP server, and passes the app's unpredictable answer to the model.
use super::{Tape, has_text, message};
use crate::testkit::off_disk::assert_off_disk;
use crate::testkit::harness::{Run, scratch};
use crate::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

#[tokio::test]
async fn live_claude_application_tools() {
    let Some(bin) = std::env::var_os("CHIRALITY_TEST_CLAUDE").map(PathBuf::from) else {
        return;
    };
    let root = Run::new(&scratch(), "claude-tools").root;
    let url = crate::testkit::claude_model::start().await;
    crate::testkit::claude_scratch::run(&bin, &root, &url, "testkit::claude::app_tools::isolated_catalog", true).await;
    std::fs::remove_dir_all(root).unwrap();
}

#[derive(Default)]
struct Host {
    calls: Mutex<Vec<(ToolCall, String)>>,
    waiting: Notify,
    cancelled: AtomicBool,
}

struct Waiting(Arc<Host>);
impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.cancelled.store(true, Ordering::Release);
    }
}

impl Host {
    fn engine(self: &Arc<Self>, root: &Path, policy: ToolPolicy) -> Engine {
        let host = self.clone();
        let tools = AppTools {
            namespaces: vec![ToolNamespace {
                name: "estimate".into(),
                description: "Estimate tools".into(),
                tools: ["read_label", "read_total"]
                    .map(|name| AppTool {
                        name: name.into(),
                        description: "Read an estimate label.".into(),
                        input_schema: json!({"type":"object","properties":{"label":{"type":"string"}},"required":["label"],"additionalProperties":false}),
                        approval: if name == "read_total" { ToolApproval::PreApproved } else { ToolApproval::Ask },
                    })
                    .into(),
            }],
            handler: Arc::new(move |call: ToolCall| {
                let host = host.clone();
                async move {
                    let wait = call.arguments_json().unwrap()["label"] == "wait";
                    let answer = format!("estimate-{}", uuid::Uuid::new_v4());
                    host.calls.lock().unwrap().push((call, answer.clone()));
                    if wait {
                        let _waiting = Waiting(host.clone());
                        host.waiting.notify_one();
                        std::future::pending::<()>().await;
                    }
                    ToolOutput::text(answer)
                }
            }),
        };
        let mut harnesses = crate::testkit::harness::harnesses(root, Some(root.join("no-codex")), None, std::env::var_os("CHIRALITY_TEST_CLAUDE").map(Into::into));
        harnesses.each.entry(Harness::ClaudeCode).or_default().tools = policy;
        Engine::new(EngineConfig { harnesses: crate::testkit::harness::codex_home(harnesses, root.join("codex")), state_dir: root.join("state"), workflow_roots: vec![], tools: Some(tools), external: Vec::new() }).unwrap()
    }
}

fn tape(engine: &Engine) -> Tape {
    Tape {
        events: vec![],
        reads: vec![],
        receiver: engine.subscribe(),
    }
}

async fn decide(engine: &Engine, tape: &mut Tape, thread: &ThreadId, allow: bool) {
    let request = tape.expect_pending().await;
    assert_eq!(&request.thread, thread);
    let Request::Choice { detail: Some(detail), .. } = &request.request else {
        panic!("Expected native tool approval")
    };
    assert!(detail.contains("mcp__estimate__read_label"), "{detail}");
    engine
        .answer(
            &request.id,
            Answer::Choice {
                id: if allow { "allow" } else { "deny" }.into(),
            },
        )
        .await
        .unwrap();
}

fn is_app_item(item: &Item) -> bool {
    matches!(&item.body, ItemBody::ToolCall { server: Some(namespace), tool, arguments, status: ToolCallStatus::Completed, result: Some(text), .. }
        if namespace == "estimate" && tool == "read_label" && serde_json::from_str::<serde_json::Value>(arguments).unwrap() == json!({"label":"ready"})
            && text.starts_with("estimate-"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only through the isolated Claude launcher"]
async fn isolated_catalog() {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(PathBuf::from) else {
        return;
    };
    for (policy, request) in [
        (ToolPolicy::Standard, "APPTOOL_STANDARD"),
        (ToolPolicy::ApplicationCatalog, "APPTOOL_RESTRICTED"),
    ] {
        let host = Arc::new(Host::default());
        let engine = host.engine(&root, policy);
        let project = engine.add_project(root.join("project")).await.unwrap();
        let mut events = tape(&engine);
        let thread = engine
            .start_thread(&project.id, Harness::ClaudeCode, message(request, None), unset())
            .await
            .unwrap();
        decide(&engine, &mut events, &thread, true).await;
        let mut bearers = vec![endpoint_of(&engine, &project.id, &thread).await];
        events.expect_end(TurnState::Completed).await;
        // The bearer is searched for after each step: start, a second session, reopening and close.
        // Claude Code declares no `Fork` action (IF-13), so no step forks.
        assert_off_disk(&root, &bearers, "start");
        assert!(
            events
                .events
                .iter()
                .any(|event| matches!(event, Event::Item { item, .. } if is_app_item(item)))
        );
        let view = engine.read_thread(&thread).await.unwrap();
        {
            let calls = host.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            let (call, value) = &calls[0];
            assert_eq!(call.thread, thread);
            assert_eq!(call.project, project.id);
            assert_eq!(&call.turn, &view.turns[0].id);
            assert_eq!(call.namespace.as_deref(), Some("estimate"));
            assert_eq!(call.tool, "read_label");
            assert_eq!(call.arguments_json().unwrap(), json!({"label":"ready"}));
            assert!(has_text(&view, value), "The model received the actual app answer");
        }
        std::fs::create_dir_all(root.join("second-project")).unwrap();
        let second = engine.add_project(root.join("second-project")).await.unwrap();
        let other = engine
            .start_thread(&second.id, Harness::ClaudeCode, message(request, None), unset())
            .await
            .unwrap();
        assert_ne!(thread, other);
        decide(&engine, &mut events, &other, false).await;
        bearers.push(endpoint_of(&engine, &second.id, &other).await);
        events.expect_end(TurnState::Completed).await;
        assert_off_disk(&root, &bearers, "a second session");
        assert_eq!(host.calls.lock().unwrap().len(), 1, "denied call must not reach the app");
        assert!(has_text(&engine.read_thread(&other).await.unwrap(), "Application tool refused"));
        engine
            .send(&other, message(&format!("{request} WAIT"), None), unset())
            .await
            .unwrap();
        decide(&engine, &mut events, &other, true).await;
        tokio::time::timeout(Duration::from_secs(8), host.waiting.notified()).await.unwrap();
        engine.interrupt(&other).await.unwrap();
        events.expect_end(TurnState::Interrupted).await;
        engine.shutdown().await;
        assert!(host.cancelled.load(Ordering::Acquire));
        assert_off_disk(&root, &bearers, "close of the first sessions");
        {
            let calls = host.calls.lock().unwrap();
            assert_eq!(calls[1].0.thread, other);
            assert_eq!(calls[1].0.project, second.id);
        }

        let reopened = host.engine(&root, policy);
        let restored = reopened.read_thread(&thread).await.unwrap();
        assert!(has_text(&restored, &host.calls.lock().unwrap()[0].1));
        assert!(restored.turns.iter().flat_map(|turn| &turn.items).any(is_app_item));
        let mut events = tape(&reopened);
        reopened
            .send(&thread, message(request, None), unset())
            .await
            .unwrap();
        decide(&reopened, &mut events, &thread, true).await;
        events.expect_end(TurnState::Completed).await;
        bearers.push(endpoint_of(&reopened, &project.id, &thread).await);
        assert_off_disk(&root, &bearers, "the first resumed turn");
        // The reopened session is offered what a new one is: the restricted launch the application's catalog alone.
        let offered = servers_of(&reopened, &project.id, &thread).await;
        assert_eq!(offered, if policy == ToolPolicy::ApplicationCatalog { vec!["estimate".to_string()] } else { vec!["chirality".to_string(), "estimate".into()] });
        let view = reopened.read_thread(&thread).await.unwrap();
        {
            let calls = host.calls.lock().unwrap();
            assert_eq!(calls.len(), 3);
            assert_eq!(calls[2].0.thread, thread);
            assert!(has_text(&view, &calls[2].1));
        }
        // A pre-approved tool runs with no prompt; read_label, above, still asks.
        let mut events = tape(&reopened);
        reopened.send(&thread, message(&format!("{request} APPROVED"), None), unset()).await.unwrap();
        events.expect_end(TurnState::Completed).await;
        assert!(!events.events.iter().any(|e| matches!(e, Event::Pending { .. })), "a pre-approved tool asks nothing");
        let (call, value) = {
            let calls = host.calls.lock().unwrap();
            assert_eq!(calls.len(), 4);
            calls[3].clone()
        };
        assert_eq!((call.tool.as_str(), &call.thread), ("read_total", &thread));
        assert!(has_text(&reopened.read_thread(&thread).await.unwrap(), &value));
        if policy == ToolPolicy::Standard {
            subagent_calls(&reopened, &host, &thread).await;
        }
        assert_off_disk(&root, &bearers, "the resumed session's later turns");
        reopened.shutdown().await;
        assert_off_disk(&root, &bearers, "close");
    }
}

/// The authorization the session of `thread` was given.
async fn endpoint_of(engine: &Engine, project: &ProjectId, thread: &ThreadId) -> String {
    let harnesses = &engine.inner().harnesses;
    let slot = harnesses.session_slot(&harnesses.session_key(project, Harness::ClaudeCode, Some(thread)).unwrap()).unwrap();
    let open = slot.open().lock().await;
    open.as_ref().and_then(|open| open.tools.as_ref()).expect("the session's endpoint").endpoint().authorization().to_owned()
}

/// The namespaces the session of `thread` is served.
async fn servers_of(engine: &Engine, project: &ProjectId, thread: &ThreadId) -> Vec<String> {
    let harnesses = &engine.inner().harnesses;
    let slot = harnesses.session_slot(&harnesses.session_key(project, Harness::ClaudeCode, Some(thread)).unwrap()).unwrap();
    let open = slot.open().lock().await;
    open.as_ref().and_then(|open| open.tools.as_ref()).expect("the session's endpoint").endpoint().servers().iter().map(|s| s.name().to_owned()).collect()
}

/// A native subagent's call to the application's tool reaches the handler
/// under its session's thread and running turn: Claude Code does not name the
/// subagent to the endpoint.
async fn subagent_calls(engine: &Engine, host: &Host, thread: &ThreadId) {
    let mut events = tape(engine);
    engine.send(thread, message("SUBAGENT_TOOL", None), unset()).await.unwrap();
    let turn = loop {
        match events.next().await {
            Event::TurnStarted { thread: started, turn } if &started == thread => break turn,
            _ => {}
        }
    };
    loop {
        match events.next().await {
            Event::Pending { request } => engine.answer(&request.id, Answer::Choice { id: "allow".into() }).await.unwrap(),
            Event::TurnEnded { state, .. } => {
                assert_eq!(state, TurnState::Completed);
                break;
            }
            _ => {}
        }
    }
    let calls = host.calls.lock().unwrap();
    let (call, _) = calls.last().unwrap();
    assert_eq!((call.tool.as_str(), &call.thread, &call.turn), ("read_total", thread, &turn), "the subagent's call, under its parent's turn");
}
