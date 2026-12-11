//! A Claude Code or Antigravity recording plays the supplier's part on its
//! session's tool plane too, as `mcp_replay` does Codex's. The supplier's MCP
//! exchanges are not in its frames; what it said of them is:
//!
//! - it lists every namespace's tools once its session is set up (after the
//!   adapter's first frame naming the servers is answered);
//! - it calls a tool it says it calls (Claude Code's `tool_use` of
//!   `mcp__<namespace>__<tool>`, Antigravity's `tool_call` of
//!   `mcp_<namespace>_<tool>`), once the person allows it where the supplier
//!   asked them first;
//! - the answer it reports (its `tool_result`, or its completed or failed
//!   `tool_call_update`) must be the one the endpoint gives, a failure too.
//!
//! The URL and header are the ones the adapter gave in that frame, and the
//! call's `_meta` the keys the harness sends at its Tested Version (`meta`).

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::mcp_replay::call;

type Answer = Result<Value, String>;

#[derive(Default)]
pub(super) struct Plane {
    /// Each namespace's name, URL and header, as the adapter gave them.
    servers: Vec<(String, String, String)>,
    listed: bool,
    calls: HashMap<String, JoinHandle<Answer>>,
    /// Calls waiting on the person, by the id of the supplier's request to them.
    held: HashMap<String, (String, String, String, String)>,
    next: u64,
}

/// Whether `frame` says the supplier calls a tool.
pub(super) fn starts_call(frame: &Value) -> bool {
    !started(frame).is_empty()
}

/// A call the supplier says it makes: its id, namespace, tool and arguments.
fn started(frame: &Value) -> Vec<(String, String, Value)> {
    let update = &frame["params"]["update"];
    if update["sessionUpdate"] == "tool_call" {
        let mut arguments = update["rawInput"].clone();
        // Antigravity sends its own summary of a call to the model, never to the tool.
        if let Some(map) = arguments.as_object_mut() {
            map.remove("toolSummary");
        }
        return [(update["toolCallId"].as_str().unwrap_or_default().to_owned(), update["name"].as_str().unwrap_or_default().to_owned(), arguments)].into();
    }
    if frame["type"] != "assistant" {
        return Vec::new();
    }
    let uses = frame["message"]["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "tool_use");
    uses.map(|block| (block["id"].as_str().unwrap_or_default().to_owned(), block["name"].as_str().unwrap_or_default().to_owned(), block["input"].clone())).collect()
}

/// The `_meta` the supplier sends with call `id`, which `frame` says it makes:
/// Claude Code 2.1.337 names the call's tool use (`claudecode/toolUseId`);
/// Antigravity 1.5.22 names a subagent's call's conversations (its own, which
/// prefixes the call's id, and its parent's and root's, the session's), and a
/// progress token of its own making, left out here. An Antigravity call of the
/// session's own conversation is sent without.
fn meta(frame: &Value, id: &str, progress: u64) -> Option<Value> {
    if frame["type"] == "assistant" {
        return Some(json!({"claudecode/toolUseId": id, "progressToken": progress}));
    }
    let (conversation, _) = id.split_once(':')?;
    let session = &frame["params"]["sessionId"];
    Some(json!({
        "antigravity.google/conversation_id": conversation,
        "antigravity.google/parent_conversation_id": session,
        "antigravity.google/root_conversation_id": session,
    }))
}

/// What the supplier reports a call answered: whether it failed, and its text.
#[derive(Debug, PartialEq)]
struct Heard {
    failed: bool,
    texts: Vec<String>,
}

/// The answers the supplier reports, by call.
fn finished(frame: &Value) -> Vec<(String, Heard)> {
    let update = &frame["params"]["update"];
    let texts = |content: &Value, pointer: &str| match content.as_str() {
        Some(text) => vec![text.to_owned()],
        None => content.as_array().into_iter().flatten().filter_map(|c| c.pointer(pointer)?.as_str().map(String::from)).collect::<Vec<_>>(),
    };
    if update["sessionUpdate"] == "tool_call_update" && ["completed", "failed"].contains(&update["status"].as_str().unwrap_or_default()) {
        let heard = Heard { failed: update["status"] == "failed", texts: texts(&update["content"], "/content/text") };
        return [(update["toolCallId"].as_str().unwrap_or_default().to_owned(), heard)].into();
    }
    if frame["type"] != "user" {
        return Vec::new();
    }
    let results = frame["message"]["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "tool_result");
    results.map(|r| (r["tool_use_id"].as_str().unwrap_or_default().to_owned(), Heard { failed: r["is_error"] == true, texts: texts(&r["content"], "/text") })).collect()
}

/// The id of the supplier's request that the person allow call `id`, among the frames it sends next.
fn asked(id: &str, upcoming: &[Value]) -> Option<String> {
    let ends = |f: &Value| finished(f).iter().any(|(call, _)| call == id);
    upcoming.iter().take_while(|f| !ends(f)).find_map(|f| {
        let claude = f["request"]["subtype"] == "can_use_tool" && f["request"]["tool_use_id"] == id;
        let acp = f["method"] == "session/request_permission" && f["params"]["toolCall"]["toolCallId"] == id;
        match (claude, acp) {
            (true, _) => f["request_id"].as_str().map(String::from),
            (_, true) => Some(f["id"].to_string()),
            _ => None,
        }
    })
}

impl Plane {
    /// Takes the servers a frame of the adapter's names, as it gave them; and
    /// makes a held call the person's answer allows.
    pub fn sent(&mut self, frame: &Value) {
        let claude = frame["request"]["mcpServers"].as_object().into_iter().flatten().map(|(name, s)| (name.clone(), s["url"].clone(), s["headers"]["Authorization"].clone()));
        let acp = frame["params"]["mcpServers"].as_array().into_iter().flatten().map(|s| (s["name"].as_str().unwrap_or_default().to_owned(), s["url"].clone(), s["headers"][0]["value"].clone()));
        let named: Vec<_> = claude.chain(acp).filter_map(|(name, url, header)| Some((name, url.as_str()?.to_owned(), header.as_str()?.to_owned()))).collect();
        if !named.is_empty() {
            self.servers = named;
        }
        let (key, allowed) = match frame["type"] == "control_response" {
            true => (frame["response"]["request_id"].as_str().map(String::from), frame["response"]["response"]["behavior"] == "allow"),
            false => (frame.get("method").is_none().then(|| frame["id"].to_string()), frame["result"]["outcome"]["optionId"].as_str().is_some_and(|o| o.starts_with("allow"))),
        };
        if let Some((id, url, header, body)) = key.and_then(|key| self.held.remove(&key))
            && allowed
        {
            self.calls.insert(id, tokio::spawn(call(url, header, body)));
        }
    }

    /// Before the supplier's `frame` is played: an answer it reports was the endpoint's.
    pub async fn before(&mut self, frame: &Value) -> Result<(), String> {
        for (id, heard) in finished(frame) {
            let Some(call) = self.calls.remove(&id) else { continue };
            let answered = match tokio::time::timeout(Duration::from_secs(15), call).await {
                Ok(Ok(answered)) => answered?,
                _ => return Err(format!("the endpoint did not answer the call {id}")),
            };
            let texts = answered["result"]["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str().map(String::from)).collect();
            let given = Heard { failed: answered["result"]["isError"] == true, texts };
            if given != heard {
                return Err(format!("the call {id} was answered {answered}, recorded {heard:?}"));
            }
        }
        Ok(())
    }

    /// After the supplier's `frame` is played: it lists its tools once its
    /// session is set up, and makes the calls it says it makes, or holds them
    /// for the person's answer to its request among the `upcoming` frames.
    pub async fn after(&mut self, frame: &Value, upcoming: &[Value]) -> Result<(), String> {
        if !self.listed && !self.servers.is_empty() {
            self.listed = true;
            for (name, url, header) in self.servers.clone() {
                let listed = call(url, header, json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"}).to_string()).await?;
                if !listed["result"]["tools"].is_array() {
                    return Err(format!("{name} listed no tools: {listed}"));
                }
            }
        }
        for (id, name, arguments) in started(frame) {
            let found = self.servers.iter().find_map(|(server, url, header)| Some((name.strip_prefix(&format!("mcp__{server}__")).or_else(|| name.strip_prefix(&format!("mcp_{server}_")))?, url, header)));
            let Some((tool, url, header)) = found else { continue };
            self.next += 1;
            let mut params = json!({"name": tool, "arguments": arguments});
            if let Some(meta) = meta(frame, &id, self.next) {
                params["_meta"] = meta;
            }
            let body = json!({"jsonrpc": "2.0", "id": self.next, "method": "tools/call", "params": params}).to_string();
            match asked(&id, upcoming) {
                Some(request) => {
                    self.held.insert(request, (id, url.clone(), header.clone(), body));
                }
                None => {
                    self.calls.insert(id, tokio::spawn(call(url.clone(), header.clone(), body)));
                }
            }
        }
        Ok(())
    }
}
