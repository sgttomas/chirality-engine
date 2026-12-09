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
use crate::testkit::CodexSettings;

/// The thread another client of the same Codex profile made.
const FOREIGN: &str = "foreign-root";

fn config(root: &Path) -> EngineConfig {
    EngineConfig {
        harnesses: super::harness::harnesses(root, None, None, None),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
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
    let settings = CodexSettings { model: "m".into(), effort: None, access: Access::Ask }.told();
    let message = Message { text: "Lead the survey.".into(), attachments: vec![], workflow: None, threads: vec![] };
    let starting = tokio::spawn({
        let (engine, project) = (engine.clone(), project.clone());
        async move { engine.start_thread(&project, Harness::Codex, message, settings).await }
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

/// A project added back while Codex runs: its recorded thread is there and
/// opens at once, though Codex's listing is late; what Codex then tells of it,
/// unnamed, older and with its own model, keeps the recorded title, recency
/// and settings, in the snapshot and on disk.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_added_back_has_its_recorded_threads_at_once_as_recorded() {
    let root = super::harness::Run::new(&super::harness::scratch(), "routing-readd").root;
    let folder = root.join("project");
    let (engine, mut wires, _codex) = over(&root).await;
    engine.connect().await.expect("Codex starts");
    let mut wire = wires.recv().await.expect("a connection");
    let project = crate::projects::project_for(&folder).unwrap().id;
    let settings = CodexSettings { model: "gpt-6.2-astra".into(), effort: Some(Effort("high".into())), access: Access::FullAccess }.told();
    let kept = ThreadSummary { harness: Harness::Codex, id: ThreadId("kept".into()), project, title: Some("Reviewed title".into()), status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 50, settings: Some(settings.clone()) };
    engine.record_route(Harness::Codex, kept.clone());
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    let listing = wire.next().await;
    assert_eq!(listing["method"], "thread/list", "{listing}");
    let shown = || engine.snapshot().threads.into_iter().find(|t| t.id == kept.id);
    until("the recorded thread is listed before Codex's listing", || shown().is_some()).await;
    let reading = tokio::spawn({
        let engine = engine.clone();
        async move { engine.read_thread(&ThreadId("kept".into())).await }
    });
    let codex_row = json!({"id": "kept", "status": {"type": "idle"}, "cwd": folder.display().to_string(), "preview": "Codex's preview", "model": "gpt-5", "reasoningEffort": "low", "updatedAt": 1});
    wire.answer("thread/read", json!({"thread": codex_row})).await;
    wire.answer("thread/turns/list", page(Vec::new())).await;
    assert_eq!(reading.await.unwrap().expect("it opens while the listing is late").summary.id, kept.id);
    wire.send(json!({"method": "thread/started", "params": {"thread": codex_row}}));
    wire.send(json!({"id": listing["id"], "result": page(vec![codex_row.clone()])}));
    wire.answer("thread/list", page(Vec::new())).await;
    adding.await.unwrap().expect("the project is added");
    let after = shown().unwrap();
    assert_eq!((after.title.as_deref(), after.updated_at, after.settings.clone()), (Some("Reviewed title"), 50, Some(settings)));
    engine.shutdown().await;
    let index = std::fs::read_to_string(root.join("state/routing.json")).unwrap();
    assert!(index.contains("Reviewed title") && index.contains("gpt-6.2-astra") && !index.contains("gpt-5\""), "{index}");
    let _ = std::fs::remove_dir_all(root);
}

/// Codex telling of a top-level thread the engine neither routes nor asked for
/// takes in nothing: not into the snapshot, not into the index.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unasked_top_level_thread_codex_tells_of_is_not_taken_in() {
    let root = super::harness::Run::new(&super::harness::scratch(), "routing-unasked").root;
    let folder = root.join("project");
    let (engine, mut wires, _codex) = over(&root).await;
    engine.connect().await.expect("Codex starts");
    let mut wire = wires.recv().await.expect("a connection");
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    answer_listings(&mut wire, Vec::new(), Vec::new()).await;
    adding.await.unwrap().expect("the project is added");
    let lead = start_lead(&engine, &mut wire, &crate::projects::project_for(&folder).unwrap().id, &folder).await;
    wire.send(json!({"method": "thread/started", "params": {"thread": root_thread(FOREIGN, &folder, "Someone else's")}}));
    let child = json!({"id": "child", "status": {"type": "idle"}, "cwd": folder.display().to_string(), "parentThreadId": lead.0});
    wire.send(json!({"method": "thread/started", "params": {"thread": child}}));
    until("the lead's subagent is taken in", || listed(&engine).contains(&"child".to_string())).await;
    assert_eq!(listed(&engine), ["child", "lead"]);
    engine.shutdown().await;
    let index = std::fs::read_to_string(root.join("state/routing.json")).unwrap();
    assert!(!index.contains(FOREIGN) && index.contains("child"), "{index}");
    let _ = std::fs::remove_dir_all(root);
}

/// A recorded thread Codex's listing leaves out still has its subagents
/// listed, and one in another folder is in its ancestor's project.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn subagents_of_a_recorded_thread_are_found_whatever_codexs_listing_and_their_folder() {
    let root = super::harness::Run::new(&super::harness::scratch(), "routing-descendants").root;
    let folder = root.join("project");
    let (engine, mut wires, _codex) = over(&root).await;
    engine.connect().await.expect("Codex starts");
    let mut wire = wires.recv().await.expect("a connection");
    super::fake::routed(&engine, &folder, &[json!({"id": "lead", "name": "Lead", "updatedAt": 3})]);
    let worker = json!({"id": "worker", "status": {"type": "idle"}, "cwd": root.join("elsewhere").display().to_string(), "parentThreadId": "lead", "agentNickname": "Hume"});
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    answer_listings(&mut wire, Vec::new(), vec![worker]).await;
    adding.await.unwrap().expect("the project is added");
    until("the subagent is listed", || listed(&engine) == ["lead", "worker"]).await;
    let worker = engine.snapshot().threads.into_iter().find(|t| t.id.0 == "worker").unwrap();
    assert_eq!((worker.project, worker.subagent.map(|s| s.parent)), (crate::projects::project_for(&folder).unwrap().id, Some(ThreadId("lead".into()))));
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// The project each thread has in the routing index on disk.
fn projects_on_disk(root: &Path) -> Vec<(String, String)> {
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(root.join("state/routing.json")).unwrap()).unwrap();
    let mut found: Vec<(String, String)> = stored["threads"].as_array().unwrap().iter().map(|t| (t["native"].as_str().unwrap().into(), t["project"].as_str().unwrap().into())).collect();
    found.sort();
    found
}

/// A subagent Codex lists before the one that started it, in another folder,
/// is still in the routed thread's tree and project.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subagent_listed_before_its_parent_is_found_in_the_trees_project() {
    let root = super::harness::Run::new(&super::harness::scratch(), "routing-order").root;
    let folder = root.join("project");
    let project = crate::projects::project_for(&folder).unwrap().id;
    let (engine, mut wires, _codex) = over(&root).await;
    engine.connect().await.expect("Codex starts");
    let mut wire = wires.recv().await.expect("a connection");
    super::fake::routed(&engine, &folder, &[json!({"id": "lead", "name": "Lead", "updatedAt": 3})]);
    let adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    wire.answer("thread/list", page(Vec::new())).await;
    let grandchild = json!({"id": "grandchild", "status": {"type": "idle"}, "cwd": root.join("elsewhere").display().to_string(), "parentThreadId": "child"});
    let child = json!({"id": "child", "status": {"type": "idle"}, "cwd": folder.display().to_string(), "parentThreadId": "lead"});
    let frame = wire.next().await;
    assert_eq!(frame["params"]["ancestorThreadId"], "lead", "{frame}");
    wire.send(json!({"id": frame["id"], "result": page(vec![grandchild, child])}));
    adding.await.unwrap().expect("the project is added");
    until("the whole tree is listed", || listed(&engine) == ["child", "grandchild", "lead"]).await;
    assert!(engine.snapshot().threads.iter().all(|t| t.project == project));
    engine.shutdown().await;
    assert_eq!(projects_on_disk(&root), ["child", "grandchild", "lead"].map(|id| (id.to_string(), project.0.clone())));
    let _ = std::fs::remove_dir_all(root);
}

/// A subagent the engine has stays in its project when Codex later tells of
/// it in another project's folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subagent_stays_in_its_project_whatever_folder_codex_later_gives() {
    let root = super::harness::Run::new(&super::harness::scratch(), "routing-stays").root;
    let (here, there) = (root.join("project"), root.join("other"));
    std::fs::create_dir_all(&there).unwrap();
    let project = crate::projects::project_for(&here).unwrap().id;
    let (engine, mut wires, _codex) = over(&root).await;
    engine.connect().await.expect("Codex starts");
    let mut wire = wires.recv().await.expect("a connection");
    super::fake::routed(&engine, &here, &[json!({"id": "lead", "name": "Lead", "updatedAt": 3})]);
    let worker = |cwd: &Path| json!({"id": "worker", "status": {"type": "idle"}, "cwd": cwd.display().to_string(), "parentThreadId": "lead"});
    for (folder, descendants) in [(&here, vec![worker(&here)]), (&there, Vec::new())] {
        let adding = tokio::spawn({
            let (engine, folder) = (engine.clone(), folder.clone());
            async move { engine.add_project(folder).await }
        });
        answer_listings(&mut wire, Vec::new(), descendants).await;
        adding.await.unwrap().expect("the project is added");
    }
    until("the worker is listed", || listed(&engine) == ["lead", "worker"]).await;
    wire.send(json!({"method": "thread/started", "params": {"thread": worker(&there)}}));
    wire.send(json!({"method": "thread/name/updated", "params": {"threadId": "worker", "threadName": "Told after"}}));
    let titled = || engine.snapshot().threads.into_iter().find(|t| t.id.0 == "worker").unwrap();
    until("Codex's later news is taken in", || titled().title.as_deref() == Some("Told after")).await;
    assert_eq!(titled().project, project);
    engine.shutdown().await;
    assert_eq!(projects_on_disk(&root), ["lead", "worker"].map(|id| (id.to_string(), project.0.clone())));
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
