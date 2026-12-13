//! `IF-14`, the contained session contract: one session a contained host
//! bounds, run by an adapter in its contained mode over the host's launch and
//! frame transport, on the same types, frame transport seam (`IF-01`'s
//! launched supplier behind it), tool plane (`IF-10`) and adapters every
//! standard session uses. It bypasses the desktop parts: no `Store`, no
//! snapshot, no numbered events, no `chirality` namespace, and no external MCP
//! server.
//!
//! **The host gives** its launch of the supplier and the frame transport over
//! it ([`crate::frames::Frames`], which hands the host each raw frame before
//! the session reads it), the work folder, one [`Catalog`] and the
//! [`ContainedLimits`]. Whatever else the host decides of the launch (a
//! sandbox, a wrapper, how it proves the file it ran), of the model relay and
//! of admitting the session stays the host's.
//!
//! **Memory.** [`ContainedLimits::max_bytes`] is the most the session holds,
//! on every thread, computable before it starts; the host reserves it. The
//! session's own buffers (the frame in hand, decoding, the event ring and its
//! unread events, the reply slots, the writer) are charged to its ledger
//! before they are allocated; the ring and the writer are allocated when the
//! session is made and never grow, and a charge past the bound or a full ring
//! ends the session with the memory-exhaustion cause
//! (`Protocol(Fault::OverBudget)`). The tool plane's encoding, its encoded
//! catalog and its record of request IDs (reserved when it starts) are rows
//! of the bound beside them:
//!
//! ```text
//! session = frame 128 KiB + read 1 KiB + decoding 4 KiB
//!         + class(event_bytes / 512 × 128) + event_bytes
//!         + 4 × 4 KiB replies + 128 KiB writer + 64 KiB fixed
//! plane   = connections × (64 KiB + 2 × argument_bytes + 64 KiB + max(response_bytes, catalog_bytes + 2 KiB))
//!         + catalog_bytes + 16 KiB names + 32 KiB endpoint + record(calls)
//! ```
//!
//! **The catalog policy.** The host's catalog is the session's only
//! namespace, served by the tool plane, each call admitted only in the
//! running turn and reaching the host's handler. Anything outside the catalog
//! ends the session at once with a typed [`TerminationCause`], and the frame
//! that ends it is neither published nor answered: an item of another tool or
//! a built-in ([`ItemActivity`]), an unavoidable supplier built-in when it is
//! invoked, a request from the supplier to its client, and every refusal by
//! the tool plane of the session's own requests ([`crate::mcp::Refusal`],
//! reported to the session's one cause owner). Other ending events (another
//! thread, an unmapped notification, an error, a warning, a thread that
//! closes or changes to another status) end it too.
//!
//! **The terminal cause** is latched once and replaced only by one of higher
//! rank: `External` (the host's own, by its code), then `Boundary`, then
//! `Protocol` and `StrictPolicy` (equal: the first stays), then `Transport`,
//! then `HostClosed`. So the host's cause still wins when it comes after
//! another, and a later close never lowers it. It stays readable after close
//! for as long as a handle lives. When the session ends because its
//! transport ended, the frames the supplier had already sent are classified
//! first (the drain), so a cause they state is not lost to the end of the
//! pipe.
//!
//! **Per harness.**
//!
//! - **Codex** (`0.174.0`, [`crate::codex::contained`]). The thread is
//!   ephemeral, in the host's work folder, with no environments; its
//!   `thread/start` names the tool plane as its one MCP server in
//!   `config.mcp_servers`, each catalog tool approved, and carries no
//!   `dynamicTools`. With the host's configuration turning off Codex's
//!   features, Codex still offers the model `list_mcp_resources`,
//!   `list_mcp_resource_templates` and `read_mcp_resource` beside the
//!   catalog, and `request_user_input` unless
//!   `[tools.experimental_request_user_input]` is off. Invoked, a resource
//!   stub shows as an `mcpToolCall` item that is not a catalog tool's
//!   (`server` `codex`, or the catalog's server with another tool), and the
//!   tool plane refuses its `resources/*` request (`UnknownMethod`); either
//!   ends the session. `request_user_input` reaches the client as an
//!   `item/tool/requestUserInput` request, which ends it. A call naming a
//!   tool Codex does not offer, `request_user_input` outside a mode that
//!   allows it included, never runs: Codex answers the model `unsupported
//!   call` and puts nothing on the wire, so the session cannot see it and it
//!   does not end the session.
//! - **Claude Code** (`2.1.337`, [`claude::ContainedClaude`]). With its
//!   restricted arguments and `ENABLE_TOOL_SEARCH=false`, the model receives
//!   exactly the bridge catalog. Its only registration is on stdin. The
//!   optional `server/discover` and event-stream GET negotiate fallback
//!   before `tools/list`. Neither grants authority. An unoffered tool still
//!   appears in an assistant `tool_use` block and ends the session. A
//!   permission request also ends it. Control replies stay private.
//! - **Antigravity** (`1.5.22`, [`antigravity::ContainedAntigravity`]).
//!   With the restricted named agent the model sees `call_mcp_tool`,
//!   `list_resources`, `read_resource` and `manage_task`. Only a call through
//!   `call_mcp_tool` naming the catalog's server and one of its tools is in
//!   scope. The turn lease starts on completion of the prompt write and
//!   ends on the matching reply, interrupt or close. A request for permission
//!   ends the session unanswered. The host owns the supplier profile. Its
//!   private session files may retain registration data after close.

pub(crate) mod budget;
mod cause;
mod classes;
mod events;
pub(crate) mod native;
pub(crate) mod limits;
pub(crate) mod wire;

use std::sync::Arc;

use crate::api::{ToolFuture, ToolNamespace};
use crate::mcp::RawToolCall;

pub use crate::codex::contained::ContainedConfig;
pub use crate::harness::antigravity::contained as antigravity;
pub use crate::harness::claude::contained as claude;
pub use native::ContainedEvents as NativeEvents;
pub use budget::Finished;
pub use cause::{BoundaryCause, Fault, PolicyViolation, TerminationCause, TransportEnd};
pub use classes::{BuiltInToolKind, ItemActivity};
pub use events::{ContainedEvent, ItemRef, Method, RemoteControl};
pub use limits::ContainedLimits;

pub(crate) use cause::{activity as check_activity, raise};
pub(crate) use classes::severity;
pub(crate) use events::event_bytes;

/// The host's tools: one namespace, served by the tool plane, and the
/// handler each admitted call reaches with its raw arguments.
#[derive(Clone)]
pub struct Catalog {
    pub namespace: ToolNamespace,
    pub handler: Arc<dyn Fn(RawToolCall) -> ToolFuture + Send + Sync>,
}

impl std::fmt::Debug for Catalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Catalog").field("namespace", &self.namespace).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContainedError {
    /// Nothing was written, and nothing changed.
    Invalid { reason: &'static str },
    /// The supplier refused a request, with its own code and message.
    Supplier { code: i64, message: String },
    Closed { cause: TerminationCause },
}

impl std::fmt::Display for ContainedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContainedError::Invalid { reason } => write!(f, "invalid: {reason}"),
            ContainedError::Supplier { code, message } => write!(f, "the supplier refused ({code}): {message}"),
            ContainedError::Closed { .. } => f.write_str("the contained session is closed"),
        }
    }
}

impl std::error::Error for ContainedError {}
