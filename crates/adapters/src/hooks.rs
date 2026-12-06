//! Narrow extension boundary between the engine's core and built-in engine
//! features (such as thread-to-thread orchestration): a reserved built-in tool
//! namespace, item mapping for its calls, and lifecycle notifications.
//!
//! Core modules depend only on [`EngineHooks`]; concrete implementations are
//! wired at the top in [`crate`].

use std::sync::Arc;

use serde_json::Value;

use crate::api::{ItemBody, ThreadId, ToolCall, ToolCallStatus, ToolHandler, ToolOutput, TurnId, TurnState};
use crate::protocol as p;
use crate::session::Inner;

/// Built-in engine extension wired into [`Inner`].
pub trait EngineHooks: Send + Sync + 'static {
    /// Reserved tool namespace owned by this extension, if any.
    fn namespace(&self) -> Option<&'static str> {
        None
    }

    /// Tool specification offered at `thread/start`, if any.
    fn tool_spec(&self) -> Option<p::DynamicToolSpec> {
        None
    }

    /// Maps a dynamic tool call in [`Self::namespace`] to a conversation item body.
    fn map_tool_item(&self, _tool: &str, _arguments: &Value, _result: Option<&str>, _status: ToolCallStatus) -> Option<ItemBody> {
        None
    }

    /// Handler answering calls in [`Self::namespace`].
    fn tool_handler(&self, _inner: &Arc<Inner>) -> Arc<dyn ToolHandler> {
        Arc::new(|_: ToolCall| async { ToolOutput::failure("Unsupported tool.") })
    }

    /// Codex stopped or the engine is shutting down.
    fn codex_stopped(&self) {}

    /// A thread left the engine (archived, deleted, failed start, or project removed).
    fn forget_thread(&self, _thread: &ThreadId) {}

    /// Codex announced a non-report marked user message starting `turn` on `thread`.
    fn marked_message(&self, _thread: &ThreadId, _turn: &TurnId, _from: &ThreadId) {}

    /// The engine is about to send `turn/start` for a non-report message from `from`.
    fn turn_starting(&self, _thread: &ThreadId, _from: &ThreadId) {}

    /// Codex answered that `turn/start` (with its turn, unless it already ended or failed).
    fn turn_started(&self, _thread: &ThreadId, _turn: Option<&TurnId>) {}

    /// A turn ended, after the snapshot and (when `known`) [`crate::api::Event::TurnEnded`] updated.
    fn turn_ended(&self, _inner: &Arc<Inner>, _thread: ThreadId, _turn: TurnId, _state: TurnState, _known: bool) {}

    #[cfg(any(test, feature = "testkit"))]
    fn as_any(&self) -> &dyn std::any::Any;
}

/// No-op hooks for core unit tests.
#[cfg(any(test, feature = "testkit"))]
pub struct NoHooks;

#[cfg(any(test, feature = "testkit"))]
impl EngineHooks for NoHooks {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
