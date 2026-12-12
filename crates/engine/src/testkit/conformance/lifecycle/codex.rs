//! The recorded app-server runs the threads. Before the first project,
//! the scripted server supplies the idle confirmation and the test release's
//! handshake, neither of which is in a Tested Version recording.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chirality_engine_adapters::installed::Launchable;
use serde_json::Value;

use super::{Entry, Site, distinct};
use crate::testkit::codex_restart::restarted;
use crate::testkit::codex_targets::{Wires, answer_listing, apply, held_listing};
use crate::testkit::fake::FakeCodex;
use crate::testkit::record::Replay;
use crate::testkit::transcript::Places;
use crate::transport::{ConnectFuture, Connector};
use crate::{Engine, Harness, InstallState, Installs};

/// Two starts, each with the greeting and its read from the restart
/// recording. The second follows the fresh listing and continues with
/// the held turn through its interruption, as recorded by Stop.
pub(super) fn sessions(restart: &[Entry], stop: &[Entry]) -> (Vec<Entry>, Vec<Entry>) {
    let exit = restart.iter().position(|e| matches!(e, Entry::RuntimeExit)).unwrap();
    let first = &restart[..exit];
    let start = first.iter().position(|e| matches!(e, Entry::ExpectOutbound { label, .. } if label == "thread/start")).unwrap();
    let hold = stop.iter().enumerate().filter(|(_, e)| matches!(e, Entry::ExpectOutbound { label, .. } if label == "turn/start")).nth(1).unwrap().0;
    let listing = &restart[exit + 1..];
    let read = listing.iter().position(|e| matches!(e, Entry::ExpectOutbound { label, .. } if label == "thread/read")).unwrap();
    let mut next = listing[..read].to_vec();
    next.extend(distinct(&first[start..]));
    next.extend(distinct(&stop[hold..]));
    (first.to_vec(), next)
}

pub(super) struct Connection {
    idle: Arc<FakeCodex>,
    threads: Arc<Replay>,
    recording: AtomicBool,
}

impl Connector for Connection {
    fn connect(&self, prepared: Option<Launchable>) -> ConnectFuture {
        if self.recording.load(Ordering::SeqCst) {
            self.threads.connect(prepared)
        } else {
            self.idle.connect(prepared)
        }
    }
}

pub(super) struct Sessions {
    pub connector: Arc<Connection>,
    pub replay: Arc<Replay>,
    wires: Wires,
    responses: Vec<(String, Value)>,
}

impl Sessions {
    pub fn new(mut entries: Vec<Entry>, places: Places, fresh: bool) -> Self {
        let (idle, wires) = FakeCodex::new();
        let mut responses = vec![];
        if !fresh {
            // Only the initial connect reads account and models. An Apply
            // keeps them, and replays the handshake and subsequent work.
            idle.hold("account/read");
            idle.hold("model/list");
            entries.retain(|entry| {
                if let Entry::EmitInbound { label, frame } = entry && matches!(label.as_str(), "account/read" | "model/list") {
                    responses.push((label.clone(), frame["result"].clone()));
                }
                !matches!(entry, Entry::ExpectOutbound { label, .. } | Entry::EmitInbound { label, .. } if label == "account/read" || label == "model/list")
            });
        }
        let replay = Replay::new(entries, places);
        let connector = Arc::new(Connection { idle, threads: replay.clone(), recording: AtomicBool::new(fresh) });
        Self { connector, replay, wires, responses }
    }

    pub async fn apply(&mut self, engine: &Engine, site: &Site) {
        let h = Harness::Codex;
        let connecting = tokio::spawn({
            let engine = engine.clone();
            async move { engine.connect().await }
        });
        let mut initial = self.wires.recv().await.unwrap();
        for (method, result) in self.responses.drain(..) {
            initial.answer(&method, result).await;
        }
        connecting.await.unwrap().unwrap();
        self.connector.idle.hold("initialize");

        // Promote through a second application sharing the folder so the
        // explicit Apply sees the change before an automatic restart does.
        let other = Installs::alone(&site.config.harnesses);
        other.use_channels(site.server.channels());
        other.refresh(h).await;
        site.publish(site.newer);
        other.install(h, true).await.unwrap();
        other.settle().await;
        let applying = apply(engine);
        let listing = held_listing(&mut initial).await;
        let pending = site.state(engine);
        assert!(pending.pending_restart);
        assert!(matches!(pending.install, InstallState::Ready { version, .. } if version == site.newer));
        assert_eq!(pending.running_version.as_deref(), Some(site.version));
        answer_listing(&initial, &listing);
        let mut updated = restarted(&mut self.wires, site.newer).await;
        applying.await.unwrap().unwrap();
        let state = site.state(engine);
        assert_eq!(state.running_version.as_deref(), Some(site.newer));
        assert!(!state.pending_restart);

        other.rollback(h).await.unwrap();
        self.connector.recording.store(true, Ordering::SeqCst);
        let applying = apply(engine);
        let listing = held_listing(&mut updated).await;
        answer_listing(&updated, &listing);
        applying.await.unwrap().unwrap();
        assert_eq!(site.state(engine).running_version.as_deref(), Some(site.version));
    }
}
