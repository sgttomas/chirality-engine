//! The actual CLI receives its MCP catalog on stdin, calls the app through its
//! loopback MCP server, and passes the app's unpredictable answer to the model.
use super::{Tape, has_text, message};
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
    fn engine(self: &Arc<Self>, root: &Path, policy: ClaudeToolPolicy) -> Engine {
        let host = self.clone();
        let tools = AppTools {
            namespace: ToolNamespace {
                name: "estimate".into(),
                description: "Estimate tools".into(),
            },
            tools: vec![AppTool {
                name: "read_label".into(),
                description: "Read an estimate label.".into(),
                input_schema: json!({"type":"object","properties":{"label":{"type":"string"}},"required":["label"],"additionalProperties":false}),
            }],
            handler: Arc::new(move |call: ToolCall| {
                let host = host.clone();
                async move {
                    let wait = call.arguments["label"] == "wait";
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
        Engine::new_with_native_options(
            EngineConfig {
                codex_bin: root.join("no-codex"),
                codex_home: Some(root.join("codex")),
                state_dir: root.join("state"),
                workflow_roots: vec![],
                codex_settings: vec![],
                tools: Some(tools),
            },
            HarnessConfig {
                claude_code: Some(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap().into()),
                ..Default::default()
            },
            NativeHarnessOptions {
                claude_code_tool_policy: policy,
                ..Default::default()
            },
        )
        .unwrap()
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
        (ClaudeToolPolicy::Standard, "APPTOOL_STANDARD"),
        (ClaudeToolPolicy::ApplicationCatalog, "APPTOOL_RESTRICTED"),
    ] {
        let host = Arc::new(Host::default());
        let engine = host.engine(&root, policy);
        let project = engine.add_project(root.join("project")).await.unwrap();
        let mut events = tape(&engine);
        let thread = engine
            .start_harness_thread(&project.id, Harness::ClaudeCode, message(request, None), HarnessSettings::default())
            .await
            .unwrap();
        decide(&engine, &mut events, &thread, true).await;
        events.expect_end(TurnState::Completed).await;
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
            assert_eq!(call.project.as_ref(), Some(&project.id));
            assert_eq!(&call.turn, &view.turns[0].id);
            assert_eq!(call.namespace.as_deref(), Some("estimate"));
            assert_eq!(call.tool, "read_label");
            assert_eq!(call.arguments, json!({"label":"ready"}));
            assert!(has_text(&view, value), "The model received the actual app answer");
        }
        std::fs::create_dir_all(root.join("second-project")).unwrap();
        let second = engine.add_project(root.join("second-project")).await.unwrap();
        let other = engine
            .start_harness_thread(&second.id, Harness::ClaudeCode, message(request, None), HarnessSettings::default())
            .await
            .unwrap();
        assert_ne!(thread, other);
        decide(&engine, &mut events, &other, false).await;
        events.expect_end(TurnState::Completed).await;
        assert_eq!(host.calls.lock().unwrap().len(), 1, "denied call must not reach the app");
        assert!(has_text(&engine.read_thread(&other).await.unwrap(), "Application tool refused"));
        engine
            .send_harness(&other, message(&format!("{request} WAIT"), None), HarnessSettings::default())
            .await
            .unwrap();
        decide(&engine, &mut events, &other, true).await;
        tokio::time::timeout(Duration::from_secs(8), host.waiting.notified()).await.unwrap();
        engine.interrupt(&other).await.unwrap();
        events.expect_end(TurnState::Interrupted).await;
        engine.shutdown().await;
        assert!(host.cancelled.load(Ordering::Acquire));
        {
            let calls = host.calls.lock().unwrap();
            assert_eq!(calls[1].0.thread, other);
            assert_eq!(calls[1].0.project.as_ref(), Some(&second.id));
        }

        let reopened = host.engine(&root, policy);
        let restored = reopened.read_thread(&thread).await.unwrap();
        assert!(has_text(&restored, &host.calls.lock().unwrap()[0].1));
        assert!(restored.turns.iter().flat_map(|turn| &turn.items).any(is_app_item));
        let mut events = tape(&reopened);
        reopened
            .send_harness(&thread, message(request, None), HarnessSettings::default())
            .await
            .unwrap();
        decide(&reopened, &mut events, &thread, true).await;
        events.expect_end(TurnState::Completed).await;
        let view = reopened.read_thread(&thread).await.unwrap();
        {
            let calls = host.calls.lock().unwrap();
            assert_eq!(calls.len(), 3);
            assert_eq!(calls[2].0.thread, thread);
            assert!(has_text(&view, &calls[2].1));
        }
        reopened.shutdown().await;
    }
}
