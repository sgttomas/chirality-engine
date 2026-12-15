//! The thin end-to-end path, stages one and two: the typed client starts
//! the first recorded `app_tool` turn through IPC. The engine (`MOD-02`) admits
//! the application tool over loopback. Check the events,
//! snapshot and thread read through the Tauri adapter (`MOD-04`) headless.
//! Each stage prints `thin-path: <stage> ok` once it holds;
//! `.github/scripts/thin-path.mjs` reads them, and hands the data the adapter
//! carried (written to `THIN_PATH_OUTPUT` when set) to the interface's stage.
//!
//! Its own harness (`harness = false`): the engine launches this executable as
//! its Codex, which answers `--version` with the Tested Version and, as `app-server`,
//! plays the transcript's frames back over stdio. No installed Codex, live model or outside connection.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chirality_engine_tauri::chirality_engine::{
    AppTool, AppTools, EngineConfig, Event, Harness, HarnessConfig, HarnessesConfig, InstallState, ItemBody, Numbered, Project, Snapshot,
    ThreadId, ThreadView, ToolApproval, ToolCall, ToolCallStatus, ToolNamespace, ToolOutput, TurnAdmission, TurnState,
};
use chirality_engine_tauri::{EVENT, commands, engine, plugin, shutdown};
use serde::Serialize;
use serde_json::{Value, json};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::{Listener, WebviewWindowBuilder};
use tauri_utils::acl::capability::Capability;
use tauri_utils::acl::manifest::{Manifest, PermissionFile};
use tauri_utils::acl::resolved::Resolved;

mod webview;

#[path = "../../engine/src/testkit/mcp_replay.rs"]
mod mcp_replay;

const NAME: &str = "the_thin_path";
const TRANSCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/fixtures/codex/app_tool.ndjson");
const RESULT: &str = "The estimate of 120 checks out.";
const ANSWER: &str = "Done: The estimate of 120 checks out.";
const PROJECT_VAR: &str = "THIN_PATH_PROJECT";
const ROOT_VAR: &str = "THIN_PATH_ROOT";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("codex-cli 0.174.0");
    } else if args.iter().any(|a| a == "app-server") {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(play_transcript());
    } else if args.iter().any(|a| a == "--list") {
        println!("{NAME}: test");
    } else if args.iter().any(|a| a == "--ignored") || !selected(&args) {
        println!("0 passed; 1 filtered out");
    } else {
        the_thin_path();
        println!("test {NAME} ... ok");
    }
}

/// As libtest filters: run when no filter is given or one is part of the name.
fn selected(args: &[String]) -> bool {
    let mut filters = Vec::new();
    let mut skip_value = false;
    for arg in args {
        if skip_value {
            skip_value = false;
        } else if matches!(arg.as_str(), "--test-threads" | "--skip" | "--format" | "--color" | "-Z") {
            skip_value = true;
        } else if !arg.starts_with('-') {
            filters.push(arg);
        }
    }
    filters.is_empty() || filters.iter().any(|f| NAME.contains(f.as_str()))
}

// ---------- the recorded Codex ----------

fn is_request(frame: &Value) -> bool {
    frame.get("method").is_some() && frame.get("id").is_some_and(|id| !id.is_null())
}

/// Whether the engine's frame is the one the transcript expects next: the
/// same method (or, for an answer, the same id); the engine's request ids are
/// its own.
fn same_kind(expected: &Value, actual: &Value) -> bool {
    match (expected.get("method"), actual.get("method")) {
        (Some(a), Some(b)) => a == b,
        (None, None) => expected.get("id") == actual.get("id"),
        _ => false,
    }
}

/// Plays `app_tool` as Codex sent it: each expected frame is waited for, and
/// each of Codex's frames written with the run's paths and the engine's ids.
async fn play_transcript() {
    let mut plane = mcp_replay::Plane::default();
    let text = std::fs::read_to_string(TRANSCRIPT).expect("the recorded transcript");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let places = [("<codex-home>", var("CODEX_HOME")), ("<project>", var(PROJECT_VAR)), ("<root>", var(ROOT_VAR))];
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut stdout = std::io::stdout().lock();
    let mut received: VecDeque<Value> = VecDeque::new();
    let mut ids: HashMap<String, Value> = HashMap::new();
    let entries: Vec<Value> = text.lines().filter(|l| !l.trim().is_empty()).map(|line| serde_json::from_str(line).expect("a transcript entry")).collect();
    for (index, entry) in entries.iter().enumerate() {
        let frame = entry["frame"].clone();
        match entry["type"].as_str() {
            Some("expect_outbound") => loop {
                if let Some(at) = received.iter().position(|f| same_kind(&frame, f)) {
                    let actual = received.remove(at).unwrap();
                    if frame["method"] == "turn/start" {
                        assert_eq!(actual["params"]["input"], frame["params"]["input"], "wrong prompt reached Codex");
                    }
                    plane.sent(&actual);
                    if is_request(&frame) {
                        ids.insert(frame["id"].to_string(), actual["id"].clone());
                    }
                    break;
                }
                match lines.next() {
                    Some(Ok(line)) => received.push_back(serde_json::from_str(&line).expect("a JSON frame from the engine")),
                    _ => return,
                }
            },
            Some("emit_inbound") => {
                let mut out = frame.to_string();
                for (place, real) in &places {
                    out = out.replace(place, &real.replace('\\', "\\\\").replace('"', "\\\""));
                }
                let mut out: Value = serde_json::from_str(&out).unwrap();
                if out.get("method").is_none()
                    && let Some(id) = out.get("id").and_then(|id| ids.get(&id.to_string()))
                {
                    out["id"] = id.clone();
                }
                plane.before(&out).await.expect("the application answered as recorded");
                writeln!(stdout, "{out}").and_then(|()| stdout.flush()).expect("the engine reads");
                plane.ready(&out).await.expect("discovery");
                if mcp_replay::starts_call(&out) {
                    let upcoming: Vec<Value> = entries[index + 1..].iter().filter(|e| e["type"] == "emit_inbound").map(|e| e["frame"].clone()).collect();
                    plane.after(&out, &upcoming);
                }
            }
            Some("runtime_exit") => return,
            _ => {}
        }
    }
    // The transcript is over: stay until the engine closes the pipe.
    for line in lines {
        if line.is_err() {
            break;
        }
    }
}

// ---------- the path ----------

fn config(codex: PathBuf, root: &Path, calls: Arc<Mutex<Vec<ToolCall>>>, release: Arc<tokio::sync::Notify>) -> EngineConfig {
    EngineConfig {
        harnesses: HarnessesConfig {
            managed_dir: Some(root.join("managed-harnesses")),
            each: [(Harness::Codex, HarnessConfig { path_override: Some(codex), home: Some(root.join("home")), settings: vec!["analytics.enabled=false".into()], ..HarnessConfig::default() })].into(),
            ..HarnessesConfig::default()
        },
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: Some(AppTools {
            namespaces: vec![ToolNamespace {
                name: "estimate".into(),
                description: "The project's estimate.".into(),
                tools: vec![AppTool {
                    name: "check_estimate".into(),
                    description: "Check the total.".into(),
                    input_schema: json!({"type":"object", "properties":{"total":{"type":"number"}}, "required":["total"]}),
                    approval: ToolApproval::PreApproved,
                }],
            }],
            handler: Arc::new(move |call: ToolCall| {
                let calls = calls.clone();
                let release = release.clone();
                async move {
                    let total = call.arguments_json().unwrap()["total"].as_u64().unwrap();
                    calls.lock().unwrap().push(call);
                    if total == 0 {
                        release.notified().await;
                        return ToolOutput::failure("The estimate has no total.");
                    }
                    ToolOutput::text(format!("The estimate of {total} checks out."))
                }
            }),
        }),
        external: Vec::new(),
    }
}

fn agent_text(view: &ThreadView) -> String {
    view.turns.iter().flat_map(|t| &t.items).filter_map(|i| match &i.body {
        ItemBody::AgentMessage { text, .. } => Some(text.as_str()),
        _ => None,
    }).collect()
}

fn stage_ok(stage: &str) {
    println!("thin-path: {stage} ok");
    let _ = std::io::stdout().flush();
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Replay {
    before: Snapshot,
    frames: Vec<Value>,
    after: Snapshot,
    after_events: usize,
    view: ThreadView,
}

fn the_thin_path() {
    // A frame the recording lacks leaves a call unanswered: fail, not hang.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(90));
        eprintln!("thin-path: timed out");
        std::process::exit(1);
    });
    let root = std::env::temp_dir().join(format!("chirality-thin-path-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["home", "state", "project"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let root = root.canonicalize().unwrap();
    let project_dir = root.join("project");
    // The recorded Codex (this executable) reads them.
    unsafe {
        std::env::set_var(PROJECT_VAR, &project_dir);
        std::env::set_var(ROOT_VAR, &root);
    }
    let codex = std::env::current_exe().unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(tokio::sync::Notify::new());
    let entries = Arc::new(AtomicUsize::new(0));
    let permissions: PermissionFile = toml::from_str(include_str!("../permissions/engine.toml")).unwrap();
    let acl = BTreeMap::from([(tauri_utils::acl::APP_ACL_KEY.to_owned(), Manifest::new(vec![permissions], None))]);
    let main: Capability = toml::from_str("identifier = \"main\"\nwindows = [\"main\"]\npermissions = [\"allow-engine\"]").unwrap();
    let resolved = Resolved::resolve(&acl, BTreeMap::from([("main".into(), main)]), tauri_utils::platform::Target::current()).unwrap();
    assert!(resolved.has_app_acl);
    let mut context = mock_context(noop_assets());
    *context.runtime_authority_mut() = tauri::runtime_authority!(acl, resolved);
    let app = mock_builder().plugin(plugin({
        let root = root.clone();
        let calls = calls.clone();
        let release = release.clone();
        move |_| Ok(config(codex, &root, calls, release))
    }))
    .invoke_handler({
        let entries = entries.clone();
        let handle = commands(|_| false);
        move |invoke| {
            if invoke.message.command() == "engine:try_start_turn" {
                entries.fetch_add(1, Ordering::SeqCst);
            }
            handle(invoke)
        }
    })
    .build(context)
    .unwrap();
    let forwarded = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen = forwarded.clone();
    app.listen_any(EVENT, move |e| seen.lock().unwrap().push(serde_json::from_str(e.payload()).unwrap()));
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();

    // MOD-02: the engine starts, a thread starts, and its turn runs to completion.
    let engine = tauri::async_runtime::block_on(engine(app.handle())).expect("mod02-engine: the engine starts");
    let mut events = engine.subscribe();
    // Installation checks can advance the sequence while the webview starts.
    let before = tauri::async_runtime::block_on(async {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let snapshot = engine.snapshot();
                if snapshot.harnesses.iter().all(|h| h.install != InstallState::Checking) {
                    return snapshot;
                }
                events.recv().await.expect("mod02-engine: startup event stream");
            }
        })
        .await
        .expect("mod02-engine: initial installation checks finish")
    });
    let mut client = webview::Client::new(&project_dir, "turn");
    let ipc_before: Snapshot = client.invoke(&webview, "engine:snapshot").unwrap();
    let project: Project = client.invoke(&webview, "engine:add_project").unwrap();
    let thread: ThreadId = client.invoke(&webview, "engine:start_thread").unwrap();
    let mut numbered: Vec<Numbered> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    let ended = tauri::async_runtime::block_on(async {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(left, events.recv()).await {
                Ok(Ok(n)) => {
                    let end = match &n.event {
                        Event::TurnEnded { thread: t, state, .. } if t == &thread => Some(state.clone()),
                        _ => None,
                    };
                    numbered.push(n);
                    if let Some(state) = end {
                        return Some(state);
                    }
                }
                Ok(Err(e)) => panic!("mod02-engine: the event stream failed: {e}"),
                Err(_) => return None,
            }
        }
    });
    assert_eq!(ended, Some(TurnState::Completed), "mod02-engine: the turn did not complete");
    let replies: Vec<&str> = numbered.iter().filter_map(|n| match &n.event {
        Event::Item { thread: t, item, .. } if t == &thread && item.done => match &item.body {
            ItemBody::AgentMessage { text, .. } => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    }).collect();
    assert_eq!(replies, [ANSWER], "mod02-engine: the agent's reply");
    let first = before.seq + 1;
    let gap_free = |numbered: &[Numbered]| numbered.iter().filter(|n| n.seq >= first).enumerate().all(|(i, n)| n.seq == first + i as u64);
    assert!(gap_free(&numbered), "mod02-engine: events numbered without gaps after the snapshot");
    stage_ok("mod02-engine");

    // MOD-04: the thread read, the same events and the snapshot, carried through IPC.
    assert_eq!(ipc_before.seq, before.seq, "mod04-tauri: the first snapshot");
    assert!(ipc_before.harnesses.iter().all(|h| h.install != InstallState::Checking), "mod04-tauri: settled installation checks");
    assert_eq!(serde_json::to_value(&ipc_before).unwrap(), serde_json::to_value(&before).unwrap(), "mod04-tauri: the complete first snapshot");
    let read: ThreadView = client.invoke(&webview, "engine:read_thread").expect("mod04-tauri: engine:read_thread");
    assert_eq!(agent_text(&read), ANSWER, "mod04-tauri: the thread read");
    let [turn] = &read.turns[..] else { panic!("one recorded turn") };
    {
        let calls = calls.lock().unwrap();
        let [call] = &calls[..] else { panic!("one call admitted through the tool plane, got {}", calls.len()) };
        assert_eq!((&call.project, &call.thread, &call.turn), (&project.id, &thread, &turn.id));
        assert_eq!((call.namespace.as_deref(), call.tool.as_str()), (Some("estimate"), "check_estimate"));
        assert_eq!(call.arguments_json().unwrap(), json!({"total":120}));
        assert!(call.item.0.starts_with("mcp-"));
    }
    assert!(turn.items.iter().any(|i| i.done && matches!(&i.body,
        ItemBody::ToolCall { server: Some(ns), tool, status: ToolCallStatus::Completed, result: Some(result), .. }
            if ns == "estimate" && tool == "check_estimate" && result == RESULT)));
    println!("thin-path: EngineClient start_thread via Tauri IPC, estimate.check_estimate admitted");
    assert_eq!(read.turns.last().map(|t| t.state.clone()), Some(TurnState::Completed), "mod04-tauri: the turn read");
    // Settle: what the read and the turn's end set off is numbered, forwarded and marked too.
    std::thread::sleep(Duration::from_millis(2500));
    while let Ok(n) = events.try_recv() {
        numbered.push(n);
    }
    numbered.retain(|n| n.seq >= first);
    assert!(gap_free(&numbered), "mod04-tauri: the engine's events after the read are numbered without gaps");
    let after = engine.snapshot();
    assert_eq!(after.seq, numbered.last().unwrap().seq, "mod04-tauri: the snapshot holds the last event");
    let ipc_after: Snapshot = client.invoke(&webview, "engine:snapshot").expect("mod04-tauri: engine:snapshot");
    assert_eq!(serde_json::to_value(&ipc_after).unwrap(), serde_json::to_value(&after).unwrap(), "mod04-tauri: the snapshot as the engine has it");
    let sent = forwarded.lock().unwrap().clone();
    let carried: Vec<Value> = sent.iter().filter(|v| v.get("event").is_some() && v["seq"].as_u64().is_some_and(|s| s >= first && s <= after.seq)).cloned().collect();
    let expected: Vec<Value> = numbered.iter().map(|n| serde_json::to_value(n).unwrap()).collect();
    assert_eq!(carried, expected, "mod04-tauri: every event forwarded, in order, as the engine numbered it");
    let marked = sent.iter().rev().find_map(|v| v.get("last").and_then(Value::as_u64));
    assert!(marked.is_some_and(|m| m >= after.seq), "mod04-tauri: a mark follows the events");

    // Keep the first turn's complete UI replay. Drive the next recorded
    // turn separately, once through each side of the application's ACL.
    let blocked = WebviewWindowBuilder::new(&app, "ungranted", Default::default()).build().unwrap();
    let denied = client.invoke::<TurnAdmission>(&blocked, "engine:try_start_turn").unwrap_err();
    assert!(denied.to_string().contains("not allowed"), "{denied}");
    assert_eq!(entries.load(Ordering::SeqCst), 0);
    let missing = client
        .invoke_after::<TurnAdmission>(&webview, "engine:try_start_turn", |args| {
            assert!(args.remove("settings").is_some());
        })
        .unwrap_err();
    assert!(missing.to_string().contains("settings"), "{missing}");
    assert_eq!(entries.load(Ordering::SeqCst), 1);
    assert_eq!(engine.snapshot().seq, after.seq);
    assert_eq!(calls.lock().unwrap().len(), 1);
    let admitted: TurnAdmission = client.invoke(&webview, "engine:try_start_turn").unwrap();
    let TurnAdmission::Accepted { turn: second } = admitted else { panic!("missing admission") };
    assert_ne!(second, turn.id);
    let declined: TurnAdmission = client.invoke(&webview, "engine:try_start_turn").unwrap();
    assert_eq!(declined, TurnAdmission::NotIdle);
    assert_eq!(entries.load(Ordering::SeqCst), 3);
    assert!(engine.snapshot().queued.is_none());
    release.notify_one();
    let inputs = tauri::async_runtime::block_on(async {
        tokio::time::timeout(Duration::from_secs(20), async {
            let mut messages = vec![];
            let mut starts = Vec::new();
            loop {
                match events.recv().await.unwrap().event {
                    Event::Queued { .. } | Event::Dequeued { .. } => panic!("unexpected queued input"),
                    Event::TurnStarted { thread, turn } => starts.push((thread, turn)),
                    Event::TurnEnded { thread: target, turn, state } => {
                        assert_eq!((&target, &turn, state), (&thread, &second, TurnState::Completed));
                        break;
                    }
                    Event::Item { item, .. } if item.done => {
                        if let ItemBody::UserMessage { text, .. } = item.body {
                            messages.push(text);
                        }
                    }
                    _ => {}
                }
            }
            assert_eq!(starts, [(thread.clone(), second.clone())]);
            messages
        }).await.unwrap()
    });
    assert_eq!(inputs, ["STUB[none] check the estimate"]);
    let two: ThreadView = client.invoke(&webview, "engine:read_thread").unwrap();
    client.finish();
    assert_eq!(two.turns.len(), 2);
    assert_eq!(two.turns[1].id, second);
    let invoked = calls.lock().unwrap().clone();
    assert_eq!(invoked.len(), 2);
    assert_eq!((&invoked[1].project, &invoked[1].thread, &invoked[1].turn), (&project.id, &thread, &second));
    assert!(two.turns[1].items.iter().any(|item| matches!(&item.body,
        ItemBody::ToolCall { result: Some(detail), status: ToolCallStatus::Failed, .. } if detail == "The estimate has no total.")));
    println!("thin-path: conditional command denied before entry, admitted once, refused while busy, application failure preserved");
    stage_ok("mod04-tauri");

    // The data the adapter carried, as the interface's replay reads it.
    if let Some(out) = std::env::var_os("THIN_PATH_OUTPUT") {
        let data = Replay {
            before: ipc_before,
            frames: sent.into_iter().filter(|v| v["seq"].as_u64().or_else(|| v["last"].as_u64()).is_some_and(|seq| seq >= first && seq <= after.seq)).collect(),
            after: ipc_after,
            after_events: carried.iter().filter(|v| v["seq"].as_u64() <= Some(read.seq)).count(),
            view: read,
        };
        std::fs::write(&out, serde_json::to_string_pretty(&data).unwrap()).expect("the engine data is written");
    }

    tauri::async_runtime::block_on(shutdown(app.handle()));
    let _ = std::fs::remove_dir_all(&root);
}
