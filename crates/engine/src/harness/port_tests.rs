//! The session harnesses' adapter on the ports: what it changes reaches the
//! core through its sink, and a turn takes in nothing while the sink is full.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::harness::index::Record;
use crate::harness::install::Installs;
use crate::harness::native_store::NativeStore;
use crate::harness::output::{Live, TurnOutput};
use crate::sink::{Gate, SinkMode};
use crate::store::Store;

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("chirality-native-port-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir.canonicalize().unwrap())
}

fn native(gate: &Arc<Gate>) -> Arc<NativeStore> {
    Arc::new(NativeStore::new([Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec()))
}

#[tokio::test]
async fn a_projects_threads_come_and_go_and_are_marked_read_through_the_sink() {
    let root = scratch("projects");
    let project = crate::projects::project_for(&root.0).unwrap();
    let core = Arc::new(Store::new());
    let store = native(&Gate::new(core.clone()));
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, None, None));
    let hub = Arc::new(Harnesses::new(installs, Default::default(), None, store.clone(), &root.0).unwrap());
    let id = ThreadId("claudeCode:s1".into());
    let record = Record { harness: Harness::ClaudeCode, native: "s1".into(), project: project.id.clone(), title: Some("Earlier".into()), updated_at: 1, settings: Default::default() };
    hub.index.put(&id, record).unwrap();
    let adapter = NativeAdapter::new(Harness::ClaudeCode, hub.clone(), Vec::new());
    adapter.projects_changed(std::slice::from_ref(&project));
    adapter.project_added(&project).await.unwrap();
    assert_eq!(core.summary(&id).and_then(|t| t.title), Some("Earlier".into()), "the project's thread is taken in");
    store.change_native(&id, |t| t.unread = true);
    adapter.mark_read(&id);
    assert!(!core.summary(&id).unwrap().unread, "read");
    adapter.project_removed(&project.id).await;
    assert!(core.summary(&id).is_none(), "the project's thread leaves with it");
}

#[tokio::test]
async fn a_turn_takes_in_nothing_while_the_sink_is_full() {
    let core = Arc::new(Store::new());
    let gate = Gate::with_capacity(core.clone(), 1);
    gate.hold();
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let out = TurnOutput::begin(native(&gate), live, Default::default(), ThreadId("antigravity:s".into()), message).unwrap();
    let waiting = tokio::spawn({
        let out = out.clone();
        async move { out.ready().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished(), "the next frame waits for room");
    gate.release();
    tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("room again, the frame is taken in").unwrap();
    assert_eq!(core.seq(), 2, "the turn's start and its message, in order");
}
