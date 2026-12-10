//! Codex in contained mode against a scripted Codex: what each method takes,
//! what each notification does, the transport's ends, and the drain.

mod contained_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chirality_engine_adapters::codex::contained::*;
use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::frames::FrameError;
use chirality_engine_adapters::mcp::Refusal;
use chirality_engine_core::api::TurnId;
use contained_support::*;
use serde_json::{Value, json};

fn invalid(result: Result<impl std::fmt::Debug, ContainedError>) -> &'static str {
    match result {
        Err(ContainedError::Invalid { reason }) => reason,
        other => panic!("{other:?}"),
    }
}

fn cause_of(result: Result<impl std::fmt::Debug, ContainedError>) -> TerminationCause {
    match result {
        Err(ContainedError::Closed { cause }) => cause,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_catalog_call_runs_in_its_turn_and_a_call_after_it_ends_the_session() {
    let (session, mut events, mut host, start) = opened(catalog()).await;
    let plane = Plane::of(&start);
    turn(&session, &mut host, "turn-1").await;
    let answer = plane.call(1, "solve", json!({"x": 1})).await;
    assert_eq!(answer["result"]["content"][0]["text"], r#"solve {"x":1}"#, "{answer}");
    host.note("item/completed", json!({"threadId": THREAD, "turnId": "turn-1", "item": {"id": "c1", "type": "mcpToolCall", "server": NAMESPACE, "tool": "solve"}})).await;
    host.note("turn/completed", json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "completed", "items": []}})).await;
    let mut seen = Vec::new();
    while seen.len() < 2 {
        if let Some(ContainedEvent::Notification { method, activity, .. }) = events.recv().await {
            seen.push((method, activity));
        }
    }
    assert_eq!(seen, [(Method::ItemCompleted, Some(ItemActivity::CatalogToolCall)), (Method::TurnCompleted, None)]);
    let late = plane.call(2, "solve", json!({})).await;
    assert_eq!(late["error"]["code"], -32000, "no call outside a turn: {late}");
    let refused = TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::NoActiveTurn));
    assert_eq!(closed(&mut events).await, refused);
    // A refusal after close raises nothing.
    plane.post(&json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}).to_string()).await;
    assert_eq!(session.terminal_cause(), Some(refused));
    assert!(matches!(events.try_recv(), Err(ContainedError::Closed { .. })), "nothing after Closed");
}

#[tokio::test]
async fn new_keeps_nothing_it_refuses() {
    let refused = |limits: ContainedLimits, namespace: &str, work_dir: &str| {
        let (frames, _host) = frames();
        let mut catalog = catalog();
        catalog.namespace.name = namespace.into();
        invalid(ContainedCodex::new(ContainedConfig { frames, work_dir: work_dir.into(), catalog, limits }).map(drop))
    };
    assert_eq!(refused(ContainedLimits { connections: 0, ..LIMITS }, NAMESPACE, "/w"), "a limit is out of range");
    assert_eq!(refused(LIMITS, "codex", "/w"), "the catalog's namespace is Codex's own, or it has over 64 tools");
    assert_eq!(refused(LIMITS, "chirality", "/w"), "the catalog is not one the tool plane serves");
    assert_eq!(refused(LIMITS, NAMESPACE, "w"), "work_dir is not an absolute UTF-8 path of at most 1,024 bytes");
    assert_eq!(ContainedCodex::max_bytes(&LIMITS), LIMITS.max_bytes());
}

#[tokio::test]
async fn each_method_refuses_what_it_cannot_do_now() {
    let (frames, mut host) = frames();
    let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    assert_eq!(invalid(session.open_thread(&options()).await), "not connected");
    assert_eq!(invalid(session.send_text("go").await), "remote control is not disabled");
    assert_eq!(invalid(session.interrupt().await), "no open thread");
    let connect = async {
        let request = host.reply(json!({})).await;
        assert_eq!(request["params"]["clientInfo"]["name"], "chirality-contained");
        assert_eq!(request["params"]["capabilities"], json!({"experimentalApi": true}));
    };
    let (connected, ()) = tokio::join!(session.connect(), connect);
    connected.unwrap();
    assert_eq!(invalid(session.connect().await), "connect was called");
    assert_eq!(host.written().await, json!({"method": "initialized"}));
    host.note("remoteControl/status/changed", json!({"status": "disabled"})).await;
    assert_eq!(events.recv().await, Some(ContainedEvent::RemoteControl { status: RemoteControl::Disabled }));
    assert_eq!(session.remote_control(), Some(RemoteControl::Disabled));
    assert_eq!(invalid(session.send_text("go").await), "no open thread");
    let open = async {
        let start = host.written().await;
        host.feed(json!({"id": start["id"], "result": {"thread": {"id": THREAD, "ephemeral": true, "environments": [{}, {}]},
            "approvalPolicy": "never", "sandbox": {"type": "readOnly", "networkAccess": false}, "model": "m", "modelProvider": "p", "cwd": "/scratch/work"}}).to_string()).await;
    };
    let options = ThreadOptions { model: Some("m".into()), provider: Some("p".into()), base_instructions: Some("Be brief.".into()), ..options() };
    let (opened, ()) = tokio::join!(session.open_thread(&options), open);
    let opened = opened.unwrap();
    assert_eq!((opened.approval_policy, opened.sandbox_type, opened.network_access), (Reported::Value("never".into()), Reported::Value("readOnly".into()), Reported::Value(false)));
    assert_eq!((opened.environments, opened.model, opened.cwd), (Reported::Value(2), Reported::Value("m".into()), Reported::Value("/scratch/work".into())));
    assert_eq!(invalid(session.open_thread(&options).await), "open_thread was called");
    assert_eq!(invalid(session.interrupt().await), "no turn runs");
    assert_eq!(invalid(session.send_text(&"x".repeat(140_000)).await), "the frame is over 131,071 bytes");
    turn(&session, &mut host, "turn-1").await;
    assert_eq!(invalid(session.send_text("again").await), "a turn runs");
    // An interrupt whose caller gives up once it is sent, then its turn ends before its reply.
    let interrupt = {
        let mut stop = std::pin::pin!(session.interrupt());
        let written = host.from_session.recv();
        tokio::pin!(written);
        tokio::select! {
            biased;
            frame = &mut written => serde_json::from_slice::<Value>(&frame.unwrap()).unwrap(),
            _ = &mut stop => panic!("the interrupt was answered"),
        }
    };
    assert_eq!(interrupt["method"], "turn/interrupt");
    host.feed_taken(json!({"method": "turn/completed", "params": {"threadId": THREAD, "turn": {"id": "turn-1", "status": "interrupted"}}}).to_string()).await;
    assert_eq!(invalid(session.send_text("go").await), "a request is in flight");
    host.feed_taken(json!({"id": interrupt["id"], "result": {}}).to_string()).await;
    // The same method twice at once.
    let reply = async {
        let start = host.written().await;
        assert_eq!(invalid(session.send_text("twice").await), "already in flight");
        host.feed(json!({"id": start["id"], "result": {"turn": {"id": "turn-2", "status": "inProgress"}}}).to_string()).await;
    };
    let (started, ()) = tokio::join!(session.send_text("go"), reply);
    assert_eq!(started.unwrap(), TurnId("turn-2".into()));
    drop(session);
    assert_eq!(closed(&mut events).await, TerminationCause::HostClosed, "dropping the session closes it");
}

#[tokio::test]
async fn codexs_refusals_reach_their_callers() {
    let (frames, mut host) = frames();
    let (session, _events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    let refuse = async {
        let request = host.written().await;
        host.feed(json!({"id": request["id"], "error": {"code": -32600, "message": "not \"now\""}}).to_string()).await;
    };
    let (connected, ()) = tokio::join!(session.connect(), refuse);
    assert_eq!(connected, Err(ContainedError::Supplier { code: -32600, message: "not \"now\"".into() }));
    assert_eq!(format!("{}", connected.unwrap_err()), "the supplier refused (-32600): not \"now\"");

    let (session, mut events, mut host, _) = opened(catalog()).await;
    let refuse = async {
        let request = host.written().await;
        host.feed(json!({"id": request["id"], "error": {"code": -1, "message": "busy"}}).to_string()).await;
    };
    let (started, ()) = tokio::join!(session.send_text("go"), refuse);
    assert_eq!(started, Err(ContainedError::Supplier { code: -1, message: "busy".into() }));
    turn(&session, &mut host, "turn-1").await;
    let refuse = async {
        let request = host.written().await;
        host.feed(json!({"id": request["id"], "error": {"code": -2, "message": "no"}}).to_string()).await;
    };
    let (stopped, ()) = tokio::join!(session.interrupt(), refuse);
    assert_eq!(stopped, Err(ContainedError::Supplier { code: -2, message: "no".into() }));
    // A reply that is no reply to anything in flight breaks the protocol.
    host.feed(json!({"id": 99, "result": {}}).to_string()).await;
    assert_eq!(closed(&mut events).await, TerminationCause::Protocol(Fault::InvalidFrame));
    assert_eq!(format!("{}", ContainedError::Closed { cause: TerminationCause::HostClosed }), "the contained session is closed");
    assert_eq!(format!("{}", ContainedError::Invalid { reason: "x" }), "invalid: x");
}

/// Each frame, fed in the first turn, ends the session with its cause.
async fn ends(frame: Value, cause: TerminationCause) {
    let (session, mut events, mut host, _) = opened(catalog()).await;
    turn(&session, &mut host, "turn-1").await;
    host.feed(frame.to_string()).await;
    assert_eq!(closed(&mut events).await, cause, "{frame}");
    the_hosts_cause_wins(&session);
}

fn the_hosts_cause_wins(session: &ContainedCodex) {
    session.close_with_cause(3);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::External(3)));
}

#[tokio::test]
async fn each_notification_outside_the_catalog_policy_ends_the_session() {
    let held = |params: Value| params;
    let policy = TerminationCause::StrictPolicy;
    let cases = [
        (json!({"method": "turn/started", "params": {"threadId": "other", "turn": {"id": "t", "status": "inProgress"}}}), policy(PolicyViolation::Unheld)),
        (json!({"method": "thread/closed", "params": held(json!({"threadId": THREAD}))}), policy(PolicyViolation::ThreadClosed)),
        (json!({"method": "thread/status/changed", "params": {"threadId": THREAD, "status": {"type": "systemError"}}}), policy(PolicyViolation::ThreadStatus)),
        (json!({"method": "warning", "params": {"threadId": THREAD, "message": "w"}}), policy(PolicyViolation::Warning)),
        (json!({"method": "configWarning", "params": {"message": "w"}}), policy(PolicyViolation::ConfigWarning)),
        (json!({"method": "error", "params": {"threadId": THREAD, "turnId": "turn-1", "willRetry": false}}), policy(PolicyViolation::Error)),
        (json!({"method": "mcpServer/startupStatus/updated", "params": {"threadId": THREAD, "name": NAMESPACE, "status": "failed"}}), policy(PolicyViolation::McpServerStatus)),
        (json!({"method": "mcpServer/startupStatus/updated", "params": {"threadId": THREAD, "name": "other", "status": "ready"}}), policy(PolicyViolation::McpServerStatus)),
        (json!({"method": "mcpServer/startupStatus/updated", "params": {"threadId": THREAD, "status": "ready"}}), policy(PolicyViolation::Unmapped)),
        (json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": "turn-1", "item": {"type": "agentMessage"}}}), policy(PolicyViolation::Unmapped)),
        (json!({"method": "item/agentMessage/delta", "params": {"threadId": THREAD, "turnId": "turn-1"}}), policy(PolicyViolation::Unmapped)),
        (json!({"method": "error", "params": {"threadId": THREAD, "turnId": "turn-1"}}), policy(PolicyViolation::Unmapped)),
        (json!({"method": "turn/started", "params": {"threadId": THREAD, "turn": {"id": "turn-1"}}}), policy(PolicyViolation::Unmapped)),
        (json!({"method": "thread/status/changed", "params": {"threadId": THREAD, "status": {}}}), policy(PolicyViolation::Unmapped)),
        (json!({"method": "thread/tokenUsage/updated", "params": {"threadId": THREAD}}), policy(PolicyViolation::Unmapped)),
        (json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": "turn-9", "item": {"id": "i", "type": "agentMessage"}}}), TerminationCause::Protocol(Fault::WrongTurn)),
        (json!({"method": "turn/completed", "params": {"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress"}}}), TerminationCause::Protocol(Fault::InvalidFrame)),
        (json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": "turn\u{1}", "item": {"id": "i", "type": "agentMessage"}}}), TerminationCause::Protocol(Fault::InvalidFrame)),
        (json!({"method": "remoteControl/status/changed", "params": {"status": "connecting"}}), TerminationCause::Boundary(BoundaryCause::RemoteControlNotDisabled)),
        (json!({"id": 5, "method": "item/tool/requestUserInput", "params": {"threadId": THREAD}}), TerminationCause::Boundary(BoundaryCause::SupplierRequest)),
        (json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": "turn-1", "item": {"id": "i", "type": "dynamicToolCall"}}}), TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool)),
    ];
    for (frame, cause) in cases {
        ends(frame, cause).await;
    }
}

#[tokio::test]
async fn what_the_catalog_policy_lets_through_is_told_in_order() {
    let (session, mut events, mut host, _) = opened(catalog()).await;
    let mut told = Vec::new();
    for (method, params) in [("thread/started", json!({"thread": {"id": THREAD}})), ("mcpServer/startupStatus/updated", json!({"threadId": THREAD, "name": NAMESPACE, "status": "starting"})), ("account/rateLimits/updated", json!({}))] {
        host.note(method, params).await;
        let Some(ContainedEvent::Notification { method, status, .. }) = events.recv().await else { panic!() };
        told.push((method, status));
    }
    turn(&session, &mut host, "turn-1").await;
    for (method, params) in [
        ("thread/status/changed", json!({"threadId": THREAD, "status": {"type": "active"}})),
        ("turn/started", json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress", "items": []}})),
        ("item/reasoning/summaryTextDelta", json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "r"})),
        ("item/reasoning/summaryPartAdded", json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "r"})),
        ("item/reasoning/textDelta", json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "r"})),
        ("item/agentMessage/delta", json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "m", "delta": "hi"})),
        ("error", json!({"threadId": THREAD, "turnId": "turn-1", "willRetry": true})),
        ("thread/tokenUsage/updated", json!({"threadId": THREAD, "turnId": "turn-1"})),
        ("configWarning", json!({"threadId": null})),
    ] {
        host.note(method, params).await;
        // Unread events go with the session when it closes: each is read as it comes.
        match events.recv().await.unwrap() {
            ContainedEvent::Notification { method, status, .. } => told.push((method, status)),
            ContainedEvent::Closed { cause } => {
                assert_eq!(cause, TerminationCause::StrictPolicy(PolicyViolation::ConfigWarning));
                break;
            }
            other => panic!("{other:?}"),
        }
    }
    let s = |t: &str| Some(t.to_owned());
    assert_eq!(told, [
        (Method::ThreadStarted, None),
        (Method::McpServerStatus, s("starting")),
        (Method::RateLimits, None),
        (Method::ThreadStatus, s("active")),
        (Method::TurnStarted, s("inProgress")),
        (Method::ReasoningSummaryDelta, None),
        (Method::ReasoningSummaryPart, None),
        (Method::ReasoningDelta, None),
        (Method::AgentMessageDelta, None),
        (Method::Retrying, None),
        (Method::TokenUsage, None),
    ]);
    // `json` is the parameters as sent, and `{}` when there are none.
    let (session, mut events, host, _) = opened(catalog()).await;
    host.feed(r#"{"method":"account/rateLimits/updated"}"#).await;
    assert!(matches!(events.recv().await, Some(ContainedEvent::Notification { json, .. }) if json == "{}"));
    drop(session);
}

#[tokio::test]
async fn the_transports_ends_each_end_the_session() {
    for (end, cause) in [
        (FrameError::TooLong, TerminationCause::Protocol(Fault::OverBudget)),
        (FrameError::Io(std::io::Error::other("gone")), TerminationCause::Transport(TransportEnd::InputEnded)),
        (FrameError::Ended, TerminationCause::Transport(TransportEnd::InputEnded)),
    ] {
        let (frames, host) = scripted(8, false);
        let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
        let connect = tokio::spawn(async move { session.connect().await.map(|()| drop(session)) });
        host.sent(1).await;
        host.fail(end).await;
        assert_eq!(closed(&mut events).await, cause);
        assert_eq!(cause_of(connect.await.unwrap()), cause);
    }
    // A frame that is not UTF-8, and one over the frame in hand.
    for (frame, cause) in [(vec![0xff, 0xfe], Fault::InvalidFrame), (Vec::with_capacity(256 * 1024), Fault::OverBudget)] {
        let (frames, host) = scripted(8, false);
        let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
        let connect = tokio::spawn(async move { session.connect().await.map(|()| drop(session)) });
        host.sent(1).await;
        host.to_session.send(Ok(frame)).await.unwrap();
        assert_eq!(closed(&mut events).await, TerminationCause::Protocol(cause));
        drop(connect.await);
    }
}

#[tokio::test]
async fn a_frame_the_supplier_does_not_take_ends_the_session_and_close_ends_a_waiting_send() {
    // `initialize` taken, `initialized` refused.
    let (frames, host) = scripted(1, false);
    let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    let session = Arc::new(session);
    let connect = tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    });
    let initialize = host.sent(1).await;
    host.feed(json!({"id": initialize["id"], "result": {}}).to_string()).await;
    let output = TerminationCause::Transport(TransportEnd::OutputClosed);
    // The reply may be read first, or the end of the supplier's input.
    let connected = connect.await.unwrap();
    assert!(connected.is_ok() || connected == Err(ContainedError::Closed { cause: output }), "{connected:?}");
    assert_eq!(closed(&mut events).await, output);
    tokio::time::timeout(Duration::from_secs(5), session.finished()).await.expect("finished");

    // A send that never completes, then the host closes.
    let (frames, _host) = scripted(0, true);
    let (session, _events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    let session = Arc::new(session);
    let connect = tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    session.close();
    assert_eq!(cause_of(connect.await.unwrap()), TerminationCause::HostClosed);
    tokio::time::timeout(Duration::from_secs(5), session.finished()).await.expect("a waiting send ends with the session");
}

/// The host stops taking frames while Codex's are queued and not yet read:
/// they are classified before the cause is latched.
async fn drained(queued: Vec<String>) -> TerminationCause {
    let (frames, host) = scripted(3, false);
    let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    let session = Arc::new(session);
    let connect = tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    });
    let initialize = host.sent(1).await;
    host.feed(json!({"id": initialize["id"], "result": {}}).to_string()).await;
    connect.await.unwrap().unwrap();
    host.feed(json!({"method": "remoteControl/status/changed", "params": {"status": "disabled"}}).to_string()).await;
    let open = tokio::spawn({
        let session = session.clone();
        async move { session.open_thread(&options()).await.map(drop) }
    });
    let start = host.sent(3).await;
    host.feed(json!({"id": start["id"], "result": {"thread": {"id": THREAD}}}).to_string()).await;
    open.await.unwrap().unwrap();
    // Codex's frames, sent and not yet read when the host stops taking frames.
    for frame in &queued {
        host.queue_behind(frame.clone());
    }
    // The next frame written is refused: the session closes and drains.
    let sent = session.send_text("go").await;
    assert_eq!(host.sink.refused.load(Ordering::SeqCst), 1, "the send was tried and refused");
    let cause = closed(&mut events).await;
    assert_eq!(cause_of(sent), cause);
    let left = host.behind.lock().unwrap().len();
    // Every frame up to one nothing from Codex outranks is read.
    let read = queued.iter().position(|f| f.contains("requestUserInput")).map_or(queued.len(), |at| at + 1);
    assert_eq!(left, queued.len() - read, "{queued:?}");
    cause
}

#[tokio::test]
async fn the_drain_classifies_what_codex_sent_before_the_pipe_ended() {
    let item = |kind: &str| json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": "t", "item": {"id": "i", "type": kind}}}).to_string();
    let output = TerminationCause::Transport(TransportEnd::OutputClosed);
    assert_eq!(drained(vec![]).await, output, "nothing queued");
    assert_eq!(drained(vec![r#"{"method":"account/rateLimits/updated"}"#.into()]).await, output, "only harmless frames");
    assert_eq!(drained(vec![r#"{"method":"x/unknown"}"#.into()]).await, TerminationCause::StrictPolicy(PolicyViolation::Unmapped));
    // The highest found: a boundary behind a policy end, and nothing after it is read.
    let boundary = json!({"id": 1, "method": "item/tool/requestUserInput"}).to_string();
    assert_eq!(drained(vec![r#"{"method":"x/unknown"}"#.into(), boundary.clone(), "{".into()]).await, TerminationCause::Boundary(BoundaryCause::SupplierRequest));
    assert_eq!(drained(vec!["{".into(), item("agentMessage")]).await, TerminationCause::Protocol(Fault::InvalidFrame), "the first of equal rank stays");
}

/// What the tool plane refuses once the host has closed the session raises
/// nothing: the host's close stays the cause.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_after_the_hosts_close_raises_nothing() {
    let (session, mut events, _host, start) = opened(catalog()).await;
    let plane = Plane::of(&start);
    session.close();
    let mut answered = 0;
    for id in 0..20 {
        let (status, _) = plane.post(&json!({"jsonrpc": "2.0", "id": id, "method": "resources/list"}).to_string()).await;
        answered += usize::from(status == 200);
    }
    assert_eq!(closed(&mut events).await, TerminationCause::HostClosed);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::HostClosed), "{answered} refused after close");
}
