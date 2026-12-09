//! The application's own MCP servers given to Claude Code's and Antigravity's
//! sessions: Claude Code's `initialize` names each, an authenticated one with
//! the header issued for that session's thread alone; Antigravity, which keeps
//! a session's server headers on disk, is refused an authenticated server
//! before any header is asked for or any process started, and is given one
//! that takes no header.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::install::Installs;
use crate::api::*;
use crate::testkit::frames::{StandIn, stand_in};
use chirality_engine_adapters::frames::Frames;

/// One stand-in process for each launch, each new Claude Code session taking the next id.
#[derive(Default)]
struct Sessions {
    frames: Mutex<Vec<Frames>>,
    ids: Mutex<Vec<String>>,
    launches: Mutex<usize>,
}

impl chirality_engine_adapters::harness::supplied::Suppliers for Sessions {
    fn instead(&self, _: Harness) -> Option<Frames> {
        *self.launches.lock().unwrap() += 1;
        let mut frames = self.frames.lock().unwrap();
        (!frames.is_empty()).then(|| frames.remove(0))
    }
    fn launched(&self, _: Harness, frames: Frames) -> Frames {
        frames
    }
    fn new_session(&self) -> Option<String> {
        let mut ids = self.ids.lock().unwrap();
        (!ids.is_empty()).then(|| ids.remove(0))
    }
}

/// What the callback was asked, and the header it issued each time.
#[derive(Default)]
struct Issued(Mutex<Vec<(ExternalSession, String)>>);

impl Issued {
    fn server(self: &Arc<Self>, namespace: &str) -> ExternalServer {
        let issued = self.clone();
        let auth = move |session: ExternalSession| {
            let value = format!("Bearer external-{}", uuid::Uuid::new_v4().simple());
            issued.0.lock().unwrap().push((session, value.clone()));
            async move { ExternalHeader::new("Authorization", value) }
        };
        ExternalServer { namespace: namespace.into(), url: format!("http://127.0.0.1:9/{namespace}/mcp"), auth: Some(Arc::new(auth)) }
    }
}

fn open_server(namespace: &str) -> ExternalServer {
    ExternalServer { namespace: namespace.into(), url: format!("https://{namespace}.example/mcp"), auth: None }
}

/// A session manager for `harness` with the application's servers `external` and no in-process tools.
fn hub(dir: &Path, harness: Harness, external: Vec<ExternalServer>, projects: &[PathBuf]) -> (Arc<super::Harnesses>, Arc<Sessions>, Vec<ProjectId>) {
    let projects: Vec<_> = projects.iter().map(|p| crate::projects::project_for(p).unwrap()).collect();
    let (_observed, native) = super::native_store::detached();
    native.set_projects(projects.clone());
    let installs = Installs::alone(&crate::testkit::harness::harnesses(dir, None, None, None));
    let version = if harness == Harness::ClaudeCode { "2.1.337" } else { "1.5.22" };
    installs.publish(harness, InstallState::Ready { version: version.into(), path: "/work/supplier".into(), update_available: None, rollback_version: None });
    installs.mark_checked(harness);
    let hub = Arc::new(super::over_installs(installs, Default::default(), None, native).with_external(external));
    let sessions = Arc::new(Sessions::default());
    let _ = hub.suppliers.set(sessions.clone());
    (hub, sessions, projects.into_iter().map(|p| p.id).collect())
}

fn scratch(name: &str, projects: usize) -> (PathBuf, Vec<PathBuf>) {
    let dir = std::env::temp_dir().join(format!("chirality-external-{name}-{}", std::process::id()));
    let folders: Vec<_> = (0..projects).map(|n| dir.join(format!("project-{n}"))).collect();
    for folder in &folders {
        std::fs::create_dir_all(folder).unwrap();
    }
    (dir, folders)
}

fn message() -> Message {
    Message { text: "Go".into(), attachments: vec![], workflow: None, threads: vec![] }
}

/// Answers the adapter's frames with empty successes until it sends the prompt.
async fn until_prompted(supplier: &mut StandIn, prompt: impl Fn(&Value) -> bool) {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), supplier.next()).await.expect("the session goes on").expect("a frame");
        if prompt(&frame) {
            return;
        }
        match frame["type"] == "control_request" {
            true => supplier.say(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": frame["request_id"], "response": {}}})),
            false => supplier.say(&json!({"jsonrpc": "2.0", "id": frame["id"], "result": {}})),
        }
    }
}

fn recorded(supplier: &str, line: usize) -> Value {
    let text = match supplier {
        "claude" => include_str!("../../fixtures/claude/text_turn.ndjson"),
        _ => include_str!("../../fixtures/antigravity/text_turn.ndjson"),
    };
    serde_json::from_str(text.lines().nth(line).unwrap()).unwrap()
}

#[tokio::test]
async fn claude_code_is_given_each_sessions_own_header_for_its_thread() {
    let (dir, folders) = scratch("claude", 2);
    let issued = Arc::new(Issued::default());
    let (hub, sessions, projects) = hub(&dir, Harness::ClaudeCode, vec![issued.server("ledger"), open_server("survey")], &folders);
    let mut threads = Vec::new();
    for (n, project) in projects.iter().enumerate() {
        let (frames, mut claude) = stand_in();
        sessions.frames.lock().unwrap().push(frames);
        sessions.ids.lock().unwrap().push(format!("00000000-0000-0000-0000-00000000000{n}"));
        let sending = tokio::spawn({
            let (hub, project) = (hub.clone(), project.clone());
            async move { hub.send(project, Harness::ClaudeCode, None, message(), Default::default(), "Go".into()).await }
        });
        let initialize = claude.next().await.expect("the initialize request");
        let (session, header) = issued.0.lock().unwrap().last().cloned().expect("a header issued before Claude Code is spoken to");
        let servers = &initialize["request"]["mcpServers"];
        assert_eq!(servers["ledger"], json!({"type": "http", "alwaysLoad": true, "url": "http://127.0.0.1:9/ledger/mcp", "headers": {"Authorization": header}}));
        assert_eq!(servers["survey"], json!({"type": "http", "alwaysLoad": true, "url": "https://survey.example/mcp"}));
        let mut response = recorded("claude", 2)["frame"]["response"]["response"].clone();
        response["mcp_servers_applied"] = json!(true);
        claude.say(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": initialize["request_id"], "response": response}}));
        until_prompted(&mut claude, |frame| frame["type"] == "user").await;
        let thread = tokio::time::timeout(Duration::from_secs(5), sending).await.unwrap().unwrap().expect("the thread starts");
        assert_eq!(session, ExternalSession { namespace: "ledger".into(), harness: Harness::ClaudeCode, project: project.clone(), thread: Some(thread.clone()), forked_from: None });
        threads.push((thread, claude));
    }
    let issued = issued.0.lock().unwrap().clone();
    assert_eq!(issued.len(), 2, "once for each session");
    assert_ne!(issued[0].1, issued[1].1, "each session's header is its own");
    assert_ne!(threads[0].0, threads[1].0);
    hub.close(None).await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn antigravity_is_refused_an_authenticated_server_before_its_header_is_asked_for_or_it_starts() {
    let (dir, folders) = scratch("agy-refused", 1);
    let issued = Arc::new(Issued::default());
    let stub = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", stub.local_addr().unwrap());
    let server = ExternalServer { url, ..issued.server("ledger") };
    let (hub, sessions, projects) = hub(&dir, Harness::Antigravity, vec![server, open_server("survey")], &folders);
    let refusal = EngineError::external_auth_unsupported(Harness::Antigravity, "ledger");
    let sent = hub.send(projects[0].clone(), Harness::Antigravity, None, message(), Default::default(), "Go".into()).await;
    assert_eq!(sent, Err(refusal.clone()));
    assert_eq!(hub.options(&projects[0], Harness::Antigravity, None, None).await, Err(refusal), "nor a session opened for its options");
    assert!(issued.0.lock().unwrap().is_empty(), "the callback is never asked");
    assert_eq!(*sessions.launches.lock().unwrap(), 0, "no supplier is started");
    assert!(tokio::time::timeout(Duration::from_millis(200), stub.accept()).await.is_err(), "and the server hears nothing");
    hub.close(None).await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn antigravity_is_given_a_server_that_takes_no_header() {
    let (dir, folders) = scratch("agy-open", 1);
    let (hub, sessions, projects) = hub(&dir, Harness::Antigravity, vec![open_server("survey")], &folders);
    let (frames, mut agy) = stand_in();
    sessions.frames.lock().unwrap().push(frames);
    let sending = tokio::spawn({
        let (hub, project) = (hub.clone(), projects[0].clone());
        async move { hub.send(project, Harness::Antigravity, None, message(), Default::default(), "Go".into()).await }
    });
    let initialize = agy.next().await.expect("initialize");
    agy.say(&json!({"jsonrpc": "2.0", "id": initialize["id"], "result": recorded("antigravity", 2)["frame"]["result"]}));
    let new = agy.next().await.expect("session/new");
    assert_eq!(new["params"]["mcpServers"], json!([{"type": "http", "name": "survey", "url": "https://survey.example/mcp", "headers": []}]));
    agy.say(&json!({"jsonrpc": "2.0", "id": new["id"], "result": recorded("antigravity", 4)["frame"]["result"]}));
    until_prompted(&mut agy, |frame| frame["method"] == "session/prompt").await;
    tokio::time::timeout(Duration::from_secs(5), sending).await.unwrap().unwrap().expect("the session opens");
    hub.close(None).await;
    let _ = std::fs::remove_dir_all(&dir);
}
