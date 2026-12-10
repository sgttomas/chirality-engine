//! A user-installed Claude Code binary. Its programmatic CLI owns authentication,
//! tool execution and the session store. Each thread resumes its exact native UUID.
mod history;
mod mcp;
mod options;
mod permissions;
mod projection;
reached! {
    mod access;
    mod wire;
}

use serde_json::json;
use std::collections::HashMap;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::task::{AbortHandle, JoinSet};
use uuid::Uuid;

use super::{NativeSession, Selections, TurnOutput, invalid};
use history::Cuts;
use crate::api::*;
use crate::frames::Frames;
use super::start::{Servers, Start};
use crate::external::Wired;
use crate::mcp::Endpoint;
use options::Options;
use projection::{CatalogNames, Projection};
pub use wire::Begin;
use wire::{Connection, Frame, TurnFrame};

struct Session {
    id: String,
    conn: Connection,
    catalog_names: Option<CatalogNames>,
    options: Mutex<Options>,
    history: Mutex<Vec<Turn>>,
    /// Where a fork through each turn is cut.
    cuts: Mutex<Cuts>,
    awaiting_first_init: AtomicBool,
    /// For a fork, set once Claude Code has begun its first turn, and so keeps it.
    kept: Option<Arc<AtomicBool>>,
    interrupted: Arc<AtomicBool>,
}

/// A session forked from another at a message, which Claude Code keeps only
/// once it is sent a message: until then it is this.
pub struct Fork {
    /// The session forked.
    pub from: String,
    /// The message its conversation ends with.
    pub at: String,
    /// The forked session's turns up to and including that message's.
    pub turns: Vec<Turn>,
    pub cuts: Cuts,
    pub kept: Arc<AtomicBool>,
}

/// What a session holds of its conversation as it opens.
struct Held {
    history: Vec<Turn>,
    cuts: Cuts,
    kept: Option<Arc<AtomicBool>>,
}

#[cfg(feature = "testkit")]
pub use wire::launch;

/// The application's pre-approved tools, by the names Claude Code calls them.
pub fn approved(tools: &AppTools) -> Vec<String> {
    let tools = tools.namespaces.iter().flat_map(|ns| ns.tools.iter().map(move |t| (ns, t)));
    tools.filter(|(_, t)| t.approval == ToolApproval::PreApproved).map(|(ns, t)| format!("mcp__{}__{}", ns.name, t.name)).collect()
}

/// The session's external headers are asked for once its id, and so its
/// thread, is known, and before Claude Code starts. `resume` names a session
/// Claude Code keeps, or with `fork`, the fork's own.
pub async fn open(
    start: Start,
    project: &Project,
    resume: Option<&str>,
    fork: Option<&Fork>,
    servers: Servers<'_>,
    approved: &[String],
    policy: ToolPolicy,
) -> Result<Arc<dyn NativeSession>> {
    let (id, held) = prepare(project, resume, fork, start.new_session()).await?;
    let thread = ThreadId(format!("{}:{id}", Harness::ClaudeCode.prefix()));
    crate::external::refuse(servers.external, Harness::ClaudeCode, super::port::capabilities(Harness::ClaudeCode).external_mcp_auth)?;
    let external = crate::external::issue(servers.external, Harness::ClaudeCode, &project.id, Some(&thread), None).await?;
    let initialized = servers.endpoint.is_some() || !external.is_empty();
    let begin = begin(fork, resume);
    let frames = start.frames(|launch| wire::launch(launch, &project.path, &id, begin, initialized, approved, policy))?;
    let fresh = !matches!(begin, Begin::Resume);
    session(frames, id, held, fresh, servers.endpoint, &external, policy).await
}

/// How the session's process begins: as Claude Code's fork while the session is one, else
/// resuming the session Claude Code keeps, else a new one.
fn begin<'a>(fork: Option<&'a Fork>, resume: Option<&str>) -> Begin<'a> {
    match (fork, resume) {
        (Some(fork), _) => Begin::Fork { from: &fork.from, at: &fork.at },
        (None, Some(_)) => Begin::Resume,
        (None, None) => Begin::New,
    }
}

/// The session's id, `chosen` or a new one unless it `resume`s, and what is
/// held of its conversation: the history Claude Code keeps of it, or a fork's.
async fn prepare(project: &Project, resume: Option<&str>, fork: Option<&Fork>, chosen: Option<String>) -> Result<(String, Held)> {
    let id = match resume {
        Some(id) => Uuid::parse_str(id)
            .map_err(|_| invalid("Invalid Claude Code session ID."))?
            .hyphenated()
            .to_string(),
        None => chosen.unwrap_or_else(|| Uuid::new_v4().to_string()),
    };
    if let Some(fork) = fork {
        return Ok((id, Held { history: fork.turns.clone(), cuts: fork.cuts.clone(), kept: Some(fork.kept.clone()) }));
    }
    let (history, cuts) = if resume.is_some() {
        let path = project.path.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || history::read(&path, &id))
            .await
            .map_err(invalid)??
    } else {
        Default::default()
    };
    Ok((id, Held { history, cuts, kept: None }))
}

/// The session `id` over Claude Code's frames, with the `history` it had
/// before; `fresh` when Claude Code has not yet begun it.
pub async fn over(
    frames: Frames,
    id: String,
    history: Vec<Turn>,
    fresh: bool,
    endpoint: Option<&Endpoint>,
    external: &[Wired],
    policy: ToolPolicy,
) -> Result<Arc<dyn NativeSession>> {
    session(frames, id, Held { history, cuts: Cuts::new(), kept: None }, fresh, endpoint, external, policy).await
}

async fn session(
    frames: Frames,
    id: String,
    held: Held,
    fresh: bool,
    endpoint: Option<&Endpoint>,
    external: &[Wired],
    policy: ToolPolicy,
) -> Result<Arc<dyn NativeSession>> {
    let Held { mut history, cuts, kept } = held;
    let conn = Connection::over(frames, &id);
    let reply = match mcp::initialize(&conn, endpoint, external, policy).await {
        Ok(reply) => reply,
        Err(error) => {
            conn.close().await;
            return Err(error);
        }
    };
    let catalog_names = endpoint.map(CatalogNames::from_endpoint);
    if let Some(names) = &catalog_names {
        for item in history.iter_mut().flat_map(|turn| &mut turn.items) {
            names.apply(item);
        }
    }
    Ok(Arc::new(Session {
        id,
        options: Mutex::new(Options::new(reply)?),
        conn,
        catalog_names,
        history: Mutex::new(history),
        cuts: Mutex::new(cuts),
        awaiting_first_init: AtomicBool::new(fresh),
        kept,
        interrupted: Arc::new(AtomicBool::new(false)),
    }))
}

#[async_trait::async_trait]
impl NativeSession for Session {
    fn id(&self) -> &str {
        &self.id
    }
    fn alive(&self) -> bool {
        self.conn.alive()
    }
    fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        self.conn.exited()
    }
    fn take_history(&self) -> Vec<Turn> {
        std::mem::take(&mut *self.history.lock().unwrap())
    }
    fn fork_point(&self, turn: &TurnId) -> Option<String> {
        self.cuts.lock().unwrap().get(turn).cloned()
    }
    fn options(&self) -> Vec<HarnessOption> {
        self.options.lock().unwrap().view()
    }
    fn confirmed(&self) -> bool {
        self.options.lock().unwrap().confirmed()
    }
    async fn configure(&self, settings: Selections) -> Result<Vec<HarnessOption>> {
        let mut values: Vec<_> = settings.into_iter().collect();
        values.sort_by_key(|(key, _)| key != "model");
        for (key, value) in values {
            let mut next = self.options.lock().unwrap().clone();
            let result = next.set(&self.conn, &key, &value).await;
            *self.options.lock().unwrap() = next;
            result?;
        }
        Ok(self.options())
    }
    async fn prompt(&self, input: String, settings: Selections, out: TurnOutput) -> Result<TurnState> {
        self.configure(settings).await?;
        let prompt_id = Uuid::new_v4().to_string();
        let mut rx = self.conn.turn(&prompt_id)?;
        self.interrupted.store(false, Ordering::Release);
        let frame = json!({"type":"user","uuid":prompt_id,"session_id":self.id,"message":{"role":"user","content":input},"parent_tool_use_id":null});
        if let Err(error) = self.conn.writer.send(frame).await {
            self.conn.close().await;
            return Err(error);
        }
        // Cancelling a fresh CLI's first queued message before system/init leaves
        // no session to resume. The first init precedes model output. Later turns
        // already have a native session and can be cancelled in the queue.
        if !self.awaiting_first_init.load(Ordering::Acquire) {
            out.started();
        }
        let mut projection = Projection::default();
        let mut requests = JoinSet::new();
        let mut handlers = HashMap::<String, AbortHandle>::new();
        loop {
            let frame = tokio::select! {
                frame = rx.recv() => frame.ok_or_else(|| invalid("Claude Code stopped before completing the turn."))??,
                reply = requests.join_next(), if !requests.is_empty() => {
                    match reply {
                        Some(Ok((id, sent))) => {
                            handlers.remove(&id);
                            if let Err(error) = sent {
                                self.conn.close().await;
                                return Err(error);
                            }
                        }
                        Some(Err(error)) if !error.is_cancelled() => {
                            self.conn.close().await;
                            return Err(invalid("Could not answer the Claude Code request."));
                        }
                        _ => {}
                    }
                    continue;
                }
            };
            out.ready().await;
            let TurnFrame::Message(frame) = frame else {
                return Ok(TurnState::Interrupted);
            };
            // The agent's own message, which a fork through this turn ends with if it is the last.
            if frame.kind == "assistant" && frame.parent_tool_use_id.is_none() && let Some(uuid) = &frame.uuid {
                self.cuts.lock().unwrap().insert(out.turn_id().clone(), uuid.clone());
            }
            match frame.kind.as_str() {
                "control_request" => {
                    let Some(id) = frame.request_id else { continue };
                    if handlers.contains_key(&id) {
                        self.conn.close().await;
                        return Err(invalid("Claude Code reused a pending request ID."));
                    }
                    let sender = self.conn.writer.clone();
                    let out = out.clone();
                    let key = id.clone();
                    let task = requests.spawn(async move {
                        let result = if frame.request["subtype"] == "can_use_tool" {
                            // Refuse an unsupported or withdrawn request at the supplier boundary.
                            let answer = permissions::reply(&frame.request, out)
                                .await
                                .unwrap_or_else(|e| json!({"behavior":"deny","message":e.to_string()}));
                            Ok(answer)
                        } else {
                            Err(invalid("Unsupported Claude Code control request."))
                        };
                        let sent = sender.reply(&id, result).await;
                        (id, sent)
                    });
                    handlers.insert(key, task);
                }
                "control_cancel_request" => {
                    if let Some(id) = frame.request_id
                        && let Some(task) = handlers.remove(&id)
                    {
                        task.abort();
                    }
                }
                "system" if matches!(frame.subtype.as_deref(), Some("init" | "status")) => {
                    if frame.subtype.as_deref() == Some("init") && self.awaiting_first_init.swap(false, Ordering::AcqRel) {
                        out.started();
                        if let Some(kept) = &self.kept {
                            kept.store(true, Ordering::Release);
                        }
                    }
                    self.options.lock().unwrap().observe(&frame);
                }
                "result" => return self.end(frame),
                _ => projection.update(&frame, &out, self.catalog_names.as_ref()),
            }
        }
    }
    async fn interrupt(&self) -> Result<()> {
        self.conn
            .control(json!({"subtype":"interrupt","cancel_queued":true}), Some(self.interrupted.clone()))
            .await?;
        Ok(())
    }
    async fn close(&self) {
        self.conn.close().await;
    }
}

impl Session {
    fn end(&self, frame: Frame) -> Result<TurnState> {
        if frame.is_error != Some(false) || frame.subtype.as_deref() != Some("success") {
            if self.interrupted.load(Ordering::Acquire) && frame.subtype.as_deref() == Some("error_during_execution") {
                return Ok(TurnState::Interrupted);
            }
            let message = frame
                .result
                .filter(|t| !t.is_empty())
                .or_else(|| (!frame.errors.is_empty()).then(|| frame.errors.join("\n")))
                .unwrap_or_else(|| "Claude Code could not finish the turn.".into());
            return Ok(TurnState::Failed { message });
        }
        Ok(TurnState::Completed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pre_approved_tools_are_allowed_by_name() {
        let tool = |name: &str, approval| AppTool { name: name.into(), description: String::new(), input_schema: json!({"type": "object"}), approval };
        let namespace = |name: &str, tools| ToolNamespace { name: name.into(), description: String::new(), tools };
        let tools = AppTools {
            namespaces: vec![
                namespace("estimate", vec![tool("check", ToolApproval::PreApproved), tool("plot", ToolApproval::Ask)]),
                namespace("survey", vec![tool("level", ToolApproval::PreApproved)]),
            ],
            handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }),
        };
        assert_eq!(approved(&tools), ["mcp__estimate__check", "mcp__survey__level"]);
        assert!(approved(&AppTools { namespaces: vec![namespace("estimate", vec![tool("plot", ToolApproval::Ask)])], ..tools }).is_empty());
    }

    #[test]
    fn a_fork_begins_as_claude_codes_fork_until_claude_code_keeps_it() {
        let fork = Fork { from: "source".into(), at: "message".into(), turns: vec![], cuts: Cuts::new(), kept: Arc::default() };
        assert!(matches!(begin(Some(&fork), Some("fork")), Begin::Fork { from: "source", at: "message" }));
        assert!(matches!(begin(None, Some("kept")), Begin::Resume));
        assert!(matches!(begin(None, None), Begin::New));
    }
}
