//! What a Codex contained session is given, checked before anything is kept,
//! and the `thread/start` that offers Codex the catalog over the tool plane.

use std::path::PathBuf;

use crate::api::{ThreadId, ToolNamespace};
use crate::contained::wire::Writer;
use crate::contained::{Catalog, ContainedLimits};
use crate::frames::Frames;

/// What [`super::ContainedCodex::new`] takes.
pub struct ContainedConfig {
    /// The host's launch of Codex and its frame transport, which hands the
    /// host each raw frame before the session reads it.
    pub frames: Frames,
    pub work_dir: PathBuf,
    pub catalog: Catalog,
    pub limits: ContainedLimits,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadOptions {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub base_instructions: Option<String>,
    pub policy: ThreadPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadPolicy {
    pub sandbox: SandboxMode,
    pub approval: ApprovalPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxMode {
    ReadOnly,
    WorkspaceWrite,
    DangerFullAccess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalPolicy {
    Untrusted,
    OnRequest,
    Never,
}

impl SandboxMode {
    const fn wire(self) -> &'static str {
        match self {
            SandboxMode::ReadOnly => "read-only",
            SandboxMode::WorkspaceWrite => "workspace-write",
            SandboxMode::DangerFullAccess => "danger-full-access",
        }
    }
}

impl ApprovalPolicy {
    const fn wire(self) -> &'static str {
        match self {
            ApprovalPolicy::Untrusted => "untrusted",
            ApprovalPolicy::OnRequest => "on-request",
            ApprovalPolicy::Never => "never",
        }
    }
}

/// Each as Codex reported it in the `thread/start` reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedThread {
    /// `result.thread.id`, an identity.
    pub thread: ThreadId,
    /// `result.approvalPolicy`.
    pub approval_policy: Reported<String>,
    /// `result.sandbox.type`.
    pub sandbox_type: Reported<String>,
    /// `result.sandbox.networkAccess`.
    pub network_access: Reported<bool>,
    /// `result.thread.ephemeral`.
    pub ephemeral: Reported<bool>,
    /// `result.thread.environments`, counted, not kept.
    pub environments: Reported<u32>,
    /// `result.model`.
    pub model: Reported<String>,
    /// `result.modelProvider`.
    pub model_provider: Reported<String>,
    /// `result.cwd`.
    pub cwd: Reported<String>,
}

/// `Absent`: missing or `null`. `Other`: present but not of this type, a
/// string over 256 bytes once unescaped (1,024 for `cwd`), or a constant with
/// an escape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reported<T> {
    Absent,
    Value(T),
    Other,
}

/// The most tools a contained catalog has, and a tool name's length.
pub(crate) const TOOLS: usize = 64;
const TOOL_NAME: usize = 128;
/// The name Codex gives its own MCP-resource built-ins' items (0.174.0).
pub(crate) const CODEX_SERVER: &str = "codex";

/// The catalog's namespace and tools' names, inline, kept for the session.
pub(crate) struct Names {
    namespace: [u8; 64],
    namespace_len: u8,
    names: [[u8; TOOL_NAME]; TOOLS],
    lens: [u8; TOOLS],
    count: usize,
}

impl Names {
    pub(crate) fn namespace(&self) -> &str {
        std::str::from_utf8(&self.namespace[..self.namespace_len as usize]).unwrap_or_default()
    }

    pub(crate) fn tools(&self) -> impl Iterator<Item = &str> {
        self.names[..self.count].iter().zip(&self.lens).map(|(name, len)| std::str::from_utf8(&name[..*len as usize]).unwrap_or_default())
    }

    pub(crate) fn holds(&self, tool: &str) -> bool {
        self.tools().any(|name| name == tool)
    }
}

/// The catalog's names, once its namespace is one Codex takes as an MCP
/// server's and the tool plane serves, beside Codex's own `codex`.
pub(crate) fn names(namespace: &ToolNamespace) -> Result<Names, &'static str> {
    crate::api::check_namespaces(std::slice::from_ref(namespace)).map_err(|_| "the catalog is not one the tool plane serves")?;
    if namespace.name.eq_ignore_ascii_case(CODEX_SERVER) || namespace.tools.len() > TOOLS {
        return Err("the catalog's namespace is Codex's own, or it has over 64 tools");
    }
    let mut names = Names { namespace: [0; 64], namespace_len: namespace.name.len() as u8, names: [[0; TOOL_NAME]; TOOLS], lens: [0; TOOLS], count: 0 };
    names.namespace[..namespace.name.len()].copy_from_slice(namespace.name.as_bytes());
    for tool in &namespace.tools {
        names.names[names.count][..tool.name.len()].copy_from_slice(tool.name.as_bytes());
        names.lens[names.count] = tool.name.len() as u8;
        names.count += 1;
    }
    Ok(names)
}

/// Whether `work_dir` is absolute UTF-8 of at most 1,024 bytes.
pub(crate) fn work_dir(work_dir: &std::path::Path) -> Result<&str, &'static str> {
    match work_dir.to_str() {
        Some(text) if work_dir.is_absolute() && text.len() <= 1024 => Ok(text),
        _ => Err("work_dir is not an absolute UTF-8 path of at most 1,024 bytes"),
    }
}

/// The tool plane as `thread/start` names it.
pub(crate) struct Plane<'a> {
    pub url: &'a str,
    pub authorization: &'a str,
}

/// The longest endpoint a contained catalog is served at, and its header.
pub(crate) fn longest(names: &Names) -> (String, String) {
    (format!("http://127.0.0.1:65535/mcp/{}", names.namespace()), format!("Bearer {}", "0".repeat(32)))
}

/// Whether `thread/start` fits a frame with the longest endpoint and policy
/// and no model, provider or instructions (`open_thread` adds those).
pub(crate) fn fits(names: &Names, work_dir: &str) -> bool {
    let (url, authorization) = longest(names);
    let policy = ThreadPolicy { sandbox: SandboxMode::DangerFullAccess, approval: ApprovalPolicy::OnRequest };
    let options = ThreadOptions { model: None, provider: None, base_instructions: None, policy };
    let mut w = Writer::measure();
    thread_start(&mut w, 2, names, work_dir, &Plane { url: &url, authorization: &authorization }, &options);
    w.fits()
}

/// `thread/start`: the given model, provider and instructions, the work
/// folder, ephemeral, the policy, no environments, and in `config` the tool
/// plane as the one MCP server, each catalog tool approved; no `dynamicTools`.
pub(crate) fn thread_start(w: &mut Writer, id: i64, names: &Names, work_dir: &str, plane: &Plane, options: &ThreadOptions) {
    w.raw("{\"id\":").integer(id).raw(",\"method\":\"thread/start\",\"params\":{");
    for (key, value) in [("model", &options.model), ("modelProvider", &options.provider), ("baseInstructions", &options.base_instructions)] {
        if let Some(value) = value {
            w.raw("\"").raw(key).raw("\":").string(value).raw(",");
        }
    }
    w.raw("\"cwd\":").string(work_dir).raw(",\"ephemeral\":true,\"sandbox\":\"").raw(options.policy.sandbox.wire());
    w.raw("\",\"approvalPolicy\":\"").raw(options.policy.approval.wire()).raw("\",\"environments\":[]");
    w.raw(",\"config\":{\"mcp_servers\":{").string(names.namespace()).raw(":{\"url\":").string(plane.url);
    w.raw(",\"http_headers\":{\"Authorization\":").string(plane.authorization).raw("},\"tools\":{");
    for (at, tool) in names.tools().enumerate() {
        if at > 0 {
            w.raw(",");
        }
        w.string(tool).raw(":{\"approval_mode\":\"approve\"}");
    }
    w.raw("}}}}}}");
}
