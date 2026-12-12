//! Claude Code stream-JSON over the host's transport. Control replies can
//! echo the registration header and never enter the event ring.

use serde_json::value::RawValue;
use uuid::Uuid;

use super::access::Launch;
use crate::api::{ToolApproval, TurnId};
use crate::contained::native::{Incoming, Progress, Protocol, Session, invalid};
use crate::contained::wire::{self, Writer, constant, elements, identity, pick};
use crate::contained::{
    BoundaryCause, Catalog, ContainedConfig, ContainedError, ContainedLimits, Fault, Finished, ItemActivity, Method, NativeEvents, PolicyViolation,
    TerminationCause, severity,
};
use crate::mcp::{Endpoint, Server};

/// One fresh session. Dropping the handle closes it.
pub struct ContainedClaude(Session);

impl ContainedClaude {
    /// Arguments for the host's launch with `ENABLE_TOOL_SEARCH=false`.
    /// Registration goes privately over stdin after launch.
    pub fn arguments(id: Uuid, catalog: &Catalog) -> Result<Vec<String>, ContainedError> {
        let ns = &catalog.namespace;
        if ns.tools.len() > 64 || crate::api::check_namespaces(std::slice::from_ref(ns)).is_err() {
            return Err(invalid("invalid contained catalog"));
        }
        let approved = ns
            .tools
            .iter()
            .filter(|t| t.approval == ToolApproval::PreApproved)
            .map(|t| format!("mcp__{}__{}", ns.name, t.name))
            .collect::<Vec<_>>()
            .join(",");
        let id = id.to_string();
        let args = super::wire::arguments(&id, super::Begin::New, true, &approved, Launch::Restricted)
            .expect("a restricted launch always has the application catalog");
        Ok(args.into_iter().filter(|a| *a != "--include-partial-messages").chain(["--no-session-persistence"]).map(str::to_owned).collect())
    }

    /// `id` is the fresh session ID passed at launch.
    pub fn new(config: ContainedConfig, id: Uuid) -> Result<(Self, NativeEvents), ContainedError> {
        let protocol = Claude { id: id.to_string(), next: 0, pending: None, started: false, ended: None };
        let (session, events) = Session::new(config, protocol)?;
        Ok((Self(session), events))
    }

    pub const fn max_bytes(limits: &ContainedLimits) -> u64 {
        limits.max_bytes()
    }

    /// Registers the bridge and waits for the exact dynamic catalog.
    pub async fn connect(&self) -> Result<(), ContainedError> {
        self.0.connect().await
    }

    /// Queues one prompt. Its turn lease begins on command_lifecycle started.
    pub async fn send_text(&self, text: &str) -> Result<TurnId, ContainedError> {
        self.0.send_text(text).await
    }

    /// Withdraws the lease as the interrupt is queued.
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

#[derive(Clone, Copy)]
enum Request {
    Initialize,
    Status,
    Interrupt,
}

struct Claude {
    id: String,
    next: i64,
    pending: Option<Request>,
    started: bool,
    ended: Option<Uuid>,
}

const SERVER: TerminationCause = TerminationCause::StrictPolicy(PolicyViolation::McpServerStatus);
const UNMAPPED: TerminationCause = TerminationCause::StrictPolicy(PolicyViolation::Unmapped);
const UNKNOWN: TerminationCause = TerminationCause::Boundary(BoundaryCause::UnrecognizedToolActivity);
const FOREIGN: TerminationCause = TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool);

impl Claude {
    fn control(&mut self, w: &mut Writer, request: Request) {
        self.next += 1;
        self.pending = Some(request);
        w.raw(r#"{"type":"control_request","request_id":""#).integer(self.next).raw(r#"","request":{"subtype":"#);
    }

    fn response(&mut self, response: &RawValue, server: &Server) -> Result<Incoming<'static>, TerminationCause> {
        let [id, kind, body] = pick(response.get(), ["request_id", "subtype", "response"]).ok_or(Fault::InvalidFrame)?;
        let id = id.and_then(wire::constant).and_then(|s| s.parse::<i64>().ok());
        let request = self.pending.take().filter(|_| id == Some(self.next)).ok_or(Fault::InvalidFrame)?;
        if kind.and_then(constant) != Some("success") {
            return Err(match request {
                Request::Interrupt => TerminationCause::StrictPolicy(PolicyViolation::Error),
                _ => SERVER,
            });
        }
        if matches!(request, Request::Interrupt) {
            return Ok(Incoming::Ignore);
        }
        let [applied, servers] = pick(body.ok_or(SERVER)?.get(), ["mcp_servers_applied", "mcpServers"]).ok_or(SERVER)?;
        let progress = match request {
            Request::Initialize if applied.and_then(wire::boolean) == Some(true) => Progress::Next,
            Request::Status => registration(servers.ok_or(SERVER)?, server, true)?,
            _ => return Err(SERVER),
        };
        Ok(Incoming::Setup(progress))
    }
}

impl Protocol for Claude {
    fn setup(&mut self, w: &mut Writer, endpoint: &Endpoint, _: &str) {
        if self.next == 0 {
            let server = &endpoint.servers()[0];
            self.control(w, Request::Initialize);
            w.string("initialize").raw(r#","mcpServers":{"#).string(server.name());
            w.raw(r#":{"type":"http","alwaysLoad":true,"url":"#).string(server.url());
            w.raw(r#","headers":{"Authorization":"#).string(endpoint.authorization()).raw("}}}}}");
        } else {
            self.control(w, Request::Status);
            w.string("mcp_status").raw(r#","liveReply":true}}"#);
        }
    }

    fn thread(&self) -> &str {
        &self.id
    }

    fn prompt(&mut self, w: &mut Writer, turn: &str, text: &str) {
        w.raw(r#"{"type":"user","uuid":"#).string(turn).raw(r#","session_id":"#).string(&self.id);
        w.raw(r#","message":{"role":"user","content":"#).string(text).raw(r#"},"parent_tool_use_id":null}"#);
    }

    fn interrupt(&mut self, w: &mut Writer) {
        self.control(w, Request::Interrupt);
        w.string("interrupt").raw("}}");
    }

    fn receive<'a>(&mut self, text: &'a str, server: &Server, turn: Option<&str>) -> Result<Incoming<'a>, TerminationCause> {
        let [kind, subtype, session, parent, reply, command, state, message, servers, prompt, error] = pick(
            text,
            [
                "type",
                "subtype",
                "session_id",
                "parent_tool_use_id",
                "response",
                "command_uuid",
                "state",
                "message",
                "mcp_servers",
                "user_message_uuid",
                "is_error",
            ],
        )
        .ok_or(Fault::InvalidFrame)?;
        let kind = kind.and_then(constant).ok_or(Fault::InvalidFrame)?;
        if kind == "control_request" {
            return Err(TerminationCause::Boundary(BoundaryCause::SupplierRequest));
        }
        if kind == "control_response" {
            return self.response(reply.ok_or(Fault::InvalidFrame)?, server);
        }
        if parent.is_some_and(|p| !wire::is_null(p)) {
            return Err(FOREIGN);
        }
        let subtype = subtype.and_then(constant);
        let note = match (kind, subtype) {
            ("assistant" | "user", _) => {
                let activity = message_activity(message.ok_or(UNKNOWN)?, server, kind)?;
                crate::contained::check_activity(Some(activity))?;
                Incoming::Note(Method::ItemCompleted, Some(activity), None)
            }
            ("system", Some("init")) => {
                if registration(servers.ok_or(SERVER)?, server, false)? != Progress::Ready {
                    return Err(SERVER);
                }
                Incoming::Note(Method::McpServerStatus, None, Some("connected"))
            }
            ("system", Some(s)) if s.starts_with("task_") => return Err(FOREIGN),
            ("command_lifecycle", _) => {
                let mut buf = [0; wire::IDENTITY];
                let command = command.and_then(|v| identity(v, &mut buf)).ok_or(Fault::InvalidFrame)?;
                match state.and_then(constant) {
                    Some("completed") if self.ended.is_some() && self.ended == Uuid::parse_str(command).ok() => Incoming::Ignore,
                    _ if Some(command) != turn => return Err(Fault::WrongTurn.into()),
                    Some("queued") if !self.started => Incoming::Ignore,
                    Some("started") if !self.started => {
                        self.started = true;
                        Incoming::Note(Method::TurnStarted, None, Some("started"))
                    }
                    _ => return Err(Fault::WrongTurn.into()),
                }
            }
            ("result", Some("success")) if error.and_then(wire::boolean) == Some(false) => {
                if !self.started || prompt.and_then(constant) != turn {
                    return Err(Fault::WrongTurn.into());
                }
                self.started = false;
                self.ended = turn.and_then(|id| Uuid::parse_str(id).ok());
                Incoming::Note(Method::TurnCompleted, None, subtype)
            }
            ("result", _) => return Err(TerminationCause::StrictPolicy(PolicyViolation::Error)),
            _ => return Err(UNMAPPED),
        };
        if session.and_then(constant) != Some(self.id.as_str()) {
            return Err(TerminationCause::StrictPolicy(PolicyViolation::Unheld));
        }
        if matches!(note, Incoming::Note(Method::ItemCompleted | Method::McpServerStatus, ..)) && !self.started {
            return Err(Fault::WrongTurn.into());
        }
        Ok(note)
    }
}

// One server, dynamically registered by this session. A bit per tool
// checks both membership and multiplicity without sorting or allocating.
fn registration(servers: &RawValue, server: &Server, check_tools: bool) -> Result<Progress, TerminationCause> {
    let mut result = Err(SERVER);
    let count = elements(servers.get(), &mut |entry| {
        let Some([name, source, status, tools]) = pick(entry.get(), ["name", "source", "status", "tools"]) else { return };
        if name.and_then(constant) != Some(server.name()) || source.and_then(constant) != Some("dynamic") {
            return;
        }
        result = match status.and_then(constant) {
            Some("pending") => Ok(Progress::Retry),
            Some("connected") if !check_tools || tools.is_some_and(|t| catalog_matches(t, server)) => Ok(Progress::Ready),
            _ => Err(SERVER),
        };
    });
    match count {
        Some(0) if check_tools => Ok(Progress::Retry),
        Some(1) => result,
        _ => Err(SERVER),
    }
}

fn catalog_matches(tools: &RawValue, server: &Server) -> bool {
    let mut seen = 0u64;
    let count = elements(tools.get(), &mut |tool| {
        let Some([Some(name)]) = pick(tool.get(), ["name"]) else { return };
        let mut buf = [0; wire::IDENTITY];
        let Some(name) = identity(name, &mut buf) else { return };
        if let Some(i) = server.tool_names().iter().position(|t| t == name) {
            seen |= 1 << i;
        }
    });
    count == Some(server.tool_names().len()) && seen.count_ones() as usize == server.tool_names().len()
}

fn message_activity(message: &RawValue, server: &Server, role: &str) -> Result<ItemActivity, TerminationCause> {
    use ItemActivity::*;
    let [sent, content] = pick(message.get(), ["role", "content"]).ok_or(UNKNOWN)?;
    let content = content.ok_or(UNKNOWN)?.get();
    if sent.and_then(constant) != Some(role) {
        return Err(UNKNOWN);
    }
    if role == "user" && content.starts_with('"') {
        return Ok(Conversation);
    }
    let mut highest = Conversation;
    let count = elements(content, &mut |block| {
        let [kind, name, id, input, result] = pick(block.get(), ["type", "name", "id", "input", "tool_use_id"]).unwrap_or_default();
        let valid_id = |value: Option<&RawValue>| value.is_some_and(|v| identity(v, &mut [0; wire::IDENTITY]).is_some());
        let activity = match (role, kind.and_then(constant)) {
            (_, Some("text")) | ("assistant", Some("thinking" | "redacted_thinking")) => Conversation,
            ("assistant", Some("tool_use")) => {
                let mut buf = [0; wire::IDENTITY];
                let name = name.and_then(|n| identity(n, &mut buf));
                let tool = name.and_then(|n| n.strip_prefix("mcp__")).and_then(|s| s.strip_prefix(server.name())).and_then(|s| s.strip_prefix("__"));
                if tool.is_some_and(|t| server.tool_names().iter().any(|name| name == t)) {
                    if valid_id(id) && input.is_some_and(wire::is_object) { CatalogToolCall } else { UnrecognizedToolCall }
                } else if name.is_some() {
                    ForeignToolCall
                } else {
                    UnrecognizedToolCall
                }
            }
            ("user", Some("tool_result")) if valid_id(result) => CatalogToolCall,
            (_, Some("server_tool_use" | "mcp_tool_use")) => ForeignToolCall,
            _ => UnrecognizedToolCall,
        };
        if severity(activity) > severity(highest) {
            highest = activity;
        }
    });
    if count.unwrap_or(0) == 0 {
        return Err(UNKNOWN);
    }
    Ok(highest)
}
