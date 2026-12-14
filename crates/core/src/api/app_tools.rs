//! Tools supplied by the application and answered by its handler in the calling turn.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use super::{EngineError, ItemId, ProjectId, Result, ThreadId, TurnId};

/// Tools the application gives the agent, in `0..N` namespaces, all answered
/// by its one [`ToolHandler`].
///
/// Every supplier receives the catalog through a private loopback MCP
/// endpoint, one MCP server per namespace: Codex through its app-server
/// process's endpoint, named in each thread's start, resume and fork; Claude
/// Code and Antigravity through an endpoint for each native session, which
/// reopening a thread makes afresh.
///
/// [`AppTools::check`] refuses a catalog no supplier can take, and the engine's
/// own namespace ([`RESERVED_NAMESPACE`]), before any supplier is started with
/// it.
///
/// Subagents: a subagent has its parent's tools, these and the engine's, and
/// its calls to these come to the handler as any other, naming the subagent's
/// own thread and turn where its supplier tells it, else its parent's. The
/// engine refuses its own tools to a subagent.
#[derive(Clone)]
pub struct AppTools {
    /// Each name the agent sees tools under, with what they are for and the
    /// tools themselves. Always named, so no tool clashes with a supplier's own.
    pub namespaces: Vec<ToolNamespace>,
    pub handler: Arc<dyn ToolHandler>,
}

impl std::fmt::Debug for AppTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppTools").field("namespaces", &self.namespaces).finish_non_exhaustive()
    }
}

/// The engine's own namespace, which no application may declare.
pub const RESERVED_NAMESPACE: &str = "chirality";

impl AppTools {
    /// Refuses (`Invalid`) a catalog that declares [`RESERVED_NAMESPACE`], a
    /// namespace twice, a namespace [`ToolNamespace::check`] refuses, or two
    /// tools a supplier would call by the same name.
    pub fn check(&self) -> Result<()> {
        check_namespaces(&self.namespaces)
    }

    /// The tool `tool` of namespace `namespace`, when the catalog has it.
    pub fn offers(&self, namespace: &str, tool: &str) -> bool {
        self.namespaces.iter().any(|ns| ns.name == namespace && ns.tools.iter().any(|t| t.name == tool))
    }
}

/// What a standard session's tool endpoint serves: the engine's own
/// namespace where the engine gives it, then the application's, each call
/// answered by its own. Only the engine adds its namespace
/// ([`crate::assignment::Binding::served`]).
#[derive(Clone, Debug)]
pub struct Served {
    pub(crate) tools: AppTools,
    pub(crate) application: Option<AppTools>,
}

impl Served {
    /// The application's tools alone.
    pub fn application(tools: AppTools) -> Served {
        Served { tools: tools.clone(), application: Some(tools) }
    }

    /// Every namespace served, and the handler that answers each.
    pub fn tools(&self) -> &AppTools {
        &self.tools
    }

    /// The application's own namespaces and handler, without the engine's.
    pub fn application_tools(&self) -> Option<&AppTools> {
        self.application.as_ref()
    }

    /// The same, each call shown to `seen` as it is admitted, before it is answered.
    #[cfg(any(test, feature = "testkit"))]
    pub fn observed(&self, seen: Arc<dyn Fn(&ToolCall) + Send + Sync>) -> Served {
        let handler = self.tools.handler.clone();
        let answer = move |call: ToolCall| {
            seen(&call);
            handler.call(call)
        };
        Served { tools: AppTools { namespaces: self.tools.namespaces.clone(), handler: Arc::new(answer) }, application: self.application.clone() }
    }
}

/// [`AppTools::check`] on the namespaces alone.
pub fn check_namespaces(namespaces: &[ToolNamespace]) -> Result<()> {
    let mut seen = HashSet::new();
    // Suppliers name a tool by joining its namespace and name: Claude Code's
    // `mcp__{namespace}__{tool}`, Antigravity's `mcp_{namespace}_{tool}`.
    let (mut claude, mut antigravity) = (HashSet::new(), HashSet::new());
    for ns in namespaces {
        if ns.name.eq_ignore_ascii_case(RESERVED_NAMESPACE) {
            return invalid(format!("tool namespace {:?} is the engine's own", ns.name));
        }
        if !seen.insert(ns.name.as_str()) {
            return invalid(format!("tool namespace {:?} is given twice", ns.name));
        }
        ns.check()?;
        for tool in &ns.tools {
            if !claude.insert(format!("{}__{}", ns.name, tool.name)) || !antigravity.insert(format!("{}_{}", ns.name, tool.name)) {
                return invalid(format!("tool {:?} of namespace {:?} has the same supplier name as another namespace's tool", tool.name, ns.name));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolNamespace {
    /// At most 64 letters, digits, `_` and `-`.
    pub name: String,
    /// At most 1024 characters.
    pub description: String,
    /// At least one.
    pub tools: Vec<AppTool>,
}

impl ToolNamespace {
    /// Refuses (`Invalid`) a name or tool name that is not an identifier or
    /// is MCP's own (`mcp`, `mcp__…`), an over-long description, no tools, a
    /// tool given twice, or an argument schema that is not of an object.
    pub fn check(&self) -> Result<()> {
        if !identifier(&self.name, 64) || mcp_own(&self.name) {
            return invalid(format!("tool namespace {:?} must be at most 64 letters, digits, _ or -, and not mcp", self.name));
        }
        if self.description.chars().count() > 1024 {
            return invalid("the tool namespace's description must be at most 1024 characters".into());
        }
        if self.tools.is_empty() {
            return invalid("there must be at least one tool".into());
        }
        let mut seen = HashSet::new();
        for tool in &self.tools {
            if !identifier(&tool.name, 128) || mcp_own(&tool.name) {
                return invalid(format!("tool name {:?} must be at most 128 letters, digits, _ or -, and not mcp", tool.name));
            }
            if !seen.insert(tool.name.as_str()) {
                return invalid(format!("tool {:?} is given twice", tool.name));
            }
            if !object_schema(&tool.input_schema) {
                return invalid(format!("tool {:?} needs a JSON Schema of an object for its arguments", tool.name));
            }
        }
        Ok(())
    }
}

/// At most `max` letters, digits, `_` and `-`, and at least one.
pub(crate) fn identifier(name: &str, max: usize) -> bool {
    !name.is_empty() && name.chars().count() <= max && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// MCP's own names: `mcp` and `mcp__…`.
pub(crate) fn mcp_own(name: &str) -> bool {
    name == "mcp" || name.starts_with("mcp__")
}

/// Arguments are an object, so their schema describes one: a schema object
/// with no `type`, `"object"`, or a union naming `"object"`.
pub fn object_schema(schema: &serde_json::Value) -> bool {
    use serde_json::Value;
    let Some(schema) = schema.as_object() else { return false };
    match schema.get("type") {
        None => true,
        Some(Value::String(kind)) => kind == "object",
        Some(Value::Array(kinds)) => kinds.iter().any(|k| k == "object"),
        Some(_) => false,
    }
}

fn invalid(message: String) -> Result<()> {
    Err(EngineError::Invalid { message })
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppTool {
    /// At most 128 letters, digits, `_` and `-`; unique in its namespace.
    pub name: String,
    /// What the tool does, for the agent.
    pub description: String,
    /// JSON Schema of the arguments.
    pub input_schema: serde_json::Value,
    pub approval: ToolApproval,
}

/// Whether a call to the tool needs the person's approval. The harness asks,
/// under its own approval policy, and the person answers; the engine never
/// answers for them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolApproval {
    /// The harness asks as its policy says.
    #[default]
    Ask,
    /// The harness runs the tool with no prompt, through its own per-tool
    /// setting, where it offers one
    /// ([`crate::HarnessCapabilities::tool_pre_approval`]); elsewhere the
    /// harness asks as for [`ToolApproval::Ask`].
    PreApproved,
}

/// The agent's call to one of the application's tools.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// The thread that made the call: a subagent's own when its supplier names
    /// it (its parent is in the snapshot, [`crate::Subagent`]), else the
    /// thread whose session made it.
    pub thread: ThreadId,
    /// The project of that thread. A call whose thread is in no project of the
    /// engine's never reaches the handler.
    pub project: ProjectId,
    /// The turn whose lease admitted the call. An unidentified subagent
    /// shares its session's thread and active turn.
    pub turn: TurnId,
    /// The Codex call item's ID. For MCP this is an engine-issued invocation
    /// ID. Suppliers can attach optional transcript metadata; the bridge
    /// assigns this ID independently.
    pub item: ItemId,
    pub namespace: Option<String>,
    pub tool: String,
    /// The argument object's JSON text as the supplier sent it, duplicate keys
    /// and all (Codex's dynamic tools give them parsed, so theirs is that JSON
    /// written out again); not checked against the schema.
    pub arguments: String,
}

impl ToolCall {
    /// [`ToolCall::arguments`] parsed, for a handler that has no need of its exact text.
    pub fn arguments_json(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::from_str(&self.arguments)
    }
}

/// The answer to a [`ToolCall`], given to the agent.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolOutput {
    /// False tells the agent the tool failed.
    pub success: bool,
    pub content: Vec<ToolContent>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolContent {
    Text(String),
    /// A `data:` URL; Codex refuses a remote image.
    Image(String),
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> ToolOutput {
        ToolOutput { success: true, content: vec![ToolContent::Text(text.into())] }
    }

    pub fn failure(text: impl Into<String>) -> ToolOutput {
        ToolOutput { success: false, content: vec![ToolContent::Text(text.into())] }
    }
}

pub type ToolFuture = Pin<Box<dyn Future<Output = ToolOutput> + Send>>;

/// Answers the agent's calls to the application's tools; any `Fn(ToolCall)`
/// returning a future of [`ToolOutput`] is one.
///
/// Each call is answered with what its future gives. Codex cancels a call
/// when its turn is interrupted or ends, or Codex stops. A native session's
/// MCP calls are similarly withdrawn on Stop, turn end and session close.
/// The engine drops the handler future on cancellation. A future that panics answers its call as failed.
///
/// A handler may now and then run, at least in part, for a call whose answer
/// never reaches the agent: Codex cancelled it, its thread was archived, or
/// Codex ended, just as the handler started. So a handler must be safe to run
/// without its answer being delivered, as anything across a process boundary
/// must be.
pub trait ToolHandler: Send + Sync {
    fn call(&self, call: ToolCall) -> ToolFuture;
}

impl<F, Fut> ToolHandler for F
where
    F: Fn(ToolCall) -> Fut + Send + Sync,
    Fut: Future<Output = ToolOutput> + Send + 'static,
{
    fn call(&self, call: ToolCall) -> ToolFuture {
        Box::pin(self(call))
    }
}


#[cfg(test)]
#[path = "app_tools_tests.rs"]
mod tests;
