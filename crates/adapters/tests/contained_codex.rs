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
use chirality_engine_core::api::{ProjectId, TurnId};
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
        let Some(ContainedEvent::Notification { method, activity, .. }) = bounded("the next session event", events.recv()).await else { panic!("expected the item and turn notifications") };
        seen.push((method, activity));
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
    let refused_with = |limits: ContainedLimits, namespace: &str, work_dir: &str, project: &str| {
        let (frames, _host) = frames();
        let mut catalog = catalog();
        catalog.namespace.name = namespace.into();
        invalid(ContainedCodex::new(ContainedConfig { frames, work_dir: work_dir.into(), catalog, limits, project: ProjectId(project.into()) }).map(drop))
    };
    let refused = |limits: ContainedLimits, namespace: &str, work_dir: &str| refused_with(limits, namespace, work_dir, PROJECT);
    assert_eq!(refused_with(LIMITS, NAMESPACE, "/w", ""), "the project is empty or over 256 bytes");
    assert_eq!(refused_with(LIMITS, NAMESPACE, "/w", &"p".repeat(257)), "the project is empty or over 256 bytes");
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
    assert_eq!(invalid(bounded("thread/start refused before connect", session.open_thread(&options())).await), "not connected");
    assert_eq!(invalid(session.send_text("go").await), "remote control is not disabled");
    assert_eq!(invalid(session.interrupt().await), "no open thread");
    let connect = async {
        let request = host.reply(json!({})).await;
        assert_eq!(request["params"]["clientInfo"]["name"], "chirality-contained");
        assert_eq!(request["params"]["capabilities"], json!({"experimentalApi": true}));
    };
    let (connected, ()) = tokio::join!(bounded("connect completes", session.connect()), connect);
    connected.unwrap();
    assert_eq!(invalid(session.connect().await), "connect was called");
    assert_eq!(host.written().await, json!({"method": "initialized"}));
    host.note("remoteControl/status/changed", json!({"status": "disabled"})).await;
    assert_eq!(bounded("the next session event", events.recv()).await, Some(ContainedEvent::RemoteControl { status: RemoteControl::Disabled }));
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
        let written = bounded("the interrupt frame", host.from_session.recv());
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
    let (connected, ()) = tokio::join!(bounded("connect completes", session.connect()), refuse);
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
        let Some(ContainedEvent::Notification { method, status, .. }) = bounded("the next session event", events.recv()).await else { panic!() };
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
        match bounded("the next session event", events.recv()).await.unwrap() {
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
    assert!(matches!(bounded("the next session event", events.recv()).await, Some(ContainedEvent::Notification { json, .. }) if json == "{}"));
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
        assert_eq!(cause_of(bounded("connect completes", connect).await.unwrap()), cause);
    }
    // A frame that is not UTF-8, and one over the frame in hand.
    for (frame, cause) in [(vec![0xff, 0xfe], Fault::InvalidFrame), (Vec::with_capacity(256 * 1024), Fault::OverBudget)] {
        let (frames, host) = scripted(8, false);
        let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
        let connect = tokio::spawn(async move { session.connect().await.map(|()| drop(session)) });
        host.sent(1).await;
        host.to_session.send(Ok(frame)).await.unwrap();
        assert_eq!(closed(&mut events).await, TerminationCause::Protocol(cause));
        drop(bounded("connect completes", connect).await);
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
    let connected = bounded("connect completes", connect).await.unwrap();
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
    assert_eq!(cause_of(bounded("connect completes", connect).await.unwrap()), TerminationCause::HostClosed);
    tokio::time::timeout(Duration::from_secs(5), session.finished()).await.expect("a waiting send ends with the session");
}

/// In a queue for [`drained`], a line too long to be a frame.
const TOO_LONG: &str = "<too long>";
/// In a queue for [`drained`], the source's end.
const ENDED: &str = "<ended>";

/// The host stops taking frames while Codex's are queued and not yet read:
/// they are classified before the cause is latched.
/// The cause and how many queued frames were left unread, the source's
/// ready count `report`ed as the test sets it.
async fn drain_with(queued: &[String], report: Option<Option<usize>>) -> (TerminationCause, usize) {
    let (frames, host) = scripted(3, false);
    let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    let session = Arc::new(session);
    let connect = tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    });
    let initialize = host.sent(1).await;
    host.feed(json!({"id": initialize["id"], "result": {}}).to_string()).await;
    bounded("connect completes", connect).await.unwrap().unwrap();
    host.feed(json!({"method": "remoteControl/status/changed", "params": {"status": "disabled"}}).to_string()).await;
    let open = tokio::spawn({
        let session = session.clone();
        async move { session.open_thread(&options()).await.map(drop) }
    });
    let start = host.sent(3).await;
    host.feed(json!({"id": start["id"], "result": {"thread": {"id": THREAD}}}).to_string()).await;
    bounded("thread/start completes", open).await.unwrap().unwrap();
    // Codex's frames, sent and not yet read when the host stops taking frames.
    *host.report.lock().unwrap() = report;
    for frame in queued {
        match frame.as_str() {
            TOO_LONG => host.fail_behind(FrameError::TooLong),
            ENDED => host.fail_behind(FrameError::Ended),
            _ => host.queue_behind(frame.clone()),
        }
    }
    // The next frame written is refused: the session closes and drains.
    let sent = session.send_text("go").await;
    assert_eq!(host.sink.refused.load(Ordering::SeqCst), 1, "the send was tried and refused");
    let cause = closed(&mut events).await;
    assert_eq!(cause_of(sent), cause);
    let left = host.behind.lock().unwrap().len();
    (cause, left)
}

async fn drained(queued: Vec<String>) -> TerminationCause {
    let (cause, left) = drain_with(&queued, None).await;
    // Every frame up to one nothing from Codex outranks is read.
    let read = queued.iter().position(|f| f.contains("requestUserInput") || f == ENDED).map_or(queued.len(), |at| at + 1);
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

/// Connected, remote control `Disabled`, no thread yet.
async fn connected() -> (ContainedCodex, ContainedEvents, Host) {
    let (frames, mut host) = frames();
    let (session, events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    let connect = async {
        host.reply(json!({})).await;
        host.written().await;
    };
    let (connected, ()) = tokio::join!(bounded("connect completes", session.connect()), connect);
    connected.unwrap();
    host.note("remoteControl/status/changed", json!({"status": "disabled"})).await;
    (session, events, host)
}

/// `open_thread`, answered with `answer` (a `result` or an `error`).
async fn opened_with(session: &ContainedCodex, host: &mut Host, answer: Value) -> Result<OpenedThread, ContainedError> {
    let reply = async {
        let start = host.written().await;
        let mut frame = answer;
        frame["id"] = start["id"].clone();
        host.feed(frame.to_string()).await;
    };
    let options = options();
    tokio::join!(session.open_thread(&options), reply).0
}

#[tokio::test]
async fn nothing_is_called_once_the_session_has_closed() {
    let (frames, _host) = frames();
    let (session, _events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    session.close();
    assert_eq!(cause_of(session.connect().await), TerminationCause::HostClosed);
    assert_eq!(cause_of(session.open_thread(&options()).await), TerminationCause::HostClosed);
}

#[tokio::test]
async fn a_thread_codex_refuses_is_the_supplier_s_error_and_odd_facts_are_other() {
    let (session, _events, mut host) = connected().await;
    let refused = opened_with(&session, &mut host, json!({"error": {"code": -32600, "message": "no"}})).await;
    assert!(matches!(refused, Err(ContainedError::Supplier { code: -32600, ref message }) if message == "no"), "{refused:?}");
    let (session, _events, mut host) = connected().await;
    let odd = json!({"result": {"thread": {"id": THREAD}, "approvalPolicy": "sometimes", "sandbox": 5}});
    let opened = opened_with(&session, &mut host, odd).await.unwrap();
    assert!(matches!(opened.approval_policy, Reported::Other), "an approval policy Codex does not report");
    assert!(matches!(opened.sandbox_type, Reported::Other), "a sandbox that is not an object");
    assert!(matches!(opened.network_access, Reported::Other));
}

#[tokio::test]
async fn a_turn_started_reply_not_in_progress_is_a_fault() {
    let (session, mut events, mut host, _) = opened(catalog()).await;
    let reply = async {
        let start = host.written().await;
        host.feed(json!({"id": start["id"], "result": {"turn": {"id": "t", "status": "completed"}}}).to_string()).await;
    };
    let (started, ()) = tokio::join!(session.send_text("go"), reply);
    assert_eq!(cause_of(started), TerminationCause::Protocol(Fault::InvalidFrame));
    assert_eq!(closed(&mut events).await, TerminationCause::Protocol(Fault::InvalidFrame));
}

/// Codex may tell a turn, and even end it, before it answers `turn/start`:
/// that turn alone is admitted, and it is not running once answered.
#[tokio::test]
async fn a_turn_told_before_its_start_is_answered_is_the_one_admitted() {
    let (session, mut events, mut host, _) = opened(catalog()).await;
    let early = async {
        let start = host.written().await;
        let turn = |status: &str| json!({"threadId": THREAD, "turn": {"id": "t", "status": status, "items": []}});
        host.note("turn/started", turn("inProgress")).await;
        host.note("item/agentMessage/delta", json!({"threadId": THREAD, "turnId": "t", "itemId": "m", "delta": "hi"})).await;
        host.note("turn/completed", turn("completed")).await;
        host.feed(json!({"id": start["id"], "result": {"turn": {"id": "t", "status": "inProgress", "items": []}}}).to_string()).await;
    };
    let (started, ()) = tokio::join!(bounded("turn/start after the early events", session.send_text("go")), early);
    assert_eq!(started.unwrap(), TurnId("t".into()));
    let mut told = Vec::new();
    for _ in 0..3 {
        let Some(ContainedEvent::Notification { method, .. }) = bounded("the next session event", events.recv()).await else { panic!() };
        told.push(method);
    }
    assert_eq!(told, [Method::TurnStarted, Method::AgentMessageDelta, Method::TurnCompleted]);
    assert_eq!(invalid(session.interrupt().await), "no turn runs");
    // A second new turn while one is being started is not admitted.
    let second = async {
        host.written().await;
        host.note("turn/started", json!({"threadId": THREAD, "turn": {"id": "u", "status": "inProgress", "items": []}})).await;
        host.note("turn/started", json!({"threadId": THREAD, "turn": {"id": "v", "status": "inProgress", "items": []}})).await;
    };
    let (started, ()) = tokio::join!(bounded("turn/start after conflicting turns", session.send_text("again")), second);
    assert_eq!(cause_of(started), TerminationCause::Protocol(Fault::WrongTurn));
}

/// A call made while the writer is out waits for it to come back.
#[tokio::test]
async fn a_call_waits_for_the_writer_another_call_has_out() {
    let (session, _events, mut host, _) = opened(catalog()).await;
    let (started, ()) = tokio::join!(session.send_text("go"), async {
        assert_eq!(invalid(session.interrupt().await), "no turn runs", "checked once the writer is back");
        let start = host.written().await;
        assert_eq!(start["method"], "turn/start");
        host.feed(json!({"id": start["id"], "result": {"turn": {"id": "t", "status": "inProgress", "items": []}}}).to_string()).await;
    });
    assert_eq!(started.unwrap(), TurnId("t".into()));
}

/// Replies Codex sent before its pipe ended are classified, and fill no slot.
#[tokio::test]
async fn replies_codex_sent_before_its_pipe_ended_are_classified() {
    let output = TerminationCause::Transport(TransportEnd::OutputClosed);
    // `turn/start` is the session's third request.
    let started = json!({"id": 3, "result": {"turn": {"id": "t", "status": "inProgress", "items": []}}}).to_string();
    assert_eq!(drained(vec![started]).await, output);
    // `thread/start` refused by the sink, its reply already queued.
    let (frames, host) = scripted(2, false);
    let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    let session = Arc::new(session);
    let connect = tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    });
    let initialize = host.sent(1).await;
    host.feed(json!({"id": initialize["id"], "result": {}}).to_string()).await;
    bounded("connect completes", connect).await.unwrap().unwrap();
    host.queue_behind(json!({"id": 2, "result": {"thread": {"id": THREAD}}}).to_string());
    assert_eq!(cause_of(session.open_thread(&options()).await), output);
    assert_eq!(closed(&mut events).await, output);
    assert!(host.behind.lock().unwrap().is_empty(), "the reply was read");
}

#[tokio::test]
async fn a_turn_or_turn_status_that_does_not_decode_is_unmapped() {
    let unmapped = TerminationCause::StrictPolicy(PolicyViolation::Unmapped);
    ends(json!({"method": "item/agentMessage/delta", "params": {"threadId": THREAD, "turnId": 5, "itemId": "m"}}), unmapped).await;
    ends(json!({"method": "turn/started", "params": {"threadId": THREAD, "turn": {"id": "turn-1", "status": 5}}}), unmapped).await;
}

#[tokio::test]
async fn a_turn_start_answered_with_another_turn_than_codex_told_is_a_fault() {
    let (session, _events, mut host, _) = opened(catalog()).await;
    let early = async {
        let start = host.written().await;
        host.note("turn/started", json!({"threadId": THREAD, "turn": {"id": "t", "status": "inProgress", "items": []}})).await;
        host.feed(json!({"id": start["id"], "result": {"turn": {"id": "u", "status": "inProgress", "items": []}}}).to_string()).await;
    };
    let (started, ()) = tokio::join!(session.send_text("go"), early);
    assert_eq!(cause_of(started), TerminationCause::Protocol(Fault::WrongTurn));
}

/// Polls `call` once: it writes its request and waits in its slot.
async fn polled_once<F: std::future::Future>(call: std::pin::Pin<&mut F>) {
    tokio::select! {
        biased;
        _ = call => panic!("the call waits for its reply"),
        () = std::future::ready(()) => {}
    }
}

/// A caller that gives up once its reply has arrived frees the method's slot.
#[tokio::test]
async fn a_reply_its_caller_gave_up_on_frees_the_slot() {
    let (session, _events, mut host) = connected().await;
    {
        let options = options();
        let mut open = std::pin::pin!(session.open_thread(&options));
        polled_once(open.as_mut()).await;
        let start = host.written().await;
        host.feed_taken(json!({"id": start["id"], "result": {"thread": {"id": THREAD}}}).to_string()).await;
    }
    // Nothing is in flight: the thread is held and a turn starts.
    let reply = async {
        let start = host.written().await;
        host.feed(json!({"id": start["id"], "result": {"turn": {"id": "t", "status": "inProgress", "items": []}}}).to_string()).await;
    };
    let started = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(session.send_text("go"), reply).0 });
    assert_eq!(started.await.expect("nothing was left in flight").unwrap(), TurnId("t".into()));
}

/// A caller that gives up after the session closed leaves nothing behind.
#[tokio::test]
async fn a_caller_that_gives_up_after_close_leaves_nothing_behind() {
    let (session, _events, mut host) = connected().await;
    {
        let options = options();
        let mut open = std::pin::pin!(session.open_thread(&options));
        polled_once(open.as_mut()).await;
        host.written().await;
        session.close();
    }
    assert_eq!(session.terminal_cause(), Some(TerminationCause::HostClosed));
    tokio::time::timeout(Duration::from_secs(5), session.finished()).await.expect("finished");
}

/// Each admitted call runs under the project the host configured.
#[tokio::test]
async fn a_call_runs_under_the_configured_project() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut catalog = catalog();
    let record = seen.clone();
    catalog.handler = Arc::new(move |call: chirality_engine_adapters::mcp::RawToolCall| {
        record.lock().unwrap().push(call.project.clone());
        Box::pin(async { chirality_engine_core::api::ToolOutput::text("done") })
    });
    let (session, _events, mut host, start) = opened(catalog).await;
    turn(&session, &mut host, "turn-1").await;
    let answer = Plane::of(&start).call(2, "solve", json!({})).await;
    assert_eq!(answer["result"]["content"][0]["text"], "done", "{answer}");
    assert_eq!(*seen.lock().unwrap(), [ProjectId(PROJECT.into())]);
}

/// Set when the handler's future is dropped.
struct Dropped(Arc<std::sync::atomic::AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A Stop cancels the running calls at once: a pending handler is dropped
/// once Codex answers the interrupt, before it ends the turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_cancels_the_running_calls_before_the_turn_ends() {
    let (entered, dropped) = (Arc::new(std::sync::atomic::AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let mut catalog = catalog();
    let (seen, gone) = (entered.clone(), dropped.clone());
    catalog.handler = Arc::new(move |_| {
        seen.store(true, Ordering::SeqCst);
        let held = Dropped(gone.clone());
        Box::pin(async move {
            let _held = held;
            std::future::pending().await
        })
    });
    let (session, _events, mut host, start) = opened(catalog).await;
    turn(&session, &mut host, "turn-1").await;
    let plane = Plane::of(&start);
    let call = tokio::spawn(async move { plane.call(2, "solve", json!({})).await });
    while !entered.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
    let (stopped, ()) = tokio::join!(session.interrupt(), async {
        host.reply(json!({})).await;
    });
    stopped.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !dropped.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the pending handler is dropped at the Stop");
    let answer = tokio::time::timeout(Duration::from_secs(5), call).await.expect("answered").unwrap();
    assert_eq!(answer["error"]["code"], -32000, "{answer}");
    assert_eq!(session.terminal_cause(), None, "a cancelled call is no refusal");
}

/// A line too long to be a frame, read in the drain, is over budget, as it
/// is when read before: the pipe's end does not hide it.
#[tokio::test]
async fn a_frame_too_long_in_the_drain_is_over_budget() {
    assert_eq!(drained(vec![TOO_LONG.into()]).await, TerminationCause::Protocol(Fault::OverBudget));
}

/// The drain reads every frame the source has ready, however many.
#[tokio::test]
async fn the_drain_reads_every_ready_frame() {
    let mut queued = vec![r#"{"method":"account/rateLimits/updated"}"#.to_string(); 300];
    queued.push(json!({"method": "warning", "params": {"threadId": THREAD, "message": "w"}}).to_string());
    assert_eq!(drained(queued).await, TerminationCause::StrictPolicy(PolicyViolation::Warning));
}

/// Closed before `connect`, the session ends the supplier's input even while
/// the host still holds its sink.
#[tokio::test]
async fn a_close_before_connect_ends_the_suppliers_input() {
    let (frames, mut host) = frames();
    let kept = frames.sink.clone();
    let (session, _events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    session.close();
    tokio::time::timeout(Duration::from_secs(5), session.finished()).await.expect("finished");
    let ended = tokio::time::timeout(Duration::from_secs(5), host.from_session.recv()).await.expect("the input ended");
    assert!(ended.is_none());
    drop(kept);
}

/// A sink whose close yields once before it ends the supplier's input.
struct Yielding(Arc<dyn chirality_engine_adapters::frames::FrameSink>);

#[async_trait::async_trait]
impl chirality_engine_adapters::frames::FrameSink for Yielding {
    async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
        self.0.send(frame).await
    }

    async fn close(&self) {
        tokio::task::yield_now().await;
        self.0.close().await;
    }
}

/// Closed on a thread with no runtime, the session leaves ending the
/// supplier's input to `finished`, which does not resolve before it has.
#[test]
fn a_close_outside_a_runtime_is_ended_before_finished_resolves() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (session, events, mut host, kept) = runtime.block_on(async {
        let (mut frames, host) = frames();
        let kept = frames.sink.clone();
        frames.sink = Arc::new(Yielding(kept.clone()));
        let (session, events) = ContainedCodex::new(config(frames, catalog())).unwrap();
        (Arc::new(session), events, host, kept)
    });
    let closing = session.clone();
    std::thread::spawn(move || closing.close()).join().unwrap();
    assert!(matches!(host.from_session.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)), "not yet ended");
    runtime.block_on(async { tokio::time::timeout(Duration::from_secs(5), session.finished()).await.expect("finished") });
    assert!(matches!(host.from_session.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)), "ended first");
    drop((session, events, kept, host, runtime));
}

/// The drain stops where the source ends: a frame after its end is not read.
#[tokio::test]
async fn the_drain_stops_at_the_sources_end() {
    let warning = json!({"method": "warning", "params": {"threadId": THREAD, "message": "w"}}).to_string();
    let (output, policy) = (TerminationCause::Transport(TransportEnd::OutputClosed), TerminationCause::StrictPolicy(PolicyViolation::Warning));
    assert_eq!(drained(vec![ENDED.into(), warning.clone()]).await, output);
    assert_eq!(drained(vec![warning, ENDED.into()]).await, policy);
}

/// The drain reads only what the source had ready when it began: a frame
/// that comes while it reads is left, so nothing keeps it reading.
#[tokio::test]
async fn the_drain_reads_what_was_ready_when_it_began() {
    let harmless = r#"{"method":"account/rateLimits/updated"}"#.to_string();
    let warning = json!({"method": "warning", "params": {"threadId": THREAD, "message": "w"}}).to_string();
    // Ready then: the first frame alone, the warning came after.
    let (cause, left) = drain_with(&[harmless.clone(), warning], Some(Some(0))).await;
    assert_eq!((cause, left), (TerminationCause::Transport(TransportEnd::OutputClosed), 1));
    // A source that cannot tell is read for at most 1,024 frames.
    let (cause, left) = drain_with(&vec![harmless; 2000], Some(None)).await;
    assert_eq!((cause, left), (TerminationCause::Transport(TransportEnd::OutputClosed), 2000 - 1024));
}

/// `initialize`'s reply, read in the drain, fills no slot and starts nothing.
#[tokio::test]
async fn an_initialize_reply_read_in_the_drain_starts_nothing() {
    let (frames, host) = scripted(0, false);
    let (session, mut events) = ContainedCodex::new(config(frames, catalog())).unwrap();
    host.queue_behind(json!({"id": 1, "result": {}}).to_string());
    let output = TerminationCause::Transport(TransportEnd::OutputClosed);
    assert_eq!(cause_of(session.connect().await), output);
    assert_eq!(closed(&mut events).await, output);
    assert!(host.behind.lock().unwrap().is_empty(), "the reply was read");
    assert_eq!(host.sink.refused.load(Ordering::SeqCst), 1, "and nothing followed initialize");
}

/// Codex telling an earlier turn's end again, while the next runs, changes nothing.
#[tokio::test]
async fn an_earlier_turns_end_told_again_leaves_the_running_turn() {
    let (session, _events, mut host, _) = opened(catalog()).await;
    let completed = |turn: &str| json!({"threadId": THREAD, "turn": {"id": turn, "status": "completed", "items": []}});
    turn(&session, &mut host, "turn-1").await;
    host.feed_taken(json!({"method": "turn/completed", "params": completed("turn-1")}).to_string()).await;
    turn(&session, &mut host, "turn-2").await;
    host.feed_taken(json!({"method": "turn/completed", "params": completed("turn-1")}).to_string()).await;
    assert_eq!(session.terminal_cause(), None);
    let (stopped, request) = tokio::join!(session.interrupt(), host.reply(json!({})));
    stopped.unwrap();
    assert_eq!(request["params"]["turnId"], "turn-2", "turn-2 still runs");
}
