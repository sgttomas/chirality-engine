//! The tool plane: an application's tool namespaces served to one supplier
//! process or session over loopback, transport-stateless MCP Streamable HTTP
//! (`POST`, JSON responses, no SSE).
//!
//! A [`Bridge`] is one endpoint: one loopback listener and one bearer,
//! serving each namespace as an MCP server of its own at
//! `http://127.0.0.1:<port>/mcp/<namespace>`. Give only that supplier the
//! endpoint and its authorization header. Discovery works while idle; a tool
//! call is admitted only under its caller's own active [`TurnLease`], and
//! reaches the handler with that caller's thread, turn and project. How the
//! caller is named is chosen when the endpoint starts ([`Attribution`]). The
//! application validates domain arguments, grants operations, and keeps their
//! actual outcomes even when the calling turn ends before delivery.
//!
//! Discovery includes two optional negotiations. An authenticated empty
//! event-stream GET gets 405 (Allow: POST), and the 2026-07-28
//! `server/discover` probe gets −32601 so the client can initialize at a
//! supported version. Neither is a refusal or grants authority. Only
//! `tools/list` counts toward [`Endpoint::wait_for_discovery`].
//!
//! The memory the endpoint's encoding may hold is
//! [`Limits::encoding_reservation`]:
//!
//! ```text
//! request   = CONNECTION_BYTES + body + argument_bytes + max(response_bytes, LIST_BYTES)
//!   where body = argument_bytes + ENVELOPE_BYTES
//! endpoint  = CONNECTIONS × request
//! ```
//!
//! with `CONNECTIONS` = 32, `CONNECTION_BYTES` = 64 KiB, `ENVELOPE_BYTES` =
//! 64 KiB and `LIST_BYTES` = 1 MiB + 2 KiB. Each request's body is read into
//! one buffer of at most `body` bytes, its arguments are copied out and the
//! body dropped before its handler runs, and its response is measured before
//! one buffer of exactly its length is filled.
mod catalog;
mod contained;
mod discovery;
mod dispatch;
mod http;
mod leases;
mod protocol;

use std::sync::Arc;
use std::time::Duration;

use chirality_engine_core::api::*;
use serde_json::value::RawValue;
use tokio::sync::watch;

use dispatch::Session;

pub use contained::{Contained, ENDPOINT_BYTES, REQUEST_ID_BYTES, Refusal, Reporter, record_bytes};

/// How an endpoint names the caller of each call. Chosen when it starts, and
/// never changed: neither kind falls back on the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attribution {
    /// One endpoint for one supplier process serving many threads (a Codex
    /// app-server). Each call names its thread in `_meta.threadId`, and is
    /// admitted only under that thread's own lease; a call naming no thread,
    /// or one with no active lease, is refused.
    SharedProcess,
    /// One endpoint for one native session (Claude Code, Antigravity). Every
    /// call is its session's thread's, a subagent's the supplier does not
    /// name included, admitted under that thread's lease.
    SessionBound,
}

/// One namespace as its supplier registers it: an MCP server of its own.
#[derive(Clone, Debug)]
pub struct Server {
    name: String,
    url: String,
    tool_names: Vec<String>,
}

impl Server {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn tool_names(&self) -> &[String] {
        &self.tool_names
    }
}

/// How a supplier reaches its own process-private endpoint. The bearer is
/// left out of its formatting.
#[derive(Clone)]
pub struct Endpoint {
    servers: Vec<Server>,
    authorization: String,
    registration: watch::Receiver<Registration>,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint").field("servers", &self.servers).finish_non_exhaustive()
    }
}

impl Endpoint {
    /// Each namespace's server, in the catalog's order.
    pub fn servers(&self) -> &[Server] {
        &self.servers
    }
    /// The complete HTTP Authorization header value, the same for every
    /// server. Pass privately to the selected runtime. Never include it in
    /// tool descriptions or telemetry.
    pub fn authorization(&self) -> &str {
        &self.authorization
    }
    /// Wait for an authenticated client to request every namespace's catalog.
    /// This proves a tools/list exchange on each, not the tools in the model request.
    pub async fn wait_for_discovery(&self) -> Result<()> {
        let mut state = self.registration.clone();
        let changed = state.wait_for(|r| *r != Registration::Waiting);
        let observed = tokio::time::timeout(Duration::from_secs(10), changed)
            .await
            .map_err(|_| invalid("The harness did not request its application tool catalog."))?;
        match observed.as_deref() {
            Ok(Registration::Discovered) => Ok(()),
            _ => Err(invalid("The application tool catalog has closed.")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Registration {
    Waiting,
    Discovered,
    Closed,
}

/// Connections an endpoint serves at once.
pub const CONNECTIONS: usize = 32;
/// What one connection's HTTP state may hold besides its request's body and response.
pub const CONNECTION_BYTES: usize = 64 * 1024;
/// A request's JSON-RPC envelope around its arguments.
pub const ENVELOPE_BYTES: usize = 64 * 1024;
/// The largest response that is not a tool's: one namespace's catalog and a request ID.
pub const LIST_BYTES: usize = catalog::CATALOG_BYTES + 2048;

/// Bounds for calls within one supplier process. Oversized requests, full
/// queues and expired calls are refused; tool handlers are never retried.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub argument_bytes: usize,
    /// Maximum serialized JSON-RPC tool response, including encoded images.
    pub response_bytes: usize,
    /// Calls running at once across the endpoint, whatever their callers.
    pub concurrent_calls: usize,
    pub calls_per_turn: usize,
    pub call_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            argument_bytes: 1024 * 1024,
            response_bytes: 8 * 1024 * 1024,
            concurrent_calls: 16,
            calls_per_turn: 1024,
            call_timeout: Duration::from_secs(300),
        }
    }
}

impl Limits {
    fn check(&self) -> Result<()> {
        if !(1..=8 * 1024 * 1024).contains(&self.argument_bytes)
            || !(1024..=32 * 1024 * 1024).contains(&self.response_bytes)
            || !(1..=16).contains(&self.concurrent_calls)
            || !(self.concurrent_calls..=4096).contains(&self.calls_per_turn)
            || self.call_timeout.is_zero()
            || self.call_timeout > Duration::from_secs(86400)
        {
            return Err(invalid("Invalid MCP tool call limits."));
        }
        Ok(())
    }

    /// The most a request's body may be.
    pub fn body_bytes(&self) -> usize {
        self.argument_bytes + ENVELOPE_BYTES
    }

    /// The most the endpoint's encoding holds for one request: its
    /// connection, its body, its arguments and its response.
    pub fn request_reservation(&self) -> usize {
        CONNECTION_BYTES + self.body_bytes() + self.argument_bytes + self.response_bytes.max(LIST_BYTES)
    }

    /// The most the endpoint's encoding holds at once: every connection's request.
    pub fn encoding_reservation(&self) -> usize {
        CONNECTIONS * self.request_reservation()
    }
}

/// A host-owned call with the original JSON object, before its numbers or
/// duplicate object keys have been materialized into a serde_json::Value.
/// `item` is the engine's correlation ID for this MCP invocation. MCP does not
/// specify an association between a request ID and a supplier transcript item.
pub struct RawToolCall {
    pub project: ProjectId,
    pub thread: ThreadId,
    pub turn: TurnId,
    pub item: ItemId,
    pub namespace: String,
    pub tool: String,
    pub arguments: Box<RawValue>,
}

type RawHandler = Arc<dyn Fn(RawToolCall) -> ToolFuture + Send + Sync>;

/// One ephemeral loopback listener, catalog and set of admitted calls. The
/// listener is closed and all handlers dropped by [`Bridge::close`].
pub struct Bridge {
    endpoint: Endpoint,
    session: Arc<Session>,
    shutdown: watch::Sender<bool>,
    finished: watch::Receiver<bool>,
}

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge").field("endpoint", &self.endpoint).field("attribution", &self.attribution()).finish_non_exhaustive()
    }
}

impl Bridge {
    /// Exposes an application's handler and namespaces, none of them the
    /// engine's own. Each call's arguments reach it as the text the supplier
    /// sent, never parsed here.
    pub async fn start(tools: Arc<AppTools>, attribution: Attribution) -> Result<Self> {
        check_namespaces(&tools.namespaces)?;
        Self::dispatching(&tools, attribution).await
    }

    /// Exposes what the engine serves a standard session: its own namespace,
    /// which only it can give, beside the application's, checked as
    /// [`Bridge::start`] checks them.
    pub async fn serve(served: &Served, attribution: Attribution) -> Result<Self> {
        served.application_tools().map_or(Ok(()), |app| check_namespaces(&app.namespaces))?;
        Self::dispatching(served.tools(), attribution).await
    }

    async fn dispatching(tools: &AppTools, attribution: Attribution) -> Result<Self> {
        let handler = tools.handler.clone();
        let dispatch: RawHandler = Arc::new(move |raw| {
            handler.call(ToolCall {
                thread: raw.thread,
                project: raw.project,
                turn: raw.turn,
                item: raw.item,
                namespace: Some(raw.namespace),
                tool: raw.tool,
                arguments: String::from(Box::<str>::from(raw.arguments)),
            })
        });
        Self::bind(&tools.namespaces, attribution, Limits::default(), dispatch).await
    }

    /// Hosts that perform lexical numeric or duplicate-key validation can
    /// inspect the exact arguments before parsing or dispatching. Revocation
    /// drops the future; the host retains custody of any operation it started.
    pub async fn start_raw<F, Fut>(
        namespaces: &[ToolNamespace],
        attribution: Attribution,
        limits: Limits,
        handler: F,
    ) -> Result<Self>
    where
        F: Fn(RawToolCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ToolOutput> + Send + 'static,
    {
        check_namespaces(namespaces)?;
        Self::bind(namespaces, attribution, limits, Arc::new(move |call| Box::pin(handler(call)))).await
    }

    /// Binds `namespaces`, checked by the caller: an application's refused the
    /// engine's own, the engine's given only by it.
    async fn bind(namespaces: &[ToolNamespace], attribution: Attribution, limits: Limits, handler: RawHandler) -> Result<Self> {
        limits.check()?;
        let catalog = catalog::Catalog::new(namespaces, handler, catalog::CATALOG_BYTES, "An MCP catalog exceeds 1 MiB.")?;
        Self::listen(namespaces, Arc::new(Session::new(catalog, limits, attribution))).await
    }

    /// Serves `session`'s catalog of `namespaces` on a loopback listener of its own.
    async fn listen(namespaces: &[ToolNamespace], session: Arc<Session>) -> Result<Self> {
        let listener = http::listen((std::net::Ipv4Addr::LOCALHOST, 0).into()).await?;
        let addr = listener.local_addr().map_err(invalid)?;
        let endpoint = Endpoint {
            servers: namespaces
                .iter()
                .map(|ns| Server {
                    name: ns.name.clone(),
                    url: format!("http://{addr}/mcp/{}", ns.name),
                    tool_names: ns.tools.iter().map(|t| t.name.clone()).collect(),
                })
                .collect(),
            authorization: format!("Bearer {}", uuid::Uuid::new_v4().simple()),
            registration: session.registration.subscribe(),
        };
        let (shutdown, closing) = watch::channel(false);
        let (done, finished) = watch::channel(false);
        tokio::spawn(http::serve(listener, addr, endpoint.authorization.clone(), session.clone(), closing, done));
        Ok(Self {
            endpoint,
            session,
            shutdown,
            finished,
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn attribution(&self) -> Attribution {
        self.session.attribution()
    }

    /// Arms the endpoint for `thread`'s running `turn` in `project`: its calls
    /// are admitted until the lease is dropped. A session-bound endpoint
    /// serves one thread and one lease at a time; a shared-process endpoint
    /// one lease per thread.
    pub fn begin(&self, thread: ThreadId, turn: TurnId, project: ProjectId) -> Result<TurnLease> {
        let generation = self.session.begin(thread.clone(), turn, project)?;
        Ok(TurnLease {
            session: self.session.clone(),
            thread,
            generation,
        })
    }

    /// Whether the very turn that made a call still holds its lease.
    pub fn active(&self, thread: &ThreadId, turn: &TurnId, project: &ProjectId) -> bool {
        self.session.active(thread, turn, project)
    }

    /// Withdraws every lease, including handlers awaiting a result.
    pub fn deactivate(&self) {
        self.session.deactivate();
    }

    /// Stops admission and waits until the listener and all connections,
    /// including requests awaiting the host, have been dropped.
    pub async fn close(&self) {
        self.session.shutdown();
        self.shutdown.send_replace(true);
        let _ = self.finished.clone().wait_for(|done| *done).await;
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.session.shutdown();
        self.shutdown.send_replace(true);
    }
}

/// One thread's authority for one turn. Dropping it withdraws it; a prior
/// lease cannot affect a newer one.
pub struct TurnLease {
    session: Arc<Session>,
    thread: ThreadId,
    generation: u64,
}

impl Drop for TurnLease {
    fn drop(&mut self) {
        self.session.withdraw(&self.thread, self.generation);
    }
}

fn invalid(message: impl ToString) -> EngineError {
    EngineError::Invalid {
        message: message.to_string(),
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod lease_tests;
#[cfg(test)]
mod bounds_tests;
#[cfg(test)]
mod graph_tests;
#[cfg(test)]
mod capture_tests;
