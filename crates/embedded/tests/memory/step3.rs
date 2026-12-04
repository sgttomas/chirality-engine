//! Step 3, measured: turn activity scans at their deepest, the drain at the
//! end of the pipe, and each strict-policy close.

use super::*;

const TURN: &str = "turn-1";
const STRICT: EmbeddedPolicy = EmbeddedPolicy::StrictCatalogOnly { require_remote_control_disabled: true };

/// `turn/started` on the running turn, its `turn` given as raw JSON members.
fn turn_started(members: &str) -> String {
    format!(r#"{{"method":"turn/started","params":{{"threadId":"{THREAD}","turn":{{"id":"{TURN}","status":"inProgress"{members}}}}}}}"#)
}

/// Arrays nested `n` deep.
fn arrays(n: usize) -> String {
    format!("{}{}", "[".repeat(n), "]".repeat(n))
}

/// A frame nesting `depth` deep: inside an item (frame, params, turn, items,
/// entry, then arrays), around the items (beside them in `turn`), or as the
/// items themselves (arrays inside `items`).
fn deep(depth: usize, place: &str) -> String {
    match place {
        "inside" => turn_started(&format!(r#","items":[{{"type":"agentMessage","x":{}}}]"#, arrays(depth - 5))),
        "around" => turn_started(&format!(r#","items":[{{"type":"plan"}}],"y":{}"#, arrays(depth - 3))),
        _ => turn_started(&format!(r#","items":[{}]"#, arrays(depth - 4))),
    }
}

/// The activity of the next event, a notification.
fn activity(events: &mut EmbeddedEvents) -> Option<ItemActivity> {
    match events.try_recv() {
        Ok(EmbeddedEvent::Notification { activity, .. }) => activity,
        other => host(|| panic!("{other:?}")),
    }
}

/// Queues a frame as the host, the engine's from now on, without waiting for
/// the engine to take it.
fn queue(host_side: &support::Host, frame: impl FnOnce() -> String) {
    let frame = host(|| frame().into_boxed_str().into_string());
    (METER.adopt)(frame.as_ptr(), frame.capacity());
    let mut frame = Some(frame);
    (METER.pause)(&mut || host_side.to_engine.try_send(frame.take().unwrap()).unwrap());
}

/// The host stops reading the engine's output.
fn deafen(s: &mut Session) {
    let (_, gone) = host(|| tokio::sync::mpsc::channel(1));
    drop(std::mem::replace(&mut s.host.from_engine, gone));
}

pub(super) async fn scenarios(limits: EmbeddedLimits) {
    scenario("turn items at depth 127 and 128", &limits, || async {
        let mut s = Session::open(limits).await;
        run_turn(&s.engine, &mut s.host, TURN).await;
        let expected = [("inside", ItemActivity::Conversation), ("around", ItemActivity::Other), ("as items", ItemActivity::UnrecognizedToolCall)];
        for (place, kind) in expected {
            feed(&s.host, || deep(127, place)).await;
            assert_eq!(activity(&mut s.events), Some(kind), "{place}");
        }
        feed(&s.host, || deep(128, "inside")).await;
        assert_eq!(closed(&mut s.events).await, TerminationCause::Protocol(Fault::InvalidFrame));
        s.finish().await;
    })
    .await;

    scenario("turn items of every shape", &limits, || async {
        use BuiltInToolKind::Command;
        let mut s = Session::open(limits).await;
        run_turn(&s.engine, &mut s.host, TURN).await;
        // `~` stands for a backslash.
        let long = "t".repeat(300);
        let cases = [
            (r#","items":[{"type":"plan"},{"type":"commandExecution"}]"#.to_string(), Some(ItemActivity::BuiltInTool(Command))),
            (r#","items":null"#.into(), Some(ItemActivity::UnrecognizedToolCall)),
            (r#","items":{"type":"plan"}"#.into(), Some(ItemActivity::UnrecognizedToolCall)),
            (String::new(), None),
            (r#","items":[]"#.into(), None),
            (r#","items":[{"type":"agentMessage"},"plan"]"#.into(), Some(ItemActivity::UnrecognizedToolCall)),
            (r#","items":[{"type":"pl~u0061n"}]"#.into(), Some(ItemActivity::UnrecognizedToolCall)),
            (format!(r#","items":[{{"type":"{}"}}]"#, "p".repeat(65)), Some(ItemActivity::UnrecognizedToolCall)),
            (r#","items":[{"type":"dynamicToolCall","namespace":"swbpip~u0065","tool":"swbpipe_solv~u0065"}]"#.into(), Some(ItemActivity::CatalogToolCall)),
            (format!(r#","items":[{{"type":"dynamicToolCall","namespace":"swbpipe","tool":"{long}"}}]"#), Some(ItemActivity::ForeignToolCall)),
        ];
        for (members, expected) in cases {
            feed(&s.host, || turn_started(&members.replace('~', "\\"))).await;
            assert_eq!(activity(&mut s.events), expected, "{members}");
        }
        s.engine.close();
        assert_eq!(closed(&mut s.events).await, TerminationCause::HostClosed);
        s.finish().await;
    })
    .await;

    scenario("the drain: deep items, then a frame too deep", &limits, || async {
        let mut s = Session::open(limits).await;
        run_turn(&s.engine, &mut s.host, TURN).await;
        deafen(&mut s);
        for place in ["inside", "around", "as items"] {
            queue(&s.host, || deep(127, place));
        }
        queue(&s.host, || deep(128, "around"));
        let invalid = TerminationCause::Protocol(Fault::InvalidFrame);
        assert_eq!(s.engine.interrupt().await, Err(EmbeddedError::Closed { cause: invalid }));
        assert_eq!(closed(&mut s.events).await, invalid);
        s.finish().await;
    })
    .await;

    scenario("the drain: a boundary frame behind harmless ones", &limits, || async {
        let mut s = Session::open_as(limits, STRICT).await;
        run_turn(&s.engine, &mut s.host, TURN).await;
        deafen(&mut s);
        for n in 0..3 {
            queue(&s.host, || json!({"method": "account/rateLimits/updated", "params": {"n": n, "pad": "p".repeat(1000)}}).to_string());
        }
        queue(&s.host, || deep(127, "inside"));
        queue(&s.host, || {
            json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": TURN, "item": {"id": "x", "type": "commandExecution"}}}).to_string()
        });
        let boundary = TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool);
        assert_eq!(s.engine.interrupt().await, Err(EmbeddedError::Closed { cause: boundary }));
        assert_eq!(closed(&mut s.events).await, boundary);
        s.finish().await;
    })
    .await;

    scenario("the drain as Codex's input ends", &limits, || async {
        let mut s = Session::open_as(limits, STRICT).await;
        run_turn(&s.engine, &mut s.host, TURN).await;
        queue(&s.host, || deep(127, "inside"));
        let (closed_to_engine, _) = host(|| tokio::sync::mpsc::channel(1));
        drop(std::mem::replace(&mut s.host.to_engine, closed_to_engine));
        assert_eq!(closed(&mut s.events).await, TerminationCause::Transport(TransportEnd::InputEnded));
        s.finish().await;
    })
    .await;

    scenario("each strict close", &limits, || async {
        let call = |arguments: Value| {
            json!({"id": 0, "method": "item/tool/call", "params": {
                "threadId": THREAD, "turnId": TURN, "callId": "call_0", "namespace": "swbpipe", "tool": "swbpipe_solve", "arguments": arguments,
            }})
            .to_string()
        };
        let cases: [(fn() -> String, TerminationCause); 5] = [
            (
                || json!({"method": "remoteControl/status/changed", "params": {"status": "connected"}}).to_string(),
                TerminationCause::Boundary(BoundaryCause::RemoteControlNotDisabled),
            ),
            (|| deep(127, "around"), TerminationCause::StrictPolicy(PolicyViolation::OtherItem)),
            (
                || json!({"id": 9, "method": "item/fileChange/requestApproval"}).to_string(),
                TerminationCause::StrictPolicy(PolicyViolation::Refused(RefusalReason::UnsupportedMethod)),
            ),
            (|| json!({"method": "x/unknown"}).to_string(), TerminationCause::StrictPolicy(PolicyViolation::Unmapped)),
            (|| json!({"method": "warning", "params": {"message": "w"}}).to_string(), TerminationCause::StrictPolicy(PolicyViolation::Warning)),
        ];
        for (frame, expected) in cases {
            let mut s = Session::open_as(limits, STRICT).await;
            run_turn(&s.engine, &mut s.host, TURN).await;
            feed(&s.host, frame).await;
            assert_eq!(closed(&mut s.events).await, expected);
            assert!(s.host.from_engine.recv().await.is_none(), "nothing written");
            s.finish().await;
        }
        // Arguments over the bound, at the largest frame.
        let mut s = Session::open_as(limits, STRICT).await;
        run_turn(&s.engine, &mut s.host, TURN).await;
        feed(&s.host, || call(json!({"pad": "a".repeat(limits.argument_bytes as usize)}))).await;
        assert_eq!(closed(&mut s.events).await, TerminationCause::Boundary(BoundaryCause::ArgumentTooLarge));
        assert!(s.host.from_engine.recv().await.is_none(), "no refusal written");
        s.finish().await;
    })
    .await;

    scenario("close_with_cause before and after close", &limits, || async {
        let mut s = Session::open(limits).await;
        s.engine.close_with_cause(7);
        s.engine.close();
        assert_eq!(closed(&mut s.events).await, TerminationCause::External(7));
        s.finish().await;
        let mut s = Session::open(limits).await;
        s.engine.close();
        assert_eq!(closed(&mut s.events).await, TerminationCause::HostClosed);
        s.engine.close_with_cause(8);
        assert_eq!(s.engine.terminal_cause(), Some(TerminationCause::External(8)));
        s.finish().await;
    })
    .await;
}
