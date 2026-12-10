//! The installed Claude Code given an application's own authenticated MCP
//! server in its `initialize`: the server hears from each session the header
//! the callback issued for that session's thread and project, and after each
//! step (start, a second session, reopening, a fork of the supplier's own and
//! close) no file in the scratch profile, project, temporary folder or engine
//! state holds any of them.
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

/// What the server heard from the `before`th request on, checked to be one
/// call of `echo`, with every request carrying `header`; gives that call's header.
fn one_call_with(server: &Stub, before: usize, header: &str) -> Vec<Option<String>> {
    let heard = &server.heard()[before..];
    assert!(!heard.is_empty() && heard.iter().all(|h| h.authorization.as_deref() == Some(header)), "every request carries the session's own header: {heard:?}");
    heard.iter().filter(|h| h.method.as_deref() == Some("tools/call")).map(|h| h.authorization.clone()).collect()
}

/// A turn on `thread` (or a thread it starts in `project`) whose model calls the server's
/// `echo`, the person allowing it; gives the thread and where the server's record of it begins.
async fn echoed(engine: &Engine, server: &Stub, project: &ProjectId, thread: Option<&ThreadId>) -> (ThreadId, usize) {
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
    assert!(has_text(&engine.read_thread(&thread).await.unwrap(), ECHOED), "the server's answer reached the model");
    (thread, before)
}

/// Claude Code's frames over a process the test launched itself, and what ends once that process has exited.
fn pumped(mut child: tokio::process::Child) -> (chirality_engine_adapters::frames::Frames, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let (frames, mut supplier) = crate::testkit::frames::stand_in();
    let (mut stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let says = supplier.says.clone();
    tokio::spawn(async move {
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if says.send(line.into_bytes()).is_err() {
                break;
            }
        }
    });
    let exited = tokio::spawn(async move {
        while let Some(frame) = supplier.sent.recv().await {
            if stdin.write_all(&frame).await.is_err() || stdin.write_all(b"\n").await.is_err() {
                break;
            }
        }
        drop(stdin);
        child.wait().await.expect("the forked Claude Code exits");
        drop(supplier);
    });
    (frames, exited)
}

/// Claude Code's own fork, which the engine does not offer (it declares no
/// `Fork`): `--resume SOURCE --fork-session --session-id CHILD`, given the
/// server with a header issued for the child's thread, and a turn on it whose
/// model calls `echo`. Gives the session manager holding it (to close it), what
/// ends once its process has exited, the child's header, and where the server's record of its turn begins.
async fn forked(root: &Path, server: &Stub, external: &ExternalServer, project: &Project, source: &ThreadId) -> (chirality_engine_adapters::harness::Harnesses, tokio::task::JoinHandle<()>, String, usize) {
    use chirality_engine_adapters::harness::{Open, claude, output::Live};
    let child = uuid::Uuid::new_v4().to_string();
    let thread = ThreadId(format!("{}:{child}", Harness::ClaudeCode.prefix()));
    let wired = chirality_engine_adapters::external::issue(std::slice::from_ref(external), Harness::ClaudeCode, &project.id, Some(&thread), None).await.unwrap();
    let header = wired[0].header.as_ref().unwrap().value().to_owned();
    let source = source.0.strip_prefix("claudeCode:").unwrap();
    let mut args = vec!["--await-initialize", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--replay-user-messages"];
    args.extend(["--permission-prompt-tool", "stdio", "--permission-mode", "manual", "--resume", source, "--fork-session", "--session-id", &child]);
    let mut command = tokio::process::Command::new(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap());
    command.args(args).current_dir(&project.path).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true);
    let (frames, exited) = pumped(command.spawn().unwrap());
    let session = claude::over(frames, child, Vec::new(), true, None, &wired, ToolPolicy::Standard).await.unwrap();
    let (observed, native) = crate::harness::native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = crate::harness::install::Installs::alone(&crate::testkit::harness::harnesses(&root.join("fork-installs"), None, None, None));
    let hub = crate::harness::over_installs(installs, Default::default(), None, native);
    let slot = hub.session_slot(&hub.session_key(&project.id, Harness::ClaudeCode, None).unwrap()).unwrap();
    let live = Live { turns: session.take_history(), ready: tokio::sync::watch::channel(false).0 };
    *slot.open().lock().await = Some(Open { tools: None, session, live: Arc::new(std::sync::Mutex::new(live)), worker: None, running: None });
    let mut events = observed.subscribe();
    let before = server.heard().len();
    let id = hub.send(project.id.clone(), Harness::ClaudeCode, None, message("EXTERNAL_LEDGER", None), Default::default(), "EXTERNAL_LEDGER".into()).await.unwrap();
    assert_eq!(id, thread, "the fork is the child session");
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(30), events.recv()).await.unwrap().unwrap().event {
            Event::Pending { request } => hub.answer(&request.id, Answer::Choice { id: "allow".into() }).unwrap(),
            Event::TurnEnded { state, .. } => break assert_eq!(state, TurnState::Completed),
            _ => {}
        }
    }
    let (turns, _) = hub.history(&id).await.unwrap();
    assert!(turns.iter().flat_map(|t| &t.items).any(|i| matches!(&i.body, ItemBody::AgentMessage { text, .. } if text.contains(ECHOED))), "the server's answer reached the forked session's model");
    (hub, exited, header, before)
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
    let (thread, from) = echoed(&engine, &server, &first.id, None).await;
    let (asked, header) = issued.last();
    assert_eq!((asked, one_call_with(&server, from, &header)), (session(&first.id, &thread), vec![Some(header.clone())]));
    assert_off_disk(&root, &headers(), "start");

    std::fs::create_dir_all(root.join("second-project")).unwrap();
    let second = engine.add_project(root.join("second-project")).await.unwrap();
    let (other, from) = echoed(&engine, &server, &second.id, None).await;
    let (asked, other_header) = issued.last();
    assert_eq!((asked, one_call_with(&server, from, &other_header)), (session(&second.id, &other), vec![Some(other_header.clone())]));
    assert_ne!(header, other_header, "each session's header is its own");
    assert_off_disk(&root, &headers(), "a second session");
    engine.shutdown().await;
    assert_off_disk(&root, &headers(), "close of the first sessions");

    // Claude Code declares no `Fork` action (IF-13): reopening the thread is a session of its own.
    let reopened = self::engine(&root, issued.server("ledger", &server.url));
    let (_, from) = echoed(&reopened, &server, &first.id, Some(&thread)).await;
    let (asked, reopened_header) = issued.last();
    assert_eq!((asked, one_call_with(&server, from, &reopened_header), issued.count()), (session(&first.id, &thread), vec![Some(reopened_header.clone())], 3));
    assert_off_disk(&root, &headers(), "reopen");
    reopened.shutdown().await;
    assert_off_disk(&root, &headers(), "close");

    let external = issued.server("ledger", &server.url);
    let (hub, exited, fork_header, from) = forked(&root, &server, &external, &first, &thread).await;
    assert_eq!((one_call_with(&server, from, &fork_header), issued.count()), (vec![Some(fork_header.clone())], 4), "the forked session's calls carry its own header");
    assert_eq!(headers().iter().filter(|h| **h == fork_header).count(), 1, "issued for the fork alone");
    assert_off_disk(&root, &headers(), "fork");
    hub.close(None).await;
    tokio::time::timeout(std::time::Duration::from_secs(15), exited).await.expect("the forked Claude Code exits once closed").unwrap();
    assert_off_disk(&root, &headers(), "close of the fork");
}
