//! A scenario's stub model, behind each supplier's own model API on loopback:
//! the Responses API for Codex (the testkit's stub), the Messages API for
//! Claude Code and the Gemini API for Antigravity. Each turn is picked by the
//! last `STUB[key]` in the person's latest message.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::scenario::{Ask, Script};
use crate::api::Harness;
use crate::testkit::stub::{self, Reply, Stub};

/// What the model does with one request.
#[derive(Debug, PartialEq)]
enum Act {
    Say(String),
    Run(String),
    Ask(Vec<Ask>),
    Hold(String),
}

/// What `script` does with a request whose whole text is `request`, `output`
/// being its call's output once the harness returned one.
fn act(script: &Script, request: &str, output: Option<&str>) -> Act {
    let say = || script.say.clone().unwrap_or_default();
    if let Some(output) = output {
        return match script.heard.iter().all(|heard| output.contains(heard.as_str())) {
            true => Act::Say(say()),
            false => Act::Say("The answer did not arrive.".into()),
        };
    }
    if !script.needs.iter().all(|need| request.contains(need.as_str())) {
        return Act::Say("Something this turn needs is missing.".into());
    }
    match (&script.run, &script.ask, &script.hold) {
        (Some(command), _, _) => Act::Run(command.clone()),
        (_, Some(questions), _) => Act::Ask(questions.clone()),
        (_, _, Some(text)) => Act::Hold(text.clone()),
        _ => Act::Say(say()),
    }
}

/// The key of the last `STUB[key]` in `text`.
fn key(text: &str) -> Option<&str> {
    let (_, rest) = text.rsplit_once("STUB[")?;
    rest.split_once(']').map(|(key, _)| key)
}

/// The model for `harness`, serving `scripts`: its base URL, and what keeps it running.
pub async fn start(harness: Harness, scripts: BTreeMap<String, Script>) -> (String, Option<Stub>) {
    match harness {
        Harness::Codex => {
            let stub = Stub::start().await;
            for (name, script) in scripts {
                let key = name.clone();
                stub.script(&name, Arc::new(move |request: &stub::Request| codex(&key, &script, request)));
            }
            (stub.base_url(), Some(stub))
        }
        Harness::ClaudeCode => (serve(Arc::new(scripts), Api::Messages).await, None),
        Harness::Antigravity => (serve(Arc::new(scripts), Api::Gemini).await, None),
    }
}

fn codex(key: &str, script: &Script, request: &stub::Request) -> Reply {
    let outputs: Vec<&str> = request.outputs.values().map(String::as_str).collect();
    let output = (!outputs.is_empty()).then(|| outputs.join("\n"));
    let call = format!("call_{key}");
    match act(script, &request.body.to_string(), output.as_deref()) {
        Act::Say(text) => Reply::Items(vec![stub::message(&format!("msg_{key}_{}", outputs.len()), &text)]),
        Act::Run(command) => Reply::Items(vec![stub::shell_call(&call, &command, true)]),
        Act::Ask(questions) => {
            let questions: Vec<Value> = questions
                .iter()
                .enumerate()
                .map(|(n, q)| json!({"id": format!("q{}", n + 1), "header": q.header, "question": q.question, "options": q.options.iter().map(|o| json!({"label": o, "description": o})).collect::<Vec<_>>()}))
                .collect();
            Reply::Items(vec![stub::question_call(&call, json!(questions))])
        }
        Act::Hold(text) => Reply::HangAfter(text),
    }
}

/// A model API served on loopback: what it does with a request, and how it says it.
#[derive(Clone, Copy)]
enum Api {
    Messages,
    Gemini,
}

/// Serves `api`'s model on loopback until the process ends.
async fn serve(scripts: Arc<BTreeMap<String, Script>>, api: Api) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let scripts = scripts.clone();
            tokio::spawn(async move { respond(stream, &scripts, api).await });
        }
    });
    url
}

async fn respond(mut stream: TcpStream, scripts: &BTreeMap<String, Script>, api: Api) {
    let Some((head, bytes)) = stub::read_request(&mut stream).await else { return };
    let line = head.lines().next().unwrap_or_default().to_string();
    let body = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
    let acted = match api {
        Api::Messages => messages(scripts, &line, &body),
        Api::Gemini => gemini(scripts, &line, &body),
    };
    match (acted, api) {
        (Some((act, model)), Api::Messages) => messages_reply(&mut stream, act, model).await,
        (Some((act, _)), Api::Gemini) => gemini_reply(&mut stream, act).await,
        (None, _) => {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        }
    }
}

// ---------- Claude Code: the Messages API ----------

fn messages(scripts: &BTreeMap<String, Script>, line: &str, body: &Value) -> Option<(Act, Option<String>)> {
    if !(line.starts_with("POST /v1/messages?") || line.starts_with("POST /v1/messages ")) {
        return None;
    }
    let messages = body["messages"].as_array()?;
    let user = |m: &&Value| m["role"] == "user";
    let text = |m: &Value| match &m["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    let model = body["model"].as_str().map(String::from);
    let Some(script) = messages.iter().rev().filter(user).find_map(|m| key(&text(m)).map(String::from)).and_then(|k| scripts.get(&k)) else {
        return Some((Act::Say("OK".into()), model));
    };
    let last = messages.iter().rfind(user)?;
    let output = last["content"].as_array().and_then(|parts| parts.iter().find(|p| p["type"] == "tool_result")).map(|result| match result["is_error"] == true {
        true => String::new(),
        false => result["content"].to_string(),
    });
    Some((act(script, &body["messages"].to_string(), output.as_deref()), model))
}

async fn messages_reply(stream: &mut TcpStream, act: Act, model: Option<String>) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if stream.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    static MESSAGE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = format!("msg_{}", MESSAGE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let start = json!({"type":"message_start","message":{"id":id,"role":"assistant","type":"message","model":model,"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":30,"output_tokens":0}}});
    let tool = |name: &str, input: Value| (json!({"type":"tool_use","id":format!("toolu_{}", uuid::Uuid::new_v4().simple()),"name":name,"input":{}}), json!({"type":"input_json_delta","partial_json":input.to_string()}));
    let text = |text: &str| (json!({"type":"text","text":""}), json!({"type":"text_delta","text":text}));
    let (block, delta, held) = match &act {
        Act::Say(said) => (text(said).0, text(said).1, false),
        Act::Hold(said) => (text(said).0, text(said).1, true),
        Act::Run(command) => {
            let (block, delta) = tool("Bash", json!({"command": command, "description": "Run the scenario's command"}));
            (block, delta, false)
        }
        Act::Ask(questions) => {
            let questions: Vec<Value> = questions
                .iter()
                .map(|q| json!({"header": q.header, "question": q.question, "multiSelect": q.many, "options": q.options.iter().map(|o| json!({"label": o, "description": format!("Pick {o}")})).collect::<Vec<_>>()}))
                .collect();
            let (block, delta) = tool("AskUserQuestion", json!({"questions": questions}));
            (block, delta, false)
        }
    };
    let tool_use = block["type"] == "tool_use";
    let events = [start, json!({"type":"content_block_start","index":0,"content_block":block}), json!({"type":"content_block_delta","index":0,"delta":delta})];
    for body in events {
        if event(stream, body).await.is_err() {
            return;
        }
    }
    if held {
        // Open until the harness stops the turn and hangs up.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(120), stream.read_u8()).await;
        return;
    }
    let stop = if tool_use { "tool_use" } else { "end_turn" };
    for body in [json!({"type":"content_block_stop","index":0}), json!({"type":"message_delta","delta":{"stop_reason":stop,"stop_sequence":null},"usage":{"output_tokens":8}}), json!({"type":"message_stop"})] {
        if event(stream, body).await.is_err() {
            return;
        }
    }
}

async fn event(stream: &mut TcpStream, body: Value) -> std::io::Result<()> {
    let kind = body["type"].as_str().unwrap_or_default().to_string();
    stream.write_all(format!("event: {kind}\ndata: {body}\n\n").as_bytes()).await
}

// ---------- Antigravity: the Gemini API ----------

fn gemini(scripts: &BTreeMap<String, Script>, line: &str, body: &Value) -> Option<(Act, Option<String>)> {
    if !line.contains(":streamGenerateContent") {
        return None;
    }
    // A request without tools is the agent's own housekeeping, not the person's turn.
    if body.get("tools").is_none() {
        return Some((Act::Say("OK".into()), None));
    }
    let contents = body["contents"].as_array()?;
    let request = contents
        .iter()
        .rev()
        .filter_map(|m| m["parts"].as_array())
        .flat_map(|parts| parts.iter().rev())
        .filter_map(|p| p["text"].as_str())
        .find(|text| text.contains("<USER_REQUEST>"))
        .unwrap_or_default();
    let Some(script) = key(request).and_then(|k| scripts.get(k)) else {
        return Some((Act::Say("OK".into()), None));
    };
    let output = contents.last().and_then(|m| m["parts"].as_array()).and_then(|parts| parts.iter().find_map(|p| p.get("functionResponse"))).map(Value::to_string);
    Some((act(script, &body["contents"].to_string(), output.as_deref()), None))
}

async fn gemini_reply(stream: &mut TcpStream, act: Act) {
    let part = match &act {
        Act::Say(text) | Act::Hold(text) => json!({"text": text}),
        Act::Run(command) => json!({"functionCall":{"name":"run_command","args":{"CommandLine":command,"IsDaemon":false,"WaitMsBeforeAsync":500,"toolSummary":"Run the scenario's command"}}}),
        Act::Ask(questions) => {
            let questions: Vec<Value> = questions.iter().map(|q| json!({"question": q.question, "options": q.options, "is_multi_select": q.many})).collect();
            json!({"functionCall":{"name":"ask_question","args":{"questions": questions}}})
        }
    };
    let held = matches!(act, Act::Hold(_));
    let mut candidate = json!({"content":{"role":"model","parts":[part]},"index":0});
    if !held {
        candidate["finishReason"] = json!("STOP");
    }
    let result = json!({"candidates":[candidate],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":10,"totalTokenCount":20}});
    let data = format!("data: {result}\n\n");
    if held {
        // No length: the stream stays open until the agent stops the turn and hangs up.
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        if stream.write_all(format!("{head}{data}").as_bytes()).await.is_ok() {
            let _ = stream.flush().await;
            let _ = tokio::time::timeout(std::time::Duration::from_secs(120), stream.read_u8()).await;
        }
        return;
    }
    let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}", data.len());
    let _ = stream.write_all(response.as_bytes()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_calls_then_says_once_the_output_holds_what_it_heard() {
        let script = Script { run: Some("printf ok".into()), heard: vec!["ok".into()], say: Some("Done.".into()), ..Script::default() };
        assert_eq!(act(&script, "go", None), Act::Run("printf ok".into()));
        assert_eq!(act(&script, "go", Some("ok")), Act::Say("Done.".into()));
        assert_eq!(act(&script, "go", Some("no")), Act::Say("The answer did not arrive.".into()));
        let needs = Script { needs: vec!["earlier".into()], say: Some("Here.".into()), ..Script::default() };
        assert_eq!(act(&needs, "the earlier turn", None), Act::Say("Here.".into()));
        assert_eq!(act(&needs, "nothing", None), Act::Say("Something this turn needs is missing.".into()));
        assert_eq!(key("STUB[a] then STUB[b] go"), Some("b"));
        assert_eq!(key("none"), None);
    }
}
