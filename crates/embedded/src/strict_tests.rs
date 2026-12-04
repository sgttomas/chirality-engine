//! Step 3 over a scripted host: refusal reasons, item and turn activity,
//! `StrictCatalogOnly`, and the terminal cause.

use serde_json::{Value, json};

use super::tests::*;
use super::*;

const TURN: &str = "turn-1";

fn strict(require_remote_control_disabled: bool) -> impl FnOnce(&mut EmbeddedConfig) {
    move |c| c.policy = EmbeddedPolicy::StrictCatalogOnly { require_remote_control_disabled }
}

/// `~` stands for a backslash.
fn escaped(frame: &str) -> String {
    frame.replace('~', "\\")
}

fn item(method: &str, item: Value) -> String {
    note(method, json!({"threadId": THREAD, "turnId": TURN, "item": item}))
}

fn turn_note(method: &str, turn: Value) -> String {
    note(method, json!({"threadId": THREAD, "turn": turn}))
}

fn call(id: u32, edit: impl FnOnce(&mut Value)) -> String {
    let mut frame = json!({"id": id, "method": "item/tool/call", "params": {
        "threadId": THREAD, "turnId": TURN, "callId": format!("call_{id}"), "namespace": "swbpipe", "tool": "swbpipe_solve", "arguments": {"x": 1},
    }});
    edit(&mut frame["params"]);
    frame.to_string()
}

fn activity_of(event: Option<EmbeddedEvent>) -> Option<ItemActivity> {
    match event {
        Some(EmbeddedEvent::Notification { activity, .. }) => activity,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn refusals_name_the_first_check_that_failed() {
    let (engine, mut events, mut host) = opened_with(|c| c.limits.argument_bytes = 16).await;
    running(&engine, &mut host, TURN).await;
    type Case = (RefusalReason, fn(&mut Value));
    let cases: [Case; 12] = [
        (RefusalReason::InvalidCallId, |p| _ = p.as_object_mut().unwrap().remove("callId")),
        (RefusalReason::InvalidCallId, |p| p["callId"] = json!("c\u{1}")),
        (RefusalReason::MissingToolIdentity, |p| _ = p.as_object_mut().unwrap().remove("namespace")),
        (RefusalReason::MissingToolIdentity, |p| p["tool"] = Value::Null),
        (RefusalReason::ForeignTool, |p| p["namespace"] = json!("other")),
        (RefusalReason::ForeignTool, |p| p["tool"] = json!("swbpipe_other")),
        (RefusalReason::WrongContext, |p| p["threadId"] = json!("thread-2")),
        (RefusalReason::WrongContext, |p| p["turnId"] = json!("turn-0")),
        (RefusalReason::MissingArguments, |p| _ = p.as_object_mut().unwrap().remove("arguments")),
        (RefusalReason::ArgumentTooLarge, |p| p["arguments"] = json!({"x": "0123456789"})),
        // A foreign tool outside the turn is named as foreign: the first that fails.
        (RefusalReason::ForeignTool, |p| (p["namespace"], p["turnId"]) = (json!("other"), json!("turn-0"))),
        (RefusalReason::WrongContext, |p| (p["turnId"], p["arguments"]) = (json!("turn-0"), json!({"x": "0123456789"}))),
    ];
    for (n, (expected, edit)) in cases.into_iter().enumerate() {
        host.send(call(n as u32, edit)).await;
        match events.recv().await {
            Some(EmbeddedEvent::Refused { reason, .. }) => assert_eq!(reason, expected, "case {n}"),
            other => panic!("case {n}: {other:?}"),
        }
        assert_eq!(host.next().await["error"]["code"], -32601, "case {n}: refused in writing");
    }
    // Not a tool call: named as such whatever its `callId`.
    host.send(json!({"id": 50, "method": "item/commandExecution/requestApproval", "params": {"callId": "c\u{1}"}})).await;
    assert!(matches!(events.recv().await, Some(EmbeddedEvent::Refused { reason: RefusalReason::UnsupportedMethod, .. })));
    host.next().await;
    let (engine, mut events, mut host) = opened_with(|c| c.limits.pending_calls = 1).await;
    running(&engine, &mut host, TURN).await;
    host.send(call(0, |_| {})).await;
    assert!(matches!(events.recv().await, Some(EmbeddedEvent::Call { .. })));
    host.send(call(1, |_| {})).await;
    assert!(matches!(events.recv().await, Some(EmbeddedEvent::Refused { reason: RefusalReason::PendingLimit, .. })));
}

#[tokio::test]
async fn notifications_carry_their_item_or_turn_activity() {
    use BuiltInToolKind as Kind;
    let (engine, mut events, mut host) = opened().await;
    running(&engine, &mut host, TURN).await;
    let cases = [
        (item("item/started", json!({"id": "i", "type": "agentMessage"})), Some(ItemActivity::Conversation)),
        (
            item("item/started", json!({"id": "c", "type": "dynamicToolCall", "namespace": "swbpipe", "tool": "swbpipe_solve"})),
            Some(ItemActivity::CatalogToolCall),
        ),
        (
            item("item/completed", json!({"id": "c", "type": "dynamicToolCall", "namespace": null, "tool": "swbpipe_solve"})),
            Some(ItemActivity::ForeignToolCall),
        ),
        (item("item/started", json!({"id": "x", "type": "commandExecution"})), Some(ItemActivity::BuiltInTool(Kind::Command))),
        (item("item/started", json!({"id": "p", "type": "plan"})), Some(ItemActivity::Other)),
        (item("item/started", json!({"id": "u", "type": "teleport"})), Some(ItemActivity::UnrecognizedToolCall)),
        (turn_note("turn/started", json!({"id": TURN, "status": "inProgress", "items": []})), None),
        (turn_note("turn/started", json!({"id": TURN, "status": "inProgress"})), None),
        (turn_note("turn/started", json!({"id": TURN, "status": "inProgress", "items": null})), Some(ItemActivity::UnrecognizedToolCall)),
        (
            turn_note("turn/started", json!({"id": TURN, "status": "inProgress", "items": [{"type": "plan"}, {"type": "commandExecution"}]})),
            Some(ItemActivity::BuiltInTool(Kind::Command)),
        ),
        (note("item/agentMessage/delta", json!({"threadId": THREAD, "turnId": TURN, "itemId": "i"})), None),
        (turn_note("turn/completed", json!({"id": TURN, "status": "completed", "items": [{"type": "agentMessage"}]})), Some(ItemActivity::Conversation)),
    ];
    for (n, (frame, expected)) in cases.into_iter().enumerate() {
        host.send(frame).await;
        assert_eq!(activity_of(events.recv().await), expected, "case {n}");
    }
    // An escaped `item.type` stays as built: `Unmapped`.
    running(&engine, &mut host, "turn-2").await;
    host.send(escaped(r#"{"method":"item/started","params":{"threadId":"thread-1","turnId":"turn-2","item":{"id":"i","type":"pl~u0061n"}}}"#)).await;
    assert!(matches!(events.recv().await, Some(EmbeddedEvent::Unmapped { .. })));
}

/// Each strict close: only `Closed { cause }` is read, and nothing is written.
async fn closes_strictly(require: bool, frames: Vec<String>, expected: TerminationCause) {
    let (engine, mut events, mut host) = opened_with(strict(require)).await;
    running(&engine, &mut host, TURN).await;
    for frame in &frames {
        host.send(frame).await;
    }
    assert_eq!(events.recv().await, Some(EmbeddedEvent::Closed { cause: expected }), "{frames:?}");
    assert_eq!(events.recv().await, None);
    assert_eq!(host.from_engine.recv().await, None, "nothing written, then to_codex ended: {frames:?}");
    assert_eq!(engine.terminal_cause(), Some(expected));
    engine.finished().await;
}

#[tokio::test]
async fn strict_catalog_only_closes_on_each_violation() {
    use TerminationCause::{Boundary, StrictPolicy};
    let remote = |status: &str| note("remoteControl/status/changed", json!({"status": status}));
    let cases: Vec<(bool, Vec<String>, TerminationCause)> = vec![
        (true, vec![remote("connecting")], Boundary(BoundaryCause::RemoteControlNotDisabled)),
        (true, vec![item("item/started", json!({"id": "x", "type": "commandExecution"}))], Boundary(BoundaryCause::ForeignOrBuiltInTool)),
        (
            true,
            vec![item("item/started", json!({"id": "c", "type": "dynamicToolCall", "namespace": "other", "tool": "t"}))],
            Boundary(BoundaryCause::ForeignOrBuiltInTool),
        ),
        (true, vec![item("item/completed", json!({"id": "u", "type": "teleport"}))], Boundary(BoundaryCause::UnrecognizedToolActivity)),
        (true, vec![item("item/started", json!({"id": "p", "type": "plan"}))], StrictPolicy(PolicyViolation::OtherItem)),
        (
            true,
            vec![turn_note("turn/completed", json!({"id": TURN, "status": "completed", "items": [{"type": "plan"}, {"type": "webSearch"}]}))],
            Boundary(BoundaryCause::ForeignOrBuiltInTool),
        ),
        (true, vec![turn_note("turn/completed", json!({"id": TURN, "status": "completed", "items": null}))], Boundary(BoundaryCause::UnrecognizedToolActivity)),
        (true, vec![call(0, |p| p["arguments"] = json!({"x": "a".repeat(70_000)}))], Boundary(BoundaryCause::ArgumentTooLarge)),
        (true, vec![call(0, |p| p["namespace"] = json!("other"))], StrictPolicy(PolicyViolation::Refused(RefusalReason::ForeignTool))),
        (
            true,
            vec![json!({"id": 1, "method": "item/fileChange/requestApproval"}).to_string()],
            StrictPolicy(PolicyViolation::Refused(RefusalReason::UnsupportedMethod)),
        ),
        (true, vec![note("thread/status/changed", json!({"threadId": "other", "status": {"type": "active"}}))], StrictPolicy(PolicyViolation::Unheld)),
        (true, vec![note("x/unknown", json!({}))], StrictPolicy(PolicyViolation::Unmapped)),
        (true, vec![note("thread/closed", json!({"threadId": THREAD}))], StrictPolicy(PolicyViolation::ThreadClosed)),
        (
            true,
            vec![note("thread/status/changed", json!({"threadId": THREAD, "status": {"type": "systemError"}}))],
            StrictPolicy(PolicyViolation::ThreadStatus),
        ),
        (true, vec![note("error", json!({"threadId": THREAD, "turnId": TURN, "willRetry": false}))], StrictPolicy(PolicyViolation::Error)),
        (true, vec![note("warning", json!({"message": "w"}))], StrictPolicy(PolicyViolation::Warning)),
        (true, vec![note("configWarning", json!({}))], StrictPolicy(PolicyViolation::ConfigWarning)),
        // Without the requirement, remote control does not close; the next violation does.
        (false, vec![remote("connected"), note("configWarning", json!({}))], StrictPolicy(PolicyViolation::ConfigWarning)),
    ];
    for (require, frames, expected) in cases {
        closes_strictly(require, frames, expected).await;
    }
}

#[tokio::test]
async fn strict_catalog_only_keeps_what_swbpipes_rule_keeps() {
    let (engine, mut events, mut host) = opened_with(strict(false)).await;
    running(&engine, &mut host, TURN).await;
    let kept = [
        note("thread/status/changed", json!({"threadId": THREAD, "status": {"type": "active"}})),
        turn_note("turn/started", json!({"id": TURN, "status": "inProgress", "items": []})),
        item("item/started", json!({"id": "u", "type": "userMessage"})),
        item("item/started", json!({"id": "call_0", "type": "dynamicToolCall", "namespace": "swbpipe", "tool": "swbpipe_solve"})),
        call(0, |_| {}),
        note("item/agentMessage/delta", json!({"threadId": THREAD, "turnId": TURN, "itemId": "a"})),
        note("error", json!({"threadId": THREAD, "turnId": TURN, "willRetry": true})),
        note("thread/tokenUsage/updated", json!({"threadId": THREAD, "turnId": TURN})),
        note("account/rateLimits/updated", json!({})),
        note("remoteControl/status/changed", json!({"status": "errored"})),
        note("thread/status/changed", json!({"threadId": THREAD, "status": {"type": "idle"}})),
        turn_note("turn/completed", json!({"id": TURN, "status": "completed", "items": [{"type": "agentMessage"}]})),
    ];
    for frame in &kept {
        host.send(frame).await;
        let event = events.recv().await.unwrap();
        assert!(!matches!(event, EmbeddedEvent::Closed { .. }), "{frame}: {event:?}");
    }
    assert_eq!(engine.terminal_cause(), None);
    assert_eq!(engine.remote_control(), Some(RemoteControl::Errored));
    assert_eq!(engine.send_text("hi").await, Err(EmbeddedError::Invalid { reason: "remote control is not disabled" }), "send_text still requires Disabled");
}

#[tokio::test]
async fn the_cause_is_latched_once_and_only_raised() {
    // Before close: the host's own refusal.
    let (engine, mut events, _host) = opened().await;
    assert_eq!(engine.terminal_cause(), None);
    engine.close_with_cause(9);
    engine.close();
    assert_eq!(events.recv().await, Some(EmbeddedEvent::Closed { cause: TerminationCause::External(9) }));
    assert_eq!(engine.terminal_cause(), Some(TerminationCause::External(9)), "close() never lowers it");
    engine.close_with_cause(10);
    assert_eq!(engine.terminal_cause(), Some(TerminationCause::External(9)), "the first of equal rank stays");
    assert_eq!(engine.send_text("hi").await, Err(EmbeddedError::Closed { cause: TerminationCause::External(9) }));

    // After close (Stop just after a relay refused the offer): still recorded.
    let (engine, mut events, _host) = opened().await;
    engine.close();
    assert_eq!(events.recv().await, Some(EmbeddedEvent::Closed { cause: TerminationCause::HostClosed }));
    assert_eq!(events.recv().await, None);
    engine.close_with_cause(3);
    assert_eq!(engine.terminal_cause(), Some(TerminationCause::External(3)), "raised after Closed was read");
    engine.finished().await;

    // Over a transport end and a protocol fault.
    let (engine, mut events, host) = opened().await;
    drop(host.from_engine);
    assert_eq!(engine.send_text("hi").await, Err(EmbeddedError::Closed { cause: TerminationCause::Transport(TransportEnd::OutputClosed) }));
    engine.close();
    assert_eq!(engine.terminal_cause(), Some(TerminationCause::Transport(TransportEnd::OutputClosed)));
    engine.close_with_cause(1);
    assert_eq!(engine.terminal_cause(), Some(TerminationCause::External(1)));
    assert_eq!(closed_with(&mut events).await, TerminationCause::Transport(TransportEnd::OutputClosed), "Closed carries the cause at close");

    let (engine, mut events, host) = opened().await;
    host.send("not json").await;
    assert_eq!(closed_with(&mut events).await, TerminationCause::Protocol(Fault::InvalidFrame));
    engine.close();
    assert_eq!(engine.terminal_cause(), Some(TerminationCause::Protocol(Fault::InvalidFrame)));
    engine.close_with_cause(2);
    assert_eq!(engine.terminal_cause(), Some(TerminationCause::External(2)));

    // Before connect.
    let (engine, mut events, _host) = host_with(8, |_| {});
    engine.close_with_cause(4);
    assert_eq!(events.recv().await, Some(EmbeddedEvent::Closed { cause: TerminationCause::External(4) }));
    engine.finished().await;
}
