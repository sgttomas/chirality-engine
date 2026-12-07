//! Codex's `mcpServer/elicitation/request`, shown to the person as the
//! harness's own request, and their answer given back as MCP's
//! `{action, content, _meta}`:
//!
//! - Codex's approval of an MCP tool call (`_meta.codex_approval_kind =
//!   "mcp_tool_call"`, a form with no fields): a choice of allowing it, for this
//!   session or always where `_meta.persist` offers them, or declining it;
//! - a URL Codex asks the person to open (`mode: "url"`): a choice of opening it
//!   or declining;
//! - any other form: the form.
//!
//! Cancel declines and stops the turn, as for every request.

use serde_json::{Value, json};

use crate::api::*;
use crate::elicitation::Elicitation;

/// What Codex asks.
enum Asked {
    /// Its approval of an MCP tool call, and how long an approval can last.
    ToolCall { persist: Vec<String> },
    Url { url: String },
    Form(Elicitation),
}

fn asked(params: &Value) -> Option<Asked> {
    let meta = &params["_meta"];
    match params["mode"].as_str()? {
        "url" => Some(Asked::Url { url: params["url"].as_str()?.to_owned() }),
        "form" if meta["codex_approval_kind"] == "mcp_tool_call" => {
            let persist = meta["persist"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
            Some(Asked::ToolCall { persist })
        }
        _ => serde_json::from_value(params.clone()).ok().map(Asked::Form),
    }
}

const ALLOW: &str = "accept";
const DECLINE: &str = "decline";

fn choice(id: &str, label: &str) -> HarnessChoice {
    HarnessChoice { id: id.into(), label: label.into() }
}

/// The answers Codex offers for its approval of an MCP tool call.
fn tool_call_choices(persist: &[String]) -> Vec<HarnessChoice> {
    let lasting = [("session", "Allow for this session"), ("always", "Always allow")];
    let lasting = lasting.into_iter().filter(|(id, _)| persist.iter().any(|p| p == id)).map(|(id, label)| choice(id, label));
    [choice(ALLOW, "Allow")].into_iter().chain(lasting).chain([choice(DECLINE, "Decline")]).collect()
}

/// The request the person is shown; `None` for one that cannot be shown.
pub(crate) fn request(params: &Value) -> Option<Request> {
    let title = params["message"].as_str()?.to_owned();
    match asked(params)? {
        Asked::ToolCall { persist } => {
            let detail = params["_meta"]["tool_params"].as_object().filter(|p| !p.is_empty()).map(|p| Value::Object(p.clone()).to_string());
            Some(Request::Choice { title, detail, options: tool_call_choices(&persist) })
        }
        Asked::Url { url } => Some(Request::Choice { title, detail: Some(url), options: vec![choice(ALLOW, "Open"), choice(DECLINE, "Decline")] }),
        Asked::Form(form) => form.request().ok(),
    }
}

/// Codex's answer for the person's `answer`, and whether the turn is to stop
/// too; `None` for an answer that is not one to this request.
pub(crate) fn reply(params: &Value, answer: &Answer) -> Option<(Value, bool)> {
    if *answer == Answer::Cancel {
        return Some((json!({"action": "cancel"}), true));
    }
    let chosen = match answer {
        Answer::Allow => Some(ALLOW),
        Answer::AllowForSession => Some("session"),
        Answer::Decline => Some(DECLINE),
        Answer::Choice { id } => Some(id.as_str()),
        _ => None,
    };
    let reply = match asked(params)? {
        Asked::ToolCall { persist } => match chosen? {
            DECLINE => json!({"action": DECLINE}),
            ALLOW => json!({"action": "accept", "content": {}}),
            lasting if persist.iter().any(|p| p == lasting) => json!({"action": "accept", "content": {}, "_meta": {"persist": lasting}}),
            _ => return None,
        },
        Asked::Url { .. } => match chosen? {
            ALLOW => json!({"action": "accept"}),
            DECLINE => json!({"action": DECLINE}),
            _ => return None,
        },
        Asked::Form(form) => form.reply(answer)?,
    };
    Some((reply, false))
}

#[cfg(test)]
#[path = "elicit_tests.rs"]
mod tests;
