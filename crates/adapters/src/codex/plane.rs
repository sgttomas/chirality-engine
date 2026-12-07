//! The tool plane's shared-process endpoint for Codex: one per app-server
//! process, living as long as it, with a lease for each thread's running turn
//! in that thread's own project. A restarted Codex gets a fresh endpoint, and
//! the one before admits nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::api::*;
use crate::mcp::{Attribution, Bridge, Endpoint, TurnLease};

#[derive(Default)]
struct Current {
    generation: u64,
    bridge: Option<Arc<Bridge>>,
    leases: HashMap<ThreadId, TurnLease>,
}

pub struct Plane {
    tools: Option<Arc<AppTools>>,
    current: Mutex<Current>,
}

impl Plane {
    pub fn new(tools: Option<AppTools>) -> Self {
        Self { tools: tools.map(Arc::new), current: Mutex::default() }
    }

    /// Starts the endpoint for the Codex process `generation`, ending the one
    /// before. With no application tools there is none.
    pub async fn open(&self, generation: u64) -> Result<()> {
        let Some(tools) = &self.tools else { return Ok(()) };
        let bridge = Arc::new(Bridge::start(tools.clone(), Attribution::SharedProcess).await?);
        let earlier = {
            let mut current = self.current.lock().unwrap();
            let earlier = std::mem::take(&mut *current);
            *current = Current { generation, bridge: Some(bridge), leases: HashMap::new() };
            earlier
        };
        close(earlier);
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
        close(ended);
    }

    /// The running Codex's endpoint, while it has one.
    pub fn endpoint(&self) -> Option<Endpoint> {
        self.current.lock().unwrap().bridge.as_ref().map(|b| b.endpoint().clone())
    }

    /// `thread`'s `turn` runs, in `project`: its calls are admitted until it ends.
    pub fn begin(&self, thread: &ThreadId, turn: &TurnId, project: ProjectId) {
        let mut current = self.current.lock().unwrap();
        let Current { bridge: Some(bridge), leases, .. } = &mut *current else { return };
        leases.remove(thread);
        if let Ok(lease) = bridge.begin(thread.clone(), turn.clone(), project) {
            leases.insert(thread.clone(), lease);
        }
    }

    /// `thread`'s turn has ended or is being stopped: its calls are refused.
    pub fn end(&self, thread: &ThreadId) {
        let lease = self.current.lock().unwrap().leases.remove(thread);
        drop(lease);
    }
}

/// Withdraws an ended process's leases and closes its endpoint.
fn close(ended: Current) {
    drop(ended.leases);
    if let Some(bridge) = ended.bridge {
        bridge.deactivate();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { bridge.close().await });
        }
    }
}
