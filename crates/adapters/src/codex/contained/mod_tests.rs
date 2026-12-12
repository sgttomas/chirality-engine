use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::time::timeout;

use chirality_engine_anchor::SupervisedChild;

use super::*;
use crate::api::{AppTool, ToolApproval, ToolNamespace, ToolOutput};
use crate::contained::{Catalog, ContainedError, TerminationCause};
use crate::frames::{FrameError, FrameSink, FrameSource, Supplier};
use crate::mcp::Refusal;

struct Silent;

#[async_trait::async_trait]
impl FrameSource for Silent {
    async fn next(&mut self) -> Result<Vec<u8>, FrameError> {
        std::future::pending().await
    }
}

#[async_trait::async_trait]
impl FrameSink for Silent {
    async fn send(&self, _: &[u8]) -> Result<(), FrameError> {
        Ok(())
    }

    async fn close(&self) {}
}

fn session() -> (ContainedCodex, ContainedEvents) {
    session_with(crate::api::ProjectId("p".into()))
}

fn session_with(project: crate::api::ProjectId) -> (ContainedCodex, ContainedEvents) {
    let (child, _process) = SupervisedChild::double().unwrap();
    let frames = Frames { source: Box::new(Silent), sink: Arc::new(Silent), supplier: Supplier::new(child.stop_handle(), None) };
    let tool = AppTool { name: "solve".into(), description: String::new(), input_schema: serde_json::json!({"type": "object"}), approval: ToolApproval::PreApproved };
    let namespace = ToolNamespace { name: "contained".into(), description: String::new(), tools: vec![tool] };
    let catalog = Catalog { namespace, handler: Arc::new(|_: RawToolCall| Box::pin(async { ToolOutput::text("") })) };
    assert!(format!("{catalog:?}").starts_with("Catalog { namespace: ToolNamespace { name: \"contained\""), "the handler is not shown");
    let limits = ContainedLimits { pending_calls: 1, calls_per_turn: 1, calls: 1, argument_bytes: 1024, response_bytes: 1024, event_bytes: 256 * 1024, catalog_bytes: 4096, connections: 1 };
    ContainedCodex::new(ContainedConfig { frames, work_dir: "/w".into(), catalog, limits, project }).unwrap()
}

const WAIT: Duration = Duration::from_secs(5);

async fn closed_by_host(connect: impl Future<Output = Result<(), ContainedError>>) {
    let result = timeout(WAIT, connect).await.expect("close releases the pending connect");
    assert!(matches!(result, Err(ContainedError::Closed { cause: TerminationCause::HostClosed })), "{result:?}");
}

/// A refusal the tool plane reports in the moment after the host's close
/// raises nothing: the host's close stays the cause.
#[tokio::test]
async fn a_refusal_reported_after_close_raises_nothing() {
    let (session, _events) = session();
    session.close();
    session.shared.refused(Refusal::NoActiveTurn);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::HostClosed));
}

/// Closed while `connect` starts the tool plane: `connect` closes the plane
/// itself, since no writer task was started to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_while_the_tool_plane_starts_closes_the_plane() {
    let (session, _events) = session();
    let session = Arc::new(session);
    let connect = {
        // Held, `connect` waits for it once the plane has started.
        let mut out = session.shared.output.lock().unwrap();
        let connect = tokio::spawn({
            let session = session.clone();
            async move { session.connect().await }
        });
        let deadline = Instant::now() + WAIT;
        while !session.shared.lock_state().connect_called {
            if connect.is_finished() || Instant::now() >= deadline {
                drop(out);
                panic!("connect returned early or did not start the tool plane within {WAIT:?}");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        session.shared.close_step(&mut out, &mut session.shared.lock_state(), TerminationCause::HostClosed);
        connect
    };
    closed_by_host(async { connect.await.unwrap() }).await;
    assert!(session.shared.lock_state().plane.is_none(), "the session holds no plane");
    timeout(WAIT, session.finished()).await.expect("finished");
}

/// Closed before the writer task first runs: it has no sink to close, and
/// closes the plane.
#[tokio::test]
async fn a_close_before_the_writer_first_runs_still_closes_the_plane() {
    let (session, _events) = session();
    let mut connect = std::pin::pin!(session.connect());
    // One poll: the plane starts and `initialize` waits for the writer, which has not run.
    tokio::select! {
        biased;
        _ = &mut connect => panic!("connect waits for the writer"),
        () = std::future::ready(()) => {}
    }
    session.close();
    closed_by_host(connect).await;
    timeout(WAIT, session.finished()).await.expect("finished");
}

/// The tool plane's refusals reach a session that lives, and nothing once it has gone.
#[tokio::test]
async fn the_reporter_tells_a_living_session_alone() {
    reporter(std::sync::Weak::new())(Refusal::NoActiveTurn);
    let (session, _events) = session();
    reporter(Arc::downgrade(&session.shared))(Refusal::CallLimit);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::Boundary(crate::contained::BoundaryCause::BridgeRefusal(Refusal::CallLimit))));
}

/// The session keeps the project's bytes alone, however much the host's
/// string held, and nothing of it once closed.
#[tokio::test]
async fn the_project_is_kept_by_its_bytes_until_close() {
    let mut project = String::with_capacity(65_536);
    project.push('p');
    let (session, _events) = session_with(crate::api::ProjectId(project));
    assert_eq!(session.shared.lock_state().project.0.capacity(), 1);
    session.close();
    assert_eq!(session.shared.lock_state().project.0.capacity(), 0);
}

// ---------- the consumer, given frames by hand ----------

use serde_json::json;

use super::consumer::{Held, Ident};
use super::slots::Slot;
use crate::contained::budget::class;
use crate::contained::limits::FRAME_HAND;
use crate::contained::{Fault, PolicyViolation};

/// The session holds thread `t`.
fn holding(session: &ContainedCodex) {
    session.shared.lock_state().thread = Some(Held { id: Ident::new("t"), open: true });
}

/// Handles `frame` as the consumer does, with the drain's `classify_only`.
fn handled(session: &ContainedCodex, frame: Vec<u8>, classify_only: bool) -> Result<(), TerminationCause> {
    let mut out = session.shared.output.lock().unwrap();
    let mut st = session.shared.lock_state();
    session.shared.handle(&mut out, &mut st, frame, classify_only)
}

fn frame(value: serde_json::Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

/// `turn/start` in flight, its reply awaited as RPC `id`.
fn starting(session: &ContainedCodex, id: i64) {
    let mut st = session.shared.lock_state();
    st.turns.starting();
    st.slots[TURN_START] = Slot::waiting(id);
}

fn turn_note(method: &str, turn: &str, status: &str) -> Vec<u8> {
    frame(json!({"method": method, "params": {"threadId": "t", "turn": {"id": turn, "status": status, "items": []}}}))
}

fn turn_started(id: i64, turn: &str) -> Vec<u8> {
    frame(json!({"id": id, "result": {"turn": {"id": turn, "status": "inProgress", "items": []}}}))
}

/// A `turn/start` Codex refuses starts no turn: a new turn named after it breaks the turn rule.
#[tokio::test]
async fn a_refused_turn_start_admits_no_new_turn() {
    let (session, _events) = session();
    holding(&session);
    starting(&session, 5);
    handled(&session, frame(json!({"id": 5, "error": {"code": -32600, "message": "no"}})), false).unwrap();
    let delta = json!({"method": "item/agentMessage/delta", "params": {"threadId": "t", "turnId": "new", "itemId": "m", "delta": "x"}});
    assert_eq!(handled(&session, frame(delta), false), Err(Fault::WrongTurn.into()));
}

/// The last turn's end told again while the next `turn/start` is in flight
/// ends nothing new: the next turn runs once it is answered.
#[tokio::test]
async fn the_last_turns_end_told_again_leaves_the_next_turn_running() {
    let (session, _events) = session();
    holding(&session);
    session.shared.lock_state().turns.running = Some(Ident::new("a"));
    handled(&session, turn_note("turn/completed", "a", "completed"), false).unwrap();
    starting(&session, 6);
    handled(&session, turn_note("turn/completed", "a", "completed"), false).unwrap();
    handled(&session, turn_started(6, "b"), false).unwrap();
    assert!(session.shared.lock_state().turns.running.is_some_and(|running| running.as_str() == "b"));
}

/// A frame whose capacity is the frame in hand's whole row is handled; one byte more is over budget.
#[tokio::test]
async fn a_frame_at_the_hands_row_is_handled() {
    let (session, _events) = session();
    let at = |capacity: u64| {
        let mut frame = Vec::with_capacity(capacity as usize);
        frame.extend_from_slice(br#"{"method":"account/rateLimits/updated","params":{}}"#);
        assert_eq!(frame.capacity() as u64, capacity);
        frame
    };
    assert_eq!(handled(&session, at(FRAME_HAND), false), Ok(()));
    assert_eq!(handled(&session, at(FRAME_HAND + 1), false), Err(Fault::OverBudget.into()));
}

/// A note its method needs a thread for and that names none, or a warning
/// whose thread is neither absent nor an identity, is outside the catalog.
#[tokio::test]
async fn a_note_without_its_thread_is_unmapped() {
    let (session, _events) = session();
    holding(&session);
    let unmapped = Err(TerminationCause::StrictPolicy(PolicyViolation::Unmapped));
    assert_eq!(handled(&session, frame(json!({"method": "thread/tokenUsage/updated", "params": {}})), false), unmapped);
    assert_eq!(handled(&session, frame(json!({"method": "warning", "params": {"threadId": 5, "message": "w"}})), false), unmapped);
    let warning = Err(TerminationCause::StrictPolicy(PolicyViolation::Warning));
    assert_eq!(handled(&session, frame(json!({"method": "warning", "params": {"threadId": null, "message": "w"}})), false), warning);
}

/// A `thread/start` reply holds its thread's identity and each fact Codex
/// reported, each at its class, while it waits for its caller.
#[tokio::test]
async fn a_thread_start_reply_charges_its_identity_and_facts() {
    let (session, _events) = session();
    session.shared.lock_state().slots[THREAD_START] = Slot::waiting(3);
    let before = session.shared.ledger.used();
    let reply = json!({"id": 3, "result": {"thread": {"id": "t", "ephemeral": true, "environments": []}, "model": "m".repeat(100), "cwd": "/w"}});
    handled(&session, frame(reply), false).unwrap();
    assert_eq!(session.shared.ledger.used() - before, class(1) + class(100) + class(2));
}

/// A turn that ended before its `turn/start` was answered takes no lease, so
/// none of its calls is admitted; the next turn answered while it runs does.
#[tokio::test]
async fn a_turn_ended_before_its_start_was_answered_takes_no_lease() {
    let (session, _events) = session();
    let session = Arc::new(session);
    let connect = tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    });
    timeout(WAIT, async {
        while session.shared.lock_state().plane.is_none() {
            assert!(!connect.is_finished(), "connect returned without a tool plane");
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the tool plane starts");
    holding(&session);
    starting(&session, 8);
    handled(&session, turn_note("turn/started", "b", "inProgress"), false).unwrap();
    handled(&session, turn_note("turn/completed", "b", "completed"), false).unwrap();
    handled(&session, turn_started(8, "b"), false).unwrap();
    assert!(session.shared.lock_state().lease.is_none(), "an ended turn takes no lease");
    starting(&session, 9);
    handled(&session, turn_started(9, "c"), false).unwrap();
    assert!(session.shared.lock_state().lease.is_some(), "a running turn takes its lease");
    session.close();
    closed_by_host(async { connect.await.unwrap() }).await;
}
