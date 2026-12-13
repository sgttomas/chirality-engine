//! The same contained scenario against the official Claude Code CLI and
//! against its recorded frames and HTTP requests.

mod contained_support;

use chirality_engine_adapters::contained::{claude::ContainedClaude, *};
use chirality_engine_adapters::mcp::{RawToolCall, Refusal};
use chirality_engine_core::api::{ProjectId, ThreadId, ToolOutput, TurnId};
use contained_support::{
    claude_live::{self, ID},
    live::{self, Proxy, Shared},
    *,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

const CASES: [&str; 3] = ["catalog", "foreign", "refusal"];

fn recording(case: &str) -> String {
    format!("{}/tests/fixtures/contained/claude_{case}.ndjson", env!("CARGO_MANIFEST_DIR"))
}

fn limits(case: &str) -> ContainedLimits {
    if case == "refusal" { ContainedLimits { argument_bytes: 2, ..LIMITS } } else { LIMITS }
}

fn expected(case: &str) -> TerminationCause {
    match case {
        "catalog" => TerminationCause::HostClosed,
        "foreign" => TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool),
        "refusal" => TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::InvalidArguments)),
        _ => panic!("unknown scenario"),
    }
}

fn offer(entries: &[Value]) {
    let requests = entries.iter().filter(|e| e["type"] == "model_request").collect::<Vec<_>>();
    assert!(!requests.is_empty());
    for request in requests {
        let mut names = request["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(names, ["mcp__contained__observe", "mcp__contained__solve"]);
    }
    let init = entries
        .iter()
        .filter(|e| e["type"] == "inbound")
        .map(|e| serde_json::from_str::<Value>(e["line"].as_str().unwrap()).unwrap())
        .find(|f| f["type"] == "system" && f["subtype"] == "init")
        .unwrap();
    assert_eq!(init["claude_code_version"], "2.1.337");
}

type Calls = Arc<Mutex<Vec<(ThreadId, TurnId, ProjectId, String, String)>>>;

fn observed(calls: Calls) -> Catalog {
    Catalog {
        handler: Arc::new(move |call: RawToolCall| {
            calls.lock().unwrap().push((call.thread, call.turn, call.project, call.tool, call.arguments.get().into()));
            Box::pin(async { ToolOutput::text("solved") })
        }),
        ..catalog()
    }
}

fn verify(session: &ContainedClaude, case: &str, calls: Calls, turn: TurnId) {
    assert_eq!(session.terminal_cause(), Some(expected(case)));
    let called = calls.lock().unwrap();
    if case == "catalog" {
        assert_eq!(*called, [(ThreadId(ID.into()), turn, ProjectId(PROJECT.into()), "solve".into(), r#"{"value":7}"#.into())]);
    } else {
        assert!(called.is_empty());
    }
    session.close_with_cause(17);
    session.close();
    assert_eq!(session.terminal_cause(), Some(TerminationCause::External(17)));
}

#[tokio::test]
#[ignore = "needs CHIRALITY_TEST_CLAUDE at 2.1.337"]
async fn live_claude_contained() {
    for case in CASES {
        tokio::time::timeout(Duration::from_secs(45), run(case)).await.unwrap_or_else(|_| panic!("{case} timed out"));
    }
}

async fn run(case: &str) {
    let tape: Shared = Arc::default();
    let root = live::scratch(case);
    for path in [&root.canonicalize().unwrap(), &root] {
        tape.lock().unwrap().redactions.push((path.to_str().unwrap().to_owned(), "/scratch".into()));
    }
    let tool = if case == "foreign" { "mcp__contained__outside" } else { "mcp__contained__solve" };
    let (url, model) = claude_live::model(tape.clone(), tool).await;
    let proxy = Arc::new(Proxy::start(tape.clone()).await);
    let id = Uuid::parse_str(ID).unwrap();
    let calls = Calls::default();
    let catalog = observed(calls.clone());
    let args = ContainedClaude::arguments(id, &catalog).unwrap();
    let child = claude_live::launch(&root, &url, tape.clone(), &args);
    let frames = live::record(child, tape.clone(), proxy);
    let reaped = frames.supplier.reaped();
    let mut config = config(frames, catalog);
    config.limits = limits(case);
    config.work_dir = root.join("work");
    let (session, mut events) = ContainedClaude::new(config, id).unwrap();
    session.connect().await.unwrap();
    let turn = session.send_text(case).await.unwrap();
    loop {
        match events.recv().await.unwrap() {
            ContainedEvent::Notification { method: Method::TurnCompleted, .. } => session.close(),
            ContainedEvent::Closed { cause } => {
                assert_eq!(cause, expected(case), "{case}");
                break;
            }
            _ => {}
        }
    }
    session.finished().await;
    reaped.await;
    verify(&session, case, calls, turn);
    model.abort();
    std::fs::remove_dir_all(root).unwrap();
    let mut tape = tape.lock().unwrap();
    offer(&tape.entries);
    if case == "catalog" {
        assert!(tape.entries.iter().any(|e| e["result"]["content"][0]["text"] == "solved"));
    }
    tape.entries.push(json!({"type":"closed","cause":expected(case)}));
    if std::env::var("CHIRALITY_RECORD_CONTAINED").as_deref() == Ok("1") {
        let text = tape.text();
        assert!(!text.replace("Bearer <bearer>", "").contains("Bearer ") && !text.contains("/Users/"));
        std::fs::write(recording(case), text).unwrap();
    }
}

#[tokio::test]
async fn recorded_claude_contained() {
    for case in CASES {
        bounded(case, replay(case)).await;
    }
}

async fn replay(case: &str) {
    let entries: Vec<Value> = std::fs::read_to_string(recording(case)).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let id = Uuid::parse_str(ID).unwrap();
    offer(&entries);
    let calls = Calls::default();
    let catalog = observed(calls.clone());
    assert_eq!(entries[0]["version"], "2.1.337");
    let args = ContainedClaude::arguments(id, &catalog).unwrap();
    assert_eq!(entries[0]["args"], json!(args));
    assert!(args.windows(4).any(|a| a == ["--restricted", "--tools", "", "--strict-mcp-config"]));
    let (transport, mut host) = frames();
    let mut config = config(transport, catalog);
    config.limits = limits(case);
    let (session, mut events) = ContainedClaude::new(config, id).unwrap();
    let session = Arc::new(session);
    let mut connect = Some(tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    }));
    let mut plane: Option<Plane> = None;
    let mut replies = std::collections::HashMap::new();
    let mut prompt = None;
    let mut classified = Vec::new();
    for entry in &entries[1..] {
        match entry["type"].as_str().unwrap() {
            "outbound" => {
                let recorded: Value = serde_json::from_str(entry["line"].as_str().unwrap()).unwrap();
                if recorded["type"] == "user" {
                    connect.take().unwrap().await.unwrap().unwrap();
                    let turn = session.send_text(case).await.unwrap();
                    prompt = Some((recorded["uuid"].as_str().unwrap().to_owned(), turn));
                }
                let mut sent = host.written().await;
                if recorded["request"]["subtype"] == "initialize" {
                    let bridge = Plane::claude(&sent);
                    let server = &mut sent["request"]["mcpServers"][NAMESPACE];
                    assert!(bridge.url.starts_with("http://127.0.0.1:") && bridge.url.ends_with("/mcp/contained"));
                    server["url"] = json!("http://127.0.0.1:<port>/mcp/contained");
                    server["headers"]["Authorization"] = json!("Bearer <bearer>");
                    plane = Some(bridge);
                } else if let Some((old, turn)) = &prompt {
                    assert_eq!(sent["uuid"], turn.0);
                    sent["uuid"] = json!(old);
                }
                assert_eq!(sent, recorded);
            }
            "inbound" => {
                let line = entry["line"].as_str().unwrap();
                let line = match &prompt {
                    Some((old, turn)) => line.replace(old, &turn.0),
                    None => line.to_owned(),
                };
                host.feed_taken(line).await;
            }
            "mcp_request" => {
                let answer = plane.as_ref().unwrap().recorded(entry).await;
                replies.insert(entry["seq"].as_u64().unwrap(), answer);
            }
            "mcp_response" => {
                let (status, answer) = replies.remove(&entry["seq"].as_u64().unwrap()).unwrap();
                if status == 0 {
                    assert_eq!((case, entry["response"]["error"]["code"].as_i64()), ("refusal", Some(-32602)));
                } else {
                    assert_eq!(entry["status"], status);
                    assert_eq!(entry["response"], answer);
                }
            }
            "closed" => {
                assert_eq!(entry["cause"], json!(expected(case)));
                if case == "catalog" {
                    session.close();
                }
            }
            "model_request" => {}
            _ => panic!("unexpected recording entry"),
        }
        while let Ok(Some(event)) = events.try_recv() {
            match event {
                ContainedEvent::Notification { method, activity, json, .. } => {
                    assert!(!json.contains("control_response") && !json.contains("Bearer "));
                    classified.push((method, activity));
                }
                ContainedEvent::Closed { cause } => assert_eq!(cause, expected(case)),
                _ => panic!("unexpected event"),
            }
        }
    }
    session.finished().await;
    if case == "catalog" {
        assert!(classified.contains(&(Method::ItemCompleted, Some(ItemActivity::CatalogToolCall))));
        assert!(classified.contains(&(Method::ItemCompleted, Some(ItemActivity::Conversation))));
        assert!(classified.contains(&(Method::TurnCompleted, None)));
    }
    verify(&session, case, calls, prompt.unwrap().1);
    assert!(host.from_session.recv().await.is_none());
}

fn status() -> Value {
    json!({"name":NAMESPACE,"source":"dynamic","status":"connected","tools":[{"name":"solve"},{"name":"observe"}]})
}

fn response(id: &Value, body: Value) -> String {
    json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":body}}).to_string()
}

async fn registration(host: &mut Host, servers: Value, retry: bool) -> Plane {
    let init = host.written().await;
    let plane = Plane::claude(&init);
    host.feed(response(&init["request_id"], json!({"mcp_servers_applied":true}))).await;
    if retry {
        for servers in [json!([]), json!([{"name":NAMESPACE,"source":"dynamic","status":"pending"}])] {
            let req = host.written().await;
            host.feed(response(&req["request_id"], json!({"mcpServers":servers}))).await;
        }
    }
    let req = host.written().await;
    host.feed(response(&req["request_id"], json!({"mcpServers":servers}))).await;
    plane
}

fn fresh() -> (ContainedClaude, NativeEvents, Host) {
    let (frames, host) = frames();
    let (session, events) = ContainedClaude::new(config(frames, catalog()), Uuid::parse_str(ID).unwrap()).unwrap();
    (session, events, host)
}

async fn ready() -> (ContainedClaude, NativeEvents, Host, Plane) {
    let (session, events, mut host) = fresh();
    let (connected, plane) = tokio::join!(session.connect(), registration(&mut host, json!([status()]), false));
    connected.unwrap();
    (session, events, host, plane)
}

async fn started(session: &ContainedClaude, host: &mut Host) -> TurnId {
    let turn = session.send_text("go").await.unwrap();
    assert_eq!(host.written().await["uuid"], turn.0);
    host.feed_taken(json!({"type":"command_lifecycle","state":"started","command_uuid":turn.0,"session_id":ID}).to_string()).await;
    turn
}

#[tokio::test]
async fn only_one_dynamic_server_with_the_whole_catalog_can_start() {
    let (session, mut events, mut host) = fresh();
    let (connected, _) =
        bounded("pending registration", async { tokio::join!(session.connect(), registration(&mut host, json!([status()]), true)) }).await;
    connected.unwrap();
    assert_eq!(events.try_recv(), Ok(None));
    assert!(session.connect().await.is_err());
    session.close();
    let mut invalid = vec![json!([status(), status()]), json!([{}]), json!([true]), json!({})];
    for (key, value) in [
        ("name", json!("external")),
        ("source", json!("project")),
        ("status", json!("failed")),
        ("tools", json!([{"name":"solve"},{"name":"solve"}])),
        ("tools", json!([{"name":"observe"},{"name":"other"}])),
        ("tools", json!([{"name":"observe"}])),
        ("tools", json!([false,{"name":""}])),
    ] {
        let mut server = status();
        server[key] = value;
        invalid.push(json!([server]));
    }
    for servers in invalid {
        let (session, mut events, mut host) = fresh();
        let (connected, _) = tokio::join!(session.connect(), registration(&mut host, servers, false));
        let cause = TerminationCause::StrictPolicy(PolicyViolation::McpServerStatus);
        assert_eq!(connected, Err(ContainedError::Closed { cause }));
        assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }));
        assert_eq!(events.try_recv(), Err(ContainedError::Closed { cause }));
    }
}

#[tokio::test]
async fn requests_and_foreign_activity_end_before_publication_or_answer() {
    use TerminationCause::*;
    let foreign = Boundary(BoundaryCause::ForeignOrBuiltInTool);
    let unknown = Boundary(BoundaryCause::UnrecognizedToolActivity);
    let message = |block: Value| json!({"type":"assistant","session_id":ID,"message":{"role":"assistant","content":[{"type":"text"},block]}});
    for (frame, cause) in [
        (message(json!({"type":"tool_use","name":"Bash"})), foreign),
        (message(json!({"type":"tool_use","name":"mcp__contained2__solve"})), foreign),
        (message(json!({"type":"tool_use","name":"mcp__contained__solve_extra"})), foreign),
        (message(json!({"type":"server_tool_use"})), foreign),
        (message(json!({"type":"tool_use"})), unknown),
        (message(json!({"type":"tool_use","name":"mcp__contained__solve"})), unknown),
        (message(json!({"type":"other"})), unknown),
        (json!({"type":"assistant","message":{"role":"assistant","content":[]}}), unknown),
        (json!({"type":"assistant","message":{"role":"user","content":[]}}), unknown),
        (json!({"type":"assistant","parent_tool_use_id":"other"}), foreign),
        (json!({"type":"system","subtype":"task_started"}), foreign),
        (json!({"type":"control_request","request_id":"p","request":{"subtype":"can_use_tool"}}), Boundary(BoundaryCause::SupplierRequest)),
        (json!({"type":"system","subtype":"init","mcp_servers":[]}), StrictPolicy(PolicyViolation::McpServerStatus)),
        (
            json!({"type":"system","subtype":"init","mcp_servers":[{"name":NAMESPACE,"source":"dynamic","status":"pending"}]}),
            StrictPolicy(PolicyViolation::McpServerStatus),
        ),
        (json!({"type":"result","subtype":"error"}), StrictPolicy(PolicyViolation::Error)),
        (json!({"type":"result","subtype":"success","is_error":false,"user_message_uuid":"another"}), Protocol(Fault::WrongTurn)),
        (json!({"type":"command_lifecycle","state":"started","command_uuid":"other"}), Protocol(Fault::WrongTurn)),
        (json!({"type":"unexpected"}), StrictPolicy(PolicyViolation::Unmapped)),
        (json!({"type":"user","message":{"role":"user","content":"a"},"session_id":"other"}), StrictPolicy(PolicyViolation::Unheld)),
        (json!({"type":"control_response","response":{"request_id":"2"}}), Protocol(Fault::InvalidFrame)),
    ] {
        let (session, mut events, mut host, _) = ready().await;
        started(&session, &mut host).await;
        host.feed_taken(frame.to_string()).await;
        assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }), "{frame}");
        assert_eq!(events.recv().await, None);
        bounded("input closed", session.finished()).await;
        assert!(host.from_session.recv().await.is_none());
    }
}

#[tokio::test]
async fn no_lease_before_start_after_stop_or_after_result() {
    for phase in ["queued", "stopped", "done"] {
        let (session, mut events, mut host, plane) = ready().await;
        assert!(session.interrupt().await.is_err());
        assert!(session.send_text(&"x".repeat(131_072)).await.is_err());
        if phase == "queued" {
            session.send_text("queued").await.unwrap();
            host.written().await;
        } else {
            let turn = started(&session, &mut host).await;
            assert!(session.send_text("overlap").await.is_err());
            assert_eq!(plane.call(10, "solve", json!({})).await["result"]["isError"], false);
            if phase == "stopped" {
                session.interrupt().await.unwrap();
                assert!(session.interrupt().await.is_err());
                let request = host.written().await;
                assert_eq!(request["request"]["subtype"], "interrupt");
                host.feed_taken(response(&request["request_id"], json!({}))).await;
            } else {
                host.feed_taken(json!({"type":"result","session_id":ID,"subtype":"success","is_error":false,"user_message_uuid":turn.0}).to_string())
                    .await;
                host.feed_taken(json!({"type":"command_lifecycle","session_id":ID,"state":"completed","command_uuid":turn.0}).to_string()).await;
            }
        }
        let _ = plane.post(r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"solve"},"id":11}"#).await;
        let cause = TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::NoActiveTurn));
        assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }));
        session.finished().await;
        assert_eq!(plane.post("{}").await.0, 0);
    }
}

#[tokio::test]
async fn a_failed_write_drains_the_ready_frames_before_closing() {
    use chirality_engine_adapters::frames::{FrameError, FrameSink};
    struct End(Arc<dyn FrameSink>, Behind, &'static str);
    #[async_trait::async_trait]
    impl FrameSink for End {
        async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
            let sent = self.0.send(frame).await;
            if sent.is_err() {
                let mut behind = self.1.lock().unwrap();
                match self.2 {
                    "boundary" => {
                        let prompt: Value = serde_json::from_slice(frame).unwrap();
                        let start = json!({"type":"command_lifecycle","state":"started","command_uuid":prompt["uuid"],"session_id":ID});
                        behind.push_back(Ok(start.to_string().into_bytes()));
                        behind.push_back(Ok(b"not JSON".to_vec()));
                        behind.push_back(Ok(br#"{"type":"control_request"}"#.to_vec()));
                    }
                    "budget" => behind.push_back(Err(FrameError::TooLong)),
                    "eof" => behind.push_back(Err(FrameError::Ended)),
                    "bad" => behind.push_back(Ok(b"not JSON".to_vec())),
                    _ => {}
                }
            }
            sent
        }
        async fn close(&self) {
            self.0.close().await;
        }
    }
    for (case, cause) in [
        ("boundary", TerminationCause::Boundary(BoundaryCause::SupplierRequest)),
        ("budget", TerminationCause::Protocol(Fault::OverBudget)),
        ("empty", TerminationCause::Transport(TransportEnd::OutputClosed)),
        ("eof", TerminationCause::Transport(TransportEnd::OutputClosed)),
        ("bad", TerminationCause::Protocol(Fault::InvalidFrame)),
    ] {
        let (mut frames, host) = scripted(2, false);
        frames.sink = Arc::new(End(frames.sink, host.behind.clone(), case));
        let (session, mut events) = ContainedClaude::new(config(frames, catalog()), Uuid::parse_str(ID).unwrap()).unwrap();
        let setup = async {
            let init = host.sent(1).await;
            host.feed(response(&init["request_id"], json!({"mcp_servers_applied":true}))).await;
            let status_req = host.sent(2).await;
            host.feed(response(&status_req["request_id"], json!({"mcpServers":[status()]}))).await;
        };
        let (connected, ()) = tokio::join!(session.connect(), setup);
        connected.unwrap();
        session.send_text("go").await.unwrap();
        assert_eq!(bounded("drained", events.recv()).await, Some(ContainedEvent::Closed { cause }));
        session.finished().await;
    }
}

#[tokio::test]
async fn validation_and_close_before_connect() {
    let id = Uuid::parse_str(ID).unwrap();
    assert_eq!(ContainedClaude::max_bytes(&LIMITS), LIMITS.max_bytes());
    let mut invalid = catalog();
    invalid.namespace.name = "chirality".into();
    assert!(ContainedClaude::arguments(id, &invalid).is_err());
    for change in ["project", "cwd", "empty", "tools", "limits"] {
        let (frames, _host) = frames();
        let mut config = config(frames, catalog());
        match change {
            "project" => config.project.0 = "x".repeat(257),
            "cwd" => config.work_dir = "relative".into(),
            "empty" => config.project.0.clear(),
            "tools" => config.catalog = invalid.clone(),
            _ => config.limits.calls = 0,
        }
        assert!(ContainedClaude::new(config, id).is_err());
    }
    let (session, mut events, mut host) = fresh();
    assert!(session.send_text("go").await.is_err());
    let session = std::thread::spawn(move || {
        session.close();
        session
    })
    .join()
    .unwrap();
    session.finished().await;
    assert!(host.from_session.recv().await.is_none());
    assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause: TerminationCause::HostClosed }));
    assert!(session.connect().await.is_err());
}

#[tokio::test]
async fn bad_startup_replies_and_transport_loss_close_the_waiting_caller() {
    use TerminationCause::*;
    use chirality_engine_adapters::frames::FrameError;
    let failed = StrictPolicy(PolicyViolation::McpServerStatus);
    for (reply, cause) in [
        (Ok(response(&json!("1"), json!({"mcp_servers_applied":false})).into_bytes()), failed),
        (Ok(br#"{"type":"control_response","response":{"request_id":"1","subtype":"error"}}"#.to_vec()), failed),
        (Ok(br#"{"type":"control_response","response":{"request_id":"unexpected"}}"#.to_vec()), Protocol(Fault::InvalidFrame)),
        (Ok(vec![0; 131_073]), Protocol(Fault::OverBudget)),
        (Err(FrameError::TooLong), Protocol(Fault::OverBudget)),
        (Err(FrameError::Ended), Transport(TransportEnd::InputEnded)),
    ] {
        let (frames, host) = scripted(1, false);
        let (session, _) = ContainedClaude::new(config(frames, catalog()), Uuid::parse_str(ID).unwrap()).unwrap();
        let setup = async {
            host.sent(1).await;
            host.to_session.send(reply).await.unwrap();
        };
        let (connected, ()) = tokio::join!(session.connect(), setup);
        assert_eq!(connected, Err(ContainedError::Closed { cause }));
        session.finished().await;
    }
}

#[tokio::test]
async fn closing_a_blocked_writer_wakes_startup_and_ends_the_input() {
    let (frames, host) = scripted(0, true);
    let (session, mut events) = ContainedClaude::new(config(frames, catalog()), Uuid::parse_str(ID).unwrap()).unwrap();
    let close = async {
        while host.sink.refused.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        session.close();
    };
    let (connected, (), last) = bounded("cancel pending send", async { tokio::join!(session.connect(), close, events.recv()) }).await;
    assert_eq!(connected, Err(ContainedError::Closed { cause: TerminationCause::HostClosed }));
    assert_eq!(last, Some(ContainedEvent::Closed { cause: TerminationCause::HostClosed }));
    session.finished().await;
}

#[tokio::test]
async fn a_turn_needs_one_start_and_an_interrupt_error_ends_the_session() {
    for (case, cause) in [
        ("early", TerminationCause::Protocol(Fault::WrongTurn)),
        ("twice", TerminationCause::Protocol(Fault::WrongTurn)),
        ("interrupt", TerminationCause::StrictPolicy(PolicyViolation::Error)),
    ] {
        let (session, mut events, mut host, _) = ready().await;
        let bad = if case == "early" {
            json!({"type":"user","session_id":ID,"message":{"role":"user","content":"unprompted"}})
        } else {
            let turn = started(&session, &mut host).await;
            if case == "twice" {
                json!({"type":"command_lifecycle","command_uuid":turn.0,"state":"started","session_id":ID})
            } else {
                session.interrupt().await.unwrap();
                let id = host.written().await["request_id"].clone();
                json!({"type":"control_response","response":{"request_id":id,"subtype":"error"}})
            }
        };
        host.feed_taken(bad.to_string()).await;
        assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }));
    }
    let (transport, _) = frames();
    let mut cfg = config(transport, catalog());
    cfg.limits.catalog_bytes = 1024;
    cfg.catalog.namespace.tools[0].description = "d".repeat(1500);
    let (session, _) = ContainedClaude::new(cfg, Uuid::parse_str(ID).unwrap()).unwrap();
    assert!(matches!(session.connect().await, Err(ContainedError::Invalid { .. })));
}

#[tokio::test]
async fn a_waiting_reader_sees_the_start_and_every_message_across_a_worker_yield() {
    let (session, mut events, mut host, _) = ready().await;
    let (event, turn) = bounded("wake on start", async { tokio::join!(biased; events.recv(), started(&session, &mut host)) }).await;
    assert!(matches!(event, Some(ContainedEvent::Notification { method: Method::TurnStarted, turn: Some(id), .. }) if id == turn));
    for n in 0..40 {
        let frame = json!({"type":"assistant","session_id":ID,"message":{"role":"assistant","content":[{"type":"text","text":n.to_string()}]}});
        host.to_session.try_send(frame.to_string().into_bytes()).unwrap();
    }
    for n in 0..40 {
        let Some(ContainedEvent::Notification { json, .. }) = bounded("message", events.recv()).await else { panic!("missing item") };
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["message"]["content"][0]["text"], n.to_string());
    }
    session.close();
    session.finished().await;
}
