//! §5 scenario 2 on Claude Code's and Antigravity's recorded frames: the
//! application's tools discovered on the session's endpoint, called in a
//! running turn with the thread's project (pre-approved, or once the person
//! allows it), and refused once Stop has ended the turn. The adapters and the
//! endpoint run as they do; the recording stands where the process would and
//! plays its part on the tool plane too (`testkit::native_plane`). The ignored
//! tests are the isolated halves of the runs that record these frames from the
//! installed runtimes.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::*;
use super::recorded_tests::{RECORDING, places, project, taped_launch};
use chirality_engine_adapters::harness::Open;
use chirality_engine_adapters::harness::adapter::NativeSession;
use chirality_engine_adapters::harness::output::Live;
use chirality_engine_adapters::mcp::{Attribution, Bridge, Endpoint};
use crate::api::*;
use crate::harness::install::Installs;
use crate::testkit::frames::{play, stand_in};
use crate::testkit::transcript::{self, Entry};

const SCENARIO: &str = "app_tool";

/// A turn the person starts: the message, and whether its tool call asks them first.
struct Step {
    text: &'static str,
    asks: bool,
    tool: &'static str,
}

/// Claude Code: `read_total` is pre-approved (`--allowedTools`), `read_label` asks.
const CLAUDE_STEPS: [Step; 2] = [Step { text: "APPTOOL_STANDARD APPROVED", asks: false, tool: "read_total" }, Step { text: "APPTOOL_STANDARD", asks: true, tool: "read_label" }];
/// Antigravity 1.5.22 offers no per-tool pre-approval: its call asks.
const AGY_STEPS: [Step; 1] = [Step { text: "Measure application west", asks: true, tool: "measure" }];
const CLAUDE_HOLD: &str = "HOLD for Stop";
const AGY_HOLD: &str = "Pause for Stop";

/// The application's tools for `harness`, as its stub model calls them; each answer is fixed, so the recording replays.
fn tools(harness: Harness, seen: mpsc::UnboundedSender<ToolCall>) -> AppTools {
    let tool = |name: &str, field: &str, approval| AppTool {
        name: name.into(),
        description: "Read a test value.".into(),
        input_schema: json!({"type":"object","properties":{field:{"type":"string"}},"required":[field],"additionalProperties":false}),
        approval,
    };
    let namespace = match harness {
        Harness::ClaudeCode => ToolNamespace { name: "estimate".into(), description: "Estimate tools".into(), tools: vec![tool("read_label", "label", ToolApproval::Ask), tool("read_total", "label", ToolApproval::PreApproved)] },
        _ => ToolNamespace { name: "domain".into(), description: "Project measurements.".into(), tools: vec![tool("measure", "location", ToolApproval::Ask)] },
    };
    let handler = move |call: ToolCall| {
        let answer = match call.tool.as_str() {
            "measure" => "measurement-west".to_string(),
            tool => format!("estimate-{tool}"),
        };
        seen.send(call).unwrap();
        async move { ToolOutput::text(answer) }
    };
    AppTools { namespaces: vec![namespace], handler: Arc::new(handler) }
}

/// A `tools/call` of the namespace's first tool, as the supplier would make it with the header it was given.
async fn call_after_stop(endpoint: &Endpoint, tool: &str) -> Value {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let url = endpoint.servers()[0].url().strip_prefix("http://").unwrap();
    let (address, path) = url.split_at(url.find('/').unwrap());
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let body = json!({"jsonrpc":"2.0","id":9001,"method":"tools/call","params":{"name":tool,"arguments":{}}}).to_string();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        endpoint.authorization(),
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

/// The scenario on `session`, a new thread of `harness` in the project under
/// `root` whose endpoint is `bridge`. `waiting`: live, how to know the held
/// model request is under way before Stop (a replay has nothing to wait for).
async fn scenario(root: &Path, harness: Harness, session: Arc<dyn NativeSession>, bridge: Arc<Bridge>, app: Arc<AppTools>, mut seen: mpsc::UnboundedReceiver<ToolCall>, waiting: Option<std::path::PathBuf>) {
    let project = project(root);
    let endpoint = bridge.endpoint().clone();
    endpoint.wait_for_discovery().await.expect("the supplier listed every namespace's tools");
    let (store, native) = super::native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(root, None, None, None));
    let hub = over_installs(installs, Default::default(), Some(app), native);
    let slot = hub.session_slot(&hub.session_key(&project.id, harness, None).unwrap()).unwrap();
    let live = Live { turns: session.take_history(), ready: tokio::sync::watch::channel(false).0 };
    *slot.open().lock().await = Some(Open { tools: Some(bridge), session, live: Arc::new(Mutex::new(live)), worker: None, running: None });
    let mut events = store.subscribe();
    let mut next = async |want: &dyn Fn(&Event) -> bool| loop {
        let event = tokio::time::timeout(Duration::from_secs(30), events.recv()).await.expect("an event in time").unwrap().event;
        if want(&event) {
            return event;
        }
    };
    let (steps, hold): (&[Step], _) = if harness == Harness::ClaudeCode { (&CLAUDE_STEPS, CLAUDE_HOLD) } else { (&AGY_STEPS, AGY_HOLD) };
    let message = |text: &str| Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] };
    let mut thread = None;
    for step in steps {
        let sent = hub.send(project.id.clone(), harness, thread.clone(), message(step.text), Default::default(), step.text.into());
        let id = tokio::time::timeout(Duration::from_secs(30), sent).await.unwrap().unwrap();
        let Event::TurnStarted { turn, .. } = next(&|e| matches!(e, Event::TurnStarted { .. })).await else { unreachable!() };
        if step.asks {
            let Event::Pending { request } = next(&|e| matches!(e, Event::Pending { .. })).await else { unreachable!() };
            hub.answer(&request.id, Answer::Choice { id: "allow".into() }).unwrap();
        }
        let Event::TurnEnded { state, .. } = next(&|e| matches!(e, Event::TurnEnded { .. } | Event::Pending { .. })).await else { panic!("{} asked the person", step.tool) };
        assert_eq!(state, TurnState::Completed, "{}", step.text);
        let call = seen.try_recv().expect("the call reached the handler");
        assert_eq!((call.tool.as_str(), &call.thread, &call.turn, &call.project), (step.tool, &id, &turn, &project.id), "admitted under the running turn, with its project");
        thread = Some(id);
    }
    let thread = thread.unwrap();
    hub.send(project.id.clone(), harness, Some(thread.clone()), message(hold), Default::default(), hold.into()).await.unwrap();
    next(&|e| matches!(e, Event::TurnStarted { .. })).await;
    if let Some(waiting) = waiting {
        for _ in 0..300 {
            if waiting.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    hub.interrupt(&thread).await.unwrap();
    let Event::TurnEnded { state, .. } = next(&|e| matches!(e, Event::TurnEnded { .. })).await else { unreachable!() };
    assert_eq!(state, TurnState::Interrupted);
    let refused = call_after_stop(&endpoint, steps[0].tool).await;
    assert!(refused["error"].is_object(), "a call after Stop is refused: {refused}");
    assert!(seen.try_recv().is_err(), "and reaches no handler");
    hub.close(None).await;
}

fn recording(supplier: &str) -> Vec<Entry> {
    transcript::read_at(&transcript::fixture_of(supplier, SCENARIO))
}

/// The scenario over `harness`'s recording, the endpoint started as the session opens.
async fn replayed(harness: Harness, supplier: &str) {
    let root = super::recorded_tests::Scratch::new();
    let (seen, calls) = mpsc::unbounded_channel();
    let app = Arc::new(tools(harness, seen));
    let bridge = Arc::new(Bridge::start(app.clone(), Attribution::SessionBound).await.unwrap());
    let entries = recording(supplier);
    let (frames, supplier) = stand_in();
    let played = tokio::spawn(play(entries.clone(), places(&root.0), supplier));
    let endpoint = bridge.endpoint().clone();
    let opening = async {
        match harness {
            Harness::ClaudeCode => {
                let id = entries.iter().find_map(|entry| match entry {
                    Entry::ExpectOutbound { frame, .. } if frame["type"] == "user" => frame["session_id"].as_str().map(String::from),
                    _ => None,
                });
                claude::over(frames, id.expect("a recorded user message"), Vec::new(), true, Some(&endpoint), &[], ToolPolicy::default()).await
            }
            _ => antigravity::over(frames, &project(&root.0), None, Some(&endpoint), &[]).await,
        }
    };
    let session = tokio::time::timeout(Duration::from_secs(30), opening).await.unwrap().unwrap();
    tokio::time::timeout(Duration::from_secs(60), scenario(&root.0, harness, session, bridge, app, calls, None)).await.expect("the replay finished in time");
    tokio::time::timeout(Duration::from_secs(30), played).await.unwrap().unwrap().expect("every recorded frame was sent, and none differed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recorded_claude_code_application_tools_are_discovered_admitted_in_a_turn_and_refused_after_stop() {
    replayed(Harness::ClaudeCode, "claude").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recorded_antigravity_application_tools_are_discovered_admitted_in_a_turn_and_refused_after_stop() {
    replayed(Harness::Antigravity, "antigravity").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_claude_code_tool_frames"]
async fn isolated_claude_code_tool_recording() {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(std::path::PathBuf::from) else { return };
    let binary = std::path::PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap());
    let (project, policy) = (project(&root), ToolPolicy::default());
    let (seen, calls) = mpsc::unbounded_channel();
    let app = Arc::new(tools(Harness::ClaudeCode, seen));
    let bridge = Arc::new(Bridge::start(app.clone(), Attribution::SessionBound).await.unwrap());
    let id = uuid::Uuid::new_v4().to_string();
    let approved = claude::approved(&app);
    let (tape, version, frames) = taped_launch(&root, Harness::ClaudeCode, binary, |launch| claude::launch(launch, &project.path, &id, claude::Begin::New, true, &approved, policy)).await;
    let session = claude::over(frames, id, Vec::new(), true, Some(bridge.endpoint()), &[], policy).await.unwrap();
    scenario(&root, Harness::ClaudeCode, session, bridge, app, calls, None).await;
    transcript::write_at(&root.join(RECORDING), &tape.finish("claude-code.stream-json", &version, SCENARIO, places(&root)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_antigravity_tool_frames"]
async fn isolated_antigravity_tool_recording() {
    let Some(root) = std::env::var_os("CHIRALITY_AGY_TEST_ROOT").map(std::path::PathBuf::from) else { return };
    let binary = std::path::PathBuf::from(std::env::var_os("CHIRALITY_TEST_AGY").unwrap());
    let project = project(&root);
    let (seen, calls) = mpsc::unbounded_channel();
    let app = Arc::new(tools(Harness::Antigravity, seen));
    let bridge = Arc::new(Bridge::start(app.clone(), Attribution::SessionBound).await.unwrap());
    let (tape, version, frames) = taped_launch(&root, Harness::Antigravity, binary, |launch| antigravity::launch(launch, &project.path, None)).await;
    let session = antigravity::over(frames, &project, None, Some(bridge.endpoint()), &[]).await.unwrap();
    scenario(&root, Harness::Antigravity, session, bridge, app, calls, Some(root.join("model-waiting"))).await;
    transcript::write_at(&root.join(RECORDING), &tape.finish("antigravity.acp", &version, SCENARIO, places(&root)));
}
