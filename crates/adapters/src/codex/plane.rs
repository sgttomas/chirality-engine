//! The tool plane's shared-process endpoint for Codex: one per app-server
//! process, living as long as it, with a lease for each thread's running turn
//! in that thread's own project. A restarted Codex gets a fresh endpoint, and
//! the one before admits nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::api::*;
use crate::mcp::{Attribution, Bridge, Endpoint, TurnLease};

/// The running process's endpoint and leases. Dropping it withdraws the
/// leases and ends the endpoint (`Bridge`'s drop): it admits nothing more.
#[derive(Default)]
struct Current {
    generation: u64,
    leases: HashMap<ThreadId, TurnLease>,
    bridge: Option<Bridge>,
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
        let bridge = Bridge::start(tools.clone(), Attribution::SharedProcess).await?;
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
