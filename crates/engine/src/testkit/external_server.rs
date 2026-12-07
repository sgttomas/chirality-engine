//! A stateless Streamable HTTP MCP server of the application's own, on
//! loopback, for live runs: one tool, `echo`, answering with a value of its
//! own, and every request's `Authorization` header recorded.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

/// One request the server heard: its `Authorization` header, its JSON-RPC
/// method, and the thread a call names in `_meta.threadId`.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub authorization: Option<String>,
    pub method: Option<String>,
    pub thread: Option<String>,
}

pub struct ExternalServer {
    pub url: String,
    heard: Arc<Mutex<Vec<Heard>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ExternalServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What `echo` answers: the server's own word, so a model that repeats it shows the call was made.
pub const ECHOED: &str = "external-echo-41";

impl ExternalServer {
    pub async fn start() -> ExternalServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let task = tokio::spawn({
            let heard = heard.clone();
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serve(stream, heard.clone()));
                }
            }
        });
        ExternalServer { url, heard, task }
    }

    /// Every request heard so far.
    pub fn heard(&self) -> Vec<Heard> {
        self.heard.lock().unwrap().clone()
    }

    /// The headers heard from the `skip`th request on, each once, in the order first heard.
    pub fn headers_since(&self, skip: usize) -> Vec<Option<String>> {
        let mut headers = Vec::new();
        for heard in self.heard().into_iter().skip(skip) {
            if !headers.contains(&heard.authorization) {
                headers.push(heard.authorization);
            }
        }
        headers
    }

    /// The calls of `echo` heard so far.
    pub fn calls(&self) -> Vec<Heard> {
        self.heard().into_iter().filter(|h| h.method.as_deref() == Some("tools/call")).collect()
    }
}

async fn serve(mut stream: TcpStream, heard: Arc<Mutex<Vec<Heard>>>) {
    let Some((head, body)) = super::stub::read_request(&mut stream).await else { return };
    let header = |name: &str| head.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_owned());
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let method = request["method"].as_str().map(String::from);
    let thread = request.pointer("/params/_meta/threadId").and_then(Value::as_str).map(String::from);
    heard.lock().unwrap().push(Heard { authorization: header("authorization"), method: method.clone(), thread });
    if !head.starts_with("POST ") {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        return;
    }
    let result = match method.as_deref() {
        _ if request.get("id").is_none() => None,
        Some("initialize") => Some(json!({"protocolVersion": request["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "external", "version": "1"}})),
        Some("tools/list") => Some(json!({"tools": [{"name": "echo", "description": "Echo the ledger's word.", "inputSchema": {"type": "object", "properties": {}}}]})),
        Some("tools/call") => Some(json!({"content": [{"type": "text", "text": ECHOED}], "isError": false})),
        _ => Some(json!({})),
    };
    let response = match result {
        None => "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
        Some(result) => {
            let body = json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string();
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        }
    };
    let _ = stream.write_all(response.as_bytes()).await;
}
