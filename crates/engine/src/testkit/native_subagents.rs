//! A Claude Code or Antigravity native subagent's call of the engine's own
//! tools (`IF-06`, `VER-004`), recorded from the real runtime at its Tested
//! Version: the loopback model, as the main agent, starts one of the harness's
//! own subagents (Claude Code's `Agent`, Antigravity's `invoke_subagent`),
//! and the subagent calls `chirality.threads`, then `chirality.read` of the
//! thread its session belongs to. Nothing in either call names the subagent
//! to the engine as a thread: Claude Code 2.1.337 sends `_meta`
//! `claudecode/toolUseId` (the subagent's own tool use) and Antigravity 1.5.22
//! the subagent's `conversation_id` beside its parent's and root's. The engine
//! answers both as the parent thread's, while the parent's turn runs.
//!
//! The replays play each recording through the engine, the recording's calls
//! made of the session's endpoint as the harness made them, and check each
//! call's answer and the turn running when it was answered. The engine's
//! tools never read a call's turn, so the subagent then calls an application
//! tool on the same endpoint whose handler is told the thread and turn its
//! lease gave the call: the witness that the subagent's calls are admitted
//! under the parent's turn.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::conformance::supply::{Native, Recording};
use super::heard::{Call, Heard, Watched};
use crate::harness::recorded_tests::{RECORDING, places};
use crate::*;

const SCENARIO: &str = "subagent_tool";

/// What a run of the scenario saw.
struct Seen {
    thread: ThreadId,
    turn: TurnId,
    state: TurnState,
    /// Every engine event, in order.
    events: Vec<Event>,
}

/// The thread and turn of each call of `witness.check`, as its handler was told them.
type Witnessed = Arc<Mutex<Vec<(ThreadId, TurnId)>>>;

/// The application's `witness.check`, pre-approved where the harness offers
/// it, whose handler keeps each call's thread and turn.
fn witness() -> (AppTools, Witnessed) {
    let kept: Witnessed = Arc::default();
    let tool = AppTool { name: "check".into(), description: "Check.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::PreApproved };
    let seen = kept.clone();
    let handler = move |call: ToolCall| {
        seen.lock().unwrap().push((call.thread, call.turn));
        async { ToolOutput::text("checked") }
    };
    (AppTools { namespaces: vec![ToolNamespace { name: "witness".into(), description: "A witness.".into(), tools: vec![tool] }], handler: Arc::new(handler) }, kept)
}

/// The scenario on `engine`: a new thread of `harness` asked `ask`, every
/// request the harness makes of the person allowed, to the end of its turn.
async fn scenario(engine: &Engine, root: &Path, harness: Harness, ask: &str, heard: &Arc<Heard>) -> Seen {
    let project = engine.add_project(root.join("project")).await.unwrap();
    let mut events = engine.subscribe();
    heard.follow(engine.subscribe());
    let message = Message { text: ask.into(), attachments: vec![], threads: vec![], workflow: None };
    let thread = engine.start_thread(&project.id, harness, message, unset()).await.unwrap();
    // The loopback model reads the parent thread's id here (Antigravity's requests do not name the session).
    std::fs::write(root.join("parent-thread"), &thread.0).unwrap();
    let (mut seen, mut turn) = (Vec::new(), None);
    let state = loop {
        let event = tokio::time::timeout(Duration::from_secs(60), events.recv()).await.expect("an event in time").unwrap().event;
        seen.push(event.clone());
        match event {
            Event::TurnStarted { thread: started, turn: id } if started == thread => turn = Some(id),
            Event::Pending { request } => {
                assert_eq!(request.thread, thread, "the subagent's call asks the person on its parent's thread");
                let Request::Choice { options, .. } = &request.request else { panic!("{request:?}") };
                let allow = options.iter().find(|o| o.id == "allow").expect("an allow");
                engine.answer(&request.id, Answer::Choice { id: allow.id.clone() }).await.unwrap();
            }
            Event::TurnEnded { thread: ended, state, .. } if ended == thread => break state,
            _ => {}
        }
    };
    Seen { thread, turn: turn.expect("the turn started"), state, events: seen }
}

/// The one call of the engine's `tool` heard, the subagent's.
fn one(heard: &Heard, tool: &str) -> Call {
    let calls = heard.tool_calls(tool);
    assert_eq!(calls.len(), 1, "one call of {tool}: {calls:?}");
    calls.into_iter().next().unwrap()
}

fn answered(call: &Call) -> (bool, String) {
    let result = &call.answer["result"];
    (result["isError"] == true, result["content"][0]["text"].as_str().unwrap_or_default().to_owned())
}

/// The subagent's calls were answered as its parent thread's, in the parent's running turn.
fn check(seen: &Seen, heard: &Heard, witnessed: &Mutex<Vec<(ThreadId, TurnId)>>) {
    assert_eq!(seen.state, TurnState::Completed);
    let parent = Some((seen.thread.clone(), seen.turn.clone()));
    assert_eq!(witnessed.lock().unwrap().clone(), vec![(seen.thread.clone(), seen.turn.clone())], "the subagent's application call, under its parent's lease");
    let read = one(heard, "read");
    assert_eq!(read.body["params"]["arguments"]["thread"], seen.thread.0.as_str(), "the subagent reads the thread its session belongs to");
    assert_eq!(answered(&read), (true, "That is this thread.".into()), "the engine took the subagent's read as its parent thread's: {read:?}");
    assert_eq!(read.running, parent, "answered while the parent's turn ran");
    let threads = one(heard, "threads");
    let (failed, text) = answered(&threads);
    let listed: Value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("{threads:?}"));
    assert!(!failed && listed["threads"] == json!([]), "the parent's view: no thread but itself, which it does not list: {threads:?}");
    assert_eq!(threads.running, parent, "answered while the parent's turn ran");
}

/// The `_meta` each harness's subagent sent, as its Tested Version sends it.
fn check_meta(harness: Harness, seen: &Seen, heard: &Heard) {
    for call in [one(heard, "threads"), one(heard, "read")] {
        let meta = &call.body["params"]["_meta"];
        assert!(meta.get("threadId").is_none(), "no thread is named: {meta}");
        match harness {
            Harness::ClaudeCode => assert!(meta["claudecode/toolUseId"].as_str().is_some_and(|id| id.starts_with("toolu_subagent_")), "{meta}"),
            _ => {
                let session = seen.thread.0.strip_prefix("antigravity:").unwrap();
                assert_eq!((&meta["antigravity.google/root_conversation_id"], &meta["antigravity.google/parent_conversation_id"]), (&json!(session), &json!(session)), "{meta}");
                assert!(meta["antigravity.google/conversation_id"].as_str().is_some_and(|c| c != session), "the subagent's own conversation: {meta}");
            }
        }
    }
}

/// An engine whose `harness` is `binary` (live) or none (a replay), each other harness absent.
fn engine(root: &Path, harness: Harness, binary: Option<PathBuf>, tools: AppTools) -> Engine {
    let own = |h: Harness| {
        let path_override = if h == harness { binary.clone() } else { Some(root.join(format!("absent-{}", h.name().replace(' ', "-")))) };
        (h, HarnessConfig { path_override, home: (h == Harness::Codex).then(|| root.join("home")), ..HarnessConfig::default() })
    };
    let harnesses = HarnessesConfig { managed_dir: Some(root.join("managed")), allow_managed_installs: false, check_updates: false, each: Harness::ALL.map(own).into() };
    Engine::new(EngineConfig { harnesses, state_dir: root.join("state"), workflow_roots: vec![], tools: Some(tools), external: Vec::new() }).unwrap()
}

fn ask(harness: Harness) -> &'static str {
    match harness {
        Harness::ClaudeCode => super::claude_subagent::ASK,
        _ => super::gemini_subagent::ASK,
    }
}

fn key(harness: Harness) -> &'static str {
    if harness == Harness::ClaudeCode { "claude" } else { "antigravity" }
}

/// Live, in the isolated run: the scenario on the installed `harness`, its
/// frames kept as the recording and what it was heard to send as evidence.
async fn record(root: &Path, harness: Harness, binary: PathBuf) {
    let (protocol, version) = match harness {
        Harness::ClaudeCode => ("claude-code.stream-json", "2.1.337"),
        _ => ("antigravity.acp", "1.5.22"),
    };
    let probed = chirality_engine_anchor::probe(&binary, None, &[std::ffi::OsStr::new("--version")]).await.unwrap().version;
    assert!(probed.contains(version), "{harness:?} {probed} is not its Tested Version {version}");
    let (tools, witnessed) = witness();
    let engine = engine(root, harness, Some(binary), tools);
    let watched = Arc::new(Watched { native: Native::live(places(root)), heard: Arc::default() });
    let _ = engine.inner().harnesses.suppliers.set(watched.clone());
    let seen = scenario(&engine, root, harness, ask(harness), &watched.heard).await;
    engine.shutdown().await;
    let evidence = root.join("evidence");
    std::fs::create_dir_all(&evidence).unwrap();
    let calls: Vec<Value> = watched.heard.calls().iter().map(Call::to_json).collect();
    std::fs::write(evidence.join("mcp.json"), serde_json::to_string_pretty(&calls).unwrap()).unwrap();
    std::fs::write(evidence.join("events.json"), serde_json::to_string_pretty(&seen.events).unwrap()).unwrap();
    check(&seen, &watched.heard, &witnessed);
    check_meta(harness, &seen, &watched.heard);
    std::fs::write(root.join(RECORDING), watched.native.recording(protocol, version, SCENARIO, vec![]).text()).unwrap();
}

/// What the interface's replay data takes from a replay: the snapshot before,
/// every event, the thread as read once its turn ended, and the snapshot after.
struct Taped {
    before: Snapshot,
    events: Vec<Event>,
    view: ThreadView,
    after: Snapshot,
}

/// The recording of `harness` played through the engine, each recorded MCP call heard on its way.
async fn replayed(harness: Harness) -> (Seen, Arc<Heard>, Witnessed) {
    let (seen, heard, witnessed, _) = replayed_taped(harness).await;
    (seen, heard, witnessed)
}

/// The interface's replay data from Antigravity's recorded subagent, as `interface_data` writes it.
pub(super) async fn interface_data() -> String {
    let (seen, _, _, taped) = replayed_taped(Harness::Antigravity).await;
    assert_eq!(seen.state, TurnState::Completed);
    let data = json!({
        "before": taped.before, "events": taped.events, "after": taped.after,
        "reads": [{ "afterEvents": taped.events.len(), "view": taped.view }], "workflows": [], "instructions": {},
    });
    super::conformance::interface::stable_data(&data.to_string())
}

async fn replayed_taped(harness: Harness) -> (Seen, Arc<Heard>, Witnessed, Taped) {
    let scratch = crate::harness::recorded_tests::Scratch::new();
    let root = scratch.0.clone();
    let recording = Recording::read(&super::transcript::fixture_of(key(harness), SCENARIO));
    let (tools, witnessed) = witness();
    let engine = engine(&root, harness, None, tools);
    let native = Native::replay(places(&root), &recording);
    let watched = Arc::new(Watched { native: native.clone(), heard: Arc::default() });
    let _ = engine.inner().harnesses.suppliers.set(watched.clone());
    engine.checked().await;
    let version = recording.version().expect("the recording names its version");
    let ready = InstallState::Ready { version, path: format!("/work/{}", key(harness)).into(), update_available: None, rollback_version: None };
    engine.inner().installs.publish(harness, ready);
    let before = engine.snapshot();
    let mut taping = engine.subscribe();
    let seen = tokio::time::timeout(Duration::from_secs(60), scenario(&engine, &root, harness, ask(harness), &watched.heard)).await.expect("the replay finished in time");
    let view = engine.read_thread(&seen.thread).await.unwrap();
    let mut events = Vec::new();
    while let Ok(numbered) = taping.try_recv() {
        events.push(numbered.event);
    }
    let after = engine.snapshot();
    let taped: Value = serde_json::from_str(&serde_json::to_string(&(before, events, view, after)).unwrap().replace(&root.display().to_string(), "/work/run")).unwrap();
    let (before, events, view, after) = serde_json::from_value(taped).unwrap();
    engine.shutdown().await;
    native.finish();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(native.failure(), None, "every recorded frame was sent, and none differed");
    (seen, watched.heard.clone(), witnessed, Taped { before, events, view, after })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_claude_code_subagents_call_of_the_engines_tools_is_its_parent_threads_in_its_turn() {
    let (seen, heard, witnessed) = replayed(Harness::ClaudeCode).await;
    check(&seen, &heard, &witnessed);
    check_meta(Harness::ClaudeCode, &seen, &heard);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_antigravity_subagents_call_of_the_engines_tools_is_its_parent_threads_in_its_turn() {
    let (seen, heard, witnessed) = replayed(Harness::Antigravity).await;
    check(&seen, &heard, &witnessed);
    check_meta(Harness::Antigravity, &seen, &heard);
    // Antigravity reports its subagent's calls on the parent's session: the engine shows them in the parent's turn.
    let shown = seen.events.iter().any(|e| matches!(e, Event::Item { thread, turn, item } if thread == &seen.thread && turn == &seen.turn
        && matches!(&item.body, ItemBody::ThreadTool { tool: ThreadTool::Read, thread: Some(read), status: ToolCallStatus::Failed, .. } if read == &seen.thread)));
    assert!(shown, "the subagent's read, in the parent's turn");
}

/// The items the run showed, by id, each as it last was, in the order first shown.
fn items(seen: &Seen) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for event in &seen.events {
        let Event::Item { item, .. } = event else { continue };
        match items.iter_mut().find(|i| i.id == item.id) {
            Some(shown) => *shown = item.clone(),
            None => items.push(item.clone()),
        }
    }
    items
}

/// Every event names the parent thread and its turn, and no other thread is told of.
fn parent_only(seen: &Seen) {
    for event in &seen.events {
        match event {
            Event::Item { thread, turn, .. } | Event::ItemDelta { thread, turn, .. } => assert_eq!((thread, turn), (&seen.thread, &seen.turn), "{event:?}"),
            Event::Thread { thread } => assert_eq!(thread.id, seen.thread, "no thread but the parent: {event:?}"),
            Event::ThreadRemoved { .. } => panic!("{event:?}"),
            _ => {}
        }
    }
    let subagent = items(seen).into_iter().find(|i| matches!(i.body, ItemBody::Subagent { .. } | ItemBody::SubagentTool { .. }));
    assert_eq!(subagent, None, "no subagent item its supplier's frames do not carry");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_antigravity_subagent_is_the_one_tool_call_its_supplier_reports() {
    let (seen, _, _) = replayed(Harness::Antigravity).await;
    parent_only(&seen);
    let calls: Vec<Item> = items(&seen).into_iter().filter(|i| matches!(&i.body, ItemBody::ToolCall { tool, .. } if tool.contains("invoke_subagent"))).collect();
    assert_eq!(calls.len(), 1, "one item for the subagent: {calls:?}");
    let ItemBody::ToolCall { server, arguments, status, result, .. } = &calls[0].body else { unreachable!() };
    assert_eq!((server, status, result), (&None, &ToolCallStatus::Completed, &None), "Antigravity's own status, and no result it did not send");
    assert!(arguments.contains(super::gemini_subagent::TASK) && calls[0].done, "{calls:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_claude_code_subagents_own_frames_are_not_shown_as_the_parents() {
    let (seen, _, _) = replayed(Harness::ClaudeCode).await;
    parent_only(&seen);
    let shown = items(&seen);
    let tools: Vec<&Item> = shown.iter().filter(|i| matches!(i.body, ItemBody::ToolCall { .. } | ItemBody::ThreadTool { .. } | ItemBody::Command { .. } | ItemBody::FileChange { .. })).collect();
    assert!(matches!(tools[..], [Item { body: ItemBody::ToolCall { tool, .. }, .. }] if tool == "Agent"), "the main agent's one Agent call, none of the subagent's: {shown:?}");
    let said = shown.iter().find(|i| matches!(&i.body, ItemBody::AgentMessage { text, .. } if text.starts_with("threads ")));
    assert_eq!(said, None, "a message with parent_tool_use_id is the subagent's, not the parent's");
}

/// Records `fixtures/claude/subagent_tool.ndjson` from the installed Claude
/// Code (`CHIRALITY_TEST_CLAUDE`), against the loopback model; the MCP
/// requests heard and the engine's events go to `CHIRALITY_SUBAGENT_EVIDENCE`.
#[tokio::test]
#[ignore = "runs the installed Claude Code to record its frames"]
async fn record_claude_code_subagent_frames() {
    let binary = PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").expect("CHIRALITY_TEST_CLAUDE names the installed claude"));
    let root = super::harness::Run::new(&super::harness::scratch(), "claude-subagent").root;
    std::fs::create_dir_all(root.join("profile")).unwrap();
    let url = super::claude_model::start().await;
    super::claude_scratch::run(&binary, &root, &url, "testkit::native_subagents::isolated_claude_code_subagent_recording", true).await;
    keep_evidence(&root, "claude");
    super::frames::keep(&root, "claude", SCENARIO, &binary);
    std::fs::remove_dir_all(root).unwrap();
}

/// Records `fixtures/antigravity/subagent_tool.ndjson` from the installed
/// Antigravity (`CHIRALITY_TEST_AGY`), against the loopback model.
#[tokio::test]
#[ignore = "runs the installed Antigravity to record its frames"]
async fn record_antigravity_subagent_frames() {
    assert!(std::env::var_os("CHIRALITY_TEST_AGY").is_some(), "CHIRALITY_TEST_AGY names the installed agy");
    super::antigravity::run_isolated_then("testkit::native_subagents::isolated_antigravity_subagent_recording", SCENARIO, |root| keep_evidence(root, "antigravity")).await;
}

fn keep_evidence(root: &Path, supplier: &str) {
    let Some(out) = std::env::var_os("CHIRALITY_SUBAGENT_EVIDENCE").map(|o| PathBuf::from(o).join(supplier)) else { return };
    std::fs::create_dir_all(&out).unwrap();
    for entry in std::fs::read_dir(root.join("evidence")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), out.join(entry.file_name())).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_claude_code_subagent_frames"]
async fn isolated_claude_code_subagent_recording() {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(PathBuf::from) else { return };
    record(&root, Harness::ClaudeCode, PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_antigravity_subagent_frames"]
async fn isolated_antigravity_subagent_recording() {
    let Some(root) = std::env::var_os("CHIRALITY_AGY_TEST_ROOT").map(PathBuf::from) else { return };
    record(&root, Harness::Antigravity, PathBuf::from(std::env::var_os("CHIRALITY_TEST_AGY").unwrap())).await;
}
