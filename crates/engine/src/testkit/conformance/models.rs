//! A scenario's stub model, behind each supplier's own model API on loopback:
//! the Responses API for Codex (the testkit's stub), the Messages API for
//! Claude Code and the Gemini API for Antigravity. Each turn is picked by the
//! last `STUB[key]` in the person's latest message.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::scenario::{Ask, Call, Script};
use crate::api::Harness;
use crate::testkit::stub::{self, Reply, Stub};

/// What the model does with one request.
#[derive(Debug, PartialEq)]
enum Act {
    Say(String),
    Run(String),
    Ask(Vec<Ask>),
    Hold(String),
    /// The `n`th of the script's calls of the engine's own tools.
    Call(usize, Call),
}

/// The namespace the engine's own tools are served in.
const OWN: &str = crate::assignment::NAMESPACE;

/// A thread id as a supplier's conversation holds one.
fn thread_id() -> regex::Regex {
    regex::Regex::new(r"(?:claudeCode:|antigravity:)?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").unwrap()
}

/// `call`'s arguments, `$assigned` the thread `request` last lists as the
/// one this thread assigned, or else, where it assigned none, as one with no
/// relation to it.
fn arguments(call: &Call, request: &str) -> Value {
    let unrelated = || request.rmatch_indices("relation").map(|(at, _)| at).find(|at| request[*at..].chars().take(16).collect::<String>().contains("null"));
    let listed = request.rfind("you assigned it").or_else(unrelated).and_then(|at| thread_id().find_iter(&request[..at]).last()).map(|m| m.as_str().to_owned());
    let text = call.arguments.to_string().replace("$assigned", listed.as_deref().unwrap_or("none listed"));
    serde_json::from_str(&text).expect("the arguments stay JSON")
}

/// What `script` does with a request whose whole text is `request`, `output`
/// being its call's output once the harness returned one; `done` of its calls
/// of the engine's own tools have their output.
fn act(script: &Script, request: &str, output: Option<&str>, done: usize) -> Act {
    let say = || script.say.clone().unwrap_or_default();
    if !script.calls.is_empty() {
        return match script.calls.get(done) {
            Some(call) => Act::Call(done, call.clone()),
            None => Act::Say(say()),
        };
    }
    if let Some(output) = output {
        return match script.heard.iter().all(|heard| output.contains(heard.as_str())) {
            true => Act::Say(say()),
            false => Act::Say("The answer did not arrive.".into()),
        };
    }
    if !script.needs.iter().all(|need| request.contains(need.as_str())) {
        return Act::Say("Something this turn needs is missing.".into());
    }
    if script.lacks.iter().any(|gone| request.contains(gone.as_str())) {
        return Act::Say("Something this turn should not see is there.".into());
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
    let done = (0..script.calls.len()).take_while(|n| request.outputs.contains_key(&format!("{call}_{n}"))).count();
    let body = request.body.to_string();
    match act(script, &body, output.as_deref(), done) {
        Act::Call(n, own) => Reply::Items(vec![stub::tool_call(&format!("{call}_{n}"), &format!("mcp__{OWN}"), &own.tool, arguments(&own, &body))]),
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
    let request = body["messages"].to_string();
    let done = (0..script.calls.len()).take_while(|n| request.contains(&format!("\"toolu_{}_{n}\"", script_key(messages, &text)))).count();
    Some((act(script, &request, output.as_deref(), done).with_request(&request, &script_key(messages, &text)), model))
}

/// The key of the person's latest message that names one.
fn script_key(messages: &[Value], text: &impl Fn(&Value) -> String) -> String {
    messages.iter().rev().filter(|m| m["role"] == "user").find_map(|m| key(&text(m)).map(String::from)).unwrap_or_default()
}

impl Act {
    /// A call's arguments as `request` resolves them, and its id.
    fn with_request(self, request: &str, key: &str) -> Act {
        match self {
            Act::Call(n, call) => Act::Call(n, Call { tool: format!("{key}\u{0}{}", call.tool), arguments: arguments(&call, request) }),
            other => other,
        }
    }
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
        Act::Call(n, call) => {
            let (key, name) = call.tool.split_once('\u{0}').expect("a call's key");
            let block = json!({"type":"tool_use","id":format!("toolu_{key}_{n}"),"name":format!("mcp__{OWN}__{name}"),"input":{}});
            (block, json!({"type":"input_json_delta","partial_json":call.arguments.to_string()}), false)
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
    // The engine's tools answered since the person's request.
    let asked = contents.iter().rposition(|m| m["parts"].as_array().is_some_and(|parts| parts.iter().any(|p| p["text"].as_str() == Some(request)))).unwrap_or_default();
    let own = |p: &&Value| p["functionResponse"]["name"].as_str().is_some_and(|n| n.starts_with(&format!("mcp_{OWN}_")) || n == "call_mcp_tool");
    let done = contents[asked..].iter().filter_map(|m| m["parts"].as_array()).flatten().filter(own).count();
    let declared = |name: &str| body["tools"].as_array().into_iter().flatten().filter_map(|t| t["functionDeclarations"].as_array()).flatten().any(|t| t["name"] == name);
    let request = body["contents"].to_string();
    let act = match act(script, &request, output.as_deref(), done) {
        Act::Call(n, call) => {
            let form = if declared(&format!("mcp_{OWN}_{}", call.tool)) { "eager" } else { "lazy" };
            Act::Call(n, Call { tool: format!("{form}\u{0}{}", call.tool), arguments: arguments(&call, &request) })
        }
        other => other,
    };
    Some((act, None))
}

async fn gemini_reply(stream: &mut TcpStream, act: Act) {
    let part = match &act {
        Act::Say(text) | Act::Hold(text) => json!({"text": text}),
        Act::Run(command) => json!({"functionCall":{"name":"run_command","args":{"CommandLine":command,"IsDaemon":false,"WaitMsBeforeAsync":500,"toolSummary":"Run the scenario's command"}}}),
        Act::Call(_, call) => match call.tool.split_once('\u{0}').expect("a call's form") {
            ("eager", tool) => {
                let mut args = call.arguments.clone();
                args["toolSummary"] = json!(format!("The engine's {tool}"));
                json!({"functionCall":{"name":format!("mcp_{OWN}_{tool}"),"args":args}})
            }
            (_, tool) => json!({"functionCall":{"name":"call_mcp_tool","args":{"ServerName":OWN,"ToolName":tool,"Arguments":call.arguments}}}),
        },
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
        assert_eq!(act(&script, "go", None, 0), Act::Run("printf ok".into()));
        assert_eq!(act(&script, "go", Some("ok"), 0), Act::Say("Done.".into()));
        assert_eq!(act(&script, "go", Some("no"), 0), Act::Say("The answer did not arrive.".into()));
        let needs = Script { needs: vec!["earlier".into()], say: Some("Here.".into()), ..Script::default() };
        assert_eq!(act(&needs, "the earlier turn", None, 0), Act::Say("Here.".into()));
        assert_eq!(act(&needs, "nothing", None, 0), Act::Say("Something this turn needs is missing.".into()));
        let lacks = Script { needs: vec!["kept".into()], lacks: vec!["dropped".into()], say: Some("Here.".into()), ..Script::default() };
        assert_eq!(act(&lacks, "the kept turn", None, 0), Act::Say("Here.".into()));
        assert_eq!(act(&lacks, "the kept turn and the dropped one", None, 0), Act::Say("Something this turn should not see is there.".into()));
        assert_eq!(key("STUB[a] then STUB[b] go"), Some("b"));
        let calls = Script { calls: vec![Call { tool: "threads".into(), arguments: json!({}) }, Call { tool: "read".into(), arguments: json!({"thread": "$assigned"}) }], say: Some("Read.".into()), ..Script::default() };
        assert_eq!(act(&calls, "go", None, 0), Act::Call(0, calls.calls[0].clone()));
        assert_eq!(act(&calls, "go", Some("x"), 2), Act::Say("Read.".into()));
        let listed = r#"{\"id\":\"claudeCode:00000000-0000-0000-0000-000000000003\",\"relation\":\"it assigned you\"},{\"id\":\"019a1f77-98fc-79b0-ba35-59daa5dfba53\",\"relation\":\"you assigned it\"}"#;
        assert_eq!(arguments(&calls.calls[1], listed), json!({"thread": "019a1f77-98fc-79b0-ba35-59daa5dfba53"}));
        assert_eq!(arguments(&calls.calls[1], "none"), json!({"thread": "none listed"}));
        assert_eq!(key("none"), None);
    }
}
