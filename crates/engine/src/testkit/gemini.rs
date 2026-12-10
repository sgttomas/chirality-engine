//! A loopback Gemini Developer API endpoint for the unmodified Antigravity executable.
//! Only model text and function calls are scripted. The agent runs the tools, requests
//! permission, interprets answers, and stores and reloads the conversation.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub async fn listen(scratch: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let scratch = scratch.clone();
            tokio::spawn(async move { serve(stream, &scratch).await });
        }
    });
    url
}

async fn serve(mut stream: TcpStream, scratch: &Path) {
    let Some((head, bytes)) = super::stub::read_request(&mut stream).await else {
        return;
    };
    if !head
        .lines()
        .next()
        .is_some_and(|l| l.contains(":streamGenerateContent"))
    {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
            .await;
        return;
    }
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let transcript = body["contents"].to_string();
    let last_request = body["contents"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .filter_map(|m| m["parts"].as_array())
        .flat_map(|parts| parts.iter().rev())
        .filter_map(|p| p["text"].as_str())
        .find(|text| text.contains("<USER_REQUEST>"))
        .unwrap_or_default();
    let last_parts = body["contents"]
        .as_array()
        .unwrap()
        .last()
        .and_then(|m| m["parts"].as_array());
    let output = last_parts
        .into_iter()
        .flatten()
        .find_map(|p| p.get("functionResponse"))
        .map(Value::to_string);
    let is_agent = body.get("tools").is_some();
    let part = if !is_agent {
        json!({"text":"Local workflow check"})
    } else if let Some(part) = super::gemini_subagent::answer(&body, last_request, scratch).await {
        part
    } else if last_request.contains("STUB[hello]") {
        json!({"text":"Hello from the stub."})
    } else if last_request.contains("Delegate the measurement") {
        match output {
            // Antigravity's subagents run on their own: the turn waits for the subagent's measurement.
            _ if transcript.contains("has gone idle") => json!({"text":"Delegated."}),
            Some(_) => {
                for _ in 0..300 {
                    if DELEGATED.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
                json!({"text":"Delegated."})
            }
            None => json!({"functionCall":{"name":"invoke_subagent","args":{"TypeName":"self","Role":"Measurement Reader","Prompt":"Measure application delegated"}}}),
        }
    } else if last_request.contains("Measure application") || transcript.contains("Measure application delegated") {
        // A subagent's task is its first message, not a person's request.
        let prompt = if last_request.contains("Measure application") { last_request } else { &transcript };
        measure(&body, prompt, last_parts.and_then(|parts| parts.iter().find_map(|p| p.get("functionResponse"))))
    } else if last_request.contains("Read the ledger") {
        ledger(&body, output.as_deref())
    } else if last_request.contains("Pause for Stop") {
        std::fs::write(scratch.join("model-waiting"), "").unwrap();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(45), stream.read_u8()).await;
        return;
    } else if last_request.contains("Continue the same conversation") {
        let reply = if transcript.contains("Approved command completed.") {
            "The earlier approved command is in this conversation."
        } else {
            "The earlier conversation is missing."
        };
        json!({"text":reply})
    } else if last_request.contains("Ask for two choices") {
        match output {
            Some(text)
                if text.contains("A1: Blue, Green, Yellow") && text.contains("A2: Charlie") =>
            {
                json!({"text":"Both answers reached the model."})
            }
            Some(_) => json!({"text":"An answer is missing."}),
            None => json!({"functionCall":{"name":"ask_question","args":{"questions":[
                {"question":"Choose colors","is_multi_select":true,"options":["Blue","Green"]},
                {"question":"Choose a letter","options":["Alpha","Bravo"]}
            ]}}}),
        }
    } else if last_request.contains("Ask about the result") {
        match output {
            Some(text) if text.contains("Green") => json!({"text":"The person chose Green."}),
            Some(_) => json!({"text":"Missing answer."}),
            None => json!({"functionCall":{"name":"ask_question","args":{"questions":[
                {"question":"Which color?","options":["Blue","Green"]}
            ]}}}),
        }
    } else if !last_request.contains("Evaluate the example")
        || !last_request.contains("evaluation-report")
    {
        json!({"text":"The workflow is missing."})
    } else {
        match output {
            Some(text) if text.contains("chirality-loopback") && text.contains("code 0") => {
                json!({"text":"Approved command completed."})
            }
            Some(_) => json!({"text":"The command was refused or failed."}),
            None => json!({"functionCall":{"name":"run_command","args":{
                "CommandLine":"printf chirality-loopback","IsDaemon":false,
                "WaitMsBeforeAsync":500,"toolSummary":"Print a local test marker"
            }}}),
        }
    };
    let result = json!({
        "candidates":[{"content":{"role":"model","parts":[part]},"finishReason":"STOP","index":0}],
        "usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":10,"totalTokenCount":20}
    });
    let data = format!("data: {result}\n\n");
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
        data.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

/// Echo only the measurement supplied by the unmodified CLI's tool result.
/// A subagent's measurement has been answered.
static DELEGATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn measure(body: &Value, prompt: &str, output: Option<&Value>) -> Value {
    let location = ["named", "east", "wait", "west", "delegated"].into_iter()
        .find(|s| prompt.contains(&format!("Measure application {s}"))).expect("measurement site");
    let declarations: Vec<_> = body["tools"].as_array().into_iter().flatten()
        .filter_map(|t| t["functionDeclarations"].as_array()).flatten()
        .filter_map(|tool| tool["name"].as_str()).collect();
    let named = location == "named";
    let function = if named { "call_mcp_tool" } else { "mcp_domain_measure" };
    if !declarations.contains(&function) || declarations.contains(&"run_command") == named {
        return json!({"text":"The expected tool offer is missing."});
    }
    if let Some(result) = output {
        DELEGATED.fetch_or(location == "delegated", std::sync::atomic::Ordering::SeqCst);
        let reading = result.pointer("/response/output").and_then(Value::as_str).and_then(|s| s.lines().find(|l| l.starts_with("measurement-")));
        return json!({"text":reading.unwrap_or("Measurement declined.")});
    }
    let args = if named {
        json!({"ServerName":"domain","ToolName":"measure","Arguments":{"location":location}})
    } else {
        json!({"location":location,"toolSummary":"Read the application measurement"})
    };
    json!({"functionCall":{"name":function,"args":args}})
}

/// The application's own server's `echo`, called for "Read the ledger"; its answer is repeated as given.
fn ledger(body: &Value, output: Option<&str>) -> Value {
    if let Some(output) = output {
        return json!({"text":format!("The ledger said {output}")});
    }
    let offered = body["tools"].as_array().into_iter().flatten().filter_map(|t| t["functionDeclarations"].as_array()).flatten().any(|tool| tool["name"] == "mcp_ledger_echo");
    match offered {
        true => json!({"functionCall":{"name":"mcp_ledger_echo","args":{"toolSummary":"Read the ledger"}}}),
        false => json!({"text":"The ledger tool is missing."}),
    }
}
