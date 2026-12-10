//! The tool plane's shared-process endpoint for Codex: one per app-server
//! process, living as long as it, with a lease for each thread's running turn
//! in that thread's own project. A restarted Codex gets a fresh endpoint, and
//! the one before admits nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::api::*;
use crate::mcp::{Attribution, Bridge, Endpoint, Server, TurnLease};
use crate::protocol as p;

/// The running process's endpoint and leases. Dropping it withdraws the
/// leases and ends the endpoint (`Bridge`'s drop): it admits nothing more.
#[derive(Default)]
struct Current {
    generation: u64,
    leases: HashMap<ThreadId, TurnLease>,
    bridge: Option<Bridge>,
}

pub struct Plane {
    tools: Option<Arc<Served>>,
    current: Mutex<Current>,
}

impl Plane {
    pub fn new(tools: Option<Arc<Served>>) -> Self {
        Self { tools, current: Mutex::default() }
    }

    /// Starts the endpoint for the Codex process `generation`, ending the one
    /// before. With no application tools there is none.
    pub async fn open(&self, generation: u64) -> Result<()> {
        let Some(tools) = &self.tools else { return Ok(()) };
        let bridge = Bridge::serve(tools, Attribution::SharedProcess).await?;
        let earlier = std::mem::replace(&mut *self.current.lock().unwrap(), Current { generation, leases: HashMap::new(), bridge: Some(bridge) });
        drop(earlier);
        Ok(())
    }

    /// The Codex process `generation` has ended: its endpoint closes.
    pub fn close(&self, generation: u64) {
        let ended = {
            let mut current = self.current.lock().unwrap();
            if current.generation != generation {
                return;
            }
            std::mem::take(&mut *current)
        };
        drop(ended);
    }

    /// The engine is shutting down: the running Codex's endpoint closes, and
    /// this returns once its listener and every connection have been dropped.
    pub async fn shut_down(&self) {
        let ended = std::mem::take(&mut *self.current.lock().unwrap());
        drop(ended.leases);
        if let Some(bridge) = ended.bridge {
            bridge.close().await;
        }
    }

    /// How many threads' leases the running Codex's endpoint holds.
    #[cfg(feature = "testkit")]
    pub fn leases(&self) -> usize {
        self.current.lock().unwrap().leases.len()
    }

    /// The running Codex's endpoint, while it has one.
    pub fn endpoint(&self) -> Option<Endpoint> {
        self.current.lock().unwrap().bridge.as_ref().map(|b| b.endpoint().clone())
    }

    /// What a thread's start, resume or fork on the Codex process
    /// `generation` gives Codex: each namespace as an MCP server at that
    /// process's endpoint, with its bearer, and each pre-approved tool's
    /// `approval_mode`. It goes in the request alone; nothing is written to a
    /// file. None without application tools, or for a process that has ended.
    pub fn config(&self, generation: u64) -> Option<p::ThreadConfig> {
        let current = self.current.lock().unwrap();
        let (Some(bridge), Some(tools)) = (current.bridge.as_ref(), self.tools.as_ref()) else { return None };
        if current.generation != generation {
            return None;
        }
        let endpoint = bridge.endpoint();
        let server = |(server, namespace): (&Server, &ToolNamespace)| {
            let approved = namespace.tools.iter().filter(|t| t.approval == ToolApproval::PreApproved);
            let tools = approved.map(|t| (t.name.clone(), p::McpTool { approval_mode: "approve" })).collect();
            let http_headers = [("Authorization".to_owned(), endpoint.authorization().to_owned())].into();
            (server.name().to_owned(), p::McpServer { url: server.url().to_owned(), http_headers, tools })
        };
        Some(p::ThreadConfig { mcp_servers: endpoint.servers().iter().zip(&tools.tools().namespaces).map(server).collect() })
    }

    /// `thread`'s `turn` runs, in `project`: its calls are admitted until it ends.
    pub fn begin(&self, thread: &ThreadId, turn: &TurnId, project: ProjectId) {
        let mut current = self.current.lock().unwrap();
        let Current { bridge: Some(bridge), leases, .. } = &mut *current else { return };
        leases.remove(thread);
        leases.extend(bridge.begin(thread.clone(), turn.clone(), project).ok().map(|lease| (thread.clone(), lease)));
    }

    /// `thread`'s turn has ended or is being stopped: its calls are refused.
    pub fn end(&self, thread: &ThreadId) {
        let lease = self.current.lock().unwrap().leases.remove(thread);
        drop(lease);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> AppTools {
        let tool = |name: &str, approval| AppTool { name: name.into(), description: String::new(), input_schema: serde_json::json!({"type": "object"}), approval };
        let tools = vec![tool("check", ToolApproval::PreApproved), tool("plot", ToolApproval::Ask)];
        AppTools { namespaces: vec![ToolNamespace { name: "estimate".into(), description: String::new(), tools }], handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }) }
    }

    /// The running process's endpoint and bearer, with each pre-approved tool's own setting.
    #[tokio::test]
    async fn each_thread_request_names_the_running_processs_endpoint() {
        let plane = Plane::new(Some(Arc::new(Served::application(tools()))));
        assert!(plane.config(1).is_none(), "no process yet");
        plane.open(1).await.unwrap();
        let endpoint = plane.endpoint().unwrap();
        let config = serde_json::to_value(plane.config(1).unwrap()).unwrap();
        let expected = serde_json::json!({"mcp_servers": {"estimate": {
            "url": endpoint.servers()[0].url(),
            "http_headers": {"Authorization": endpoint.authorization()},
            "tools": {"check": {"approval_mode": "approve"}},
        }}});
        assert_eq!(config, expected);
        assert!(plane.config(2).is_none(), "nor for a process that is not the running one");
        plane.close(1);
        assert!(plane.config(1).is_none(), "nor once it has ended");
        let mut asked = tools();
        asked.namespaces[0].tools[0].approval = ToolApproval::Ask;
        let plane = Plane::new(Some(Arc::new(Served::application(asked))));
        plane.open(3).await.unwrap();
        assert!(serde_json::to_value(plane.config(3).unwrap()).unwrap()["mcp_servers"]["estimate"].get("tools").is_none(), "no tool pre-approved");
        assert!(Plane::new(None).config(1).is_none(), "no application tools");
    }
}
