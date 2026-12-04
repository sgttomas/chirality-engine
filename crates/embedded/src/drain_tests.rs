//! The drain at the end of the pipe: frames Codex sent before its output
//! ended still count, on every path, never waiting on a sender.

use std::time::Duration;

use serde_json::json;
use tokio::sync::{mpsc, oneshot};

use super::budget::FIXED;
use super::tests::*;
use super::*;

const TURN: &str = "turn-1";

fn strict() -> impl FnOnce(&mut EmbeddedConfig) {
    |c| c.policy = EmbeddedPolicy::StrictCatalogOnly { require_remote_control_disabled: true }
}

fn harmless(n: usize) -> String {
    note("account/rateLimits/updated", json!({"n": n}))
}

fn remote_connected() -> String {
    note("remoteControl/status/changed", json!({"status": "connected"}))
}

fn request(id: u32) -> String {
    json!({"id": id, "method": "item/other"}).to_string()
}

const BOUNDARY: TerminationCause = TerminationCause::Boundary(BoundaryCause::RemoteControlNotDisabled);
const INVALID: TerminationCause = TerminationCause::Protocol(Fault::InvalidFrame);
const OUTPUT_CLOSED: TerminationCause = TerminationCause::Transport(TransportEnd::OutputClosed);

/// The host stops reading: the engine's output is closed.
fn deaf(host: Host) -> Host {
    Host { to_engine: host.to_engine, from_engine: mpsc::channel(1).1 }
}

/// Queues `frames` without yielding, so the consumer has taken none of them.
fn queue(host: &Host, frames: impl IntoIterator<Item = String>) {
    for frame in frames {
        host.to_engine.as_ref().unwrap().try_send(frame).unwrap();
    }
}

/// The engine has finished, holding only the fixed row, within five seconds.
async fn finishes(engine: &EmbeddedEngine) {
    tokio::time::timeout(Duration::from_secs(5), engine.finished()).await.expect("finished");
    assert_eq!(engine.shared.ledger.used(), FIXED);
}

#[tokio::test]
async fn an_output_fault_in_a_caller_classifies_the_frames_queued() {
    // A boundary frame queued behind harmless ones outranks the transport end.
    let (engine, mut events, host) = opened_with(strict()).await;
    let host = deaf(host);
    queue(&host, [harmless(0), harmless(1), remote_connected(), "not json".into()]);
    assert_eq!(engine.send_text("hi").await, Err(EmbeddedError::Closed { cause: BOUNDARY }));
    assert_eq!(events.recv().await, Some(EmbeddedEvent::Closed { cause: BOUNDARY }), "nothing published");
    assert_eq!(events.recv().await, None);
    finishes(&engine).await;

    // Permissive: only Codex's protocol faults count, the first of equal rank kept.
    let cases: [(Vec<String>, TerminationCause); 4] = [
        (vec![harmless(0), remote_connected()], OUTPUT_CLOSED),
        (vec![harmless(0), "not json".into(), request(7), request(7)], INVALID),
        (vec![request(7), request(7), "not json".into()], TerminationCause::Protocol(Fault::RepeatedId)),
        (vec![], OUTPUT_CLOSED),
    ];
    for (frames, expected) in cases {
        let (engine, mut events, host) = opened().await;
        let host = deaf(host);
        queue(&host, frames.clone());
        assert_eq!(engine.send_text("hi").await, Err(EmbeddedError::Closed { cause: expected }), "{frames:?}");
        assert_eq!(closed_with(&mut events).await, expected);
        finishes(&engine).await;
    }
}

#[tokio::test]
async fn a_drained_call_is_classified_never_dispatched() {
    let (engine, mut events, mut host) = opened().await;
    running(&engine, &mut host, TURN).await;
    let host = deaf(host);
    let call = json!({"id": 0, "method": "item/tool/call", "params": {
        "threadId": THREAD, "turnId": TURN, "callId": "call_0", "namespace": "swbpipe", "tool": "swbpipe_solve", "arguments": {},
    }});
    queue(&host, [call.to_string(), json!({"id": 1, "method": "item/other", "params": {"callId": "call_0"}}).to_string()]);
    let repeated = TerminationCause::Protocol(Fault::RepeatedId);
    assert_eq!(engine.interrupt().await, Err(EmbeddedError::Closed { cause: repeated }), "recorded, so a repeat faults");
    assert_eq!(engine.shared.lock_state().calls_issued, 0, "no call was issued");
    assert_eq!(closed_with(&mut events).await, repeated);
    finishes(&engine).await;
}

#[tokio::test]
async fn every_caller_path_drains() {
    // `connect`: a failed `initialize`.
    let (engine, mut events, host) = host_with(8, |_| {});
    let host = deaf(host);
    queue(&host, ["not json".to_string()]);
    assert_eq!(engine.connect().await, Err(EmbeddedError::Closed { cause: INVALID }));
    assert_eq!(closed_with(&mut events).await, INVALID);
    assert!(host.to_engine.as_ref().unwrap().is_closed(), "from_codex was freed");
    finishes(&engine).await;

    // `open_thread`.
    let (engine, mut events, host) = connected(8).await;
    let host = deaf(host);
    queue(&host, ["not json".to_string()]);
    assert_eq!(engine.open_thread(&OPTIONS).await.err(), Some(EmbeddedError::Closed { cause: INVALID }));
    assert_eq!(closed_with(&mut events).await, INVALID);
    finishes(&engine).await;

    // `interrupt` and `answer`, strictly.
    for path in ["interrupt", "answer"] {
        let (engine, mut events, mut host) = opened_with(strict()).await;
        running(&engine, &mut host, TURN).await;
        let mut call = None;
        if path == "answer" {
            host.send(json!({"id": 0, "method": "item/tool/call", "params": {
                "threadId": THREAD, "turnId": TURN, "callId": "call_0", "namespace": "swbpipe", "tool": "swbpipe_solve", "arguments": {},
            }}))
            .await;
            let Some(EmbeddedEvent::Call { call: admitted, .. }) = events.recv().await else { panic!("a call") };
            call = Some(admitted);
        }
        let host = deaf(host);
        queue(&host, [harmless(0), remote_connected()]);
        let failed = match &call {
            Some(call) => engine.answer(call, true, "ok"),
            None => engine.interrupt().await,
        };
        assert_eq!(failed, Err(EmbeddedError::Closed { cause: BOUNDARY }), "{path}");
        assert_eq!(closed_with(&mut events).await, BOUNDARY, "{path}");
        finishes(&engine).await;
    }
}

#[tokio::test]
async fn the_consumers_own_output_fault_drains_and_input_ended_takes_nothing() {
    // The host reads nothing more: the second refusal does not fit, and the
    // frames behind it are classified.
    for (tail, expected) in [(harmless(0), TerminationCause::Transport(TransportEnd::OutputFull)), ("not json".into(), INVALID)] {
        let (engine, mut events, host) = opened_sized(64, 1, |_| {}).await;
        queue(&host, [request(1), request(2), tail]);
        assert_eq!(closed_with(&mut events).await, expected);
        assert_eq!(engine.terminal_cause(), Some(expected));
        finishes(&engine).await;
    }
    // Codex's input ends: every frame before the end is handled as it comes.
    for (frames, expected) in [(vec![harmless(0)], TerminationCause::Transport(TransportEnd::InputEnded)), (vec![harmless(0), remote_connected()], BOUNDARY)] {
        let (engine, mut events, mut host) = opened_with(strict()).await;
        queue(&host, frames);
        host.to_engine = None;
        assert_eq!(closed_with(&mut events).await, expected);
        finishes(&engine).await;
    }
}

/// A full channel of 256: `capacity()` is 0 there, so the drain's set is
/// `min(len, max_capacity)`, and Tokio's budget of 128 polls per task is off,
/// so a boundary frame past the 128th is still classified.
#[tokio::test]
async fn the_drain_reads_a_full_channel_past_tokios_budget() {
    let (engine, mut events, host) = opened_sized(256, 64, strict()).await;
    let host = deaf(host);
    let caller = tokio::spawn(async move {
        queue(&host, (0..255).map(harmless).chain([remote_connected()]));
        let sender = host.to_engine.as_ref().unwrap();
        assert_eq!((sender.capacity(), sender.max_capacity()), (0, 256), "full");
        let failed = engine.send_text("hi").await;
        (engine, failed)
    });
    let (engine, failed) = caller.await.unwrap();
    assert_eq!(failed, Err(EmbeddedError::Closed { cause: BOUNDARY }));
    assert_eq!(closed_with(&mut events).await, BOUNDARY);
    finishes(&engine).await;
}

/// A sender holding a reserved, unpublished slot: the drain reads only what
/// is ready, then stops at `Pending`, having classified the frames before
/// it; neither the close step nor `finished()` waits for that sender.
#[tokio::test]
async fn the_drain_stops_at_a_reserved_slot_without_waiting() {
    for frames in [vec![harmless(0), remote_connected()], vec![]] {
        let (engine, mut events, host) = opened_sized(8, 64, strict()).await;
        let host = deaf(host);
        let (held, holding) = oneshot::channel();
        let (release, released) = oneshot::channel::<()>();
        let sender = host.to_engine.clone().unwrap();
        let holder = tokio::spawn(async move {
            let permit = sender.reserve_owned().await.unwrap();
            held.send(()).unwrap();
            released.await.unwrap();
            permit.send(harmless(99));
        });
        holding.await.unwrap();
        // Queued and failed without yielding: the consumer takes none of them.
        queue(&host, frames.clone());
        let expected = if frames.is_empty() { OUTPUT_CLOSED } else { BOUNDARY };
        let failed = tokio::time::timeout(Duration::from_secs(5), engine.send_text("hi")).await.expect("the close step did not wait");
        assert_eq!(failed, Err(EmbeddedError::Closed { cause: expected }));
        finishes(&engine).await;
        assert_eq!(closed_with(&mut events).await, expected);
        release.send(()).unwrap();
        holder.await.unwrap();
    }
}

/// The consumer handling a boundary frame while a caller's write fails, on
/// two threads: either order latches `Boundary`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_boundary_frame_wins_over_a_concurrent_output_fault() {
    for round in 0..200 {
        let (engine, mut events, host) = opened_with(strict()).await;
        let host = deaf(host);
        queue(&host, [remote_connected()]);
        let caller = tokio::spawn(async move {
            for _ in 0..round % 4 {
                tokio::task::yield_now().await;
            }
            let failed = engine.send_text("hi").await;
            (engine, failed)
        });
        let (engine, failed) = caller.await.unwrap();
        assert_eq!(failed, Err(EmbeddedError::Closed { cause: BOUNDARY }), "round {round}");
        assert_eq!(closed_with(&mut events).await, BOUNDARY, "round {round}");
        finishes(&engine).await;
        drop(host);
    }
}
