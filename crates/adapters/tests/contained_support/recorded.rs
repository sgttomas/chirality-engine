//! Replays a contained session Codex recorded at its Tested Version
//! (`tests/fixtures/contained`, written by `contained_live.rs`): the session
//! is driven as the live host drove it, each frame it writes is compared with
//! the recorded one, Codex's frames are fed to it, and Codex's MCP requests
//! are made to the session's own tool plane in the order Codex made them.

use std::sync::{Arc, Mutex};

use chirality_engine_adapters::codex::contained::{ContainedCodex, ContainedConfig};
use chirality_engine_adapters::contained::{Catalog, ContainedError, ContainedEvent, ContainedLimits, Method};
use chirality_engine_adapters::mcp::RawToolCall;
use chirality_engine_core::api::*;
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::{Host, NAMESPACE, Plane, bounded, frames, options, tool};

pub fn entries(scenario: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/contained/{scenario}.ndjson", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap();
    let entries: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!((entries[0]["type"].as_str(), entries[0]["version"].as_str()), (Some("transcript_start"), Some("0.174.0")));
    entries
}

/// What a replay saw.
pub struct Replayed {
    pub session: Arc<ContainedCodex>,
    pub events: Vec<ContainedEvent>,
    /// Each frame the session wrote, as written.
    pub written: Vec<Value>,
    /// Each offer the model was given, as recorded.
    pub offers: Vec<Value>,
    /// The recorded end: the cause and the calls the handler saw.
    pub recorded: Value,
    pub calls: usize,
    pub host: Host,
}

/// The handler a scenario's host had: one that answers, or one that never does.
fn catalog(answers: bool, calls: Arc<Mutex<usize>>) -> Catalog {
    let namespace = ToolNamespace { name: NAMESPACE.into(), description: "Contained tools.".into(), tools: vec![tool("solve"), tool("observe")] };
    let handler = Arc::new(move |call: RawToolCall| -> ToolFuture {
        *calls.lock().unwrap() += 1;
        Box::pin(async move {
            if !answers {
                std::future::pending::<()>().await;
            }
            ToolOutput::text(format!("{} {}", call.tool, call.arguments.get()))
        })
    });
    Catalog { namespace, handler }
}

/// The recorded frame with the run's own endpoint and bearer standing as recorded.
fn as_recorded(mut frame: Value) -> Value {
    if let Some(servers) = frame.pointer_mut("/params/config/mcp_servers").and_then(Value::as_object_mut) {
        for server in servers.values_mut() {
            let url = server["url"].as_str().unwrap().to_owned();
            let path = &url[url.find("/mcp/").unwrap()..];
            server["url"] = json!(format!("http://127.0.0.1:<port>{path}"));
            server["http_headers"]["Authorization"] = json!("Bearer <bearer>");
        }
    }
    frame
}

type Call = JoinHandle<std::result::Result<(), ContainedError>>;

/// Starts the API call that writes `frame`, as the live host made it.
fn drive(session: &Arc<ContainedCodex>, frame: &Value) -> Option<Call> {
    let session = session.clone();
    let method = frame["method"].as_str().filter(|_| frame.get("id").is_some())?.to_owned();
    let text = frame["params"]["input"][0]["text"].as_str().map(str::to_owned);
    Some(tokio::spawn(async move {
        match method.as_str() {
            "initialize" => session.connect().await,
            "thread/start" => session.open_thread(&options()).await.map(drop),
            "turn/start" => session.send_text(&text.unwrap()).await.map(drop),
            "turn/interrupt" => session.interrupt().await,
            other => panic!("{other}"),
        }
    }))
}

pub async fn replay(scenario: &str, limits: ContainedLimits) -> Replayed {
    let entries = entries(scenario);
    let recorded = entries.iter().find(|e| e["type"] == "closed").cloned().expect("a recorded end");
    let answers = !entries.iter().any(|e| e["type"] == "mcp_response" && e["response"]["error"]["message"] == "The tool call has been cancelled.");
    let calls = Arc::new(Mutex::new(0));
    let (transport, mut host) = frames();
    let config = ContainedConfig { frames: transport, work_dir: "/scratch/work".into(), catalog: catalog(answers, calls.clone()), limits, project: ProjectId("project".into()) };
    let (session, mut events) = ContainedCodex::new(config).unwrap();
    let session = Arc::new(session);
    let (completed, mut turns) = tokio::sync::mpsc::channel(1);
    let reader = tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Some(event) = events.recv().await {
            if let ContainedEvent::Notification { method: Method::TurnCompleted, turn: Some(turn), .. } = &event {
                completed.try_send(turn.clone()).expect("one completion per turn");
            }
            seen.push(event);
        }
        seen
    });
    let (mut written, mut offers, mut driven, mut requests) = (Vec::new(), Vec::new(), Vec::<Call>::new(), Vec::new());
    let mut plane: Option<Plane> = None;
    for entry in &entries[1..] {
        tokio::task::yield_now().await;
        if session.terminal_cause().is_some() {
            break;
        }
        match entry["type"].as_str().unwrap() {
            "outbound" => {
                let frame: Value = serde_json::from_str(entry["line"].as_str().unwrap()).unwrap();
                driven.extend(drive(&session, &frame));
                let Some(sent) = host.from_session.recv().await else { break };
                let sent: Value = serde_json::from_slice(&sent).unwrap();
                if sent["method"] == "thread/start" {
                    plane = Some(Plane::of(&sent));
                }
                assert_eq!(as_recorded(sent.clone()), frame, "{scenario}: the session writes what it wrote live");
                written.push(sent);
            }
            "inbound" => {
                let line = entry["line"].as_str().unwrap();
                host.feed_taken(line).await;
                let frame: Value = serde_json::from_str(line).unwrap();
                // Like the live host, read the turn's completion before starting another turn or closing.
                if frame["method"] == "turn/completed" && recorded["cause"] == "hostClosed" {
                    let turn = bounded("turn completion", turns.recv()).await.expect("completion before close");
                    assert_eq!(turn.0, frame["params"]["turn"]["id"], "{scenario}");
                }
            }
            "mcp_request" => {
                let (plane, body) = (plane.clone().expect("the plane is named first"), entry["request"].to_string());
                let before = *calls.lock().unwrap();
                let request = tokio::spawn(async move { plane.post(&body).await });
                // A call reaches the handler, or is answered, before Codex goes on, as it did live.
                if entry["request"]["method"] == "tools/call" {
                    while *calls.lock().unwrap() == before && !request.is_finished() {
                        tokio::task::yield_now().await;
                    }
                }
                requests.push((entry["seq"].clone(), request));
            }
            "mcp_response" => {
                let at = requests.iter().position(|(seq, _)| *seq == entry["seq"]).expect("its request");
                let (_, answer) = requests.remove(at);
                let (status, response) = answer.await.unwrap();
                // A cancellation's connection may be reset, as it was live: Codex reads no answer to it.
                let cancel = entries.iter().any(|e| e["type"] == "mcp_request" && e["seq"] == entry["seq"] && e["request"]["method"] == "notifications/cancelled");
                assert!(status as u64 == entry["status"].as_u64().unwrap() || cancel && status == 0, "{scenario}: {status} {response}");
                if status == 0 {
                    continue;
                }
                let field = |v: &Value| (v["error"]["code"].clone(), v["result"]["content"].clone(), v["result"]["tools"].clone());
                assert_eq!(field(&response), field(&entry["response"]), "{scenario}");
            }
            "model_request" => offers.push(entry["tools"].clone()),
            "closed" => {}
            other => panic!("{scenario}: {other}"),
        }
    }
    if recorded["cause"] == "hostClosed" {
        for call in driven {
            call.await.unwrap().unwrap();
        }
        session.close();
    }
    let events = bounded("the session closes", reader).await.unwrap();
    assert!(matches!(events.last(), Some(ContainedEvent::Closed { .. })), "{scenario}: Closed comes last");
    let calls = *calls.lock().unwrap();
    Replayed { session, events, written, offers, recorded, calls, host }
}
