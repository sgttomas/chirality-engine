//! Codex in contained mode on frames Codex recorded at its Tested Version
//! (`tests/fixtures/contained`): what ends each session, what is offered to
//! the model, and what the session asks Codex for.

mod contained_support;

use chirality_engine_adapters::codex::contained::ContainedCodex;
use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::mcp::Refusal;
use contained_support::recorded::{Replayed, entries, replay};
use contained_support::*;
use serde_json::{Value, json};

const SCENARIOS: [&str; 10] = [
    "contained_text_turn",
    "contained_catalog_call",
    "contained_bridge_refusal",
    "contained_list_resources",
    "contained_list_templates",
    "contained_read_resource",
    "contained_unoffered_tool",
    "contained_user_input",
    "contained_interrupt",
    "contained_retry",
];

fn limits(scenario: &str) -> ContainedLimits {
    match scenario {
        "contained_bridge_refusal" => ContainedLimits { argument_bytes: 16, ..LIMITS },
        _ => LIMITS,
    }
}

/// The latched cause, as the recording names it, in `Closed` and after it.
fn ended_as_recorded(scenario: &str, replayed: &Replayed) -> TerminationCause {
    let cause = replayed.session.terminal_cause().expect("closed");
    // Codex asks the tool plane for a resource read as it starts the read's
    // item: whichever the session sees first ends it, at the same rank.
    let raced = scenario == "contained_read_resource" && cause == TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::UnknownMethod));
    assert!(serde_json::to_value(cause).unwrap() == replayed.recorded["cause"] || raced, "{scenario}: {cause:?}");
    assert_eq!(replayed.events.last(), Some(&ContainedEvent::Closed { cause }), "{scenario}: Closed comes last, with the cause");
    assert_eq!(replayed.calls as u64, replayed.recorded["calls"].as_u64().unwrap(), "{scenario}: the calls the handler saw");
    cause
}

/// A host's own cause raised after the session's still wins, a later close
/// never lowers it, and it stays readable after close.
fn the_hosts_cause_wins_after(session: &ContainedCodex) {
    session.close_with_cause(7);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::External(7)));
    session.close();
    session.close_with_cause(8);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::External(7)), "the first of equal rank stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_recorded_session_ends_as_it_did_live() {
    for scenario in SCENARIOS {
        let replayed = tokio::time::timeout(std::time::Duration::from_secs(20), replay(scenario, limits(scenario))).await.unwrap_or_else(|_| panic!("{scenario}: the replay ends"));
        let cause = ended_as_recorded(scenario, &replayed);
        let expected = match scenario {
            "contained_bridge_refusal" => TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::InvalidArguments)),
            "contained_list_resources" | "contained_list_templates" | "contained_read_resource" => TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool),
            _ => TerminationCause::HostClosed,
        };
        let raced = TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::UnknownMethod));
        assert!(cause == expected || scenario == "contained_read_resource" && cause == raced, "{scenario}: {cause:?}");
        // What ended the session is not published.
        let crossed = replayed.events.iter().any(|e| matches!(e, ContainedEvent::Notification { activity: Some(ItemActivity::ForeignToolCall | ItemActivity::BuiltInTool(_)), .. }));
        assert!(!crossed, "{scenario}: {:?}", replayed.events);
        the_hosts_cause_wins_after(&replayed.session);
        tokio::time::timeout(std::time::Duration::from_secs(10), replayed.session.finished()).await.expect("finished");
    }
}

/// The offer the model received in every recorded turn: the catalog's tools
/// in its namespace, and Codex's three MCP-resource stubs; nothing else, and
/// no `chirality` tool.
#[tokio::test]
async fn the_model_is_offered_the_catalog_and_codexs_resource_stubs_alone() {
    let expected = json!([
        ["function", "list_mcp_resources", []],
        ["function", "list_mcp_resource_templates", []],
        ["function", "read_mcp_resource", []],
        ["namespace", "mcp__contained", ["observe", "solve"]],
    ]);
    for scenario in SCENARIOS {
        let offers: Vec<Value> = entries(scenario).into_iter().filter(|e| e["type"] == "model_request").map(|e| e["tools"].clone()).collect();
        assert!(!offers.is_empty(), "{scenario}");
        for offer in offers {
            let shape: Vec<Value> = offer
                .as_array()
                .unwrap()
                .iter()
                .map(|t| json!([t["type"], t["name"], t["tools"].as_array().map(|ts| ts.iter().map(|t| t["name"].clone()).collect::<Vec<_>>()).unwrap_or_default()]))
                .collect();
            assert_eq!(Value::from(shape), expected, "{scenario}");
            assert!(!offer.to_string().contains("chirality"), "{scenario}: no chirality tool");
        }
    }
}

/// `thread/start` names the tool plane as the one MCP server, every catalog
/// tool approved, and carries no `dynamicTools`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_start_names_only_the_contained_tool_plane_and_no_dynamic_tools() {
    let replayed = replay("contained_catalog_call", LIMITS).await;
    let start = replayed.written.iter().find(|f| f["method"] == "thread/start").unwrap();
    let params = start["params"].as_object().unwrap();
    assert!(!params.contains_key("dynamicTools"), "{start}");
    let servers = start["params"]["config"]["mcp_servers"].as_object().unwrap();
    assert_eq!(servers.keys().collect::<Vec<_>>(), [NAMESPACE]);
    let server = &servers[NAMESPACE];
    assert!(server["url"].as_str().unwrap().starts_with("http://127.0.0.1:"));
    assert_eq!(server["tools"], json!({"solve": {"approval_mode": "approve"}, "observe": {"approval_mode": "approve"}}));
    assert_eq!(start["params"]["config"].as_object().unwrap().len(), 1, "nothing else in config");
    assert_eq!((&start["params"]["ephemeral"], &start["params"]["environments"]), (&json!(true), &json!([])));
}

/// Codex's `item/tool/requestUserInput` request, as recorded at its Tested
/// Version in a standard session, reaching a contained session's client: it
/// ends the session, unanswered.
#[tokio::test]
async fn a_request_for_the_persons_input_ends_the_session_unanswered() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/fixtures/codex/question.ndjson");
    let recorded = std::fs::read_to_string(path).unwrap();
    let request = recorded.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["frame"]["method"] == "item/tool/requestUserInput").unwrap()["frame"].clone();
    let (session, mut events, mut host, _) = opened(catalog()).await;
    turn(&session, &mut host, "turn-1").await;
    let mut request = request;
    request["params"]["threadId"] = json!(THREAD);
    request["params"]["turnId"] = json!("turn-1");
    host.feed(request.to_string()).await;
    assert_eq!(closed(&mut events).await, TerminationCause::Boundary(BoundaryCause::SupplierRequest));
    the_hosts_cause_wins_after(&session);
    drop(session);
    assert!(host.from_session.recv().await.is_none(), "nothing answers it");
}

/// An event's name, for comparing sequences.
fn name(event: &ContainedEvent) -> String {
    match event {
        ContainedEvent::Notification { method, item, status, .. } => {
            let detail = item.as_ref().and_then(|i| i.item_type.clone()).or(status.clone());
            format!("{method:?}{}", detail.map(|d| format!(" {d}")).unwrap_or_default())
        }
        other => format!("{other:?}").split_whitespace().next().unwrap().to_owned(),
    }
}

fn names(replayed: &Replayed) -> Vec<String> {
    replayed.events.iter().map(name).collect()
}

/// A recorded turn's items, as told, after its start.
const TEXT: [&str; 8] = [
    "ItemStarted userMessage",
    "ItemCompleted userMessage",
    "ItemStarted agentMessage",
    "ItemCompleted agentMessage",
    "TokenUsage",
    "RateLimits",
    "ThreadStatus idle",
    "TurnCompleted completed",
];

const STARTED: [&str; 2] = ["ThreadStatus active", "TurnStarted inProgress"];
const OPENED: [&str; 3] = ["RemoteControl", "ThreadStarted", "McpServerStatus starting"];

fn joined(parts: &[&[&str]]) -> Vec<String> {
    parts.iter().flat_map(|p| p.iter().map(|n| n.to_string())).collect()
}

/// Each recorded session told in wire order (the separate engine's recorded checks, ported).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_recorded_sessions_are_told_in_wire_order() {
    let ready: &[&str] = &["McpServerStatus ready"];
    // A text-only whole turn, then another.
    let text = replay("contained_text_turn", LIMITS).await;
    assert_eq!(names(&text), joined(&[&OPENED, &STARTED, ready, &TEXT, &STARTED, &TEXT, &["Closed"]]));
    let turn = |at: usize| match &text.events[at] {
        ContainedEvent::Notification { turn: Some(turn), .. } => turn.clone(),
        other => panic!("{other:?}"),
    };
    assert_ne!(turn(4), turn(15), "two turns");
    // A stream cut short, retried.
    let retry = replay("contained_retry", LIMITS).await;
    let retried = ["ItemStarted userMessage", "ItemCompleted userMessage", "RateLimits", "Retrying"];
    assert_eq!(names(&retry), joined(&[&OPENED, &STARTED, ready, &retried, &TEXT[2..], &["Closed"]]));
    // A catalog call answered whole, between its item's start and completion.
    let call = replay("contained_catalog_call", LIMITS).await;
    let called = ["ItemStarted mcpToolCall", "ItemCompleted mcpToolCall", "TokenUsage", "RateLimits"];
    assert_eq!(names(&call), joined(&[&OPENED, ready, &STARTED, &TEXT[..2], &called, &TEXT[2..], &["Closed"]]));
    assert!(call.events.iter().any(|e| matches!(e, ContainedEvent::Notification { activity: Some(ItemActivity::CatalogToolCall), .. })));
    // A call pending when the host interrupts the turn: the turn ends, the call is cancelled.
    let stopped = replay("contained_interrupt", LIMITS).await;
    let tail = ["ItemStarted mcpToolCall", "TokenUsage", "RateLimits", "ThreadStatus idle", "TurnCompleted interrupted", "Closed"];
    assert_eq!(names(&stopped), joined(&[&OPENED, &STARTED, ready, &TEXT[..2], &tail]));
    assert_eq!(stopped.session.terminal_cause(), Some(TerminationCause::HostClosed), "a cancelled call is no refusal");
}
