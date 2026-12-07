//! The application's own MCP servers, which a standard session's supplier
//! reaches directly.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use super::{AppTools, EngineError, Harness, HarnessesConfig, ProjectId, RESERVED_NAMESPACE, Result, ThreadId, ToolPolicy, identifier, mcp_own};

/// An application's own stateless Streamable HTTP MCP server, which each
/// standard session's supplier connects to directly at `url`, as the
/// namespace `namespace`. It counts among the session's `0..N` namespaces
/// beside [`AppTools`]' and the engine's own.
///
/// The engine runs no proxy, listener or forwarder for it, and its calls are
/// not admitted under the engine's turn leases: the application enforces turn
/// admission, attribution and revocation itself, with the header its
/// [`ExternalAuth`] issues for each session. A server with no `auth` takes no
/// header, and so has no such enforcement but the application's own.
///
/// With `auth`, the engine asks for a header once for each session the server
/// is wired to, and gives it to that session's supplier alone, in the same
/// way it gives the engine's own endpoint its bearer: Codex in a `thread/start`,
/// `thread/resume` or `thread/fork` request's `config.mcp_servers`, Claude Code
/// in its `initialize` on standard input. The engine writes it to no file, log
/// or engine state. A harness that does not declare
/// [`crate::HarnessCapabilities::external_mcp_auth`] keeps a server's header
/// beyond the session (Antigravity 1.5.22, in its live-session database): a
/// session of it with an authenticated server is refused
/// ([`EngineError::ExternalAuthUnsupported`]) before the header is asked for or
/// its supplier started. Such a harness is given servers without `auth`.
///
/// Codex 0.174.0 keeps a loaded thread's MCP connections, and their headers,
/// until the thread is unloaded: a `thread/resume` of a thread its app-server
/// still has loaded takes neither a fresh header nor another server. The
/// engine resumes only a thread its Codex has not loaded, so each resume
/// connects afresh with the header asked for it; while the thread stays
/// loaded, its calls carry the header of the start, resume or fork that loaded
/// it.
#[derive(Clone)]
pub struct ExternalServer {
    /// At most 64 letters, digits, `_` and `-`; neither MCP's own nor the
    /// engine's, and no other server's or [`AppTools`] namespace.
    pub namespace: String,
    /// `http` or `https`, with no user or fragment; `http` with `auth` only to
    /// a loopback host.
    pub url: String,
    /// What issues each session's header; `None` for a server that takes none.
    pub auth: Option<Arc<dyn ExternalAuth>>,
}

impl std::fmt::Debug for ExternalServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalServer").field("namespace", &self.namespace).field("url", &self.url).field("authenticated", &self.auth.is_some()).finish()
    }
}

/// The session a header is asked for. `thread` is the thread the session
/// serves; Codex names a thread it starts or forks only in its answer to the
/// request that carries the header, so for those `thread` is `None` (and a
/// fork's `forked_from` is the thread forked). Codex names the calling thread
/// in each call's `_meta.threadId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalSession {
    pub namespace: String,
    pub harness: Harness,
    pub project: ProjectId,
    pub thread: Option<ThreadId>,
    pub forked_from: Option<ThreadId>,
}

/// One HTTP header for one session. Never serialized; `Debug` shows its name only.
#[derive(Clone, PartialEq, Eq)]
pub struct ExternalHeader {
    name: String,
    value: String,
}

impl ExternalHeader {
    /// Refuses (`Invalid`) a name that is not an HTTP token, or a value that is
    /// empty, longer than 8192 bytes, or holds anything but printable ASCII,
    /// spaces and tabs.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Result<ExternalHeader> {
        let (name, value) = (name.into(), value.into());
        let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        if name.is_empty() || !name.bytes().all(token) {
            return invalid(format!("{name:?} is not a header name"));
        }
        if value.is_empty() || value.len() > 8192 || !value.bytes().all(|b| b == b'\t' || (b' '..=b'~').contains(&b)) {
            return invalid(format!("the {name} header's value must be 1 to 8192 printable characters"));
        }
        Ok(ExternalHeader { name, value })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

impl std::fmt::Debug for ExternalHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalHeader").field("name", &self.name).finish_non_exhaustive()
    }
}

pub type AuthFuture = Pin<Box<dyn Future<Output = Result<ExternalHeader>> + Send>>;

/// Issues an authenticated [`ExternalServer`]'s header for a session; any
/// `Fn(ExternalSession)` returning a future of `Result<ExternalHeader>` is
/// one. An error refuses the session: nothing reaches its supplier.
pub trait ExternalAuth: Send + Sync {
    fn header(&self, session: ExternalSession) -> AuthFuture;
}

impl<F, Fut> ExternalAuth for F
where
    F: Fn(ExternalSession) -> Fut + Send + Sync,
    Fut: Future<Output = Result<ExternalHeader>> + Send + 'static,
{
    fn header(&self, session: ExternalSession) -> AuthFuture {
        Box::pin(self(session))
    }
}

/// Refuses (`Invalid`) external servers no session can be given: a namespace
/// [`ExternalServer::namespace`] rules out, a URL [`ExternalServer::url`]
/// rules out, or any server at all beside a harness launched with
/// [`ToolPolicy::ApplicationCatalog`], which takes the [`AppTools`] catalog only.
pub fn check_external(servers: &[ExternalServer], tools: Option<&AppTools>, harnesses: &HarnessesConfig) -> Result<()> {
    let mut seen: HashSet<&str> = tools.into_iter().flat_map(|t| t.namespaces.iter().map(|ns| ns.name.as_str())).collect();
    for server in servers {
        let name = server.namespace.as_str();
        if name.eq_ignore_ascii_case(RESERVED_NAMESPACE) || !identifier(name, 64) || mcp_own(name) {
            return invalid(format!("{name:?} must be at most 64 letters, digits, _ or -, and neither mcp nor the engine's own"));
        }
        if !seen.insert(name) {
            return invalid(format!("tool namespace {name:?} is given twice"));
        }
        check_url(server)?;
    }
    match Harness::ALL.into_iter().find(|h| harnesses.get(*h).tools == ToolPolicy::ApplicationCatalog) {
        Some(harness) if !servers.is_empty() => invalid(format!("{} is launched with the application's catalog only, which has no external servers", harness.name())),
        _ => Ok(()),
    }
}

fn check_url(server: &ExternalServer) -> Result<()> {
    let refused = |why: &str| invalid(format!("the {} server's URL {why}", server.namespace));
    let Ok(url) = url::Url::parse(&server.url) else { return refused("is not a URL") };
    let Some(host) = url.host().filter(|_| matches!(url.scheme(), "http" | "https")) else { return refused("must be http or https") };
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return refused("must name no user and no fragment");
    }
    let loopback = match host {
        url::Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    if server.auth.is_some() && url.scheme() == "http" && !loopback {
        return refused("must be https to carry a header off this machine");
    }
    Ok(())
}

fn invalid<T>(message: String) -> Result<T> {
    Err(EngineError::Invalid { message })
}

#[cfg(test)]
#[path = "external_tests.rs"]
mod tests;
