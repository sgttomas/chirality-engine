//! The engine's tools: `assign`, `message`, `threads`, `read` and `close`, as
//! every harness takes them over the tool plane, and how each call is
//! answered. A call is answered as soon as its work is done: a turn it starts
//! in another thread is not waited for.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{NAMESPACE, mark};
use crate::Engine;
use crate::api::*;
use crate::engine::{Core, Posted};
use crate::queue::Delivery;

/// The answer to a subagent's call to any of these tools, where its supplier names it.
pub const SUBAGENT_REFUSED: &str = "A subagent cannot assign, message or read threads.";

const ABOUT: &str = "Work with the person's other threads, on any harness. A thread you assign is an ordinary thread the person can \
open, talk to and stop; its agent works on your brief. A message from another thread is a user message that begins with \
<thread-message from=\"<thread id>\" title=\"<title>\"/>, with report=\"completed\", \"stopped\" or \"failed\" when it reports how a \
turn you started ended. A turn another thread started (by a brief or a message) reports its last reply back to that thread by \
itself, so do not answer one with `message`; use `message` to start or continue an exchange. A message to a running thread waits \
for its turn to end. Read a thread to see where it stands or what it did; message it to ask for its judgment or have it act.";

fn tool(name: &str, description: &str, input_schema: Value, asking: &[String]) -> AppTool {
    let approval = if asking.iter().any(|t| t == name) { ToolApproval::Ask } else { ToolApproval::PreApproved };
    AppTool { name: name.into(), description: description.into(), input_schema, approval }
}

/// The namespace as every harness is given it, each tool pre-approved but those `asking`.
pub(super) fn namespace(asking: &[String]) -> ToolNamespace {
    let thread = json!({"type": "string", "description": "A thread's id, from `threads` or `assign`."});
    let tools = vec![
        tool(
            "assign",
            "Start a new thread with a title and a brief (its first message), on this thread's harness or another, in this \
             thread's project or another, and return its id. Model and reasoning effort are this thread's on its harness unless \
             named; access can only be the same or lower (the new thread's agent asks the person for more).",
            json!({"type": "object", "properties": {
                "title": {"type": "string", "description": "The new thread's title."},
                "brief": {"type": "string", "description": "The work, as the new thread's first message."},
                "harness": {"type": "string", "enum": ["codex", "claudeCode", "antigravity"], "description": "The harness to run it on; this thread's when left out."},
                "project": {"type": "string", "description": "A project's name or path, from `threads`; this thread's project when left out."},
                "workflow": {"type": "string", "description": "A workflow's name or id, for the new thread to follow."},
                "model": {"type": "string", "description": "A model id of that harness."},
                "effort": {"type": "string", "description": "A reasoning effort that harness offers."},
                "access": {"type": "string", "enum": ["readOnly", "ask", "fullAccess"], "description": "readOnly, ask or fullAccess."}
            }, "required": ["title", "brief"], "additionalProperties": false}),
            asking,
        ),
        tool(
            "message",
            "Send text to another thread, to start or continue an exchange. It starts a turn there, or waits until the turn running \
             there ends; that turn's last reply comes back to you by itself.",
            json!({"type": "object", "properties": {"thread": thread, "text": {"type": "string"}}, "required": ["thread", "text"], "additionalProperties": false}),
            asking,
        ),
        tool(
            "threads",
            "The threads you can address, on every harness and in every project, most recently active first: each with its title, \
             harness, project, whether it is running, idle or waiting on the person, and whether you assigned it or it assigned you.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            asking,
        ),
        tool(
            "read",
            "Read another thread, in any project, a subagent's too, to see where it stands or what it did; it is not woken. Gives \
             its title, project, status and last error, then its items newest first; when there are more, `before` in the answer \
             gives the ones before.",
            json!({"type": "object", "properties": {
                "thread": thread,
                "view": {"type": "string", "enum": ["messages", "activity"], "description": "messages (the default): messages in and the agent's final replies; activity adds commands, file changes and tool calls."},
                "before": {"type": "string", "description": "The `before` an earlier answer gave."},
                "limit": {"type": "integer", "description": "How many items at most (20 unless given)."}
            }, "required": ["thread"], "additionalProperties": false}),
            asking,
        ),
        tool(
            "close",
            "End an assignment you made: no more reports come from that thread.",
            json!({"type": "object", "properties": {"thread": thread}, "required": ["thread"], "additionalProperties": false}),
            asking,
        ),
    ];
    ToolNamespace { name: NAMESPACE.into(), description: ABOUT.into(), tools }
}

/// Answers a call as the engine's own task, so a call its supplier withdraws
/// never leaves its work half done.
pub(super) async fn answer(core: Option<Arc<Core>>, call: ToolCall) -> ToolOutput {
    let Some(core) = core else { return ToolOutput::failure("The engine has shut down.") };
    let work = tokio::spawn(async move { called(&Engine::of_core(core), call).await });
    match work.await.unwrap_or_else(|_| Err("The tool failed.".into())) {
        Ok(answer) => ToolOutput::text(answer.to_string()),
        Err(message) => ToolOutput::failure(message),
    }
}

type Answer = std::result::Result<Value, String>;

fn args<T: serde::de::DeserializeOwned>(text: &str) -> std::result::Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("Invalid arguments: {e}"))
}

fn known(engine: &Engine, thread: &ThreadId) -> std::result::Result<ThreadSummary, String> {
    engine.core().store.summary(thread).ok_or_else(|| EngineError::NotFound { what: format!("thread {}", thread.0) }.to_string())
}

async fn called(engine: &Engine, call: ToolCall) -> Answer {
    let caller = known(engine, &call.thread)?;
    // A subagent has its parent's tools, these too; it takes no message, so it could hear no report.
    if caller.subagent.is_some() || engine.adapter(caller.harness).subagent_caller(&caller.id).is_some() {
        return Err(SUBAGENT_REFUSED.into());
    }
    match call.tool.as_str() {
        "assign" => assign(engine, &caller, args(&call.arguments)?).await,
        "message" => message(engine, &caller, args(&call.arguments)?).await,
        "threads" => Ok(threads(engine, &caller)),
        "read" => super::read::read(engine, &caller.id, args(&call.arguments)?).await,
        "close" => close(engine, &caller.id, args(&call.arguments)?),
        other => Err(format!("There is no tool {NAMESPACE}.{other}.")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignArgs {
    title: String,
    brief: String,
    harness: Option<Harness>,
    project: Option<String>,
    workflow: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    access: Option<Access>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageArgs {
    thread: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseArgs {
    thread: String,
}

fn find_project(projects: &[Project], named: &str) -> std::result::Result<Project, String> {
    projects
        .iter()
        .find(|p| p.id.0 == named || p.path.display().to_string() == named)
        .or_else(|| projects.iter().find(|p| p.name.eq_ignore_ascii_case(named)))
        .cloned()
        .ok_or_else(|| format!("There is no project {named:?}; the projects are {}.", projects.iter().map(|p| format!("{:?}", p.name)).collect::<Vec<_>>().join(", ")))
}

/// Starts the thread on its harness under the assigner's access, its brief marked as from the assigner, and records the assignment.
async fn assign(engine: &Engine, caller: &ThreadSummary, args: AssignArgs) -> Answer {
    let core = engine.core();
    let projects = core.store.projects();
    let project = match &args.project {
        Some(named) => find_project(&projects, named)?,
        None => projects.iter().find(|p| p.id == caller.project).cloned().ok_or("This thread's project is gone.")?,
    };
    let workflow = match &args.workflow {
        Some(named) => {
            let found = engine.workflows(&project.id).await.map_err(|e| e.to_string())?;
            let picked = found.iter().find(|w| w.id.0 == *named).or_else(|| found.iter().find(|w| w.name.eq_ignore_ascii_case(named)));
            Some(picked.ok_or_else(|| format!("There is no workflow {named:?} in {}.", project.name))?.id.clone())
        }
        None => None,
    };
    let harness = args.harness.unwrap_or(caller.harness);
    let ceiling = engine.adapter(caller.harness).access_ceiling(&caller.id).unwrap_or(Access::Unknown);
    // The assigner's own selections on its own harness; on another, its default model where it lists one, unless named.
    let mut values = match caller.settings.as_ref().filter(|_| harness == caller.harness) {
        Some(own) => own.values.clone(),
        None => core.store.harness(harness).models.into_iter().filter(|m| m.is_default).map(|m| ("model".to_string(), m.id)).collect(),
    };
    values.extend([("model", args.model), ("effort", args.effort)].into_iter().filter_map(|(k, v)| Some((k.to_string(), v?))));
    // Asking for none, the thread starts as the assigner's own selections and its harness allow under the ceiling.
    let settings = TurnSettings { access: args.access.unwrap_or(Access::Unknown), values };
    let from = MessageFrom { thread: caller.id.clone(), title: caller.title.clone(), report: None };
    let brief = Message { text: mark::marked(&from, &args.brief), attachments: Vec::new(), workflow, threads: Vec::new() };
    core.admits(harness, &brief).map_err(|e| e.to_string())?;
    let (opening, held) = (core.assignments.opening(&caller.id), core.store.opening(harness));
    let thread = engine.adapter(harness).open_bounded(&project.id, brief, settings, ceiling).await.map_err(|e| e.to_string())?;
    core.gate.flush().await;
    core.store.assigned(&thread, &caller.id, Some(args.title.clone()));
    drop((opening, held));
    if core.declares(harness, HarnessAction::Rename).is_ok() {
        let _ = engine.adapter(harness).rename(&thread, args.title).await;
        core.gate.flush().await;
    }
    // The access the thread started at, as its harness's adapter knows it.
    let access = engine.adapter(harness).access_ceiling(&thread).unwrap_or(Access::Unknown);
    Ok(json!({ "thread": thread.0, "harness": harness, "project": project.name, "access": access }))
}

async fn message(engine: &Engine, caller: &ThreadSummary, args: MessageArgs) -> Answer {
    let target = ThreadId(args.thread);
    let receiver = known(engine, &target)?;
    if target == caller.id {
        return Err("That is this thread.".into());
    }
    if receiver.subagent.is_some() {
        return Err("A subagent takes its messages from the agent that started it.".into());
    }
    let from = MessageFrom { thread: caller.id.clone(), title: caller.title.clone(), report: None };
    let delivered = match engine.deliver(&target, from, Delivery::Message, &args.text).await.map_err(|e| e.to_string())? {
        Posted::Now => "now",
        Posted::Later => "when its running turn ends",
    };
    Ok(json!({ "thread": target.0, "delivered": delivered }))
}

pub(super) fn status_word(status: &ThreadStatus) -> &'static str {
    match status {
        ThreadStatus::NeedsApproval | ThreadStatus::NeedsAnswer => "waiting on the person",
        ThreadStatus::Working => "running",
        ThreadStatus::Failed { .. } => "failed",
        ThreadStatus::Idle => "idle",
    }
}

fn threads(engine: &Engine, caller: &ThreadSummary) -> Value {
    let snapshot = engine.snapshot();
    let project_name = |id: &ProjectId| snapshot.projects.iter().find(|p| &p.id == id).map(|p| p.name.clone());
    let mut listed: Vec<&ThreadSummary> = snapshot.threads.iter().filter(|t| t.subagent.is_none() && t.id != caller.id).collect();
    listed.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    let threads: Vec<Value> = listed
        .into_iter()
        .map(|t| {
            let relation = if t.assigned_by.as_ref() == Some(&caller.id) {
                Some("you assigned it")
            } else if caller.assigned_by.as_ref() == Some(&t.id) {
                Some("it assigned you")
            } else {
                None
            };
            json!({ "id": t.id.0, "title": t.title, "harness": t.harness, "project": project_name(&t.project), "status": status_word(&t.status), "relation": relation })
        })
        .collect();
    let projects: Vec<Value> = snapshot.projects.iter().map(|p| json!({ "name": p.name, "path": p.path })).collect();
    json!({ "projects": projects, "threads": threads })
}

fn close(engine: &Engine, caller: &ThreadId, args: CloseArgs) -> Answer {
    let target = ThreadId(args.thread);
    known(engine, &target)?;
    let core = engine.core();
    if core.store.assignment(&target).0.as_ref() != Some(caller) {
        return Err("This thread did not assign that thread.".into());
    }
    core.store.closed(&target);
    core.store.turns().drop_reports(caller, &target);
    Ok(json!({ "thread": target.0, "closed": true }))
}
