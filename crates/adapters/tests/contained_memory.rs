//! A contained session's memory, measured on the shared stack (`IF-14`): a
//! global allocator counts every allocation on every thread (the runtime's
//! workers, the tool plane's listener and connections), each at its class.
//! Every scenario runs once unmeasured first, so one-time runtime state is
//! not counted; then from zero: its peak stays within the bound the limits
//! give ([`ContainedLimits::max_bytes`]), and once every handle has dropped,
//! nothing it allocated remains. What the host makes is not counted until
//! the session takes it (a frame); Codex's MCP client is a host thread.
//!
//! The ported scenarios of the separate Codex contained engine's checks are
//! named in each scenario's label; `docs/embedding.md` maps every one.

#[path = "memory/antigravity.rs"]
mod antigravity;
#[path = "memory/claude.rs"]
mod claude;
#[path = "memory/calls.rs"]
mod calls;
#[path = "memory/harness.rs"]
mod harness;
#[path = "memory/meter.rs"]
mod meter;
#[path = "memory/strict.rs"]
mod strict;

use std::future::Future;

use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::frames::Supplier;
use chirality_engine_anchor::SupervisedChild;
use harness::{Codex, Session, THREAD, answering, catalog, run, session};
use meter::host;
use serde_json::json;

#[global_allocator]
static ALLOCATOR: meter::Counting = meter::Counting;

pub const LIMITS: ContainedLimits = ContainedLimits {
    pending_calls: 16,
    calls_per_turn: 1024,
    calls: 1024,
    argument_bytes: 65_536,
    response_bytes: 65_536,
    event_bytes: 256 * 1024,
    catalog_bytes: 128 * 1024,
    connections: 4,
};

/// What every scenario shares: the supplier (made once, unmeasured) and Codex's MCP client.
pub struct World {
    pub supplier: Supplier,
    pub codex: Codex,
}

impl World {
    pub fn session(&self, limits: ContainedLimits) -> Session {
        session(limits, catalog(answering(), 16), &self.supplier)
    }

    pub async fn open(&self, limits: ContainedLimits) -> Session {
        self.session(limits).open(&self.codex).await
    }
}

/// Runs a scenario: its peak within the bound, and nothing left once every handle has dropped.
pub async fn scenario<F: Future<Output = ()>>(label: &str, limits: &ContainedLimits, run: impl FnOnce() -> F) {
    if meter::measured() {
        meter::reset();
    }
    let ran = tokio::time::timeout(std::time::Duration::from_secs(60), run()).await;
    assert!(ran.is_ok(), "{label}: timed out");
    if !meter::measured() {
        return;
    }
    let left = meter::settled().await;
    let (peak, raw) = meter::peaks();
    let max = limits.max_bytes();
    host(|| eprintln!("{label}: peak {peak} ({raw} as allocated) of {max}, left {left}"));
    assert!(peak <= max, "{label}: peak {peak} over {max}");
    assert!(peak > 0, "{label}: nothing counted");
    assert_eq!(left, 0, "{label}: bytes left after every handle dropped: {:?}", host(meter::left_sizes));
}

/// After startup, nothing the session reserved grows: once its work is
/// done and its events read, every thread holds what it held when the
/// session had started.
pub async fn unchanged_since(startup: u64, s: &mut Session, label: &str) {
    s.drain();
    let now = meter::settled().await;
    assert_eq!(now, startup, "{label}: what the session holds grew after startup");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_session_stays_within_its_bound_on_every_thread() {
    meter::host_thread();
    let (child, _process) = SupervisedChild::double().unwrap();
    let world = World { supplier: Supplier::new(child.stop_handle(), None), codex: Codex::start() };
    for measured in [false, true] {
        meter::set_measured(measured);
        scenarios(&world).await;
        calls::scenarios(&world).await;
        strict::scenarios(&world).await;
        claude::scenarios(&world).await;
        antigravity::scenarios(&world).await;
    }
    meter::set_measured(false);
    drop(child);
}

async fn scenarios(world: &World) {
    for (label, recording) in [
        ("the recorded text turns (recorded text turns)", "contained_text_turn"),
        ("the recorded retry (recorded retry)", "contained_retry"),
        ("the recorded call (recorded call, answered with 65,515 bytes)", "contained_catalog_call"),
    ] {
        scenario(label, &LIMITS, || async { harness::replay(&world.supplier, &world.codex, recording, catalog(answering(), 16)).await }).await;
    }
    scenario("the recorded interrupt (recorded call, interrupted)", &LIMITS, || async {
        harness::replay(&world.supplier, &world.codex, "contained_interrupt", catalog(std::sync::Arc::new(|_: &chirality_engine_adapters::mcp::RawToolCall| None), 16)).await
    })
    .await;

    scenario("a text turn, then another", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        let startup = meter::settled().await;
        for turn in ["turn-1", "turn-2"] {
            // The second turn's text is the longest a frame carries, written after startup: the writer does not grow.
            let text = if turn == "turn-2" { 130_900 } else { 2 };
            s.turn_with(turn, text).await;
            for delta in ["Hello", " from", " the stub."] {
                s.host.note("item/agentMessage/delta", || json!({"threadId": THREAD, "turnId": turn, "itemId": "m", "delta": delta})).await;
            }
            s.host.note("turn/completed", || json!({"threadId": THREAD, "turn": {"id": turn, "status": "completed", "items": [{"type": "agentMessage"}]}})).await;
            assert_eq!(s.drain(), 4);
            unchanged_since(startup, &mut s, turn).await;
        }
        s.finish().await;
    })
    .await;

    scenario("a stream cut short, retried", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        s.turn("turn-1").await;
        s.host.note("error", || json!({"threadId": THREAD, "turnId": "turn-1", "willRetry": true, "error": {"message": "Reconnecting... 1/5"}})).await;
        s.host.note("turn/completed", || json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "completed", "items": []}})).await;
        assert_eq!(s.drain(), 2);
        s.finish().await;
    })
    .await;

    scenario("a catalog at its bytes (tools at depth 123)", &LIMITS, || async {
        // Two tools whose descriptions bring the encoded catalog near its limit.
        let description = LIMITS.catalog_bytes as usize / 2 - 512;
        let s = session(LIMITS, catalog(answering(), description), &world.supplier).open(&world.codex).await;
        s.finish().await;
    })
    .await;

    scenario("refused configurations keep nothing (validation)", &LIMITS, || async {
        let refused = |limits: ContainedLimits, work_dir: &str| {
            let (config, h) = harness::config(limits, catalog(answering(), 16), &world.supplier, work_dir);
            let before = meter::live();
            assert!(meter::session(|| chirality_engine_adapters::codex::contained::ContainedCodex::new(config)).is_err());
            assert_eq!(meter::live(), before, "a refused configuration keeps nothing");
            host(|| drop(h));
        };
        refused(ContainedLimits { event_bytes: 0, ..LIMITS }, "/scratch/work");
        refused(LIMITS, "relative");
        // A catalog over its bytes is refused when the tool plane starts.
        let s = session(LIMITS, catalog(answering(), LIMITS.catalog_bytes as usize), &world.supplier);
        let connect = run(&s.session, |s| Box::pin(async move { s.connect().await }));
        assert!(matches!(connect.await.unwrap(), Err(ContainedError::Invalid { .. })));
        s.finish().await;
    })
    .await;

    // At the smallest limits a catalog far over its bytes is refused before
    // it is encoded: nothing near its size is ever held.
    let tight = ContainedLimits { pending_calls: 1, calls_per_turn: 1, calls: 1, argument_bytes: 1, response_bytes: 1024, event_bytes: 256 * 1024, catalog_bytes: 1024, connections: 1 };
    scenario("a catalog far over its bytes, at the smallest limits", &tight, || async {
        let s = session(tight, catalog(answering(), 350 * 1024), &world.supplier);
        let connect = run(&s.session, |s| Box::pin(async move { s.connect().await }));
        assert!(matches!(connect.await.unwrap(), Err(ContainedError::Invalid { .. })));
        s.finish().await;
    })
    .await;

    scenario("a project with spare capacity keeps only its bytes", &LIMITS, || async {
        let (mut config, h) = harness::config(LIMITS, catalog(answering(), 16), &world.supplier, "/scratch/work");
        let project = meter::session(|| {
            let mut project = String::with_capacity(65_536);
            project.push('p');
            chirality_engine_core::api::ProjectId(project)
        });
        host(|| drop(std::mem::replace(&mut config.project, project)));
        harness::session_of(config, h).finish().await;
    })
    .await;

    scenario("close before connect", &LIMITS, || async {
        let s = world.session(LIMITS);
        s.finish().await;
    })
    .await;

    scenario("close by dropping the session mid-connect", &LIMITS, || async {
        let s = world.session(LIMITS);
        let Session { session, events, host: h, plane, .. } = s;
        let finished = host(|| session.finished());
        let connect = run(&session, |s| Box::pin(async move { s.connect().await }));
        let mut h = h;
        let _initialize = h.written().await;
        connect.abort();
        let _ = connect.await;
        drop(session);
        tokio::time::timeout(std::time::Duration::from_secs(10), finished).await.expect("finished");
        host(|| drop((h, plane)));
        drop(events);
    })
    .await;

    scenario("replies uncollected across repeated interrupts", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        s.turn("turn-1").await;
        for _ in 0..50 {
            let stop = run(&s.session, |s| Box::pin(async move { s.interrupt().await }));
            s.host.reply(|| json!({})).await;
            stop.await.unwrap().unwrap();
            // Dropped before its reply: discarded when it comes.
            let stop = run(&s.session, |s| Box::pin(async move { s.interrupt().await }));
            let request = s.host.written().await;
            stop.abort();
            let _ = stop.await;
            let id = host(|| request["id"].clone());
            s.host.feed(|| json!({"id": id, "result": {}}).to_string()).await;
        }
        s.session.close();
        assert_eq!(s.closed().await, TerminationCause::HostClosed);
        s.finish().await;
    })
    .await;

    scenario("the ring filled, drained and refilled", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        let startup = meter::settled().await;
        let slots = LIMITS.event_bytes as usize / 512;
        for pad in [0, 300, 0] {
            for n in 0..slots {
                s.host.note("account/rateLimits/updated", || json!({"n": n, "pad": "p".repeat(pad)})).await;
            }
            assert_eq!(s.drain(), slots);
            unchanged_since(startup, &mut s, "the ring filled and drained").await;
        }
        for _ in 0..3 {
            for _ in 0..2 {
                s.host.note("account/rateLimits/updated", || json!({"pad": "p".repeat(120_000)})).await;
            }
            assert_eq!(s.drain(), 2, "{:?}", s.session.terminal_cause());
        }
        for n in 0..=slots {
            s.host.note("account/rateLimits/updated", || json!({"n": n})).await;
        }
        assert_eq!(s.closed().await, TerminationCause::Protocol(Fault::OverBudget), "a full ring is the memory-exhaustion cause");
        s.finish().await;
    })
    .await;

    scenario("close mid-turn with a caller waiting and events unread", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        s.turn("turn-1").await;
        s.host.note("thread/status/changed", || json!({"threadId": THREAD, "status": {"type": "active"}})).await;
        let stop = run(&s.session, |s| Box::pin(async move { s.interrupt().await }));
        let _request = s.host.written().await;
        s.session.close();
        assert_eq!(harness::closed_with(stop.await.unwrap()), TerminationCause::HostClosed);
        assert_eq!(s.closed().await, TerminationCause::HostClosed);
        s.finish().await;
    })
    .await;

    scenario("close as Codex's input ends", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        s.turn("turn-1").await;
        let (gone, _) = host(|| tokio::sync::mpsc::channel(1));
        host(|| drop(std::mem::replace(&mut s.host.to_session, gone)));
        assert_eq!(s.closed().await, TerminationCause::Transport(TransportEnd::InputEnded));
        s.finish().await;
    })
    .await;

    scenario("close as the host's output closes", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        let (_, gone) = host(|| tokio::sync::mpsc::channel(1));
        host(|| drop(std::mem::replace(&mut s.host.from_session, gone)));
        let send = run(&s.session, |s| Box::pin(async move { s.send_text("hi").await.map(drop) }));
        assert_eq!(harness::closed_with(send.await.unwrap()), TerminationCause::Transport(TransportEnd::OutputClosed));
        s.finish().await;
    })
    .await;
}
