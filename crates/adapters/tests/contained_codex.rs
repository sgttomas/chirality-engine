//! Codex in contained mode against a scripted Codex: the catalog policy, the
//! terminal cause and the offer, at the frame transport and the tool plane.

mod contained_support;

use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::mcp::Refusal;
use contained_support::*;
use serde_json::json;

#[tokio::test]
async fn a_catalog_call_runs_in_its_turn_and_the_session_stays_open() {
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
    assert_eq!(closed(&mut events).await, TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::NoActiveTurn)));
    assert_eq!(session.terminal_cause(), Some(TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::NoActiveTurn))));
}
