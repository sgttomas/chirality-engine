//! Calls through the tool plane, measured: answered at their largest,
//! pending when the turn is interrupted, as many as may run at once, and the
//! record of request IDs full. After startup, nothing the session reserved
//! grows: once each turn's calls are done, every thread holds what it held
//! when the session had started.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::mcp::{RawToolCall, Refusal};
use serde_json::{Value, json};

use super::harness::{Session, THREAD, catalog, run, session};
use super::meter::{self, host};
use super::{LIMITS, World, scenario, unchanged_since};

/// The longest answer text whose response is within `response_bytes`.
fn largest() -> String {
    "t".repeat(LIMITS.response_bytes as usize - 128)
}

/// Arguments of exactly `argument_bytes`.
fn widest() -> Value {
    json!({"pad": "a".repeat(LIMITS.argument_bytes as usize - r#"{"pad":""}"#.len())})
}

fn turn_completed(turn: &'static str, status: &'static str) -> impl FnOnce() -> Value {
    move || json!({"threadId": THREAD, "turn": {"id": turn, "status": status, "items": []}})
}

/// `pending_calls` calls at once, each with the widest arguments, each
/// answered with the largest text.
async fn calls_at_once(world: &World, s: &Session, first: i64) {
    let plane = s.plane.clone().unwrap();
    let calls: Vec<_> = (0..LIMITS.pending_calls as i64).map(|n| world.codex.call(&plane, first + n, "solve", widest)).collect();
    for (status, answer) in futures_join(calls).await {
        assert_eq!(status, 200);
        let text = host(|| answer["result"]["content"][0]["text"].as_str().map(str::len));
        assert_eq!(text, Some(LIMITS.response_bytes as usize - 128), "{answer}");
    }
}

async fn futures_join<F: Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut out = Vec::with_capacity(futures.len());
    let mut pinned: Vec<_> = host(|| futures.into_iter().map(Box::pin).collect());
    for future in &mut pinned {
        out.push(future.await);
    }
    host(|| drop(pinned));
    out
}

pub(super) async fn scenarios(world: &World) {
    let largest_answers = || catalog(Arc::new(|_: &RawToolCall| Some(largest())), 16);

    scenario("a call answered with the largest response (recorded call, answered with 65,515 bytes)", &LIMITS, || async {
        let mut s = session(LIMITS, largest_answers(), &world.supplier).open(&world.codex).await;
        let startup = meter::settled().await;
        s.turn("turn-1").await;
        let plane = s.plane.clone().unwrap();
        let (status, answer) = world.codex.call(&plane, 2, "solve", || json!({"family": "load_cases"})).await;
        assert_eq!(status, 200, "{answer}");
        s.host.note("turn/completed", turn_completed("turn-1", "completed")).await;
        unchanged_since(startup, &mut s, "an answered call").await;
        s.finish().await;
    })
    .await;

    scenario("a call pending when the turn is interrupted (recorded call, interrupted)", &LIMITS, || async {
        let entered = host(|| Arc::new(AtomicUsize::new(0)));
        let seen = entered.clone();
        let never = catalog(Arc::new(move |_: &RawToolCall| { seen.fetch_add(1, SeqCst); None }), 16);
        let mut s = session(LIMITS, never, &world.supplier).open(&world.codex).await;
        let startup = meter::settled().await;
        s.turn("turn-1").await;
        let plane = s.plane.clone().unwrap();
        let pending = world.codex.call(&plane, 2, "solve", || json!({}));
        while entered.load(SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        let stop = run(&s.session, |s| Box::pin(async move { s.interrupt().await }));
        s.host.reply(|| json!({})).await;
        stop.await.unwrap().unwrap();
        s.host.note("turn/completed", turn_completed("turn-1", "interrupted")).await;
        let (status, answer) = pending.await;
        assert_eq!((status, host(|| answer["error"]["code"].clone())), (200, json!(-32000)), "cancelled with its turn");
        assert_eq!(s.session.terminal_cause(), None, "a cancelled call is no refusal");
        unchanged_since(startup, &mut s, "an interrupted call").await;
        s.finish().await;
    })
    .await;

    scenario("calls at once, at their largest, turn after turn (calls pending and answered, at their largest)", &LIMITS, || async {
        let mut s = session(LIMITS, largest_answers(), &world.supplier).open(&world.codex).await;
        let startup = meter::settled().await;
        let mut id = 2;
        for turn in ["turn-1", "turn-2"] {
            s.turn(turn).await;
            for _ in 0..3 {
                calls_at_once(world, &s, id).await;
                id += LIMITS.pending_calls as i64;
            }
            s.host.note("turn/completed", turn_completed(turn, "completed")).await;
            unchanged_since(startup, &mut s, turn).await;
        }
        s.session.close();
        assert_eq!(s.closed().await, TerminationCause::HostClosed);
        s.finish().await;
    })
    .await;

    scenario("the record of request IDs full, then one more (a full record of refused requests, then one more)", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        let plane = s.plane.clone().unwrap();
        s.turn("turn-1").await;
        let mut id = 2;
        while id < 2 + LIMITS.calls as i64 {
            let batch: Vec<_> = (id..(id + 16).min(2 + LIMITS.calls as i64)).map(|n| world.codex.call(&plane, n, "observe", || json!({}))).collect();
            id += batch.len() as i64;
            for (status, _) in futures_join(batch).await {
                assert_eq!(status, 200);
            }
            s.drain();
        }
        assert_eq!(s.session.terminal_cause(), None);
        let (_, refused) = world.codex.call(&plane, id, "observe", || json!({})).await;
        assert_eq!(host(|| refused["error"]["code"].clone()), json!(-32000));
        assert_eq!(s.closed().await, TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::CallLimit)));
        s.finish().await;
    })
    .await;
}

use std::future::Future;
