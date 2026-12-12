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

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chirality_engine_tauri::chirality_engine::{
    AppTool, AppTools, EngineConfig, Event, Harness, HarnessConfig, HarnessesConfig, ItemBody, Numbered, Project, Snapshot, ThreadId, ThreadView,
    ToolApproval, ToolCall, ToolCallStatus, ToolNamespace, ToolOutput, TurnState,
};
use chirality_engine_tauri::{EVENT, commands, engine, plugin, shutdown};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets};
use tauri::webview::InvokeRequest;
use tauri::{Listener, WebviewWindow, WebviewWindowBuilder};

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

fn call(webview: &WebviewWindow<MockRuntime>, cmd: &str, args: Value) -> Result<Value, Value> {
    let request = InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: "tauri://localhost".parse().unwrap(),
        body: InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(webview, request).map(|body| body.deserialize::<Value>().unwrap())
}

/// Send the typed client's actual request to the headless Tauri window.
fn start(webview: &WebviewWindow<MockRuntime>, project: &Project) -> ThreadId {
    let mut client = Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/client.mts"))
        .arg(&project.id.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("Node 24 runs the interface client");
    let mut line = String::new();
    BufReader::new(client.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let request: Value = serde_json::from_str(&line).expect("the client's invocation");
    assert_eq!(request["command"], "engine:start_thread");
    let answer = call(webview, request["command"].as_str().unwrap(), request["args"].clone()).expect("IPC start");
    writeln!(client.stdin.take().unwrap(), "{answer}").unwrap();
    assert!(client.wait().unwrap().success(), "the client received the thread");
    serde_json::from_value(answer).unwrap()
}

fn config(codex: PathBuf, root: &Path, calls: Arc<Mutex<Vec<ToolCall>>>) -> EngineConfig {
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
                async move {
                    let total = call.arguments_json().unwrap()["total"].as_u64().unwrap();
                    calls.lock().unwrap().push(call);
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
    let app = mock_builder().plugin(plugin({
        let root = root.clone();
        let calls = calls.clone();
        move |_| Ok(config(codex, &root, calls))
    }))
    .invoke_handler(commands(|_| false))
    .build(mock_context(noop_assets()))
    .unwrap();
    let forwarded = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen = forwarded.clone();
    app.listen_any(EVENT, move |e| seen.lock().unwrap().push(serde_json::from_str(e.payload()).unwrap()));
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();

    // MOD-02: the engine starts, a thread starts, and its turn runs to completion.
    let engine = tauri::async_runtime::block_on(engine(app.handle())).expect("mod02-engine: the engine starts");
    let mut events = engine.subscribe();
    let before = engine.snapshot();
    let ipc_before = call(&webview, "engine:snapshot", json!({}));
    let project: Project = serde_json::from_value(call(&webview, "engine:add_project", json!({ "path": project_dir })).unwrap()).unwrap();
    let thread = start(&webview, &project);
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
    let ipc_before: Snapshot = serde_json::from_value(ipc_before.expect("mod04-tauri: engine:snapshot")).expect("mod04-tauri: a snapshot");
    assert_eq!(ipc_before.seq, before.seq, "mod04-tauri: the first snapshot");
    let ipc_view: Value = call(&webview, "engine:read_thread", json!({ "thread": thread })).expect("mod04-tauri: engine:read_thread");
    let read: ThreadView = serde_json::from_value(ipc_view.clone()).expect("mod04-tauri: a thread view");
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
    let ipc_after: Value = call(&webview, "engine:snapshot", json!({})).expect("mod04-tauri: engine:snapshot");
    assert_eq!(ipc_after, serde_json::to_value(&after).unwrap(), "mod04-tauri: the snapshot as the engine has it");
    let sent = forwarded.lock().unwrap().clone();
    let carried: Vec<Value> = sent.iter().filter(|v| v.get("event").is_some() && v["seq"].as_u64().is_some_and(|s| s >= first && s <= after.seq)).cloned().collect();
    let expected: Vec<Value> = numbered.iter().map(|n| serde_json::to_value(n).unwrap()).collect();
    assert_eq!(carried, expected, "mod04-tauri: every event forwarded, in order, as the engine numbered it");
    let marked = sent.iter().rev().find_map(|v| v.get("last").and_then(Value::as_u64));
    assert!(marked.is_some_and(|m| m >= after.seq), "mod04-tauri: a mark follows the events");
    stage_ok("mod04-tauri");

    // The data the adapter carried, as the interface's replay reads it.
    if let Some(out) = std::env::var_os("THIN_PATH_OUTPUT") {
        let reads_at = carried.iter().filter(|v| v["seq"].as_u64() <= Some(read.seq)).count();
        let data = json!({
            "before": serde_json::to_value(&ipc_before).unwrap(),
            "frames": sent.iter().filter(|v| v["seq"].as_u64().or_else(|| v["last"].as_u64()).is_some_and(|seq| seq >= first && seq <= after.seq)).collect::<Vec<_>>(),
            "after": ipc_after,
            "reads": [{ "afterEvents": reads_at, "view": ipc_view }],
            "workflows": [],
            "instructions": {},
        });
        std::fs::write(&out, serde_json::to_string_pretty(&data).unwrap()).expect("the engine data is written");
    }

    tauri::async_runtime::block_on(shutdown(app.handle()));
    let _ = std::fs::remove_dir_all(&root);
}
