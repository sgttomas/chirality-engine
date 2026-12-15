//! Exercise the adapter port without the core's earlier refusal checks.
//! Hold the transport, the adapter's view, and the supplier's reply apart.

use crate::api::*;
use crate::codex_store::tests::NoInstalls;
use crate::harness::{Harnesses, NativeStore};
use crate::installed::{ActiveRead, Entry, Installed, Launchable, Launcher};
use crate::sink::{Gate, SinkMode};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

#[async_trait::async_trait]
impl Installed for NoInstalls {
    fn shared(&self, _: Harness) -> bool {
        false
    }
    fn stop_signal(&self) -> watch::Receiver<bool> {
        watch::channel(false).1
    }
    fn is_shut(&self) -> bool {
        false
    }
    fn shut(&self) {}
    async fn settle(&self) {}
    fn mark_checked(&self, _: Harness) {}
    async fn checked(&self, _: Harness) {}
    fn known(&self, _: Harness, _: &Entry) -> Option<bool> {
        None
    }
    fn found_read(&self, _: Harness) -> Option<ActiveRead> {
        None
    }
    async fn active_entry(&self, _: Harness) -> Option<ActiveRead> {
        None
    }
    fn active_now(&self, _: Harness) -> Option<ActiveRead> {
        None
    }
    async fn refresh(&self, _: Harness) -> InstallState {
        panic!("unexpected install check")
    }
}

#[async_trait::async_trait]
impl Launcher for NoInstalls {
    async fn launch(self: Arc<Self>, _: Harness) -> std::result::Result<Launchable, String> {
        panic!("an admission launched a supplier")
    }
}

pub(crate) fn sessions(gate: &Arc<Gate>, config: HarnessesConfig) -> Arc<Harnesses> {
    let installs = Arc::new(NoInstalls(gate.observed()));
    let sinks = [Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec();
    Arc::new(Harnesses::new(installs.clone(), installs, config, None, Arc::new(NativeStore::new(sinks))))
}

pub(crate) fn project() -> Project {
    Project { id: ProjectId("p".into()), name: "Project".into(), path: "/project".into() }
}

pub(crate) fn thread(harness: Harness) -> ThreadSummary {
    ThreadSummary {
        harness,
        id: ThreadId(if harness == Harness::Codex { "thread".into() } else { format!("{}:s", harness.prefix()) }),
        project: project().id,
        title: None,
        status: ThreadStatus::Idle,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: 1,
        settings: None,
    }
}

pub(crate) fn input() -> Message {
    Message { text: "inspect".into(), attachments: vec![], workflow: None, threads: vec![] }
}

pub(crate) fn settings() -> TurnSettings {
    TurnSettings { access: Access::Ask, values: Default::default() }
}

pub(crate) async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(4), work).await.expect("adapter did not finish the scripted exchange")
}
