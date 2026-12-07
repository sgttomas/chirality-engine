//! The installed Antigravity and an application's own MCP servers. It keeps
//! the MCP servers a session is given, header included, in its live-session
//! database (`0o600`), which is why it declares no `external_mcp_auth`: a
//! session with an authenticated server is refused before the callback is
//! asked and before Antigravity starts, and one that takes no header is
//! discovered and called.
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use super::*;
use crate::testkit::external_codex::Issued;
use crate::testkit::external_server::{ECHOED, ExternalServer as Stub};

fn engine_external(root: &Path, tools: Option<AppTools>, external: Vec<ExternalServer>) -> Engine {
    let harnesses = super::super::harness::harnesses(root, Some(root.join("unavailable-codex")), std::env::var_os("CHIRALITY_TEST_AGY").map(Into::into), None);
    Engine::new(EngineConfig { harnesses, state_dir: root.join("state"), workflow_roots: vec![], tools, external }).unwrap()
}

/// Every file under `root` holding `token`, with its permissions.
fn holding(root: &Path, token: &str) -> Vec<(PathBuf, u32)> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => stack.push(path),
                Ok(kind) if kind.is_file() => {
                    if std::fs::read(&path).is_ok_and(|bytes| bytes.windows(token.len()).any(|w| w == token.as_bytes())) {
                        found.push((path.strip_prefix(root).unwrap().to_path_buf(), entry.metadata().unwrap().permissions().mode() & 0o777));
                    }
                }
                _ => {}
            }
        }
    }
    found
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only inside the live_antigravity_external_servers scratch launcher"]
async fn isolated_external_servers() {
    let Some(root) = std::env::var_os("CHIRALITY_AGY_TEST_ROOT").map(PathBuf::from) else {
        return;
    };
    let server = Stub::start().await;
    let issued = Arc::new(Issued::default());

    // Refused: no header asked for, nothing launched, the server hears nothing.
    let refused = engine_external(&root, None, vec![issued.server("ledger", &server.url)]);
    let project = refused.add_project(root.join("project")).await.unwrap();
    let opened = refused.start_thread(&project.id, Harness::Antigravity, message("Read the ledger", None), unset()).await;
    assert_eq!(opened, Err(EngineError::external_auth_unsupported(Harness::Antigravity, "ledger")));
    assert_eq!(refused.harness_options(&project.id, Harness::Antigravity, None, None).await, Err(EngineError::external_auth_unsupported(Harness::Antigravity, "ledger")));
    assert_eq!(issued.count(), 0, "the callback is never asked");
    assert!(server.heard().is_empty(), "the server hears nothing");
    assert_eq!(refused.snapshot().harnesses[Harness::Antigravity as usize].runtime, HarnessRuntime::Idle, "no session started");
    refused.shutdown().await;

    // A server that takes no header is discovered and called.
    let open = ExternalServer { namespace: "ledger".into(), url: server.url.clone(), auth: None };
    let engine = engine_external(&root, None, vec![open]);
    let mut events = engine.subscribe();
    let thread = engine.start_thread(&project.id, Harness::Antigravity, message("Read the ledger", None), unset()).await.unwrap();
    let Event::Pending { request } = until(&mut events, |e| matches!(e, Event::Pending { .. })).await else { unreachable!() };
    engine.answer(&request.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    let Event::TurnEnded { state, .. } = until(&mut events, |e| matches!(e, Event::TurnEnded { .. })).await else { unreachable!() };
    assert_eq!(state, TurnState::Completed);
    let calls = server.calls();
    assert_eq!(calls.len(), 1, "the model's call reached the server");
    assert!(server.heard().iter().all(|h| h.authorization.is_none()), "with no header");
    assert!(engine.read_thread(&thread).await.unwrap().turns.iter().flat_map(|t| &t.items).any(|i| matches!(&i.body, ItemBody::AgentMessage { text } if text.contains(ECHOED))));
    engine.shutdown().await;

    // What sets `external_mcp_auth: false`: a header a session is given is kept on disk.
    let tool = AppTool { name: "measure".into(), description: "Read a test measurement.".into(), input_schema: json!({"type":"object"}), approval: ToolApproval::Ask };
    let tools = AppTools { namespaces: vec![ToolNamespace { name: "domain".into(), description: "Measurements.".into(), tools: vec![tool] }], handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }) };
    let keeping = engine_external(&root, Some(tools), vec![]);
    let mut events = keeping.subscribe();
    let thread = keeping.start_thread(&project.id, Harness::Antigravity, message("STUB[hello]", None), unset()).await.unwrap();
    until(&mut events, |e| matches!(e, Event::TurnEnded { .. })).await;
    let harnesses = &keeping.inner().harnesses;
    let slot = harnesses.session_slot(&harnesses.session_key(&project.id, Harness::Antigravity, Some(&thread)).unwrap()).unwrap();
    let bearer = slot.open().lock().await.as_ref().and_then(|o| o.tools.as_ref()).unwrap().endpoint().authorization().to_owned();
    let kept = holding(&root, bearer.strip_prefix("Bearer ").unwrap());
    eprintln!("Antigravity keeps the session's MCP server header in: {kept:?}");
    assert!(!kept.is_empty() && kept.iter().all(|(_, mode)| *mode == 0o600), "{kept:?}");
    keeping.shutdown().await;
}
