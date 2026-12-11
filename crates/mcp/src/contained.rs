//! A contained session's endpoint (`IF-14`): one namespace, served to one
//! session, with its connections, its record of request IDs and its encoding
//! all bounded before it starts, and every refusal of the session's own
//! requests told to the session's one terminal-cause owner.

use std::sync::Arc;

use chirality_engine_core::api::*;
use serde::Serialize;

use super::dispatch::Session;
use super::{Bridge, CONNECTION_BYTES, CONNECTIONS, Limits, RawHandler, RawToolCall, catalog, check_namespaces, invalid};

/// Why the endpoint refused a request whose bearer was its own. A request
/// with no or another bearer, to another path or from another host is
/// refused before it is read, and is not told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    /// Not a JSON-RPC request the endpoint reads: another HTTP method or
    /// content type, a body that does not parse, or one that came too slowly.
    InvalidRequest,
    /// A body over the endpoint's limit.
    TooLarge,
    /// A method the endpoint does not serve, such as `resources/list`.
    UnknownMethod,
    /// A tool outside the namespace's catalog.
    UnknownTool,
    /// Arguments that are not an object within `argument_bytes`, or call
    /// parameters that do not decode.
    InvalidArguments,
    /// A call with no active turn to run under.
    NoActiveTurn,
    /// A call past a call limit.
    CallLimit,
    /// A tool request ID the caller already used.
    RepeatedRequestId,
    /// The host's answer was over `response_bytes`, or held an invalid image.
    InvalidResponse,
}

/// Told each [`Refusal`], with no lock of the endpoint's held.
pub type Reporter = Arc<dyn Fn(Refusal) + Send + Sync>;

/// What a contained endpoint holds beyond its [`Limits`].
#[derive(Clone)]
pub struct Contained {
    /// Connections served at once: 1 to [`CONNECTIONS`].
    pub connections: usize,
    /// Tool calls the endpoint admits in its life: 1 to 65,536. Its record of
    /// their request IDs is reserved when it starts.
    pub calls: usize,
    /// The most the namespace's encoded catalog may be: 1 KiB to 1 MiB.
    pub catalog_bytes: usize,
    pub refused: Reporter,
}

impl std::fmt::Debug for Contained {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Contained").field("connections", &self.connections).field("calls", &self.calls).field("catalog_bytes", &self.catalog_bytes).finish_non_exhaustive()
    }
}

impl Contained {
    fn check(&self) -> Result<()> {
        if !(1..=CONNECTIONS).contains(&self.connections) || !(1..=super::leases::CALLS_PER_PROCESS).contains(&self.calls) || !(1024..=catalog::CATALOG_BYTES).contains(&self.catalog_bytes) {
            return Err(invalid("Invalid contained MCP endpoint bounds."));
        }
        Ok(())
    }
}

/// What a contained endpoint holds besides its encoding, whatever its calls:
/// its listener and serving task, its catalog's names, its endpoint and lease.
pub const ENDPOINT_BYTES: usize = 32 * 1024;
/// One request ID the record keeps: every one is one size, a text's included.
const RECORD_ENTRY: usize = std::mem::size_of::<super::leases::Recorded>();
/// The longest text request ID the endpoint takes.
pub const REQUEST_ID_BYTES: usize = 256;

/// What an allocation of `bytes` takes: the next power of two of at least 16.
const fn class(bytes: usize) -> usize {
    if bytes == 0 {
        0
    } else if bytes <= 16 {
        16
    } else {
        bytes.next_power_of_two()
    }
}

/// The most a contained endpoint's record of `calls` request IDs holds: its
/// one table, reserved at start, at the class it is allocated at.
pub const fn record_bytes(calls: usize) -> usize {
    let wanted = calls * 8 / 7 + 1;
    let buckets = if wanted < 4 { 4 } else { wanted.next_power_of_two() };
    class(buckets * (RECORD_ENTRY + 1) + 16)
}

impl Limits {
    /// The most a contained endpoint's encoding holds at once: each of its
    /// `connections`' request, with the catalog's list at most
    /// `catalog_bytes` and its request ID, each buffer at its class.
    pub const fn contained_reservation(&self, connections: usize, catalog_bytes: usize) -> usize {
        let list = catalog_bytes + 2048;
        let response = if self.response_bytes > list { self.response_bytes } else { list };
        connections * (CONNECTION_BYTES + class(self.argument_bytes + super::ENVELOPE_BYTES) + class(self.argument_bytes) + class(response))
    }
}

impl Bridge {
    /// A contained session's endpoint for `namespace` alone, session-bound,
    /// each call's arguments reaching `handler` as the supplier sent them. Its
    /// record of `contained.calls` request IDs and its one lease are reserved
    /// now; each refusal of a request bearing its bearer is told to
    /// `contained.refused`, a cancelled call's excepted.
    pub async fn start_contained<F, Fut>(namespace: &ToolNamespace, limits: Limits, contained: Contained, handler: F) -> Result<Bridge>
    where
        F: Fn(RawToolCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ToolOutput> + Send + 'static,
    {
        let namespaces = std::slice::from_ref(namespace);
        check_namespaces(namespaces)?;
        contained.check()?;
        limits.check()?;
        let handler: RawHandler = Arc::new(move |call| Box::pin(handler(call)));
        let catalog = catalog::Catalog::new(namespaces, handler, contained.catalog_bytes, "The contained catalog exceeds its byte limit.")?;
        let session = Session::contained(catalog, limits, contained.connections, contained.calls, contained.refused);
        Self::listen(namespaces, Arc::new(session)).await
    }

    /// Names a contained endpoint's one thread before its first turn.
    pub fn hold(&self, thread: ThreadId) -> Result<()> {
        self.session.hold(thread)
    }
}

#[cfg(test)]
#[path = "contained_tests.rs"]
mod tests;
