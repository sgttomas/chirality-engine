//! The host side of a contained ACP session. Capture and replay use the same
//! supplier launch definition and the same assertions on calls and causes.
mod contained_support;
#[path = "contained_support/antigravity_live.rs"]
mod live_acp;

use chirality_engine_adapters::contained::{antigravity::ContainedAntigravity, *};
use chirality_engine_adapters::mcp::{RawToolCall, Refusal};
use chirality_engine_core::api::{ProjectId, ThreadId, ToolOutput, TurnId};
use contained_support::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const ID: &str = "00000000-0000-0000-0000-000000000001";

fn response(id: i64, result: Value) -> String {
    json!({"jsonrpc":"2.0","id":id,"result":result}).to_string()
}

fn registration(start: &Value) -> Plane {
    assert_eq!(start["method"], "session/new");
    let servers = start["params"]["mcpServers"].as_array().unwrap();
    assert_eq!(servers.len(), 1);
    let server = &servers[0];
    assert_eq!(server["name"], NAMESPACE);
    assert_eq!(server["type"], "http");
    assert_eq!(server["headers"].as_array().unwrap().len(), 1);
    assert_eq!(server["headers"][0]["name"], "Authorization");
    let url = server["url"].as_str().unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/mcp/contained"));
    let authorization = server["headers"][0]["value"].as_str().unwrap();
    assert!(authorization.starts_with("Bearer "));
    Plane { url: url.into(), authorization: authorization.into() }
}

async fn setup(host: &mut Host) -> Plane {
    let init = host.written().await;
    assert_eq!(init["method"], "initialize");
    assert_eq!(init["params"]["protocolVersion"], 1);
    host.feed(response(1, json!({"protocolVersion":1}))).await;
    let new = host.written().await;
    assert_eq!(new["params"]["cwd"], "/scratch/work");
    let plane = registration(&new);
    let tools = plane.rpc(1, "tools/list", json!({})).await;
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 2);
    host.feed(response(2, json!({"sessionId":ID}))).await;
    plane
}

async fn open(transport: chirality_engine_adapters::frames::Frames, mut host: Host) -> (ContainedAntigravity, NativeEvents, Host, Plane) {
    let (session, events) = ContainedAntigravity::new(config(transport, catalog())).unwrap();
    let (result, plane) = bounded("ACP setup", async { tokio::join!(session.connect(), setup(&mut host)) }).await;
    result.unwrap();
    (session, events, host, plane)
}

async fn ready() -> (ContainedAntigravity, NativeEvents, Host, Plane) {
    let (transport, host) = frames();
    open(transport, host).await
}

fn update(body: Value) -> String {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":ID,"update":body}}).to_string()
}

fn tool_update(name: &str, server: &str, tool: &str) -> Value {
    let args = json!({"ServerName":server,"ToolName":tool,"Arguments":{"value":7}});
    json!({"sessionUpdate":"tool_call","toolCallId":"a","name":name,"args":args,"rawInput":args,"status":"in_progress","kind":"execute"})
}

fn permission() -> String {
    json!({"jsonrpc":"2.0","id":"1","method":"session/request_permission","params":{"sessionId":ID}}).to_string()
}

async fn prompt(session: &ContainedAntigravity, host: &mut Host, id: i64) -> TurnId {
    let turn = session.send_text("go").await.unwrap();
    let req = host.written().await;
    assert_eq!(req, json!({"jsonrpc":"2.0","id":id,"method":"session/prompt","params":{"sessionId":ID,"prompt":[{"type":"text","text":"go"}]}}));
    turn
}

async fn no_authority(plane: &Plane, events: &mut NativeEvents) {
    let _ = plane.post(r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"solve","arguments":{}},"id":17}"#).await;
    let cause = TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::NoActiveTurn));
    assert_eq!(bounded("inactive lease", events.recv()).await, Some(ContainedEvent::Closed { cause }));
}

#[tokio::test]
async fn only_the_registered_agent_and_one_catalog() {
    assert_eq!(ContainedAntigravity::max_bytes(&LIMITS), LIMITS.max_bytes());
    assert_eq!(ContainedAntigravity::ARGUMENTS, ["acp", "--agent", "contained"]);
    let mut host_catalog = catalog();
    host_catalog.namespace.name = "true".into();
    let definition = ContainedAntigravity::agent_definition(&host_catalog).unwrap();
    assert!(definition.contains("\ntools: []\nmcpServers:\n  - name: \"true\"\n---\n"));
    host_catalog.namespace.name = "chirality".into();
    assert!(ContainedAntigravity::agent_definition(&host_catalog).is_err());
    let (session, mut events, host, plane) = ready().await;
    assert!(session.interrupt().await.is_err());
    host.feed_taken(update(json!({"sessionUpdate":"usage_update","used":1}))).await;
    host.feed_taken(update(json!({"sessionUpdate":"available_commands_update","availableCommands":[]}))).await;
    assert_eq!(events.try_recv(), Ok(None));
    no_authority(&plane, &mut events).await;
    session.finished().await;
}

#[tokio::test]
async fn matching_prompt_grants_once_and_completion_or_cancel_revokes() {
    for cancel in [false, true] {
        let (session, mut events, mut host, plane) = ready().await;
        assert!(session.send_text(&"x".repeat(131_072)).await.is_err());
        for id in [3, 4] {
            let turn = prompt(&session, &mut host, id).await;
            assert!(session.send_text("overlap").await.is_err());
            assert_eq!(events.try_recv(), Ok(None));
            assert_eq!(plane.call(id, "solve", json!({"value":7})).await["result"]["isError"], false);
            if cancel {
                session.interrupt().await.unwrap();
                assert!(session.interrupt().await.is_err());
                assert_eq!(host.written().await, json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":ID}}));
                if id == 4 {
                    break;
                }
            }
            let status = if cancel { "cancelled" } else { "end_turn" };
            host.feed_taken(response(id, json!({"stopReason":status}))).await;
            assert!(
                matches!(events.recv().await, Some(ContainedEvent::Notification {method: Method::TurnCompleted, turn: Some(t), status: Some(s), ..}) if t == turn && s == status)
            );
        }
        no_authority(&plane, &mut events).await;
        session.finished().await;
        assert_eq!(plane.post("{}").await.0, 0);
    }
}

async fn refused_after_close(old: &Plane, endpoints: &[&Plane]) {
    let body = r#"{"jsonrpc":"2.0","method":"tools/list","params":{},"id":8}"#;
    assert_eq!(old.post(body).await.0, 0);
    assert!(!endpoints.is_empty());
    for live in endpoints {
        let stale = Plane { url: live.url.clone(), authorization: old.authorization.clone() };
        assert_eq!(stale.post(body).await.0, 401);
        assert_eq!(live.post(body).await.0, 200);
    }
}

#[tokio::test]
async fn a_closed_registration_is_refused_by_concurrent_and_later_sessions() {
    let (closing, _events, mut host, old) = ready().await;
    let (sibling, _sibling_events, _sibling_host, other) = ready().await;
    prompt(&closing, &mut host, 3).await;
    assert_eq!(old.call(3, "solve", json!({"value":7})).await["result"]["isError"], false);
    closing.close();
    bounded("closed session", closing.finished()).await;

    let (later, _later_events, _later_host, new) = ready().await;
    refused_after_close(&old, &[&other, &new]).await;
    for session in [sibling, later] {
        session.close();
        bounded("live session closed", session.finished()).await;
    }
}

#[tokio::test]
async fn dropping_the_last_handle_closes_the_active_session_and_revokes_its_endpoint() {
    let (session, mut events, mut host, plane) = ready().await;
    prompt(&session, &mut host, 3).await;
    assert_eq!(plane.call(3, "solve", json!({"value":7})).await["result"]["isError"], false);
    let finished = session.finished();
    drop(session);
    assert_eq!(events.try_recv(), Ok(Some(ContainedEvent::Closed { cause: TerminationCause::HostClosed })));
    bounded("dropped session", finished).await;
    assert!(host.from_session.recv().await.is_none());
    assert_eq!(plane.post("{}").await.0, 0);
}

#[tokio::test]
async fn catalog_activity_and_conversation_keep_the_real_turn() {
    let (session, mut events, mut host, _) = ready().await;
    let turn = prompt(&session, &mut host, 3).await;
    for (name, method) in
        [("agent_message_chunk", Method::AgentMessageDelta), ("agent_thought_chunk", Method::ReasoningDelta), ("usage_update", Method::TokenUsage)]
    {
        let wire = update(json!({"sessionUpdate":name,"content":{"type":"text","text":"hello"}}));
        host.feed_taken(wire.clone()).await;
        assert!(
            matches!(events.recv().await, Some(ContainedEvent::Notification {method: m, turn: Some(t), json, ..}) if m == method && t == turn && json == wire)
        );
    }
    let mut call = tool_update("call_mcp_tool", NAMESPACE, "solve");
    for (status, method) in [
        ("in_progress", Method::ItemStarted),
        ("pending", Method::ItemStarted),
        ("completed", Method::ItemCompleted),
        ("failed", Method::ItemCompleted),
    ] {
        call["status"] = json!(status);
        host.feed_taken(update(call.clone())).await;
        assert!(matches!(events.recv().await, Some(ContainedEvent::Notification {
            method: m, turn: Some(t), activity: Some(ItemActivity::CatalogToolCall), status: Some(s), ..
        }) if m == method && t == turn && s == status));
        call["sessionUpdate"] = json!("tool_call_update");
    }
    session.close();
    session.finished().await;
}

#[tokio::test]
async fn wrong_session_wrong_reply_foreign_calls_and_requests_never_reach_the_host() {
    use TerminationCause::*;
    let foreign = Boundary(BoundaryCause::ForeignOrBuiltInTool);
    let unknown = Boundary(BoundaryCause::UnrecognizedToolActivity);
    let request = Boundary(BoundaryCause::SupplierRequest);
    let unheld = StrictPolicy(PolicyViolation::Unheld);
    let mut cases = vec![
        (permission(), request),
        (json!({"jsonrpc":"2.0","id":7,"method":"elicitation/create","params":{}}).to_string(), request),
        (json!({"jsonrpc":"2.0","id":3,"method":"other","params":{}}).to_string(), request),
        (response(4, json!({"stopReason":"end_turn"})), Protocol(Fault::WrongTurn)),
        (response(3, json!({"stopReason":"end_turn","sessionId":"other"})), unheld),
        (response(3, json!({"stopReason":"what"})), Protocol(Fault::InvalidFrame)),
        (json!({"jsonrpc":"2.0","id":3,"error":{"code":-1,"message":"failed"}}).to_string(), StrictPolicy(PolicyViolation::Error)),
        (update(json!({"sessionUpdate":"usage_update"})).replace(ID, "other"), unheld),
        (update(json!({"sessionUpdate":"new_kind"})), StrictPolicy(PolicyViolation::Unmapped)),
        (json!({"jsonrpc":"2.0","method":"other"}).to_string(), StrictPolicy(PolicyViolation::Unmapped)),
        (update(tool_update("call_mcp_tool", "contained2", "solve")), foreign),
        (update(tool_update("call_mcp_tool", NAMESPACE, "solve2")), foreign),
    ];
    for name in ["list_resources", "read_resource", "manage_task", "run_command", "mcp_contained_solve", "invoke_subagent"] {
        cases.push((update(tool_update(name, NAMESPACE, "solve")), foreign));
    }
    for (key, value) in
        [("name", json!(null)), ("toolCallId", json!("")), ("status", json!("other")), ("rawInput", json!({})), ("args", json!(false))]
    {
        let mut call = tool_update("call_mcp_tool", NAMESPACE, "solve");
        call[key] = value;
        cases.push((update(call), unknown));
    }
    for (key, value, reason) in [
        ("ToolName", json!("observe"), unknown),
        ("ToolName", json!("other"), foreign),
        ("Arguments", json!({"value":1}), unknown),
        ("Arguments", json!(false), unknown),
    ] {
        let mut call = tool_update("call_mcp_tool", NAMESPACE, "solve");
        call["sessionUpdate"] = json!("tool_call_update");
        call["args"][key] = value;
        cases.push((update(call), reason));
    }
    for (frame, cause) in cases {
        let (session, mut events, mut host, _) = ready().await;
        prompt(&session, &mut host, 3).await;
        host.feed_taken(frame.clone()).await;
        assert_eq!(bounded("rejected frame", events.recv()).await, Some(ContainedEvent::Closed { cause }), "{frame}");
        assert_eq!(events.recv().await, None);
        session.finished().await;
        assert!(host.from_session.recv().await.is_none());
        assert_eq!(session.terminal_cause(), Some(cause));
        session.close_with_cause(19);
        session.close();
        assert_eq!(session.terminal_cause(), Some(External(19)));
    }
}

#[tokio::test]
async fn setup_rejects_bad_version_wrong_id_bad_session_and_client_requests() {
    use TerminationCause::*;
    let invalid = Protocol(Fault::InvalidFrame);
    for (init, frame, cause) in [
        (true, permission(), Boundary(BoundaryCause::SupplierRequest)),
        (true, response(1, json!({"protocolVersion":2})), invalid),
        (true, response(2, json!({"protocolVersion":1})), Protocol(Fault::WrongTurn)),
        (true, r#"{"id":1,"result":{"protocolVersion":1}}"#.into(), invalid),
        (false, response(2, json!({"sessionId":""})), invalid),
        (false, response(1, json!({"sessionId":ID})), Protocol(Fault::WrongTurn)),
    ] {
        let (transport, mut host) = frames();
        let (session, mut events) = ContainedAntigravity::new(config(transport, catalog())).unwrap();
        let answer = async {
            host.written().await;
            if !init {
                host.feed(response(1, json!({"protocolVersion":1}))).await;
                host.written().await;
            }
            host.feed(frame).await;
        };
        let (result, ()) = bounded("bad setup", async { tokio::join!(session.connect(), answer) }).await;
        assert_eq!(result, Err(ContainedError::Closed { cause }));
        assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }));
        session.finished().await;
        assert!(host.from_session.recv().await.is_none());
    }
}

use chirality_engine_adapters::frames::{FrameError, FrameSink};
use tokio::sync::Notify;

struct Held {
    sink: Arc<dyn FrameSink>,
    method: &'static str,
    release: Notify,
    returned: Notify,
    fail: bool,
}

#[async_trait::async_trait]
impl FrameSink for Held {
    async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
        self.sink.send(frame).await?;
        if serde_json::from_slice::<Value>(frame).unwrap()["method"] == self.method {
            self.release.notified().await;
            self.returned.notify_one();
            if self.fail {
                return Err(FrameError::Ended);
            }
        }
        Ok(())
    }

    async fn close(&self) {
        self.sink.close().await;
    }
}

async fn held(method: &'static str, fail: bool) -> (ContainedAntigravity, NativeEvents, Host, Plane, Arc<Held>) {
    let (mut transport, host) = frames();
    let gate = Arc::new(Held { sink: transport.sink, method, release: Notify::new(), returned: Notify::new(), fail });
    transport.sink = gate.clone();
    let (session, events, host, plane) = open(transport, host).await;
    (session, events, host, plane, gate)
}

#[tokio::test]
async fn a_pending_setup_or_cancel_write_cannot_authorize_a_waiting_prompt() {
    for method in ["session/new", "session/cancel"] {
        let (session, mut events, mut host, plane, _gate) = held(method, false).await;
        if method == "session/cancel" {
            prompt(&session, &mut host, 3).await;
            session.interrupt().await.unwrap();
            assert_eq!(host.written().await["method"], method);
            host.feed_taken(response(3, json!({"stopReason":"cancelled"}))).await;
            assert!(matches!(events.recv().await, Some(ContainedEvent::Notification { method: Method::TurnCompleted, .. })));
        }
        let waiting = session.send_text("still queued");
        tokio::pin!(waiting);
        tokio::select! {
            biased;
            _ = &mut waiting => panic!("writer was occupied"),
            () = tokio::task::yield_now() => {}
        }
        no_authority(&plane, &mut events).await;
        assert!(matches!(waiting.await, Err(ContainedError::Closed { .. })));
        bounded("close blocked writer", session.finished()).await;
        assert!(host.from_session.recv().await.is_none());
    }
}

#[tokio::test]
async fn a_prompt_write_must_succeed_while_the_same_turn_is_still_active() {
    for race in ["stalled", "failed", "cancel", "complete", "close", "success"] {
        let (session, mut events, mut host, plane, gate) = held("session/prompt", race == "failed").await;
        prompt(&session, &mut host, 3).await;
        match race {
            "stalled" => no_authority(&plane, &mut events).await,
            "close" => session.close(),
            _ => {
                if race == "cancel" {
                    bounded("stop before write", session.interrupt()).await.unwrap();
                }
                if race == "complete" {
                    host.feed_taken(response(3, json!({"stopReason":"end_turn"}))).await;
                    assert!(matches!(events.recv().await, Some(ContainedEvent::Notification { method: Method::TurnCompleted, .. })));
                }
                gate.release.notify_one();
                bounded("write returned", gate.returned.notified()).await;
                match race {
                    "failed" => {
                        let cause = TerminationCause::Transport(TransportEnd::OutputClosed);
                        assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }));
                    }
                    "success" => {
                        assert_eq!(plane.call(3, "solve", json!({})).await["result"]["isError"], false);
                        session.close();
                    }
                    _ => {
                        if race == "cancel" {
                            assert_eq!(host.written().await["method"], "session/cancel");
                        }
                        no_authority(&plane, &mut events).await;
                    }
                }
            }
        }
        bounded("session ends", session.finished()).await;
        assert!(host.from_session.recv().await.is_none());
        assert_eq!(plane.post("{}").await.0, 0);
    }
}

#[tokio::test]
async fn a_failed_write_still_classifies_a_waiting_request_without_answering() {
    let (transport, host) = scripted(2, false);
    let (session, mut events) = ContainedAntigravity::new(config(transport, catalog())).unwrap();
    let setup = async {
        host.sent(1).await;
        host.feed(response(1, json!({"protocolVersion":1}))).await;
        let plane = registration(&host.sent(2).await);
        plane.rpc(1, "tools/list", json!({})).await;
        host.feed(response(2, json!({"sessionId":ID}))).await;
    };
    let (connected, ()) = bounded("connect", async { tokio::join!(session.connect(), setup) }).await;
    connected.unwrap();
    host.queue_behind(permission());
    session.send_text("go").await.unwrap();
    let cause = TerminationCause::Boundary(BoundaryCause::SupplierRequest);
    assert_eq!(bounded("request wins", events.recv()).await, Some(ContainedEvent::Closed { cause }));
    session.finished().await;
    assert_eq!(host.taken().len(), 2);
    session.close_with_cause(42);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::External(42)));
}

#[tokio::test]
async fn closing_while_waiting_for_catalog_discovery_interrupts_connect() {
    let (transport, mut host) = frames();
    let (session, _) = ContainedAntigravity::new(config(transport, catalog())).unwrap();
    let discovery = async {
        host.written().await;
        host.feed(response(1, json!({"protocolVersion":1}))).await;
        host.written().await;
        host.feed_taken(response(2, json!({"sessionId":ID}))).await;
        tokio::task::yield_now().await;
        assert!(session.send_text("early").await.is_err());
        session.close();
    };
    let (result, ()) = bounded("discovery", async { tokio::join!(session.connect(), discovery) }).await;
    assert_eq!(result, Err(ContainedError::Closed { cause: TerminationCause::HostClosed }));
    session.finished().await;
}

#[tokio::test]
async fn setup_cannot_succeed_without_discovery() {
    let (transport, mut host) = frames();
    let (session, mut events) = ContainedAntigravity::new(config(transport, catalog())).unwrap();
    let answer = async {
        host.written().await;
        host.feed(response(1, json!({"protocolVersion":1}))).await;
        host.written().await;
        host.feed(response(2, json!({"sessionId":ID}))).await;
    };
    let connect = tokio::time::timeout(WAIT * 2, session.connect());
    let (result, ()) = tokio::join!(connect, answer);
    let cause = TerminationCause::StrictPolicy(PolicyViolation::McpServerStatus);
    assert_eq!(result.unwrap(), Err(ContainedError::Closed { cause }));
    assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }));
    session.finished().await;
}

#[tokio::test]
async fn interrupt_drops_the_in_flight_handler_and_a_late_reply_cannot_end_a_new_turn() {
    use tokio::sync::oneshot;
    let (transport, mut host) = frames();
    let (entered, seen) = oneshot::channel();
    let (alive, dropped) = oneshot::channel::<()>();
    let state = Mutex::new(Some((entered, alive)));
    let observed = Catalog {
        handler: Arc::new(move |call: RawToolCall| {
            let (entered, alive) = state.lock().unwrap().take().unwrap();
            Box::pin(async move {
                let _alive = alive;
                entered.send((call.thread, call.turn, call.project)).unwrap();
                std::future::pending().await
            })
        }),
        ..catalog()
    };
    let (session, mut events) = ContainedAntigravity::new(config(transport, observed)).unwrap();
    let (result, plane) = bounded("ACP setup", async { tokio::join!(session.connect(), setup(&mut host)) }).await;
    result.unwrap();
    let turn = prompt(&session, &mut host, 3).await;
    let request = tokio::spawn(async move { plane.call(11, "solve", json!({})).await });
    assert_eq!(bounded("admission", seen).await.unwrap(), (ThreadId(ID.into()), turn, ProjectId(PROJECT.into())));
    session.interrupt().await.unwrap();
    assert!(bounded("handler dropped", dropped).await.is_err());
    assert_eq!(host.written().await["method"], "session/cancel");
    let answer = bounded("call cancelled", request).await.unwrap();
    assert_eq!(answer["error"]["code"], -32000);
    host.feed_taken(response(3, json!({"stopReason":"cancelled"}))).await;
    assert!(matches!(events.recv().await, Some(ContainedEvent::Notification { method: Method::TurnCompleted, .. })));
    prompt(&session, &mut host, 4).await;
    host.feed_taken(response(3, json!({"stopReason":"end_turn"}))).await;
    let cause = TerminationCause::Protocol(Fault::WrongTurn);
    assert_eq!(events.recv().await, Some(ContainedEvent::Closed { cause }));
    session.finished().await;
}
