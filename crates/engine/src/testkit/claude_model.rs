//! Loopback Messages API for the official Claude Code CLI. Permission requests, tool execution,
//! session storage, and stream-json output all come from Claude Code.
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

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

async fn respond(mut stream: TcpStream) -> std::io::Result<()> {
    let Some((head, bytes)) = super::stub::read_request(&mut stream).await else {
        return Ok(());
    };
    let path = head.lines().next().unwrap_or_default();
    if !path.starts_with("POST /v1/messages?") && !path.starts_with("POST /v1/messages ") {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}").await;
    }
    let body: Value = serde_json::from_slice(&bytes)?;
    let messages = body["messages"].as_array().unwrap();
    let last = messages.iter().rfind(|m| m["role"] == "user").unwrap();
    let text = last["content"].to_string();
    let result = last["content"]
        .as_array()
        .and_then(|parts| parts.iter().find(|p| p["type"] == "tool_result"));
    let content = if let Some(content) = super::claude_subagent::answer(&head, &body) {
        content
    } else if let Some(content) = application_tool(messages, &body["tools"], &text, result) {
        content
    } else if let Some(content) = external_tool(messages, &body["tools"], &text, result) {
        content
    } else if text.contains("SUBAGENT_TOOL") && result.is_none() {
        // A native subagent whose task is to call the pre-approved application tool.
        let agent = ["Agent", "Task"].into_iter().find(|name| body["tools"].as_array().is_some_and(|tools| tools.iter().any(|t| t["name"] == *name)));
        let input = json!({"description": "Read the total", "prompt": "APPTOOL_STANDARD APPROVED", "subagent_type": "general-purpose"});
        json!({"type":"tool_use","id":"toolu_subagent","name":agent.unwrap_or("Agent"),"input":input})
    } else if let Some(result) = result {
        if result["is_error"] == true {
            json!({"type":"text","text":"The tool was refused."})
        } else if result["content"].to_string().contains("Red, Teal") {
            json!({"type":"text","text":"Both the selection and the custom answer arrived."})
        } else if result["content"].to_string().contains("Blue") {
            json!({"type":"text","text":"The person chose Blue."})
        } else {
            json!({"type":"text","text":"The approved command finished."})
        }
    } else if text.contains("APPROVAL")
        && text.contains("# Define work")
        && body["model"].as_str().is_some_and(|m| m.contains("sonnet"))
        && body["output_config"]["effort"] == "low"
    {
        json!({"type":"tool_use","id":"toolu_marker","name":"Bash","input":{"command":"echo approved > marker.txt","description":"Write a test marker"}})
    } else if text.contains("QUESTION") {
        let many = text.contains("MULTIPLE");
        let (id, question) = if many {
            ("toolu_colors", "Choose colors?")
        } else {
            ("toolu_color", "Pick a color?")
        };
        json!({"type":"tool_use","id":id,"name":"AskUserQuestion","input":{"questions":[{
            "header":"Color","question":question,"multiSelect":many,"options":[
                {"label":"Red","description":"Pick red"},{"label":"Blue","description":"Pick blue"}
            ]
        }]}})
    } else if text.contains("CONTINUE")
        && body["model"].as_str().is_some_and(|m| m.contains("sonnet"))
        && body["output_config"]["effort"] == "low"
        && messages
            .iter()
            .any(|m| m["role"] == "assistant" && m["content"].to_string().contains("The approved command finished."))
    {
        json!({"type":"text","text":"The original conversation resumed."})
    } else if text.contains("STUB[hello]") {
        json!({"type":"text","text":"Hello from the stub."})
    } else if text.contains("HOLD") && !text.contains("CONTINUE") {
        // After an interrupt, Claude can group the earlier HOLD and new CONTINUE in one user message.
        json!({"type":"text","text":"Waiting for Stop"})
    } else {
        json!({"type":"text","text":"The expected workflow or session history was missing."})
    };
    let stream = &mut stream;
    stream
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n")
        .await?;
    static MESSAGE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = format!("msg_{}", MESSAGE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let model = &body["model"];
    event(stream, json!({"type":"message_start","message":{"id":id,"role":"assistant","type":"message","model":model,"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":30,"output_tokens":0}}})).await?;
    let tool = content["type"] == "tool_use";
    let (block, delta) = if tool {
        (
            json!({"type":"tool_use","id":content["id"],"name":content["name"],"input":{}}),
            json!({"type":"input_json_delta","partial_json":content["input"].to_string()}),
        )
    } else {
        (
            json!({"type":"text","text":""}),
            json!({"type":"text_delta","text":content["text"]}),
        )
    };
    event(stream, json!({"type":"content_block_start","index":0,"content_block":block})).await?;
    event(stream, json!({"type":"content_block_delta","index":0,"delta":delta})).await?;
    if content["text"] == "Waiting for Stop" {
        // Leave the response open until the client interrupts the active request.
        let _ = stream.read_u8().await;
        return Ok(());
    }
    event(stream, json!({"type":"content_block_stop","index":0})).await?;
    event(stream, json!({"type":"message_delta","delta":{"stop_reason":if tool {"tool_use"} else {"end_turn"},"stop_sequence":null},"usage":{"output_tokens":8}})).await?;
    event(stream, json!({"type":"message_stop"})).await
}

async fn event(stream: &mut TcpStream, body: Value) -> std::io::Result<()> {
    let kind = body["type"].as_str().unwrap();
    stream.write_all(format!("event: {kind}\ndata: {body}\n\n").as_bytes()).await
}

// The scripted model sees only the declared schema and the tool result from Claude.
// It returns the host's text verbatim so a passing run requires actual delivery.
fn application_tool(messages: &[Value], tools: &Value, text: &str, result: Option<&Value>) -> Option<Value> {
    const NAME: &str = "mcp__estimate__read_label";
    // Pre-approved by the application: Claude Code runs it with no prompt.
    const APPROVED: &str = "mcp__estimate__read_total";
    if let Some(result) = result {
        let requested = messages
            .iter()
            .rev()
            .filter(|m| m["role"] == "assistant")
            .find_map(|m| m["content"].as_array()?.iter().rev().find(|b| b["type"] == "tool_use"));
        if requested.is_some_and(|call| call["name"] == NAME || call["name"] == APPROVED) {
            let returned = if result["is_error"] == true {
                "Application tool refused"
            } else {
                let value = &result["content"];
                value
                    .as_str()
                    .or_else(|| value.as_array()?.iter().find_map(|v| v["text"].as_str()))
                    .unwrap_or("Missing tool answer")
            };
            return Some(json!({"type":"text","text":returned}));
        }
        return None;
    }
    if !text.contains("APPTOOL_") {
        return None;
    }
    let offered = tools.as_array()?;
    let names: Vec<_> = offered.iter().filter_map(|t| t["name"].as_str()).collect();
    let tool = offered.iter().find(|t| t["name"] == NAME)?;
    let schema = &tool["input_schema"];
    let expected = json!({"type":"object","properties":{"label":{"type":"string"}},"required":["label"],"additionalProperties":false});
    let restricted = text.contains("APPTOOL_RESTRICTED");
    if schema != &expected || (restricted && names != [NAME, APPROVED]) || (!restricted && !names.contains(&"Bash")) {
        return Some(json!({"type":"text","text":"Incorrect application tool offer"}));
    }
    let arg = if text.contains("WAIT") { "wait" } else { "ready" };
    let name = if text.contains("APPROVED") { APPROVED } else { NAME };
    Some(json!({"type":"tool_use","id":format!("toolu_{}",uuid::Uuid::new_v4().simple()),"name":name,"input":{"label":arg}}))
}

/// The application's own server's `echo`, called for `EXTERNAL_LEDGER`; its answer is repeated as given.
fn external_tool(messages: &[Value], tools: &Value, text: &str, result: Option<&Value>) -> Option<Value> {
    const NAME: &str = "mcp__ledger__echo";
    if let Some(result) = result {
        let requested = messages.iter().rev().filter(|m| m["role"] == "assistant").find_map(|m| m["content"].as_array()?.iter().rev().find(|b| b["type"] == "tool_use"));
        if !requested.is_some_and(|call| call["name"] == NAME) {
            return None;
        }
        return Some(json!({"type":"text","text":format!("The ledger said {}", result["content"])}));
    }
    if !text.contains("EXTERNAL_LEDGER") {
        return None;
    }
    if !tools.as_array()?.iter().any(|t| t["name"] == NAME) {
        return Some(json!({"type":"text","text":"The external tool is missing."}));
    }
    Some(json!({"type":"tool_use","id":format!("toolu_{}",uuid::Uuid::new_v4().simple()),"name":NAME,"input":{}}))
}
