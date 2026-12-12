//! A fresh restricted named agent over ACP. The host supplies its project,
//! profile and transport. ACP has no turn-start notification.

use serde_json::value::RawValue;

use crate::api::{TurnId, check_namespaces};
use crate::contained::native::{Incoming, LeaseStart, Progress, Protocol, Session, invalid};
use crate::contained::wire::{self, Frame, Writer, constant, identity, integer, pick};
use crate::contained::{
    BoundaryCause, BuiltInToolKind, Catalog, ContainedConfig, ContainedError, ContainedLimits, Fault, Finished, ItemActivity, Method, NativeEvents,
    PolicyViolation, TerminationCause,
};
use crate::mcp::{Endpoint, Server};

pub struct ContainedAntigravity(Session);

impl ContainedAntigravity {
    /// Launch in the project containing [Self::agent_definition].
    pub const ARGUMENTS: [&'static str; 3] = ["acp", "--agent", "contained"];

    /// Contents of the host's `.agents/agents/contained.md`. The registration
    /// itself goes over stdin in session/new.
    pub fn agent_definition(catalog: &Catalog) -> Result<String, ContainedError> {
        let ns = &catalog.namespace;
        if ns.tools.len() > 64 || check_namespaces(std::slice::from_ref(ns)).is_err() {
            return Err(invalid("invalid contained catalog"));
        }
        Ok(format!(
            "---\nname: contained\ndescription: Contained session.\nmainAgent: true\nsubagent: false\ntools: []\nmcpServers:\n  - name: \"{}\"\n---\nUse the supplied tools.\n",
            ns.name
        ))
    }

    pub fn new(config: ContainedConfig) -> Result<(Self, NativeEvents), ContainedError> {
        let protocol = Acp { session: String::with_capacity(wire::IDENTITY), id: 0, pending: false };
        let (session, events) = Session::new(config, protocol)?;
        Ok((Self(session), events))
    }

    pub const fn max_bytes(limits: &ContainedLimits) -> u64 {
        limits.max_bytes()
    }

    /// Creates one session and waits for discovery of its catalog.
    pub async fn connect(&self) -> Result<(), ContainedError> {
        self.0.connect().await
    }

    /// Queues a prompt. Its lease begins when the transport accepts that write.
    pub async fn send_text(&self, text: &str) -> Result<TurnId, ContainedError> {
        self.0.send_text(text).await
    }

    pub async fn interrupt(&self) -> Result<(), ContainedError> {
        self.0.interrupt().await
    }

    pub fn close(&self) {
        self.0.close(TerminationCause::HostClosed);
    }

    pub fn close_with_cause(&self, code: u32) {
        self.0.close(TerminationCause::External(code));
    }

    pub fn terminal_cause(&self) -> Option<TerminationCause> {
        self.0.terminal_cause()
    }

    pub fn finished(&self) -> Finished {
        self.0.finished()
    }
}

struct Acp {
    session: String,
    id: i64,
    pending: bool,
}

const UNMAPPED: TerminationCause = TerminationCause::StrictPolicy(PolicyViolation::Unmapped);
const UNHELD: TerminationCause = TerminationCause::StrictPolicy(PolicyViolation::Unheld);
const UNKNOWN: TerminationCause = TerminationCause::Boundary(BoundaryCause::UnrecognizedToolActivity);

impl Protocol for Acp {
    fn lease_start(&self) -> LeaseStart {
        LeaseStart::PromptWritten
    }

    fn setup(&mut self, w: &mut Writer, endpoint: &Endpoint, cwd: &str) {
        self.id += 1;
        self.pending = true;
        if self.id == 1 {
            w.raw(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{"elicitation":{"form":{}}},"clientInfo":{"name":"chirality-engine","version":"#)
                .string(env!("CARGO_PKG_VERSION")).raw("}}}");
        } else {
            let server = &endpoint.servers()[0];
            w.raw(r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"#).string(cwd);
            w.raw(r#","mcpServers":[{"type":"http","name":"#).string(server.name()).raw(r#","url":"#).string(server.url());
            w.raw(r#","headers":[{"name":"Authorization","value":"#).string(endpoint.authorization()).raw("}]}]}}");
        }
    }

    fn thread(&self) -> &str {
        &self.session
    }

    fn prompt(&mut self, w: &mut Writer, _: &str, text: &str) {
        w.raw(r#"{"jsonrpc":"2.0","id":"#).integer(self.id + 1).raw(r#","method":"session/prompt","params":{"sessionId":"#).string(&self.session);
        w.raw(r#","prompt":[{"type":"text","text":"#).string(text).raw("}]}}");
        if w.text().is_some() {
            self.id += 1;
            self.pending = true;
        }
    }

    fn interrupt(&mut self, w: &mut Writer) {
        w.raw(r#"{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"#).string(&self.session).raw("}}");
    }

    fn receive<'a>(&mut self, text: &'a str, server: &Server, turn: Option<&str>) -> Result<Incoming<'a>, TerminationCause> {
        let [version] = pick(text, ["jsonrpc"]).ok_or(Fault::InvalidFrame)?;
        if version.and_then(constant) != Some("2.0") {
            return Err(Fault::InvalidFrame.into());
        }
        match wire::frame(text).ok_or(Fault::InvalidFrame)? {
            Frame::Request => Err(TerminationCause::Boundary(BoundaryCause::SupplierRequest)),
            Frame::Notification { method, params } => {
                if constant(method) != Some("session/update") {
                    return Err(UNMAPPED);
                }
                let [session, update] = pick(params.ok_or(Fault::InvalidFrame)?.get(), ["sessionId", "update"]).ok_or(Fault::InvalidFrame)?;
                let mut buf = [0; wire::IDENTITY];
                if self.session.is_empty() || session.and_then(|s| identity(s, &mut buf)) != Some(self.thread()) {
                    return Err(UNHELD);
                }
                classify(update.ok_or(Fault::InvalidFrame)?, server, turn.is_some())
            }
            Frame::Response { id, reply } => {
                if !self.pending || id != self.id {
                    return Err(Fault::WrongTurn.into());
                }
                self.pending = false;
                let result = reply.map_err(|_| TerminationCause::StrictPolicy(PolicyViolation::Error))?;
                let [protocol, session, reason] = pick(result.get(), ["protocolVersion", "sessionId", "stopReason"]).ok_or(Fault::InvalidFrame)?;
                match id {
                    1 if protocol.and_then(integer) == Some(1) => Ok(Incoming::Setup(Progress::Next)),
                    1 => Err(Fault::InvalidFrame.into()),
                    2 => {
                        let mut buf = [0; wire::IDENTITY];
                        self.session.push_str(session.and_then(|s| identity(s, &mut buf)).ok_or(Fault::InvalidFrame)?);
                        Ok(Incoming::Setup(Progress::Discover))
                    }
                    _ => {
                        if turn.is_none() {
                            return Err(Fault::WrongTurn.into());
                        }
                        if session.is_some_and(|s| identity(s, &mut [0; wire::IDENTITY]) != Some(self.thread())) {
                            return Err(UNHELD);
                        }
                        match reason.and_then(constant) {
                            Some(stop @ ("end_turn" | "cancelled" | "max_tokens" | "max_turn_requests" | "refusal")) => {
                                Ok(Incoming::Note(Method::TurnCompleted, None, Some(stop)))
                            }
                            _ => Err(Fault::InvalidFrame.into()),
                        }
                    }
                }
            }
        }
    }
}

fn classify<'a>(update: &'a RawValue, server: &Server, active: bool) -> Result<Incoming<'a>, TerminationCause> {
    let [kind, name, input, args, id, status] =
        pick(update.get(), ["sessionUpdate", "name", "rawInput", "args", "toolCallId", "status"]).ok_or(Fault::InvalidFrame)?;
    match kind.and_then(constant) {
        Some("available_commands_update" | "session_info_update") => Ok(Incoming::Ignore),
        Some("usage_update") if !active => Ok(Incoming::Ignore),
        Some("usage_update") => Ok(Incoming::Note(Method::TokenUsage, None, None)),
        Some("agent_message_chunk") => Ok(Incoming::Note(Method::AgentMessageDelta, None, None)),
        Some("agent_thought_chunk") => Ok(Incoming::Note(Method::ReasoningDelta, None, None)),
        Some("tool_call" | "tool_call_update") => {
            let activity = match name.and_then(constant).ok_or(UNKNOWN)? {
                "call_mcp_tool" => {
                    let target = catalog_tool(input.ok_or(UNKNOWN)?, server)?;
                    if let Some(args) = args
                        && catalog_tool(args, server)? != target
                    {
                        return Err(UNKNOWN);
                    }
                    ItemActivity::CatalogToolCall
                }
                "list_resources" | "read_resource" => ItemActivity::BuiltInTool(BuiltInToolKind::McpResource),
                "manage_task" => ItemActivity::BuiltInTool(BuiltInToolKind::OtherToolCall),
                _ => ItemActivity::ForeignToolCall,
            };
            crate::contained::check_activity(Some(activity))?;
            if !id.is_some_and(|id| identity(id, &mut [0; wire::IDENTITY]).is_some()) {
                return Err(UNKNOWN);
            }
            let status = status.and_then(constant).ok_or(UNKNOWN)?;
            let method = match status {
                "in_progress" | "pending" => Method::ItemStarted,
                "completed" | "failed" => Method::ItemCompleted,
                _ => return Err(UNKNOWN),
            };
            Ok(Incoming::Note(method, Some(activity), Some(status)))
        }
        _ => Err(UNMAPPED),
    }
}

fn catalog_tool<'a>(input: &'a RawValue, server: &Server) -> Result<(usize, &'a str), TerminationCause> {
    let [namespace, tool, arguments] = pick(input.get(), ["ServerName", "ToolName", "Arguments"]).ok_or(UNKNOWN)?;
    let mut buf = [0; wire::IDENTITY];
    let foreign = TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool);
    if namespace.and_then(|s| identity(s, &mut buf)).ok_or(UNKNOWN)? != server.name() {
        return Err(foreign);
    }
    let tool = tool.and_then(|s| identity(s, &mut buf)).ok_or(UNKNOWN)?;
    let index = server.tool_names().iter().position(|name| name == tool).ok_or(foreign)?;
    let arguments = arguments.filter(|a| wire::is_object(a)).ok_or(UNKNOWN)?;
    Ok((index, arguments.get()))
}
