//! The installed Claude Code given an application's own authenticated MCP
//! server in its `initialize`: the server hears from each session the header
//! the callback issued for that session's thread and project, and after each
//! step (start, a second session, reopening and close) no file in the scratch
//! profile, project, temporary folder or engine state holds any of them.
use super::{Tape, has_text, message};
use crate::testkit::external_codex::Issued;
use crate::testkit::external_server::{ECHOED, ExternalServer as Stub};
use crate::testkit::harness::{Run, scratch};
use crate::testkit::off_disk::assert_off_disk;
use crate::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[tokio::test]
async fn live_claude_external_server() {
    let Some(bin) = std::env::var_os("CHIRALITY_TEST_CLAUDE").map(PathBuf::from) else {
        return;
    };
    let root = Run::new(&scratch(), "claude-external").root;
    let url = crate::testkit::claude_model::start().await;
    crate::testkit::claude_scratch::run(&bin, &root, &url, "testkit::claude::external::isolated_external_server", true).await;
    std::fs::remove_dir_all(root).unwrap();
}

fn engine(root: &Path, server: ExternalServer) -> Engine {
    let harnesses = crate::testkit::harness::harnesses(root, Some(root.join("no-codex")), None, std::env::var_os("CHIRALITY_TEST_CLAUDE").map(Into::into));
    let config = EngineConfig { harnesses: crate::testkit::harness::codex_home(harnesses, root.join("codex")), state_dir: root.join("state"), workflow_roots: vec![], tools: None, external: vec![server] };
    Engine::new(config).unwrap()
}

/// A turn on `thread` (or a thread it starts in `project`) whose model calls the server's
/// `echo`, the person allowing it; gives the thread and the headers the server heard.
async fn echoed(engine: &Engine, server: &Stub, project: &ProjectId, thread: Option<&ThreadId>) -> (ThreadId, Vec<Option<String>>) {
    let before = server.heard().len();
    let mut tape = Tape { events: vec![], reads: vec![], receiver: engine.subscribe() };
    let thread = match thread {
        Some(thread) => {
            engine.send(thread, message("EXTERNAL_LEDGER", None), unset()).await.unwrap();
            thread.clone()
        }
        None => engine.start_thread(project, Harness::ClaudeCode, message("EXTERNAL_LEDGER", None), unset()).await.unwrap(),
    };
    let request = tape.expect_pending().await;
    assert_eq!(request.thread, thread);
    engine.answer(&request.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    tape.expect_end(TurnState::Completed).await;
    assert_eq!(server.heard()[before..].iter().filter(|h| h.method.as_deref() == Some("tools/call")).count(), 1, "the model's call reached the server");
    assert!(has_text(&engine.read_thread(&thread).await.unwrap(), ECHOED), "the server's answer reached the model");
    (thread, server.headers_since(before).into_iter().filter(Option::is_some).collect())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only through the isolated Claude launcher"]
async fn isolated_external_server() {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(PathBuf::from) else {
        return;
    };
    let server = Stub::start().await;
    let issued = Arc::new(Issued::default());
    let engine = engine(&root, issued.server("ledger", &server.url));
    let headers = || issued.headers.lock().unwrap().clone();
    let session = |project: &ProjectId, thread: &ThreadId| ExternalSession { namespace: "ledger".into(), harness: Harness::ClaudeCode, project: project.clone(), thread: Some(thread.clone()), forked_from: None };
    let first = engine.add_project(root.join("project")).await.unwrap();
    let (thread, heard) = echoed(&engine, &server, &first.id, None).await;
    let (asked, header) = issued.last();
    assert_eq!((asked, heard), (session(&first.id, &thread), vec![Some(header.clone())]));
    assert_off_disk(&root, &headers(), "start");

    std::fs::create_dir_all(root.join("second-project")).unwrap();
    let second = engine.add_project(root.join("second-project")).await.unwrap();
    let (other, heard) = echoed(&engine, &server, &second.id, None).await;
    let (asked, other_header) = issued.last();
    assert_eq!((asked, heard), (session(&second.id, &other), vec![Some(other_header.clone())]));
    assert_ne!(header, other_header, "each session's header is its own");
    assert_off_disk(&root, &headers(), "a second session");
    engine.shutdown().await;
    assert_off_disk(&root, &headers(), "close of the first sessions");

    // Claude Code declares no `Fork` action (IF-13): reopening the thread is a session of its own.
    let reopened = self::engine(&root, issued.server("ledger", &server.url));
    let (_, heard) = echoed(&reopened, &server, &first.id, Some(&thread)).await;
    let (asked, reopened_header) = issued.last();
    assert_eq!((asked, heard, issued.count()), (session(&first.id, &thread), vec![Some(reopened_header)], 3));
    assert_off_disk(&root, &headers(), "reopen");
    reopened.shutdown().await;
    assert_off_disk(&root, &headers(), "close");
}
