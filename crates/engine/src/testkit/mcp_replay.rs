//! A recording plays Codex's part on the tool plane too. Codex records each
//! MCP call it makes as an `mcpToolCall` item, with the thread that made it,
//! the server (the application's namespace), the tool and the arguments.
//! Replayed, the call is made of the engine's own endpoint as Codex 0.174.0
//! makes it (`_meta.threadId`, with the URL and bearer the engine gave in the
//! thread's `config`) once its `item/started` is played, or, where Codex asked
//! the person first (`mcpServer/elicitation/request`), once the engine has
//! sent their acceptance; and the answer must be the one Codex recorded before
//! its `item/completed` is played.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

type Answer = Result<Value, String>;

#[derive(Default)]
pub(super) struct Plane {
    /// Each namespace's URL and authorization, as the engine last gave them.
    servers: HashMap<String, (String, String)>,
    /// Each call made, by its item.
    calls: HashMap<String, JoinHandle<Answer>>,
    /// Namespaces already listed, as Codex lists each once its server is ready.
    listed: std::collections::HashSet<String>,
    /// Calls waiting on the person, by the id of Codex's request to them: the item, its URL, authorization and body.
    held: HashMap<String, (String, [String; 3])>,
    next: u64,
}

/// Whether `frame` starts an MCP call.
pub(super) fn starts_call(frame: &Value) -> bool {
    mcp_item(frame, "item/started").is_some()
}

/// Codex's request that the person approve `item`'s call, among the frames it sends next, before the call ends.
fn asked<'a>(frame: &Value, item: &Value, upcoming: &'a [Value]) -> Option<&'a Value> {
    let ended = |f: &Value| mcp_item(f, "item/completed").is_some_and(|(id, _)| item["id"] == id);
    upcoming.iter().take_while(|f| !ended(f)).find(|f| {
        let params = &f["params"];
        f["method"] == "mcpServer/elicitation/request" && params["threadId"] == frame["params"]["threadId"] && params["_meta"]["tool_name"] == item["tool"]
    })
}

/// The `mcpToolCall` item a frame of `method` carries, and its id.
fn mcp_item<'a>(frame: &'a Value, method: &str) -> Option<(&'a str, &'a Value)> {
    let item = &frame["params"]["item"];
    (frame["method"] == method && item["type"] == "mcpToolCall").then_some(())?;
    Some((item["id"].as_str()?, item))
}

impl Plane {
    /// Takes the servers a frame the engine sent names, as it sent them; and
    /// makes a call the person's answer accepts.
    pub fn sent(&mut self, frame: &Value) {
        if frame.get("method").is_none()
            && let Some((item, [url, authorization, body])) = frame.get("id").and_then(|id| self.held.remove(&id.to_string()))
            && frame["result"]["action"] == "accept"
        {
            self.calls.insert(item, tokio::spawn(call(url, authorization, body)));
        }
        let Some(servers) = frame["params"]["config"]["mcp_servers"].as_object() else { return };
        for (name, server) in servers {
            if let (Some(url), Some(authorization)) = (server["url"].as_str(), server["http_headers"]["Authorization"].as_str()) {
                self.servers.insert(name.clone(), (url.to_owned(), authorization.to_owned()));
            }
        }
    }

    /// Before Codex's `frame` is played: a call Codex recorded answered is
    /// answered so, and one it recorded unanswered is let go.
    pub async fn before(&mut self, frame: &Value) -> Result<(), String> {
        let Some((id, item)) = mcp_item(frame, "item/completed") else { return Ok(()) };
        let Some(call) = self.calls.remove(id) else { return Ok(()) };
        let Some(recorded) = item.get("result").filter(|r| !r.is_null()) else {
            call.abort();
            return Ok(());
        };
        let answered = match tokio::time::timeout(Duration::from_secs(15), call).await {
            Ok(Ok(answered)) => answered?,
            _ => return Err(format!("the engine did not answer the MCP call {id}")),
        };
        match answered.get("result") {
            Some(result) if result["content"] == recorded["content"] => Ok(()),
            _ => Err(format!("the MCP call {id} was answered {answered}, recorded {recorded}")),
        }
    }

    /// After Codex's `frame` is played: the tools of a server it says is ready
    /// are listed, as Codex lists them when it connects.
    pub async fn ready(&mut self, frame: &Value) -> Result<(), String> {
        let params = &frame["params"];
        if frame["method"] != "mcpServer/startupStatus/updated" || params["status"] != "ready" {
            return Ok(());
        }
        let Some((name, (url, authorization))) = params["name"].as_str().and_then(|n| Some((n, self.servers.get(n)?.clone()))) else { return Ok(()) };
        if !self.listed.insert(name.to_owned()) {
            return Ok(());
        }
        let listed = post(&url, &authorization, &json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"}).to_string()).await?;
        match listed["result"]["tools"].as_array() {
            Some(tools) if !tools.is_empty() => Ok(()),
            _ => Err(format!("{name} listed no tools: {listed}")),
        }
    }

    /// After Codex's `frame` is played: the call it says began is made, or
    /// held for the person's answer to the request among `upcoming` frames.
    pub fn after(&mut self, frame: &Value, upcoming: &[Value]) {
        let Some((id, item)) = mcp_item(frame, "item/started") else { return };
        let Some((url, authorization)) = item["server"].as_str().and_then(|s| self.servers.get(s)).cloned() else { return };
        self.next += 1;
        let params = json!({"name": item["tool"], "arguments": item["arguments"], "_meta": {"threadId": frame["params"]["threadId"]}});
        let body = json!({"jsonrpc": "2.0", "id": self.next, "method": "tools/call", "params": params}).to_string();
        match asked(frame, item, upcoming) {
            Some(request) => {
                self.held.insert(request["id"].to_string(), (id.to_owned(), [url, authorization, body]));
            }
            None => {
                self.calls.insert(id.to_owned(), tokio::spawn(call(url, authorization, body)));
            }
        }
    }
}

/// What the endpoint answers, once the calling turn's lease is in place:
/// Codex calls only after it has told the engine the turn started, which the
/// engine may not yet have acted on.
pub(super) async fn call(url: String, authorization: String, body: String) -> Answer {
    for _ in 0..100 {
        let answered = post(&url, &authorization, &body).await?;
        if answered["error"]["message"] != "There is no active turn for this call." {
            return Ok(answered);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Err(format!("no lease admitted the call {body}"))
}

pub(super) async fn post(url: &str, authorization: &str, body: &str) -> Answer {
    let rest = url.strip_prefix("http://").ok_or_else(|| format!("not a loopback URL: {url}"))?;
    let (address, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let mut stream = tokio::net::TcpStream::connect(address).await.map_err(|e| e.to_string())?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: {authorization}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await.map_err(|e| e.to_string())?;
    let (_, answer) = response.split_once("\r\n\r\n").ok_or_else(|| format!("no answer: {response}"))?;
    serde_json::from_str(answer).map_err(|e| format!("{e}: {response}"))
}
