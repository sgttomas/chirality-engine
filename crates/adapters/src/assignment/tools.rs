//! The engine's tools: `assign`, `message`, `threads`, `read` and `close`, as Codex
//! takes them, as their calls show in the conversation, and how each call is
//! answered. A call is answered as soon as its work is done: a turn it starts
//! in another thread is not waited for.

use std::sync::{Arc, Weak};

use serde::Deserialize;
use serde_json::{Value, json};

use super::delivery::{Delivery, Posted};
use super::{Assignments, NAMESPACE};
use crate::api::*;
use crate::codex_settings::CodexSettings;
use crate::marker::Marker;
use crate::protocol as p;
use crate::session::Inner;

const ASSIGN: &str = "assign";
const MESSAGE: &str = "message";
const THREADS: &str = "threads";
const CLOSE: &str = "close";
const READ: &str = "read";

/// The answer to a subagent's call to any of these tools.
pub const SUBAGENT_REFUSED: &str = "A subagent cannot assign, message or read threads.";

const ABOUT: &str = "Work with the person's other threads. A thread you assign is an ordinary thread the person can open, \
talk to and stop; its agent works on your brief. A message from another thread is a user message that begins with \
<thread-message from=\"<thread id>\" title=\"<title>\"/>, with report=\"completed\", \"stopped\" or \"failed\" when it reports \
how a turn you started ended. A turn another thread started (by a brief or a message) reports its last reply back to that \
thread by itself, so do not answer one with `message`; use `message` to start or continue an exchange. A message to a running \
thread waits for its turn to end. Read a thread to see where it stands or what it did; message it to ask for its judgment or \
have it act. The person may mention threads: <thread-ref id=\"<thread id>\" title=\"<title>\" \
project=\"<project>\"/>; reach one by its id.";

fn function(name: &str, description: &str, schema: Value) -> p::NamespaceTool {
    p::NamespaceTool::Function(p::FunctionSpec { name: name.into(), description: description.into(), input_schema: schema })
}

/// The engine's tools as `thread/start` takes them.
pub(crate) fn spec() -> p::DynamicToolSpec {
    let thread = json!({"type": "string", "description": "A thread's id, from `threads` or `assign`."});
    let tools = vec![
        function(
            ASSIGN,
            "Start a new thread with a title and a brief (its first message), in this thread's project or another, \
             and return its id. Model, reasoning effort and access are this thread's unless named; access can only be \
             the same or lower (the new thread's agent asks the person for more).",
            json!({"type": "object", "properties": {
                "title": {"type": "string", "description": "The new thread's title."},
                "brief": {"type": "string", "description": "The work, as the new thread's first message."},
                "project": {"type": "string", "description": "A project's name or path, from `threads`; this thread's project when left out."},
                "workflow": {"type": "string", "description": "A workflow's name or id, for the new thread to follow."},
                "model": {"type": "string", "description": "A model id."},
                "effort": {"type": "string", "description": "A reasoning effort: low, medium, high, xhigh."},
                "access": {"type": "string", "enum": ["readOnly", "ask", "fullAccess"], "description": "readOnly, ask or fullAccess."}
            }, "required": ["title", "brief"], "additionalProperties": false}),
        ),
        function(
            MESSAGE,
            "Send text to another thread, to start or continue an exchange. It starts a turn there, or waits until the turn \
             running there ends; that turn's last reply comes back to you by itself.",
            json!({"type": "object", "properties": {"thread": thread, "text": {"type": "string"}}, "required": ["thread", "text"], "additionalProperties": false}),
        ),
        function(
            THREADS,
            "The threads you can address, in every project, most recently active first: each with its title, project, \
             whether it is running, idle or waiting on the person, and whether you assigned it or it assigned you.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        ),
        function(
            READ,
            "Read another thread, in any project, a subagent's too, to see where it stands or what it did; it is not woken. \
             Gives its title, project, status and last error, then its items newest first; when there are more, `before` \
             in the answer gives the ones before. An answer can have no items and still have more: go on with its `before`.",
            json!({"type": "object", "properties": {
                "thread": thread,
                "view": {"type": "string", "enum": ["messages", "activity"], "description": "messages (the default): messages in and the agent's final replies; activity adds commands, file changes and tool calls."},
                "before": {"type": "string", "description": "The `before` an earlier answer gave."},
                "limit": {"type": "integer", "description": "How many items at most (20 unless given)."}
            }, "required": ["thread"], "additionalProperties": false}),
        ),
        function(
            CLOSE,
            "End an assignment you made: no more reports come from that thread.",
            json!({"type": "object", "properties": {"thread": thread}, "required": ["thread"], "additionalProperties": false}),
        ),
    ];
    p::DynamicToolSpec::Namespace { name: NAMESPACE.into(), description: ABOUT.into(), tools }
}

/// A call's item in the conversation; `result` is its answer's text.
pub(crate) fn item(tool: &str, arguments: &Value, result: Option<&str>, status: ToolCallStatus) -> Option<ItemBody> {
    let text = |key: &str| arguments.get(key).and_then(Value::as_str).map(str::to_string);
    let (tool, thread, sent) = match tool {
        ASSIGN => {
            let made = result.filter(|_| status == ToolCallStatus::Completed).and_then(|r| serde_json::from_str::<Value>(r).ok());
            (ThreadTool::Assign, made.and_then(|r| r["thread"].as_str().map(|t| ThreadId(t.into()))), text("brief"))
        }
        MESSAGE => (ThreadTool::Message, text("thread").map(ThreadId), text("text")),
        THREADS => (ThreadTool::Threads, None, None),
        CLOSE => (ThreadTool::Close, text("thread").map(ThreadId), None),
        READ => (ThreadTool::Read, text("thread").map(ThreadId), None),
        _ => return None,
    };
    Some(ItemBody::ThreadTool { tool, thread, text: sent, status })
}

/// Answers the engine's tools, each call as the engine's own task, so a call
/// Codex cancels never leaves its work half done.
pub(crate) struct EngineTools {
    inner: Weak<Inner>,
    assignments: Assignments,
}

impl ToolHandler for EngineTools {
    fn call(&self, call: ToolCall) -> ToolFuture {
        let inner = self.inner.upgrade();
        let assignments = self.assignments.clone();
        Box::pin(async move {
            let Some(inner) = inner else { return ToolOutput::failure("The engine has shut down.") };
            let work = tokio::spawn(async move { assignments.engine_tool(inner, call).await });
            match work.await {
                Ok(Ok(answer)) => ToolOutput::text(answer.to_string()),
                Ok(Err(message)) => ToolOutput::failure(message),
                Err(_) => ToolOutput::failure("The tool failed."),
            }
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignArgs {
    title: String,
    brief: String,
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

fn args<T: serde::de::DeserializeOwned>(text: &str) -> std::result::Result<T, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("Invalid arguments: {e}"))?;
    serde_json::from_value(value).map_err(|e| format!("Invalid arguments: {e}"))
}

fn status_word(status: &ThreadStatus) -> &'static str {
    match status {
        ThreadStatus::NeedsApproval | ThreadStatus::NeedsAnswer => "waiting on the person",
        ThreadStatus::Working => "running",
        ThreadStatus::Failed { .. } | ThreadStatus::Idle => "idle",
    }
}

type Answer = std::result::Result<Value, String>;

/// The settings the thread's turns run with; the access is unknown, or a recorded one, until the engine starts a turn.
pub(crate) fn settings_of(inner: &Inner, thread: &ThreadId) -> Option<CodexSettings> {
    inner.store.thread(thread).and_then(|e| e.starting.or(e.settings))
}

/// The thread's own settings, with its access read only unless the engine knows it.
fn sender_settings(inner: &Inner, thread: &ThreadId) -> Option<CodexSettings> {
    let entry = inner.store.thread(thread)?;
    let known = entry.access_known || entry.starting.is_some();
    let settings = entry.starting.or(entry.settings)?;
    Some(if known { settings } else { CodexSettings { access: Access::ReadOnly, ..settings } })
}

fn find_project(inner: &Inner, named: &str) -> std::result::Result<Project, String> {
    let projects = inner.store.projects();
    projects
        .iter()
        .find(|p| p.id.0 == named || p.path.display().to_string() == named)
        .or_else(|| projects.iter().find(|p| p.name.eq_ignore_ascii_case(named)))
        .cloned()
        .ok_or_else(|| format!("There is no project {named:?}; the projects are {}.", projects.iter().map(|p| format!("{:?}", p.name)).collect::<Vec<_>>().join(", ")))
}

impl Assignments {
    /// The engine's tools for this engine's calls.
    pub(crate) fn engine_tools(&self, inner: &Arc<Inner>) -> Arc<dyn ToolHandler> {
        Arc::new(EngineTools { inner: Arc::downgrade(inner), assignments: self.clone() })
    }

    async fn engine_tool(&self, inner: Arc<Inner>, call: ToolCall) -> Answer {
        let caller = call.thread.clone();
        // A subagent has its parent's tools, these too; Codex refuses any message to one, so it could hear no report.
        if inner.store.owner(caller.clone()) != caller || inner.known_thread(&caller).map_err(|e| e.to_string())?.subagent.is_some() {
            return Err(SUBAGENT_REFUSED.into());
        }
        match call.tool.as_str() {
            ASSIGN => self.assign(&inner, &caller, args(&call.arguments)?).await,
            MESSAGE => self.message(&inner, &caller, args(&call.arguments)?).await,
            THREADS => Ok(threads(&inner, &caller)),
            CLOSE => self.close_tool(&inner, &caller, args(&call.arguments)?),
            READ => self.read_for(&inner, &caller, args(&call.arguments)?).await,
            other => Err(format!("There is no tool {NAMESPACE}.{other}.")),
        }
    }

    async fn assign(&self, inner: &Arc<Inner>, caller: &ThreadId, args: AssignArgs) -> Answer {
        let entry = inner.known_thread(caller).map_err(|e| e.to_string())?;
        let base = sender_settings(inner, caller).ok_or("This thread's settings are not known yet.")?;
        let project = match &args.project {
            Some(named) => find_project(inner, named)?,
            None => inner.project(&entry.project).map_err(|e| e.to_string())?,
        };
        let workflow = match &args.workflow {
            Some(named) => {
                let found = inner.workflows(&project.id).map_err(|e| e.to_string())?;
                let picked = found.iter().find(|w| w.id.0 == *named).or_else(|| found.iter().find(|w| w.name.eq_ignore_ascii_case(named)));
                Some(picked.ok_or_else(|| format!("There is no workflow {named:?} in {}.", project.name))?.id.clone())
            }
            None => None,
        };
        let access = args.access.map_or(base.access, |asked| asked.at_most(base.access));
        let settings = CodexSettings { model: args.model.unwrap_or(base.model), effort: args.effort.map(Effort).or(base.effort), access };
        let from = Marker { from: caller.clone(), title: entry.title.clone(), report: None };
        let brief = Message { text: args.brief, attachments: Vec::new(), workflow, threads: Vec::new() };
        let thread = inner.start_assigned(&project.id, brief, settings.clone(), from, args.title).await.map_err(|e| e.to_string())?;
        Ok(json!({ "thread": thread.0, "project": project.name, "model": settings.model, "effort": settings.effort.map(|e| e.0), "access": settings.access }))
    }

    async fn message(&self, inner: &Arc<Inner>, caller: &ThreadId, args: MessageArgs) -> Answer {
        let target = ThreadId(args.thread);
        let entry = inner.known_thread(&target).map_err(|e| e.to_string())?;
        if &target == caller {
            return Err("That is this thread.".into());
        }
        if entry.subagent.is_some() {
            return Err("A subagent takes its messages from the agent that started it.".into());
        }
        // The receiving thread's own settings when its turn starts; the sender's bound one whose access is not known.
        let sender = sender_settings(inner, caller).ok_or("This thread's settings are not known yet.")?;
        let title = inner.store.thread(caller).and_then(|e| e.title);
        let from = Marker { from: caller.clone(), title, report: None };
        let delivered = match self.post(inner, target.clone(), Delivery::new(from, args.text, sender.access, sender)).await {
            Posted::Now => "now",
            Posted::Later => "when its running turn ends",
            Posted::Refused(message) => return Err(message),
            Posted::Gone => return Err("That thread is gone.".into()),
        };
        Ok(json!({ "thread": target.0, "delivered": delivered }))
    }

    /// Another thread, as `caller`'s agent reads it.
    pub(crate) async fn read_for(&self, inner: &Inner, caller: &ThreadId, args: super::read::ReadArgs) -> Answer {
        let target = ThreadId(args.thread.clone());
        let entry = inner.known_thread(&target).map_err(|e| e.to_string())?;
        if &target == caller {
            return Err("That is this thread.".into());
        }
        let status = inner.store.summary(&target).map_or(ThreadStatus::Idle, |s| s.status);
        let project = inner.project(&entry.project).ok().map(|p| p.name);
        let session = inner.session().map_err(|e| e.to_string())?;
        // A thread the engine started that Codex has not kept yet, none of whose turns has ended: Codex
        // gives no history for it, and it has none.
        let unkept = session.unkept_since(&target).is_some() && entry.last_ended.is_none();
        // The failure the engine saw, or else the latest turn's, if it failed.
        let error = match entry.failed {
            Some(failed) => Some(failed),
            None => last_failure(&session, &target).await,
        };
        let header = super::read::Header { thread: target.clone(), title: entry.title, project, status, error };
        // Codex's turns, a few at a time, newest first, with their items whole.
        let fetch = |cursor: Option<String>| {
            let (session, thread) = (session.clone(), target.0.clone());
            async move {
                let params = json!({ "threadId": thread, "cursor": cursor, "limit": super::read::PAGE_TURNS, "sortDirection": "desc", "itemsView": "full" });
                match session.call::<p::TurnsListResponse>("thread/turns/list", params).await {
                    Ok(page) => Some((page.data, page.next_cursor)),
                    Err(_) if unkept && cursor.is_none() => Some((Vec::new(), None)),
                    Err(_) => None,
                }
            }
        };
        super::read::answer(header, &args, fetch).await
    }

    fn close_tool(&self, inner: &Inner, caller: &ThreadId, args: CloseArgs) -> Answer {
        let target = ThreadId(args.thread);
        let entry = inner.known_thread(&target).map_err(|e| e.to_string())?;
        if entry.assigned_by.as_ref() != Some(caller) {
            return Err("This thread did not assign that thread.".into());
        }
        self.close(caller, &target);
        Ok(json!({ "thread": target.0, "closed": true }))
    }
}

fn threads(inner: &Inner, caller: &ThreadId) -> Value {
    let snapshot = inner.store.snapshot();
    let assigner = snapshot.threads.iter().find(|t| &t.id == caller).and_then(|t| t.assigned_by.clone());
    let project_name = |id: &ProjectId| snapshot.projects.iter().find(|p| &p.id == id).map(|p| p.name.clone());
    let mut listed: Vec<&ThreadSummary> = snapshot.threads.iter().filter(|t| t.harness == Harness::Codex && t.subagent.is_none() && &t.id != caller).collect();
    listed.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    let threads: Vec<Value> = listed
        .into_iter()
        .map(|t| {
            let relation = if t.assigned_by.as_ref() == Some(caller) {
                Some("you assigned it")
            } else if assigner.as_ref() == Some(&t.id) {
                Some("it assigned you")
            } else {
                None
            };
            json!({ "id": t.id.0, "title": t.title, "project": project_name(&t.project), "status": status_word(&t.status), "relation": relation })
        })
        .collect();
    let projects: Vec<Value> = snapshot.projects.iter().map(|p| json!({ "name": p.name, "path": p.path })).collect();
    json!({ "projects": projects, "threads": threads })
}

/// The thread's latest turn's failure, if it failed.
async fn last_failure(session: &crate::session::Session, thread: &ThreadId) -> Option<String> {
    let params = json!({ "threadId": thread.0, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" });
    let page = session.call::<p::TurnsListResponse>("thread/turns/list", params).await.ok()?;
    let turn = page.data.into_iter().next().filter(|t| t.status == p::TurnStatus::Failed)?;
    Some(turn.error.map_or_else(|| "The turn failed.".to_string(), |e| e.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_shows_as_the_work_with_the_other_thread() {
        let assigned = item(ASSIGN, &json!({"title": "Piles", "brief": "Check them."}), Some(r#"{"thread":"t2","access":"ask"}"#), ToolCallStatus::Completed);
        assert_eq!(assigned, Some(ItemBody::ThreadTool { tool: ThreadTool::Assign, thread: Some(ThreadId("t2".into())), text: Some("Check them.".into()), status: ToolCallStatus::Completed }));
        let running = item(ASSIGN, &json!({"title": "Piles", "brief": "Check them."}), None, ToolCallStatus::Running);
        assert!(matches!(running, Some(ItemBody::ThreadTool { thread: None, status: ToolCallStatus::Running, .. })));
        let refused = item(ASSIGN, &json!({}), Some("There is no project \"x\"."), ToolCallStatus::Failed);
        assert!(matches!(refused, Some(ItemBody::ThreadTool { thread: None, status: ToolCallStatus::Failed, .. })));
        let sent = item(MESSAGE, &json!({"thread": "t2", "text": "And the deck."}), None, ToolCallStatus::Completed);
        assert_eq!(sent, Some(ItemBody::ThreadTool { tool: ThreadTool::Message, thread: Some(ThreadId("t2".into())), text: Some("And the deck.".into()), status: ToolCallStatus::Completed }));
        assert_eq!(item("other", &json!({}), None, ToolCallStatus::Completed), None);
    }

    #[test]
    fn access_is_never_raised_and_an_unknown_level_runs_read_only() {
        assert_eq!(Access::FullAccess.at_most(Access::Ask), Access::Ask);
        assert_eq!(crate::mapping::access_policy(Access::Unknown), crate::mapping::access_policy(Access::ReadOnly));
    }

    #[test]
    fn arguments_that_are_not_json_are_refused_as_invalid() {
        assert!(args::<Value>("{").unwrap_err().starts_with("Invalid arguments: "));
        assert!(args::<Vec<u8>>("{}").unwrap_err().starts_with("Invalid arguments: "));
        assert_eq!(args::<Value>(r#"{"a":1}"#), Ok(json!({"a": 1})));
    }

    /// Namespaces Codex 0.174.0 keeps for the Responses API and for its own
    /// tools, whose names would win over a dynamic tool's.
    const CODEX_NAMESPACES: [&str; 17] = [
        "clock", "collaboration", "multi_agent_v1", "api_tool", "browser", "computer", "container", "file_search", "functions",
        "image_gen", "multi_tool_use", "python", "python_user_visible", "submodel_delegator", "terminal", "tool_search", "web",
    ];

    #[test]
    fn the_tools_are_ones_codex_takes() {
        let p::DynamicToolSpec::Namespace { name, description, tools } = spec();
        assert!(!CODEX_NAMESPACES.contains(&name.as_str()) && description.chars().count() <= 1024);
        for p::NamespaceTool::Function(f) in tools {
            assert!(object_schema(&f.input_schema), "{}", f.name);
        }
        let tools = vec![AppTool { name: "x".into(), description: "x".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask }];
        let clash = AppTools { namespaces: vec![ToolNamespace { name: NAMESPACE.into(), description: "Clash.".into(), tools }], handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }) };
        assert!(clash.check().is_err(), "no application takes the engine's own namespace");
    }
}
