//! What a Claude Code or Antigravity supplier asks of its session's tool
//! endpoint, heard on the way: each endpoint URL the adapter gives the
//! supplier points at a loopback proxy that passes every request on as it was
//! sent and notes it with its answer, and with the turn the engine was
//! running when the answer came back. Live, the frames are taped too; in a
//! replay, the recording's calls go through the proxy the same way.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use regex::Regex;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::api::{Event, Harness, ThreadId, TurnId};
use crate::frames::{FrameError, FrameSink, Frames};
use crate::harness::supplied::Suppliers;
use crate::testkit::conformance::supply::Native;

/// One MCP request: its body as sent (its authorization left out), the
/// answer, and the thread and turn running when it was answered.
#[derive(Clone, Debug)]
pub struct Call {
    pub request: String,
    pub body: Value,
    pub answer: Value,
    pub running: Option<(ThreadId, TurnId)>,
}

/// The requests heard, and the turn the engine is running.
#[derive(Default)]
pub struct Heard {
    calls: Mutex<Vec<Call>>,
    running: Mutex<Option<(ThreadId, TurnId)>>,
}

impl Heard {
    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    /// The `tools/call` requests heard, by tool.
    pub fn tool_calls(&self, tool: &str) -> Vec<Call> {
        self.calls().into_iter().filter(|c| c.body["method"] == "tools/call" && c.body["params"]["name"] == tool).collect()
    }

    /// Follows the engine's events: the turn running is the one started and not yet ended.
    pub fn follow(self: &Arc<Self>, mut events: tokio::sync::broadcast::Receiver<crate::api::Numbered>) {
        let heard = self.clone();
        tokio::spawn(async move {
            while let Ok(numbered) = events.recv().await {
                match numbered.event {
                    Event::TurnStarted { thread, turn } => *heard.running.lock().unwrap() = Some((thread, turn)),
                    Event::TurnEnded { .. } => *heard.running.lock().unwrap() = None,
                    _ => {}
                }
            }
        });
    }
}

/// Suppliers as `native` gives them (launched and taped, or a recording
/// played), each one's requests of its tool endpoint heard.
pub struct Watched {
    pub native: Arc<Native>,
    pub heard: Arc<Heard>,
}

impl Watched {
    fn heard(&self, frames: Frames) -> Frames {
        let Frames { source, sink, supplier } = frames;
        Frames { source, sink: Arc::new(Proxied { inner: sink, heard: self.heard.clone(), proxies: Mutex::default() }), supplier }
    }
}

impl Suppliers for Watched {
    fn instead(&self, harness: Harness) -> Option<Frames> {
        self.native.instead(harness).map(|frames| self.heard(frames))
    }

    fn launched(&self, harness: Harness, frames: Frames) -> Frames {
        self.native.launched(harness, self.heard(frames))
    }

    fn new_session(&self) -> Option<String> {
        self.native.new_session()
    }
}

/// The adapter's frames on their way to the supplier, each endpoint URL in them pointed at a proxy.
struct Proxied {
    inner: Arc<dyn FrameSink>,
    heard: Arc<Heard>,
    /// Each endpoint's proxy, by the endpoint's address.
    proxies: Mutex<HashMap<String, String>>,
}

#[async_trait::async_trait]
impl FrameSink for Proxied {
    async fn send(&self, frame: &[u8]) -> std::result::Result<(), FrameError> {
        let mut text = String::from_utf8_lossy(frame).into_owned();
        let found: Vec<String> = Regex::new(r"http://127\.0\.0\.1:\d+/mcp/").unwrap().find_iter(&text).map(|m| m.as_str().trim_end_matches("/mcp/").to_owned()).collect();
        for upstream in found {
            let known = self.proxies.lock().unwrap().get(&upstream).cloned();
            let proxy = match known {
                Some(proxy) => proxy,
                None => {
                    let proxy = proxy(upstream.trim_start_matches("http://").to_owned(), self.heard.clone()).await;
                    self.proxies.lock().unwrap().insert(upstream.clone(), proxy.clone());
                    proxy
                }
            };
            text = text.replace(&upstream, &proxy);
        }
        self.inner.send(text.as_bytes()).await
    }

    async fn close(&self) {
        self.inner.close().await;
    }
}

/// A loopback proxy to `upstream`, the endpoint's address.
async fn proxy(upstream: String, heard: Arc<Heard>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(pass(client, upstream.clone(), heard.clone()));
        }
    });
    address
}

/// Passes one request on, as its own connection: the endpoint takes only its own host.
async fn pass(mut client: TcpStream, upstream: String, heard: Arc<Heard>) {
    let Some((head, body)) = super::stub::read_request(&mut client).await else { return };
    let Ok(mut server) = TcpStream::connect(&upstream).await else { return };
    let request = head.lines().next().unwrap_or_default().to_owned();
    let kept: Vec<&str> = head.lines().filter(|l| !["connection:", "host:"].iter().any(|h| l.to_ascii_lowercase().starts_with(h))).collect();
    let _ = server.write_all(format!("{}\r\nHost: {upstream}\r\nConnection: close\r\n\r\n", kept.join("\r\n")).as_bytes()).await;
    let _ = server.write_all(&body).await;
    let mut answer = Vec::new();
    let _ = server.read_to_end(&mut answer).await;
    let running = heard.running.lock().unwrap().clone();
    let _ = client.write_all(&answer).await;
    let _ = client.shutdown().await;
    let answer = String::from_utf8_lossy(&answer);
    let answer = answer.split_once("\r\n\r\n").and_then(|(_, b)| serde_json::from_str(b).ok()).unwrap_or(Value::Null);
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    heard.calls.lock().unwrap().push(Call { request, body, answer, running });
}

impl Call {
    /// The call as evidence: what was sent, answered, and the turn running.
    pub fn to_json(&self) -> Value {
        json!({"request": self.request, "body": self.body, "answer": self.answer, "running": self.running.as_ref().map(|(t, n)| json!([t.0, n.0]))})
    }
}
