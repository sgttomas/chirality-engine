//! The catalog policy, measured: turn items at their deepest, escaped
//! names, each close the policy makes (writing nothing), the host's own
//! cause, and the drain at the end of the pipe.

use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::mcp::Refusal;
use serde_json::json;

use super::harness::{Session, THREAD, bounded, run};
use super::meter::host;
use super::{LIMITS, World, scenario};

const TURN: &str = "turn-1";

/// `turn/started` on the running turn, its `turn` given as raw JSON members.
fn turn_started(members: &str) -> String {
    format!(r#"{{"method":"turn/started","params":{{"threadId":"{THREAD}","turn":{{"id":"{TURN}","status":"inProgress"{members}}}}}}}"#)
}

fn arrays(n: usize) -> String {
    format!("{}{}", "[".repeat(n), "]".repeat(n))
}

/// A frame nesting `depth` deep: inside an item, around the items, or as the items.
fn deep(depth: usize, place: &str) -> String {
    match place {
        "inside" => turn_started(&format!(r#","items":[{{"type":"agentMessage","x":{}}}]"#, arrays(depth - 5))),
        "around" => turn_started(&format!(r#","items":[{{"type":"plan"}}],"y":{}"#, arrays(depth - 3))),
        _ => turn_started(&format!(r#","items":[{}]"#, arrays(depth - 4))),
    }
}

/// The activity of the next event, a notification.
fn activity(s: &mut Session) -> Option<ItemActivity> {
    match s.events.try_recv() {
        Ok(Some(ContainedEvent::Notification { activity, .. })) => activity,
        other => host(|| panic!("{other:?}")),
    }
}

/// A session in its first turn.
async fn turning(world: &World) -> Session {
    let mut s = world.open(LIMITS).await;
    s.turn(TURN).await;
    s
}

/// `frame` ends a session in its turn with `cause`, and nothing is written for it.
async fn ends(world: &World, frame: impl FnOnce() -> String, cause: TerminationCause) {
    let mut s = turning(world).await;
    s.host.feed(frame).await;
    assert_eq!(s.closed().await, cause);
    assert!(bounded("the session's output closed", s.host.from_session.recv()).await.is_none(), "nothing written");
    s.finish().await;
}

/// The host stops reading the session's output.
fn deafen(s: &mut Session) {
    let (_, gone) = host(|| tokio::sync::mpsc::channel(1));
    host(|| drop(std::mem::replace(&mut s.host.from_session, gone)));
}

pub(super) async fn scenarios(world: &World) {
    scenario("a notification at depth 127, then 128 (depth 127, then 128)", &LIMITS, || async {
        let nested = |depth: usize| format!("{{\"method\":\"x/deep\",\"params\":{{\"threadId\":\"{THREAD}\",\"a\":{}}}}}", arrays(depth - 2));
        ends(world, || nested(127), TerminationCause::StrictPolicy(PolicyViolation::Unmapped)).await;
        ends(world, || nested(128), TerminationCause::Protocol(Fault::InvalidFrame)).await;
    })
    .await;

    scenario("escaped keys, identities and constants", &LIMITS, || async {
        // `~` stands for a backslash.
        let mut s = turning(world).await;
        for frame in [
            // An escaped identity is unescaped: the held thread and its turn.
            r#"{"method":"item/started","params":{"threadId":"thread~u002d1","turnId":"turn~u002d1","item":{"id":"item\"1\\","type":"agentMessage"}}}"#,
            // An escaped key matches nothing.
            r#"{"method":"thread/status/changed","params":{"thread~u0049d":"other","threadId":"thread-1","status":{"type":"idle"}}}"#,
        ] {
            s.host.feed(|| frame.replace('~', "\\")).await;
        }
        let kinds: Vec<_> = host(|| std::iter::from_fn(|| s.events.try_recv().ok().flatten()).map(|e| format!("{e:?}").split_whitespace().take(3).collect::<String>()).collect());
        assert_eq!(kinds.len(), 2, "{kinds:?}");
        // An escaped constant is not taken.
        s.host.feed(|| r#"{"method":"thread/status/changed","params":{"threadId":"thread-1","status":{"type":"~u0061ctive"}}}"#.replace('~', "\\")).await;
        assert_eq!(s.closed().await, TerminationCause::StrictPolicy(PolicyViolation::Unmapped));
        s.finish().await;
        ends(world, || r#"{"m~u0065thod":"turn/started"}"#.replace('~', "\\"), TerminationCause::Protocol(Fault::InvalidFrame)).await;
        ends(world, || r#"{"id":"r~u0031","method":"item/tool/call","params":{"threadId":"thread-1"}}"#.replace('~', "\\"), TerminationCause::Boundary(BoundaryCause::SupplierRequest)).await;
    })
    .await;

    scenario("turn items at depth 127 and 128", &LIMITS, || async {
        let mut s = turning(world).await;
        s.host.feed(|| deep(127, "inside")).await;
        assert_eq!(activity(&mut s), Some(ItemActivity::Conversation));
        s.finish().await;
        ends(world, || deep(127, "around"), TerminationCause::StrictPolicy(PolicyViolation::OtherItem)).await;
        ends(world, || deep(127, "as items"), TerminationCause::Boundary(BoundaryCause::UnrecognizedToolActivity)).await;
        ends(world, || deep(128, "inside"), TerminationCause::Protocol(Fault::InvalidFrame)).await;
    })
    .await;

    scenario("turn items of every shape", &LIMITS, || async {
        let long = "t".repeat(300);
        let kept: [(String, Option<ItemActivity>); 4] = [
            (String::new(), None),
            (r#","items":[]"#.into(), None),
            (r#","items":[{"type":"mcpToolCall","server":"contain~u0065d","tool":"solv~u0065"}]"#.into(), Some(ItemActivity::CatalogToolCall)),
            (r#","items":[{"type":"agentMessage"},{"type":"mcpToolCall","server":"contained","tool":"observe"}]"#.into(), Some(ItemActivity::CatalogToolCall)),
        ];
        let mut s = turning(world).await;
        for (members, expected) in kept {
            s.host.feed(|| turn_started(&members.replace('~', "\\"))).await;
            assert_eq!(activity(&mut s), expected, "{members}");
        }
        s.finish().await;
        let foreign = TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool);
        let unrecognized = TerminationCause::Boundary(BoundaryCause::UnrecognizedToolActivity);
        let ending: [(String, TerminationCause); 8] = [
            (r#","items":[{"type":"plan"},{"type":"commandExecution"}]"#.into(), foreign),
            (r#","items":null"#.into(), unrecognized),
            (r#","items":{"type":"plan"}"#.into(), unrecognized),
            (r#","items":[{"type":"agentMessage"},"plan"]"#.into(), unrecognized),
            (r#","items":[{"type":"pl~u0061n"}]"#.into(), unrecognized),
            (format!(r#","items":[{{"type":"{}"}}]"#, "p".repeat(65)), unrecognized),
            (format!(r#","items":[{{"type":"mcpToolCall","server":"contained","tool":"{long}"}}]"#), foreign),
            (r#","items":[{"type":"mcpToolCall","server":"codex","tool":"list_mcp_resources"}]"#.into(), foreign),
        ];
        for (members, cause) in ending {
            ends(world, || turn_started(&members.replace('~', "\\")), cause).await;
        }
    })
    .await;

    scenario("each close of the catalog policy (each strict close)", &LIMITS, || async {
        let cases: [(fn() -> String, TerminationCause); 6] = [
            (|| json!({"method": "remoteControl/status/changed", "params": {"status": "connected"}}).to_string(), TerminationCause::Boundary(BoundaryCause::RemoteControlNotDisabled)),
            (|| deep(127, "around"), TerminationCause::StrictPolicy(PolicyViolation::OtherItem)),
            (|| json!({"id": 9, "method": "item/fileChange/requestApproval"}).to_string(), TerminationCause::Boundary(BoundaryCause::SupplierRequest)),
            (|| json!({"method": "x/unknown"}).to_string(), TerminationCause::StrictPolicy(PolicyViolation::Unmapped)),
            (|| json!({"method": "warning", "params": {"message": "w"}}).to_string(), TerminationCause::StrictPolicy(PolicyViolation::Warning)),
            (|| json!({"method": "error", "params": {"threadId": THREAD, "turnId": TURN, "willRetry": false, "error": {"message": "e"}}}).to_string(), TerminationCause::StrictPolicy(PolicyViolation::Error)),
        ];
        for (frame, cause) in cases {
            ends(world, frame, cause).await;
        }
        // Arguments over the bound, at the largest the tool plane reads.
        let mut s = turning(world).await;
        let plane = s.plane.clone().unwrap();
        let (status, _) = world.codex.call(&plane, 2, "solve", || json!({"pad": "a".repeat(LIMITS.argument_bytes as usize)})).await;
        assert_eq!(status, 200);
        assert_eq!(s.closed().await, TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::InvalidArguments)));
        assert!(bounded("the session's output closed", s.host.from_session.recv()).await.is_none(), "nothing written");
        s.finish().await;
    })
    .await;

    scenario("close_with_cause before and after close", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        s.session.close_with_cause(7);
        s.session.close();
        assert_eq!(s.closed().await, TerminationCause::External(7));
        s.finish().await;
        let mut s = world.open(LIMITS).await;
        s.session.close();
        assert_eq!(s.closed().await, TerminationCause::HostClosed);
        s.session.close_with_cause(8);
        assert_eq!(s.session.terminal_cause(), Some(TerminationCause::External(8)));
        s.finish().await;
    })
    .await;

    scenario("the drain: a boundary frame behind harmless ones", &LIMITS, || async {
        let mut s = turning(world).await;
        for n in 0..3 {
            s.host.behind(|| json!({"method": "account/rateLimits/updated", "params": {"n": n, "pad": "p".repeat(1000)}}).to_string());
        }
        s.host.behind(|| deep(127, "inside"));
        s.host.behind(|| json!({"method": "item/started", "params": {"threadId": THREAD, "turnId": TURN, "item": {"id": "x", "type": "commandExecution"}}}).to_string());
        s.host.behind(|| json!({"method": "x/unknown"}).to_string());
        deafen(&mut s);
        let stop = run(&s.session, |s| Box::pin(async move { s.interrupt().await }));
        let boundary = TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool);
        assert_eq!(super::harness::closed_with(stop.await.unwrap()), boundary);
        assert_eq!((s.host.refused.load(std::sync::atomic::Ordering::SeqCst), s.host.unread()), (1, 1), "drained to the boundary frame, after a refused send");
        assert_eq!(s.closed().await, boundary);
        s.finish().await;
    })
    .await;

    scenario("the drain: deep items, then a frame too deep", &LIMITS, || async {
        let mut s = turning(world).await;
        for _ in 0..3 {
            s.host.behind(|| deep(127, "inside"));
        }
        s.host.behind(|| deep(128, "inside"));
        deafen(&mut s);
        let stop = run(&s.session, |s| Box::pin(async move { s.interrupt().await }));
        let invalid = TerminationCause::Protocol(Fault::InvalidFrame);
        assert_eq!(super::harness::closed_with(stop.await.unwrap()), invalid);
        assert_eq!((s.host.refused.load(std::sync::atomic::Ordering::SeqCst), s.host.unread()), (1, 0), "every frame drained, after a refused send");
        assert_eq!(s.closed().await, invalid);
        s.finish().await;
    })
    .await;

    scenario("the drain as Codex's input ends", &LIMITS, || async {
        let mut s = turning(world).await;
        s.host.queue(|| deep(127, "inside"));
        let (gone, _) = host(|| tokio::sync::mpsc::channel(1));
        host(|| drop(std::mem::replace(&mut s.host.to_session, gone)));
        assert_eq!(s.closed().await, TerminationCause::Transport(TransportEnd::InputEnded));
        s.finish().await;
    })
    .await;
}
