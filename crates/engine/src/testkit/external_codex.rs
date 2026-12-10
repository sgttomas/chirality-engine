//! The application's own MCP servers on the scripted Codex: each start,
//! resume and fork request names them in its `config.mcp_servers`, an
//! authenticated one with the header the callback issued for that request
//! alone; a thread Codex still has loaded is never resumed, so its header is
//! never asked for again (what Codex 0.174.0 would do with one is in
//! `codex_external`).

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::fake::{add_listing, thread, turn};
use super::fake::{FakeCodex, Wire};
use super::harness::{settings, text};
use crate::Reach;
use crate::Engine;
use crate::api::*;

/// What the application's callback was asked, in order, and the headers it issued.
#[derive(Default)]
pub(super) struct Issued {
    pub sessions: Mutex<Vec<ExternalSession>>,
    pub headers: Mutex<Vec<String>>,
}

impl Issued {
    /// An authenticated server `namespace` at `url`, whose headers this issues, each one new.
    pub fn server(self: &Arc<Self>, namespace: &str, url: &str) -> ExternalServer {
        let issued = self.clone();
        let auth = move |session: ExternalSession| {
            let value = format!("Bearer external-{}", uuid::Uuid::new_v4().simple());
            issued.sessions.lock().unwrap().push(session);
            issued.headers.lock().unwrap().push(value.clone());
            async move { ExternalHeader::new("Authorization", value) }
        };
        ExternalServer { namespace: namespace.into(), url: url.into(), auth: Some(Arc::new(auth)) }
    }

    pub fn count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    pub fn last(&self) -> (ExternalSession, String) {
        (self.sessions.lock().unwrap().last().unwrap().clone(), self.headers.lock().unwrap().last().unwrap().clone())
    }
}

/// An authenticated server, `ledger`, and one that takes no header, `survey`.
fn servers(issued: &Arc<Issued>) -> Vec<ExternalServer> {
    vec![issued.server("ledger", "http://127.0.0.1:9/ledger/mcp"), ExternalServer { namespace: "survey".into(), url: "https://survey.example/mcp".into(), auth: None }]
}

async fn engine(root: &std::path::Path, external: Vec<ExternalServer>) -> (Engine, tokio::sync::mpsc::UnboundedReceiver<Wire>, Wire) {
    let config = EngineConfig { harnesses: super::harness::harnesses(root, None, None, None), state_dir: root.join("state"), workflow_roots: Vec::new(), tools: None, external };
    let (connector, mut wires) = FakeCodex::new();
    connector.hold("thread/list");
    let engine = Engine::start_with(config, connector, None).await.expect("the engine starts");
    let wire = wires.recv().await.expect("a connection");
    (engine, wires, wire)
}

/// The external servers `frame` names, checked to hold `header` for the
/// authenticated one, no header for the other, and none of `others`.
fn named(frame: &Value, header: &str, others: &[String]) {
    let servers = &frame["params"]["config"]["mcp_servers"];
    assert_eq!(servers["ledger"], json!({"url": "http://127.0.0.1:9/ledger/mcp", "http_headers": {"Authorization": header}}), "{frame}");
    assert_eq!(servers["survey"], json!({"url": "https://survey.example/mcp"}), "{frame}");
    assert_eq!(servers.as_object().unwrap().len(), 3, "the external servers, and the engine's own namespace alone of its endpoint: the application has no in-process tools");
    assert!(servers["chirality"]["url"].as_str().is_some_and(|url| url.starts_with("http://127.0.0.1:") && url.ends_with("/mcp/chirality")), "{frame}");
    for other in others.iter().filter(|o| o.as_str() != header) {
        assert!(!frame.to_string().contains(other.as_str()), "another session's header in {frame}");
    }
}

/// Answers the thread's load with Codex's, then its `turn/start`, and ends that turn.
async fn turn_runs(wire: &mut Wire, id: &str, turn_id: &str) -> Value {
    let mut loaded = None;
    loop {
        let frame = wire.next().await;
        let answer = |result: Value| json!({"id": frame["id"], "result": result});
        match frame["method"].as_str() {
            Some("thread/resume") => {
                wire.send(answer(json!({"thread": thread(id, "/", ""), "sandbox": {"type": "workspaceWrite"}})));
                loaded = Some(frame);
            }
            Some("turn/start") => {
                wire.send(answer(json!({"turn": turn(turn_id, "inProgress", json!([]))})));
                wire.send(json!({"method": "turn/completed", "params": {"threadId": id, "turn": turn(turn_id, "completed", json!([]))}}));
                return loaded.unwrap_or(Value::Null);
            }
            _ => panic!("unexpected {frame}"),
        }
    }
}

async fn idle(engine: &Engine, id: &ThreadId) {
    for _ in 0..250 {
        if engine.snapshot().threads.iter().any(|t| &t.id == id && t.status == ThreadStatus::Idle) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("{id:?} did not end its turn");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_codex_session_names_the_external_servers_with_a_header_issued_for_it_alone() {
    let root = super::harness::Run::new(&super::harness::scratch(), "external-codex").root;
    let issued = Arc::new(Issued::default());
    let (engine, _wires, mut wire) = engine(&root, servers(&issued)).await;
    let endpoint = engine.inner().plane.endpoint().expect("the engine's own namespace");
    assert_eq!(endpoint.servers().iter().map(|s| s.name()).collect::<Vec<_>>(), ["chirality"], "and none for an external server");
    let folder = root.join("project");
    let project = add_listing(&engine, &mut wire, &folder, vec![thread("lead", "", "Lead."), thread("other", "", "Other.")]).await;
    let cwd = folder.display().to_string();
    let headers = || issued.headers.lock().unwrap().clone();

    // Two sessions of two threads, each resumed into this Codex: a header each, issued for its thread.
    for (n, id) in ["lead", "other"].into_iter().enumerate() {
        let sending = tokio::spawn({
            let engine = engine.clone();
            async move { engine.send(&ThreadId(id.into()), text("Go."), settings(Access::Ask)).await }
        });
        let resumed = turn_runs(&mut wire, id, &format!("{id}-1")).await;
        sending.await.unwrap().expect("the turn starts");
        let (session, header) = issued.last();
        assert_eq!(issued.count(), n + 1);
        assert_eq!(session, ExternalSession { namespace: "ledger".into(), harness: Harness::Codex, project: project.id.clone(), thread: Some(ThreadId(id.into())), forked_from: None });
        named(&resumed, &header, &headers());
        idle(&engine, &ThreadId(id.into())).await;
    }

    // A thread Codex has loaded is not resumed: its header is not asked for again.
    let sending = tokio::spawn({
        let engine = engine.clone();
        async move { engine.send(&ThreadId("lead".into()), text("Again."), settings(Access::Ask)).await }
    });
    assert_eq!(turn_runs(&mut wire, "lead", "lead-2").await, Value::Null, "no thread/resume of a loaded thread");
    sending.await.unwrap().expect("the turn starts");
    assert_eq!(issued.count(), 2);
    idle(&engine, &ThreadId("lead".into())).await;

    // A fork and a start: Codex names the new thread only in its answer.
    let forking = tokio::spawn({
        let engine = engine.clone();
        async move { engine.fork(&ThreadId("lead".into()), &TurnId("lead-2".into())).await }
    });
    let fork = wire.next().await;
    assert_eq!(fork["method"], "thread/fork");
    let (session, header) = issued.last();
    assert_eq!((session.thread, session.forked_from, issued.count()), (None, Some(ThreadId("lead".into())), 3));
    named(&fork, &header, &headers());
    wire.send(json!({"id": fork["id"], "result": {"thread": thread("forked", &cwd, "Lead."), "sandbox": {"type": "workspaceWrite"}}}));
    forking.await.unwrap().expect("the fork is made");
    let starting = tokio::spawn({
        let (engine, project) = (engine.clone(), project.id.clone());
        async move { engine.start_thread(&project, Harness::Codex, text("Start."), settings(Access::Ask)).await }
    });
    let start = wire.next().await;
    assert_eq!(start["method"], "thread/start");
    let (session, header) = issued.last();
    assert_eq!((session.thread, session.forked_from, &session.project, issued.count()), (None, None, &project.id, 4));
    named(&start, &header, &headers());
    wire.send(json!({"id": start["id"], "result": {"thread": thread("started", &cwd, "Start.")}}));
    turn_runs(&mut wire, "started", "started-1").await;
    starting.await.unwrap().expect("the thread starts");
    let all = headers();
    assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), all.len(), "every session's header is its own");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// Two forks of a thread this Codex has not loaded: the first loads it, asking
/// for its header once and resuming it once; the second waits and finds it loaded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_loads_of_a_thread_resume_it_once_with_one_header() {
    let root = super::harness::Run::new(&super::harness::scratch(), "external-codex-concurrent").root;
    let issued = Arc::new(Issued::default());
    let (engine, _wires, mut wire) = engine(&root, servers(&issued)).await;
    let folder = root.join("project");
    add_listing(&engine, &mut wire, &folder, vec![thread("lead", "", "Lead.")]).await;
    let cwd = folder.display().to_string();
    let fork = || {
        let engine = engine.clone();
        tokio::spawn(async move { engine.fork(&ThreadId("lead".into()), &TurnId("lead-0".into())).await })
    };
    let (first, second) = (fork(), fork());
    let resume = wire.next().await;
    assert_eq!(resume["method"], "thread/resume", "{resume}");
    wire.quiet().await;
    assert_eq!(issued.count(), 1, "the second load waits for the first");
    let (session, header) = issued.last();
    assert_eq!(session.thread, Some(ThreadId("lead".into())));
    named(&resume, &header, &issued.headers.lock().unwrap());
    wire.send(json!({"id": resume["id"], "result": {"thread": thread("lead", &cwd, "Lead."), "sandbox": {"type": "workspaceWrite"}}}));
    let mut used = Vec::new();
    for n in 0..2 {
        let forked = wire.next().await;
        assert_eq!(forked["method"], "thread/fork", "one resume, then each fork: {forked}");
        let header = forked["params"]["config"]["mcp_servers"]["ledger"]["http_headers"]["Authorization"].as_str().unwrap().to_owned();
        named(&forked, &header, &issued.headers.lock().unwrap());
        used.push(header);
        wire.send(json!({"id": forked["id"], "result": {"thread": thread(&format!("fork-{n}"), &cwd, "Lead."), "sandbox": {"type": "workspaceWrite"}}}));
    }
    let forks = [first.await.unwrap().expect("a fork"), second.await.unwrap().expect("a fork")];
    assert_ne!(forks[0], forks[1]);
    let all = issued.headers.lock().unwrap().clone();
    assert_eq!((all.len(), all.iter().collect::<std::collections::HashSet<_>>().len()), (3, 3), "one header for the resume, one for each fork");
    used.sort();
    let mut issued_for_forks = all[1..].to_vec();
    issued_for_forks.sort();
    assert_eq!(used, issued_for_forks, "each fork carries a header issued for a fork");
    let sessions = issued.sessions.lock().unwrap().clone();
    assert!(sessions[1..].iter().all(|s| s.thread.is_none() && s.forked_from == Some(ThreadId("lead".into()))), "{sessions:?}");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A caller that stops waiting once its load has sent `thread/resume` leaves
/// the load to finish: the caller waiting behind it finds the thread loaded,
/// and the thread is resumed once, with one header.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_load_whose_caller_stops_waiting_still_finishes_for_the_next() {
    let root = super::harness::Run::new(&super::harness::scratch(), "external-codex-cancelled").root;
    let issued = Arc::new(Issued::default());
    let (engine, _wires, mut wire) = engine(&root, servers(&issued)).await;
    let folder = root.join("project");
    add_listing(&engine, &mut wire, &folder, vec![thread("lead", "", "Lead.")]).await;
    let cwd = folder.display().to_string();
    let fork = || {
        let engine = engine.clone();
        tokio::spawn(async move { engine.fork(&ThreadId("lead".into()), &TurnId("lead-0".into())).await })
    };
    let first = fork();
    let resume = wire.next().await;
    assert_eq!(resume["method"], "thread/resume", "{resume}");
    let second = fork();
    wire.quiet().await;
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    wire.quiet().await;
    assert_eq!(issued.count(), 1, "no second load while the first is in flight");
    wire.send(json!({"id": resume["id"], "result": {"thread": thread("lead", &cwd, "Lead."), "sandbox": {"type": "workspaceWrite"}}}));
    let forked = wire.next().await;
    assert_eq!(forked["method"], "thread/fork", "the waiting caller finds the thread loaded: {forked}");
    let (session, header) = issued.last();
    assert_eq!((session.forked_from, issued.count()), (Some(ThreadId("lead".into())), 2), "one header for the resume, one for the fork");
    named(&forked, &header, &issued.headers.lock().unwrap());
    wire.send(json!({"id": forked["id"], "result": {"thread": thread("fork-0", &cwd, "Lead."), "sandbox": {"type": "workspaceWrite"}}}));
    assert_eq!(second.await.unwrap().expect("the fork is made"), ThreadId("fork-0".into()));
    wire.quiet().await;
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_callback_that_refuses_sends_nothing_to_codex() {
    let root = super::harness::Run::new(&super::harness::scratch(), "external-codex-refused").root;
    let refusing = ExternalServer {
        namespace: "ledger".into(),
        url: "https://ledger.example/mcp".into(),
        auth: Some(Arc::new(|_: ExternalSession| async { Err(EngineError::Invalid { message: "No header for this session.".into() }) })),
    };
    let (engine, _wires, mut wire) = engine(&root, vec![refusing]).await;
    let project = add_listing(&engine, &mut wire, &root.join("project"), vec![]).await;
    let started = engine.start_thread(&project.id, Harness::Codex, text("Start."), settings(Access::Ask)).await;
    assert_eq!(started, Err(EngineError::Invalid { message: "No header for this session.".into() }));
    wire.quiet().await;
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn each_harness_declares_whether_it_takes_an_external_servers_header() {
    let root = super::harness::Run::new(&super::harness::scratch(), "external-declared").root;
    let config = |external, policy| {
        let mut harnesses = super::harness::harnesses(&root, None, None, None);
        harnesses.each.entry(Harness::ClaudeCode).or_default().tools = policy;
        EngineConfig { harnesses, state_dir: root.join("state"), workflow_roots: Vec::new(), tools: None, external }
    };
    let issued = Arc::new(Issued::default());
    let engine = crate::new(config(servers(&issued), ToolPolicy::Standard)).unwrap();
    let declared: Vec<_> = engine.snapshot().harnesses.iter().map(|h| (h.harness, h.capabilities.external_mcp_auth)).collect();
    assert_eq!(declared, [(Harness::Codex, true), (Harness::Antigravity, false), (Harness::ClaudeCode, true)]);
    engine.shutdown().await;
    let reserved = ExternalServer { namespace: "chirality".into(), ..servers(&issued).remove(1) };
    assert!(matches!(crate::new(config(vec![reserved], ToolPolicy::Standard)), Err(EngineError::Invalid { .. })), "the engine's own namespace");
    assert!(matches!(crate::new(config(servers(&issued), ToolPolicy::ApplicationCatalog)), Err(EngineError::Invalid { .. })), "beside the catalog-only launch");
    assert_eq!(issued.count(), 0, "no header is asked for while the engine is made");
    let _ = std::fs::remove_dir_all(root);
}
