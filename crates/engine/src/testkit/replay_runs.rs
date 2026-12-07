//! A scenario's run over its recording: the order the engine's own listing of
//! threads may come in, and how a run that differs or does not end fails.
//!
//! Once a restarted Codex runs, the engine lists its threads again in the
//! task that started it, while the person's next request goes out in another:
//! Codex is sent whichever comes first. A recording holds one order; here the
//! engine's frames reach it in the other.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;

use super::harness::{Ctx, replayed_through, settings, text};
use super::record::Replay;
use super::scenarios;
use crate::api::Access;
use crate::transport::{ConnectFuture, Connection, Connector};

/// The recording's connections, the restarted Codex's sent its listing of
/// threads only after the request that follows it.
struct ListsLate {
    replay: Arc<Replay>,
    connections: AtomicUsize,
    /// Set once the restarted Codex was sent another request before the listing.
    late: Arc<AtomicBool>,
}

impl Connector for ListsLate {
    fn connect(&self, prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        let restarted = self.connections.fetch_add(1, Ordering::SeqCst) == 1;
        let (connecting, late) = (self.replay.connect(prepared), self.late.clone());
        Box::pin(async move {
            let Connection { outgoing, incoming, stopper, ended } = connecting.await?;
            let (engine, mut sent) = mpsc::unbounded_channel::<String>();
            tokio::spawn(async move {
                let (mut last, mut held) = (None, None);
                while let Some(line) = sent.recv().await {
                    let method = serde_json::from_str::<Value>(&line).ok().and_then(|frame| frame["method"].as_str().map(str::to_string));
                    if restarted && method.as_deref() == Some("thread/list") && last.as_deref() == Some("initialized") {
                        held = Some(line);
                        continue;
                    }
                    if restarted && method.as_deref() == Some("thread/list") && last.as_deref() == Some("thread/resume") {
                        late.store(true, Ordering::SeqCst);
                    }
                    last = method;
                    if outgoing.send(line).is_err() {
                        break;
                    }
                    if let Some(listing) = held.take() {
                        late.store(true, Ordering::SeqCst);
                        if outgoing.send(listing).is_err() {
                            break;
                        }
                    }
                }
            });
            Ok(Connection { outgoing: engine, incoming, stopper, ended })
        })
    }
}

/// `scenario` over the recording `name`, whose restarted Codex is sent the
/// person's request before the engine's listing of its threads.
async fn listed_late(name: &str, scenario: impl AsyncFnOnce(&mut Ctx)) {
    let late = Arc::new(AtomicBool::new(false));
    let connector = {
        let late = late.clone();
        move |replay| Arc::new(ListsLate { replay, connections: AtomicUsize::new(0), late }) as Arc<dyn Connector>
    };
    replayed_through(name, Duration::from_secs(30), connector, scenario).await;
    assert!(late.load(Ordering::SeqCst), "the restarted Codex was sent the request before the listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sent_before_a_restarted_codex_is_asked_for_its_threads_starts_its_turn() {
    listed_late("restart", async |ctx| scenarios::restart(ctx).await).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_resumed_before_a_restarted_codex_is_asked_for_its_threads_keeps_its_tools() {
    listed_late("app_tool_kept", async |ctx| scenarios::app_tool_kept(ctx).await).await;
}

/// The recording answers nothing once the engine has sent what it does not
/// have, and the call that sent it has no limit of its own: the run fails,
/// saying what differed, though that call still waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[should_panic(expected = "replay: frame turn/start differs")]
async fn a_run_that_departs_from_its_recording_fails_at_once_though_a_call_still_waits() {
    replayed_through("text_turn", Duration::from_secs(30), |replay| replay, async |ctx| {
        let project = ctx.engine.add_project(ctx.run.project()).await.unwrap();
        let _ = ctx.engine.start_thread(&project.id, crate::api::Harness::Codex, text("STUB[hello] another message"), settings(Access::Ask)).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[should_panic(expected = "the replay of start_and_models has not ended in 300ms: its recording ")]
async fn a_run_still_going_at_its_limit_fails_saying_where_its_recording_stands() {
    replayed_through("start_and_models", Duration::from_millis(300), |replay| replay, async |_| std::future::pending::<()>().await).await;
}
