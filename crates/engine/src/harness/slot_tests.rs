//! A session slot's open session as the manager finds it again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chirality_engine_adapters::harness::adapter::NativeSession;
use chirality_engine_adapters::harness::output::{Live, TurnOutput};
use chirality_engine_adapters::harness::Open;

use super::*;
use super::install::Installs;
use crate::api::*;
use chirality_engine_adapters::harness::Selections;

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A session that has ended.
#[derive(Default)]
struct Ended(AtomicBool);

#[async_trait::async_trait]
impl NativeSession for Ended {
    fn alive(&self) -> bool {
        false
    }
    fn id(&self) -> &str {
        "ended"
    }
    fn options(&self) -> Vec<HarnessOption> {
        Vec::new()
    }
    fn take_history(&self) -> Vec<Turn> {
        Vec::new()
    }
    async fn configure(&self, _: Selections) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }
    async fn prompt(&self, _: String, _: Selections, _: TurnOutput) -> Result<TurnState> {
        Ok(TurnState::Completed)
    }
    async fn interrupt(&self) -> Result<()> {
        Ok(())
    }
    async fn close(&self) {
        self.0.store(true, Ordering::Release);
    }
}

/// A session that has ended, with no turn running, is closed before its
/// slot opens another.
#[tokio::test]
async fn an_ended_session_is_closed_before_its_slot_opens_another() {
    let root = Scratch(std::env::temp_dir().join(format!("chirality-native-slot-{}", std::process::id())));
    std::fs::create_dir_all(&root.0).unwrap();
    let project = crate::projects::project_for(&root.0).unwrap();
    let (_store, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, Some(root.0.join("no-agy")), None));
    let hub = Arc::new(over_installs(installs, Default::default(), None, native));
    let key = hub.session_key(&project.id, Harness::Antigravity, None).unwrap();
    let slot = hub.session_slot(&key).unwrap();
    let ended = Arc::new(Ended::default());
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    *slot.open().lock().await = Some(Open { tools: None, session: ended.clone(), live, worker: None, running: None });
    assert!(hub.options(&project.id, Harness::Antigravity, None, None).await.is_err(), "no Antigravity to open again");
    assert!(ended.0.load(Ordering::Acquire), "the ended session is closed");
    assert!(slot.open().lock().await.is_none());
}
