//! An application tool catalog over MCP Streamable HTTP for one local supplier process.
//!
//! A desktop engine starts one bridge per native session. A host that launches
//! the supplier itself may do the same. Give only that process the endpoint
//! and its authorization header. Discovery works while idle; only an active
//! [`TurnLease`] admits a tool call. A restarted supplier gets a fresh bridge.
//! The application validates domain arguments, grants operations, and keeps
//! their actual outcomes even when the calling turn ends before delivery.
mod dispatch;
mod http;
mod protocol;

use std::sync::Arc;
use std::time::Duration;

use serde_json::value::RawValue;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::{AppTool, AppTools, EngineError, ItemId, ProjectId, Result, ThreadId, ToolCall, ToolFuture, ToolNamespace, ToolOutput, TurnId};
use dispatch::{Catalog, Session};

/// How a native client reaches its own process-private MCP server. The
/// per-process bearer is intentionally omitted from formatting and serialization.
#[derive(Clone)]
pub struct Endpoint {
    name: String,
    url: String,
    authorization: String,
    tool_names: Vec<String>,
    registration: watch::Receiver<Registration>,
}

impl Endpoint {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    /// The complete HTTP Authorization header value. Pass privately to the
    /// selected runtime. Never include it in tool descriptions or telemetry.
    pub fn authorization(&self) -> &str {
        &self.authorization
    }
    pub fn tool_names(&self) -> &[String] {
        &self.tool_names
    }
    /// Wait for an authenticated client to request this catalog. This proves a
    /// tools/list exchange on this endpoint, not the tools in the model request.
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Registration {
    Waiting,
    Discovered,
    Closed,
}

/// Bounds for calls within one supplier process. Oversized requests, full
/// queues and expired calls are refused; tool handlers are never retried.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub argument_bytes: usize,
    /// Maximum serialized JSON-RPC tool response, including encoded images.
    pub response_bytes: usize,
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

impl Bridge {
    /// Exposes a desktop engine's existing application handler and schema.
    pub async fn start(tools: Arc<AppTools>, project: ProjectId) -> Result<Self> {
        let handler = tools.handler.clone();
        let dispatch: RawHandler = Arc::new(move |raw| {
            let handler = handler.clone();
            Box::pin(async move {
                let Ok(arguments) = serde_json::from_str(raw.arguments.get()) else {
                    return ToolOutput::failure("Tool arguments cannot be represented as JSON.");
                };
                handler
                    .call(ToolCall {
                        thread: raw.thread,
                        project: Some(raw.project),
                        turn: raw.turn,
                        item: raw.item,
                        namespace: Some(raw.namespace),
                        tool: raw.tool,
                        arguments,
                    })
                    .await
            })
        });
        Self::bind(&tools.namespace, &tools.tools, project, Limits::default(), dispatch).await
    }

    /// Hosts that perform lexical numeric or duplicate-key validation can
    /// inspect the exact arguments before parsing or dispatching. Revocation
    /// drops the future; the host retains custody of any operation it started.
    pub async fn start_raw<F, Fut>(
        namespace: &ToolNamespace,
        tools: &[AppTool],
        project: ProjectId,
        limits: Limits,
        handler: F,
    ) -> Result<Self>
    where
        F: Fn(RawToolCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ToolOutput> + Send + 'static,
    {
        Self::bind(namespace, tools, project, limits, Arc::new(move |call| Box::pin(handler(call)))).await
    }

    async fn bind(namespace: &ToolNamespace, tools: &[AppTool], project: ProjectId, limits: Limits, handler: RawHandler) -> Result<Self> {
        limits.check()?;
        crate::tools::validate_catalog(namespace, tools, None)?;
        let catalog = Catalog::new(namespace, tools, handler)?;
        let session = Arc::new(Session::new(project, catalog, limits));
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.map_err(invalid)?;
        let addr = listener.local_addr().map_err(invalid)?;
        let endpoint = Endpoint {
            name: namespace.name.clone(),
            url: format!("http://{addr}/mcp"),
            authorization: format!("Bearer {}", uuid::Uuid::new_v4().simple()),
            tool_names: tools.iter().map(|t| t.name.clone()).collect(),
            registration: session.registration.subscribe(),
        };
        let (shutdown, closing) = watch::channel(false);
        let (done, finished) = watch::channel(false);
        tokio::spawn(http::serve(
            listener,
            addr,
            endpoint.authorization.clone(),
            session.clone(),
            closing,
            done,
        ));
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

    /// Arms this process's server for a particular engine thread and turn.
    pub fn begin(&self, thread: ThreadId, turn: TurnId) -> Result<TurnLease> {
        self.session.begin(thread, turn)
    }

    /// Withdraws the current grant, including handlers awaiting a result.
    pub fn deactivate(&self) {
        self.session.deactivate(None);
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

/// The current turn's authority. Holding a prior lease cannot affect a newer
/// turn after [`Bridge::deactivate`].
pub struct TurnLease {
    session: Arc<Session>,
    generation: u64,
}
impl Drop for TurnLease {
    fn drop(&mut self) {
        self.session.deactivate(Some(self.generation));
    }
}

fn invalid(message: impl ToString) -> EngineError {
    EngineError::Invalid {
        message: message.to_string(),
    }
}

#[cfg(test)]
mod tests;
