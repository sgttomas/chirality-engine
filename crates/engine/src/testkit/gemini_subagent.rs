//! The loopback Gemini model's part in an Antigravity native subagent's call
//! of the engine's own tools. Asked `Delegate the threads`, the main agent
//! starts a subagent with Antigravity's own `invoke_subagent`; the subagent,
//! whose task is `CHIRALITY_SUBAGENT_TASK`, calls `mcp_chirality_threads`,
//! then `mcp_chirality_read` of the thread its session belongs to (which the
//! run names in its folder's `parent-thread`), then the application's
//! `mcp_witness_check` where it is offered, and says what they answered.
//! The main agent ends its turn only once the subagent has.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

pub const ASK: &str = "Delegate the threads";
pub const TASK: &str = "CHIRALITY_SUBAGENT_TASK";

/// The subagent has said what the engine's tools answered.
static DONE: AtomicBool = AtomicBool::new(false);

/// The reply to a request in this exchange, or `None` for any other.
pub async fn answer(body: &Value, last_request: &str, scratch: &Path) -> Option<Value> {
    let contents = body["contents"].as_array()?;
    let responses: Vec<&Value> = contents.iter().filter_map(|c| c["parts"].as_array()).flatten().filter_map(|p| p.get("functionResponse")).collect();
    let response_of = |name: &str| responses.iter().find(|r| r["name"] == name).copied();
    if last_request.contains(ASK) {
        if body["contents"].to_string().contains("has gone idle") {
            return Some(json!({"text":"Delegated."}));
        }
        if response_of("invoke_subagent").is_some() {
            for _ in 0..300 {
                if DONE.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            return Some(json!({"text":"Delegated."}));
        }
        return Some(json!({"functionCall":{"name":"invoke_subagent","args":{"TypeName":"self","Role":"Thread Reader","Prompt":TASK}}}));
    }
    if !body["contents"].to_string().contains(TASK) {
        return None;
    }
    // The subagent: its task is its first message.
    let declared: Vec<&str> = body["tools"].as_array().into_iter().flatten().filter_map(|t| t["functionDeclarations"].as_array()).flatten().filter_map(|t| t["name"].as_str()).collect();
    if !declared.contains(&"mcp_chirality_threads") || !declared.contains(&"mcp_chirality_read") {
        DONE.store(true, Ordering::SeqCst);
        return Some(json!({"text":format!("The engine's tools are missing: {declared:?}")}));
    }
    let Some(threads) = response_of("mcp_chirality_threads") else {
        return Some(json!({"functionCall":{"name":"mcp_chirality_threads","args":{"toolSummary":"List the threads"}}}));
    };
    let Some(read) = response_of("mcp_chirality_read") else {
        let mut thread = String::new();
        for _ in 0..300 {
            if let Ok(named) = std::fs::read_to_string(scratch.join("parent-thread")) {
                thread = named;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        return Some(json!({"functionCall":{"name":"mcp_chirality_read","args":{"thread":thread,"toolSummary":"Read the parent thread"}}}));
    };
    if declared.contains(&"mcp_witness_check") && response_of("mcp_witness_check").is_none() {
        return Some(json!({"functionCall":{"name":"mcp_witness_check","args":{"toolSummary":"Check the turn"}}}));
    }
    DONE.store(true, Ordering::SeqCst);
    Some(json!({"text":format!("threads {} / read {}", threads["response"], read["response"])}))
}
