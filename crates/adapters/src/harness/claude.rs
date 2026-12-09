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
use crate::api::*;
use crate::frames::Frames;
use super::start::{Servers, Start};
use crate::external::Wired;
use crate::mcp::Endpoint;
use options::Options;
use projection::{CatalogNames, Projection};
use wire::{Connection, Frame, TurnFrame};

struct Session {
    id: String,
    conn: Connection,
    catalog_names: Option<CatalogNames>,
    options: Mutex<Options>,
    history: Mutex<Vec<Turn>>,
    awaiting_first_init: AtomicBool,
    interrupted: Arc<AtomicBool>,
}

#[cfg(feature = "testkit")]
pub use wire::launch;

/// The application's pre-approved tools, by the names Claude Code calls them.
pub fn approved(tools: &AppTools) -> Vec<String> {
    let tools = tools.namespaces.iter().flat_map(|ns| ns.tools.iter().map(move |t| (ns, t)));
    tools.filter(|(_, t)| t.approval == ToolApproval::PreApproved).map(|(ns, t)| format!("mcp__{}__{}", ns.name, t.name)).collect()
}

/// The session's external headers are asked for once its id, and so its
/// thread, is known, and before Claude Code starts.
pub async fn open(
    start: Start,
    project: &Project,
    resume: Option<&str>,
    servers: Servers<'_>,
    approved: &[String],
    policy: ToolPolicy,
) -> Result<Arc<dyn NativeSession>> {
    let (id, history) = prepare(project, resume, start.new_session()).await?;
    let thread = ThreadId(format!("{}:{id}", Harness::ClaudeCode.prefix()));
    crate::external::refuse(servers.external, Harness::ClaudeCode, super::port::capabilities(Harness::ClaudeCode).external_mcp_auth)?;
    let external = crate::external::issue(servers.external, Harness::ClaudeCode, &project.id, Some(&thread), None).await?;
    let initialized = servers.endpoint.is_some() || !external.is_empty();
    let frames = start.frames(|launch| wire::launch(launch, &project.path, &id, resume.is_some(), initialized, approved, policy))?;
    over(frames, id, history, resume.is_none(), servers.endpoint, &external, policy).await
}

/// The session's id, `chosen` or a new one unless it `resume`s, and the history Claude Code keeps of it.
async fn prepare(project: &Project, resume: Option<&str>, chosen: Option<String>) -> Result<(String, Vec<Turn>)> {
    let id = match resume {
        Some(id) => Uuid::parse_str(id)
            .map_err(|_| invalid("Invalid Claude Code session ID."))?
            .hyphenated()
            .to_string(),
        None => chosen.unwrap_or_else(|| Uuid::new_v4().to_string()),
    };
    let history = if resume.is_some() {
        let path = project.path.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || history::read(&path, &id))
            .await
            .map_err(invalid)??
    } else {
        Vec::new()
    };
    Ok((id, history))
}

/// The session `id` over Claude Code's frames, with the `history` it had
/// before; `fresh` when Claude Code has not yet begun it.
pub async fn over(
    frames: Frames,
    id: String,
    mut history: Vec<Turn>,
    fresh: bool,
    endpoint: Option<&Endpoint>,
    external: &[Wired],
    policy: ToolPolicy,
) -> Result<Arc<dyn NativeSession>> {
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
        awaiting_first_init: AtomicBool::new(fresh),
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
}
