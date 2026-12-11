use std::sync::Arc;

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

fn closed_by_host(result: Result<(), ContainedError>) {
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
        while !session.shared.lock_state().connect_called {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        session.shared.close_step(&mut out, &mut session.shared.lock_state(), TerminationCause::HostClosed);
        connect
    };
    closed_by_host(connect.await.unwrap());
    assert!(session.shared.lock_state().plane.is_none(), "the session holds no plane");
    tokio::time::timeout(std::time::Duration::from_secs(5), session.finished()).await.expect("finished");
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
    closed_by_host(connect.await);
    tokio::time::timeout(std::time::Duration::from_secs(5), session.finished()).await.expect("finished");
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
