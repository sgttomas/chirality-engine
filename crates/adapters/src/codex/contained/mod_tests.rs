use std::sync::Arc;

use chirality_engine_anchor::SupervisedChild;

use super::*;
use crate::api::{AppTool, ToolApproval, ToolNamespace, ToolOutput};
use crate::contained::{Catalog, TerminationCause};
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

/// A refusal the tool plane reports in the moment after the host's close
/// raises nothing: the host's close stays the cause.
#[tokio::test]
async fn a_refusal_reported_after_close_raises_nothing() {
    let (child, _process) = SupervisedChild::double().unwrap();
    let frames = Frames { source: Box::new(Silent), sink: Arc::new(Silent), supplier: Supplier::new(child.stop_handle(), None) };
    let tool = AppTool { name: "solve".into(), description: String::new(), input_schema: serde_json::json!({"type": "object"}), approval: ToolApproval::PreApproved };
    let namespace = ToolNamespace { name: "contained".into(), description: String::new(), tools: vec![tool] };
    let catalog = Catalog { namespace, handler: Arc::new(|_: RawToolCall| Box::pin(async { ToolOutput::text("") })) };
    assert!(format!("{catalog:?}").starts_with("Catalog { namespace: ToolNamespace { name: \"contained\""), "the handler is not shown");
    let limits = ContainedLimits { pending_calls: 1, calls_per_turn: 1, calls: 1, argument_bytes: 1024, response_bytes: 1024, event_bytes: 256 * 1024, catalog_bytes: 4096, connections: 1 };
    let (session, _events) = ContainedCodex::new(ContainedConfig { frames, work_dir: "/w".into(), catalog, limits }).unwrap();
    session.close();
    session.shared.refused(Refusal::NoActiveTurn);
    assert_eq!(session.terminal_cause(), Some(TerminationCause::HostClosed));
}
