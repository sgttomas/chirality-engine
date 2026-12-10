//! The loopback model's part in a Claude Code native subagent's call of the
//! engine's own tools. Asked `SUBAGENT_CHIRALITY`, the main agent starts a
//! subagent with Claude Code's own `Agent` tool; the subagent, whose first
//! message is that task (`CHIRALITY_SUBAGENT_TASK`), calls
//! `mcp__chirality__threads`, then `mcp__chirality__read` of the thread its
//! session belongs to, then the application's `mcp__witness__check` where it
//! is offered, and says what they answered; the main agent then ends.
use serde_json::{Value, json};

pub const ASK: &str = "SUBAGENT_CHIRALITY";
const TASK: &str = "CHIRALITY_SUBAGENT_TASK";
const AGENT_USE: &str = "toolu_chirality_subagent";
/// The application's tool whose handler sees the call's thread and turn.
const WITNESS: &str = "mcp__witness__check";

/// The reply to a request in this exchange, or `None` for any other.
pub fn answer(head: &str, body: &Value) -> Option<Value> {
    let messages = body["messages"].as_array()?;
    let first = messages.first()?["content"].to_string();
    let uses: Vec<&Value> = messages.iter().filter(|m| m["role"] == "assistant").filter_map(|m| m["content"].as_array()).flatten().filter(|b| b["type"] == "tool_use").collect();
    let results: Vec<&Value> = messages.iter().filter(|m| m["role"] == "user").filter_map(|m| m["content"].as_array()).flatten().filter(|b| b["type"] == "tool_result").collect();
    let result_of = |name: &str| {
        let id = uses.iter().find(|u| u["name"] == name)?["id"].clone();
        results.iter().find(|r| r["tool_use_id"] == id).copied()
    };
    if first.contains(TASK) {
        // The subagent: its task is its first message.
        let Some(threads) = result_of("mcp__chirality__threads") else {
            return Some(json!({"type":"tool_use","id":"toolu_subagent_threads","name":"mcp__chirality__threads","input":{}}));
        };
        let Some(read) = result_of("mcp__chirality__read") else {
            let thread = format!("claudeCode:{}", session(head, body).unwrap_or_default());
            return Some(json!({"type":"tool_use","id":"toolu_subagent_read","name":"mcp__chirality__read","input":{"thread":thread}}));
        };
        let offered = body["tools"].as_array().is_some_and(|tools| tools.iter().any(|t| t["name"] == WITNESS));
        if offered && result_of(WITNESS).is_none() {
            return Some(json!({"type":"tool_use","id":"toolu_subagent_check","name":WITNESS,"input":{}}));
        }
        let said = |r: &Value| format!("{}{}", if r["is_error"] == true { "refused: " } else { "" }, text(&r["content"]));
        return Some(json!({"type":"text","text":format!("threads {} / read {}", said(threads), said(read))}));
    }
    if !messages.iter().filter(|m| m["role"] == "user").any(|m| m["content"].to_string().contains(ASK)) {
        return None;
    }
    // The main agent: start the subagent, then end once it has answered.
    if let Some(done) = result_of("Agent").or_else(|| result_of("Task")) {
        return Some(json!({"type":"text","text":format!("The subagent said: {}", text(&done["content"]))}));
    }
    let tools = body["tools"].as_array()?;
    let agent = ["Agent", "Task"].into_iter().find(|name| tools.iter().any(|t| t["name"] == *name))?;
    let input = json!({"description":"Read the threads","prompt":TASK,"subagent_type":"general-purpose"});
    Some(json!({"type":"tool_use","id":AGENT_USE,"name":agent,"input":input}))
}

/// The session a request is made for, as Claude Code names it.
fn session(head: &str, body: &Value) -> Option<String> {
    let header = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("x-claude-code-session-id")).map(|(_, v)| v.trim().to_owned()));
    header.or_else(|| {
        let user = body["metadata"]["user_id"].as_str()?;
        let parsed: Value = serde_json::from_str(user).ok()?;
        parsed["session_id"].as_str().map(String::from).or_else(|| user.split("_session_").nth(1).map(String::from))
    })
}

fn text(content: &Value) -> String {
    match content.as_str() {
        Some(text) => text.to_owned(),
        None => content.as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join(""),
    }
}
