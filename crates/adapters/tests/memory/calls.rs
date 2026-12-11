//! Calls through the tool plane, measured: answered at their largest,
//! pending when the turn is interrupted, as many as may run at once, all
//! pending together, and the record of request IDs full of the longest text
//! IDs. After startup, nothing the session reserved grows: once a call is
//! done, every thread holds what it held before it, and once each turn's
//! calls are done, what it held when the session had started.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::mcp::{RawToolCall, Refusal};
use chirality_engine_core::api::{AppTool, ToolApproval, ToolFuture, ToolNamespace, ToolOutput};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::harness::{NAMESPACE, Plane, Session, THREAD, answering, catalog, run, session};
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

/// The longest text request ID the tool plane takes, 256 bytes, made as the host.
fn text_id(n: i64) -> Value {
    host(|| json!(format!("r{n:0>255}")))
}

/// A call of `observe` with request ID `id`, as Codex 0.174.0 makes it.
fn call_as(world: &World, plane: &Plane, id: Value) -> super::harness::Fut<'static, (u16, Value)> {
    world.codex.post(plane, move || json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "observe", "arguments": {}, "_meta": {"progressToken": id}}}).to_string())
}

/// A catalog whose every call waits for a permit of `release` before it
/// answers with the largest text; each counts itself in `entered`, and in
/// `widest` when its arguments are exactly `argument_bytes`.
fn held(entered: Arc<AtomicUsize>, widest: Arc<AtomicUsize>, release: Arc<Semaphore>) -> Catalog {
    host(|| {
        let tool = |name: &str| AppTool { name: name.into(), description: "d".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::PreApproved };
        let namespace = ToolNamespace { name: NAMESPACE.into(), description: "Contained tools.".into(), tools: vec![tool("solve"), tool("observe")] };
        let handler = Arc::new(move |call: RawToolCall| -> ToolFuture {
            widest.fetch_add(usize::from(call.arguments.get().len() == LIMITS.argument_bytes as usize), SeqCst);
            entered.fetch_add(1, SeqCst);
            let release = release.clone();
            Box::pin(async move {
                release.acquire().await.expect("open").forget();
                host(|| ToolOutput::text(largest()))
            })
        });
        Catalog { namespace, handler }
    })
}

async fn until(count: &AtomicUsize, n: usize) {
    while count.load(SeqCst) < n {
        tokio::task::yield_now().await;
    }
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
        let in_turn = meter::settled().await;
        let plane = s.plane.clone().unwrap();
        let (status, answer) = world.codex.call(&plane, 2, "solve", || json!({"family": "load_cases"})).await;
        assert_eq!(status, 200, "{answer}");
        assert_eq!(meter::settled().await, in_turn, "an answered call leaves nothing in its turn");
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

    scenario("calls at once, at their largest, turn after turn", &LIMITS, || async {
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

    // Every call of `pending_calls` pending together before any is answered.
    let together = ContainedLimits { connections: LIMITS.pending_calls, ..LIMITS };
    scenario("calls pending together, at their largest, then a turn ended with them pending (calls pending and answered, at their largest)", &together, || async {
        let (entered, widest_seen, release) = host(|| (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(Semaphore::new(0))));
        let all = LIMITS.pending_calls as usize;
        let mut s = session(together, held(entered.clone(), widest_seen.clone(), release.clone()), &world.supplier).open(&world.codex).await;
        let startup = meter::settled().await;
        let plane = s.plane.clone().unwrap();
        s.turn("turn-1").await;
        let calls: Vec<_> = (0..all as i64).map(|n| world.codex.call(&plane, 2 + n, "solve", widest)).collect();
        until(&entered, all).await;
        assert_eq!(widest_seen.load(SeqCst), all, "each with the widest arguments");
        release.add_permits(all);
        for (status, answer) in futures_join(calls).await {
            let text = host(|| answer["result"]["content"][0]["text"].as_str().map(str::len));
            assert_eq!((status, text), (200, Some(LIMITS.response_bytes as usize - 128)));
        }
        s.host.note("turn/completed", turn_completed("turn-1", "completed")).await;
        unchanged_since(startup, &mut s, "turn-1").await;
        s.turn("turn-2").await;
        let calls: Vec<_> = (0..all as i64).map(|n| world.codex.call(&plane, 2 + all as i64 + n, "solve", widest)).collect();
        until(&entered, 2 * all).await;
        s.host.note("turn/completed", turn_completed("turn-2", "completed")).await;
        for (status, answer) in futures_join(calls).await {
            assert_eq!((status, host(|| answer["error"]["code"].clone())), (200, json!(-32000)), "cancelled with its turn");
        }
        assert_eq!(s.session.terminal_cause(), None);
        unchanged_since(startup, &mut s, "turn-2").await;
        s.session.close();
        assert_eq!(s.closed().await, TerminationCause::HostClosed);
        s.finish().await;
    })
    .await;

    scenario("the record of request IDs full, then one more (a full record of refused requests, then one more)", &LIMITS, || async {
        let mut s = world.open(LIMITS).await;
        let plane = s.plane.clone().unwrap();
        s.turn("turn-1").await;
        let in_turn = meter::settled().await;
        let (status, answer) = call_as(world, &plane, text_id(1)).await;
        assert_eq!((status, s.session.terminal_cause()), (200, None), "{answer}");
        assert_eq!(meter::settled().await, in_turn, "a call with the longest text ID leaves nothing in its turn");
        let mut id = 2;
        while id < 1 + LIMITS.calls as i64 {
            let batch: Vec<_> = (id..(id + 16).min(1 + LIMITS.calls as i64)).map(|n| call_as(world, &plane, text_id(n))).collect();
            id += batch.len() as i64;
            for (status, _) in futures_join(batch).await {
                assert_eq!(status, 200);
            }
            s.drain();
        }
        assert_eq!(s.session.terminal_cause(), None);
        let (_, refused) = call_as(world, &plane, text_id(id)).await;
        assert_eq!(host(|| refused["error"]["code"].clone()), json!(-32000));
        assert_eq!(s.closed().await, TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::CallLimit)));
        s.finish().await;
    })
    .await;

    // A large record at the smallest other limits: its table is most of the bound.
    let recorded = ContainedLimits { pending_calls: 1, calls_per_turn: 1024, calls: 65_536, argument_bytes: 2, response_bytes: 1024, event_bytes: 256 * 1024, catalog_bytes: 1024, connections: 1 };
    scenario("a record of 65,536 of the longest text IDs, at the smallest other limits", &recorded, || async {
        let mut s = session(recorded, catalog(answering(), 16), &world.supplier).open(&world.codex).await;
        let plane = s.plane.clone().unwrap();
        let mut id = 0;
        for turn in TURNS {
            s.turn(turn).await;
            while id < (recorded.calls_per_turn as i64) * (1 + TURNS.iter().position(|t| *t == turn).unwrap() as i64) {
                let (status, answer) = call_as(world, &plane, text_id(id)).await;
                assert_eq!(status, 200, "{answer}");
                id += 1;
            }
            s.host.note("turn/completed", turn_completed(turn, "completed")).await;
            s.drain();
        }
        assert_eq!(id, recorded.calls as i64);
        assert_eq!(s.session.terminal_cause(), None);
        s.session.close();
        assert_eq!(s.closed().await, TerminationCause::HostClosed);
        s.finish().await;
    })
    .await;
}

const TURNS: [&str; 64] = [
    "t00", "t01", "t02", "t03", "t04", "t05", "t06", "t07", "t08", "t09", "t10", "t11", "t12", "t13", "t14", "t15",
    "t16", "t17", "t18", "t19", "t20", "t21", "t22", "t23", "t24", "t25", "t26", "t27", "t28", "t29", "t30", "t31",
    "t32", "t33", "t34", "t35", "t36", "t37", "t38", "t39", "t40", "t41", "t42", "t43", "t44", "t45", "t46", "t47",
    "t48", "t49", "t50", "t51", "t52", "t53", "t54", "t55", "t56", "t57", "t58", "t59", "t60", "t61", "t62", "t63",
];

use std::future::Future;
