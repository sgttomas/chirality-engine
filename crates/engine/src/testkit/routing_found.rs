//! Which Codex threads the engine finds, against the scripted Codex: with a
//! `harness-threads.json` from `v0.4.0` in the state folder and a root thread
//! another client made on the same profile in Codex's listing, neither is
//! listed, before or after a restart; a fork the engine made and a subagent
//! Codex lists under an engine thread both are. And no product file outside
//! the core names the routing index, and none names `harness-threads.json`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::fake::{FakeCodex, Wire};
use crate::Engine;
use crate::Reach;
use crate::api::*;

/// The thread another client of the same Codex profile made.
const FOREIGN: &str = "foreign-root";

fn config(root: &Path) -> EngineConfig {
    EngineConfig {
        harnesses: super::harness::harnesses(root, None, None, None),
        codex_home: Some(root.join("home")),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        codex_settings: Vec::new(),
        tools: None,
    }
}

/// An engine over the scripted Codex, with the run's state in `root`.
async fn over(root: &Path) -> (Engine, mpsc::UnboundedReceiver<Wire>, Arc<FakeCodex>) {
    let (codex, wires) = FakeCodex::new();
    codex.hold("thread/list");
    let engine = Engine::made_with(config(root), codex.clone(), None).expect("the engine is made");
    (engine, wires, codex)
}

/// A top-level thread as Codex lists it.
fn root_thread(id: &str, cwd: &Path, preview: &str) -> Value {
    json!({"id": id, "status": {"type": "idle"}, "cwd": cwd.display().to_string(), "preview": preview, "updatedAt": 1})
}

fn page(threads: Vec<Value>) -> Value {
    json!({"data": threads, "nextCursor": null})
}

fn listed(engine: &Engine) -> Vec<String> {
    let mut ids: Vec<String> = engine.snapshot().threads.into_iter().map(|t| t.id.0).collect();
    ids.sort();
    ids
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(tokio::time::Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Answers the root listing a Codex start or a project added sends with
/// `roots`, and each listing of a thread's descendants with `descendants`.
async fn answer_listings(wire: &mut Wire, roots: Vec<Value>, descendants: Vec<Value>) {
    wire.answer("thread/list", page(roots)).await;
    loop {
        let frame = tokio::time::timeout(Duration::from_millis(300), wire.next()).await;
        let Ok(frame) = frame else { return };
        assert!(frame["method"] == "thread/list" && frame["params"]["ancestorThreadId"].is_string(), "{frame}");
        let under: Vec<Value> = descendants.iter().filter(|d| d["parentThreadId"] == frame["params"]["ancestorThreadId"]).cloned().collect();
        wire.send(json!({"id": frame["id"], "result": page(under)}));
    }
}

/// The engine's own thread `lead`, started through its API, its first turn ended.
async fn start_lead(engine: &Engine, wire: &mut Wire, project: &ProjectId, cwd: &Path) -> ThreadId {
    let settings = TurnSettings { model: "m".into(), effort: None, access: Access::Ask };
    let message = Message { text: "Lead the survey.".into(), attachments: vec![], workflow: None, threads: vec![] };
    let starting = tokio::spawn({
        let (engine, project) = (engine.clone(), project.clone());
        async move { engine.start_thread(&project, message, settings).await }
    });
    wire.answer("thread/start", json!({"thread": root_thread("lead", cwd, "Lead the survey.")})).await;
    wire.answer("turn/start", json!({"turn": {"id": "turn-1", "items": [], "status": "inProgress", "error": null}})).await;
    let lead = starting.await.unwrap().expect("the thread starts");
    wire.send(json!({"method": "turn/completed", "params": {"threadId": "lead", "turn": {"id": "turn-1", "items": [], "status": "completed", "error": null}}}));
    until("the lead's turn ends", || engine.snapshot().threads.iter().any(|t| t.id == lead && t.status == ThreadStatus::Idle)).await;
    lead
}

/// What `v0.4.0` kept of a Claude Code thread in the project.
fn old_index(state: &Path, project: &ProjectId) {
    std::fs::create_dir_all(state).unwrap();
    let entry = json!({"claudeCode:old-session": {"harness": "claudeCode", "native": "old-session", "project": project.0, "title": "Before v0.5.0", "updated_at": 5, "settings": {"values": {}}}});
    std::fs::write(state.join("harness-threads.json"), entry.to_string()).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn foreign_roots_and_old_entries_are_not_found_and_engine_forks_and_subagents_are() {
    let root = super::harness::Run::new(&super::harness::scratch(), "routing-found").root;
    let folder = root.join("project");
    let project = crate::projects::project_for(&folder).unwrap();
    old_index(&root.join("state"), &project.id);
    let (engine, mut wires, _codex) = over(&root).await;
    engine.connect().await.expect("Codex starts");
    let mut wire = wires.recv().await.expect("a connection");
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    answer_listings(&mut wire, vec![root_thread(FOREIGN, &folder, "Someone else's")], Vec::new()).await;
    adding.await.unwrap().expect("the project is added");
    assert!(listed(&engine).is_empty(), "neither the old entry nor the foreign thread: {:?}", listed(&engine));

    let lead = start_lead(&engine, &mut wire, &project.id, &folder).await;
    let forking = tokio::spawn({
        let (engine, lead) = (engine.clone(), lead.clone());
        async move { engine.fork(&lead, &TurnId("turn-1".into())).await }
    });
    let fork = json!({"id": "fork", "status": {"type": "idle"}, "cwd": folder.display().to_string(), "preview": "Lead the survey.", "forkedFromId": "lead"});
    wire.answer("thread/fork", json!({"thread": fork, "sandbox": {"type": "workspaceWrite"}})).await;
    assert_eq!(forking.await.unwrap().expect("the fork is made").0, "fork");

    // Codex stops; the one started after it lists the project again, with a subagent of the lead it made meanwhile.
    wire.kill();
    let mut wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.unwrap().expect("Codex is started again");
    let worker = json!({"id": "worker", "status": {"type": "idle"}, "cwd": folder.display().to_string(), "parentThreadId": "lead", "agentNickname": "Hume"});
    let roots = || vec![root_thread(FOREIGN, &folder, "Someone else's"), root_thread("lead", &folder, "Lead the survey."), fork.clone()];
    answer_listings(&mut wire, roots(), vec![worker.clone()]).await;
    until("the subagent is listed", || listed(&engine).contains(&"worker".to_string())).await;
    let found = |engine: &Engine| {
        let threads = engine.snapshot().threads;
        let get = |id: &str| threads.iter().find(|t| t.id.0 == id).cloned();
        (get("fork").and_then(|t| t.forked_from), get("worker").and_then(|t| t.subagent).map(|s| s.parent))
    };
    assert_eq!(listed(&engine), ["fork", "lead", "worker"]);
    assert_eq!(found(&engine), (Some(lead.clone()), Some(lead.clone())));
    engine.shutdown().await;

    // A restart: the index gives the engine's threads before Codex answers, and still none of the others.
    let (engine, mut wires, _codex) = over(&root).await;
    assert_eq!(listed(&engine), ["fork", "lead", "worker"], "from the routing index");
    assert_eq!(found(&engine).1, Some(lead.clone()), "the subagent under its parent");
    let connecting = tokio::spawn({
        let engine = engine.clone();
        async move { engine.connect().await }
    });
    let mut wire = wires.recv().await.expect("a connection");
    answer_listings(&mut wire, roots(), vec![worker]).await;
    connecting.await.unwrap().expect("Codex starts");
    assert_eq!(listed(&engine), ["fork", "lead", "worker"], "Codex's listing adds no thread the engine did not make");
    assert_eq!(found(&engine), (Some(lead.clone()), Some(lead)));
    let index = std::fs::read_to_string(root.join("state/routing.json")).unwrap();
    assert!(!index.contains(FOREIGN) && !index.contains("old-session"), "{index}");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A recorded thread Codex now lists in another folder than its project's is
/// still the engine's: it is taken in as recorded, with nothing of Codex's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_thread_codex_lists_elsewhere_is_taken_in_as_recorded() {
    let root = super::harness::Run::new(&super::harness::scratch(), "routing-elsewhere").root;
    let folder = root.join("project");
    let (engine, mut wires, _codex) = over(&root).await;
    engine.connect().await.expect("Codex starts");
    let mut wire = wires.recv().await.expect("a connection");
    super::fake::routed(&engine, &folder, &[json!({"id": "moved", "name": "Recorded title", "updatedAt": 7})]);
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    answer_listings(&mut wire, vec![root_thread("moved", &root.join("elsewhere"), "Codex's preview")], Vec::new()).await;
    adding.await.unwrap().expect("the project is added");
    until("the recorded thread is listed", || listed(&engine) == ["moved"]).await;
    let moved = engine.snapshot().threads.remove(0);
    assert_eq!((moved.title.as_deref(), moved.updated_at), (Some("Recorded title"), 7));
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// Every source file under `dirs`, from the repository's top.
fn sources(dirs: &[&str]) -> Vec<PathBuf> {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    let mut pending: Vec<PathBuf> = dirs.iter().map(|d| top.join(d)).collect();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }
    found
}

/// Whether the file is product code: the test-only folders and files are not.
fn product(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let name = path.file_name().unwrap().to_string_lossy();
    !(text.contains("/src/testkit/") || text.contains("/tests/") || text.contains("/fixtures/") || name.ends_with("_tests.rs") || name == "tests.rs")
}

#[test]
fn only_the_core_names_the_routing_index_and_nothing_names_the_old_one() {
    let crates = ["crates/adapters/src", "crates/anchor/src", "crates/embedded/src", "crates/engine/src", "crates/tauri/src", "crates/core/src"];
    let files: Vec<PathBuf> = sources(&crates).into_iter().filter(|f| product(f)).collect();
    assert!(files.iter().any(|f| f.ends_with("crates/core/src/routing.rs")), "the core's routing index is among them");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(!text.contains("harness-threads"), "{} names the old index", file.display());
        let core = file.to_string_lossy().contains("/crates/core/src/");
        assert!(core || !text.contains("routing.json"), "{} names the core's routing index", file.display());
    }
}
