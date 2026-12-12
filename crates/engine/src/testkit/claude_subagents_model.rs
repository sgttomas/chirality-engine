//! The loopback Messages API in `claude_subagents`: asked one of the asks
//! below, the main agent starts one of Claude Code's own subagents with its
//! `Agent` tool, in the foreground or the background. The subagent runs a
//! command Claude Code asks the person about, then says it is done, or
//! (`SUB_HOLD`) streams a little and holds until it is stopped. The main agent
//! ends its turn once the call has its result, and says it saw the subagent
//! finish when Claude Code tells it so.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const FOREGROUND: &str = "SUBAGENTS_FOREGROUND";
pub const STOP: &str = "SUBAGENTS_STOP";
pub const BACKGROUND: &str = "SUBAGENTS_BACKGROUND";
/// What a finished subagent says last.
pub const DONE: &str = "Subagent made the file.";
/// What the main agent says once the `Agent` call has its result.
pub const CARRIED_ON: &str = "Main carried on.";
/// What the main agent says when Claude Code tells it its subagent finished.
pub const NOTIFIED: &str = "Main saw the subagent finish.";
/// What a held subagent streams before it holds.
pub const HOLDING: &str = "Working on it.";
const COMMAND: &str = "touch made-by-subagent";

enum Reply {
    Say(String),
    Call(Value),
    Hold,
}

pub async fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((connection, _)) = listener.accept().await {
            tokio::spawn(async move {
                let _ = respond(connection).await;
            });
        }
    });
    url
}

fn reply(head: &str, body: &Value) -> Reply {
    if body.get("tools").is_none() {
        return Reply::Say("Title".into());
    }
    let text = body["messages"].to_string();
    let results: Vec<&Value> = body["messages"].as_array().into_iter().flatten().filter_map(|m| m["content"].as_array()).flatten().filter(|b| b["type"] == "tool_result").collect();
    let subagent = head.lines().any(|l| l.to_ascii_lowercase().starts_with("x-claude-code-agent-id:"));
    if subagent {
        return match (text.contains("SUB_HOLD"), results.is_empty()) {
            (true, _) => Reply::Hold,
            (false, true) => Reply::Call(json!({"type":"tool_use","id":"toolu_subagent_touch","name":"Bash","input":{"command":COMMAND,"description":"Make a file"}})),
            (false, false) => Reply::Say(DONE.into()),
        };
    }
    if text.contains("<task-notification>") {
        return Reply::Say(NOTIFIED.into());
    }
    if results.iter().any(|r| r["tool_use_id"] == "toolu_main_agent") {
        return Reply::Say(CARRIED_ON.into());
    }
    let mut input = json!({"description":"Make a file","subagent_type":"general-purpose"});
    if text.contains(FOREGROUND) {
        input["prompt"] = json!("SUB_WORK");
        input["run_in_background"] = json!(false);
    } else if text.contains(STOP) {
        input["prompt"] = json!("SUB_HOLD");
        input["run_in_background"] = json!(false);
    } else if text.contains(BACKGROUND) {
        input["prompt"] = json!("SUB_LATE");
    } else {
        return Reply::Say("No ask this model knows.".into());
    }
    Reply::Call(json!({"type":"tool_use","id":"toolu_main_agent","name":"Agent","input":input}))
}

async fn respond(mut stream: TcpStream) -> std::io::Result<()> {
    let Some((head, bytes)) = super::stub::read_request(&mut stream).await else { return Ok(()) };
    if !head.lines().next().unwrap_or_default().starts_with("POST /v1/messages") {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}").await;
    }
    let body: Value = serde_json::from_slice(&bytes)?;
    let reply = reply(&head, &body);
    if body["messages"].to_string().contains("SUB_LATE") && matches!(&reply, Reply::Call(call) if call["name"] == "Bash") {
        // The background subagent's work comes after its parent's turn has ended.
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n").await?;
    static MESSAGE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = format!("msg_subagents_{}", MESSAGE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    event(&mut stream, json!({"type":"message_start","message":{"id":id,"role":"assistant","type":"message","model":body["model"],"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":30,"output_tokens":0}}})).await?;
    let (block, delta, stop) = match &reply {
        Reply::Call(call) => (json!({"type":"tool_use","id":call["id"],"name":call["name"],"input":{}}), json!({"type":"input_json_delta","partial_json":call["input"].to_string()}), "tool_use"),
        Reply::Say(text) => (json!({"type":"text","text":""}), json!({"type":"text_delta","text":text}), "end_turn"),
        Reply::Hold => (json!({"type":"text","text":""}), json!({"type":"text_delta","text":HOLDING}), "end_turn"),
    };
    event(&mut stream, json!({"type":"content_block_start","index":0,"content_block":block})).await?;
    event(&mut stream, json!({"type":"content_block_delta","index":0,"delta":delta})).await?;
    if matches!(reply, Reply::Hold) {
        // Open until Claude Code stops the subagent and hangs up.
        let _ = tokio::time::timeout(Duration::from_secs(120), stream.read_u8()).await;
        return Ok(());
    }
    event(&mut stream, json!({"type":"content_block_stop","index":0})).await?;
    event(&mut stream, json!({"type":"message_delta","delta":{"stop_reason":stop,"stop_sequence":null},"usage":{"output_tokens":8}})).await?;
    event(&mut stream, json!({"type":"message_stop"})).await
}

async fn event(stream: &mut TcpStream, body: Value) -> std::io::Result<()> {
    let kind = body["type"].as_str().unwrap();
    stream.write_all(format!("event: {kind}\ndata: {body}\n\n").as_bytes()).await
}
