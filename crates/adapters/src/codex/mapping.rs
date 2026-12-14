//! From Codex's protocol to the engine's API, and back for what the person
//! sends: messages, access levels and answers.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::api::*;
use crate::marker::{self, Mention};
use crate::protocol::{self as p, ThreadItem, UserInput};
use crate::workflows::PickedWorkflow;

// ---------- what the person sends ----------

const FILE_PREFIX: &str = "Attached file: ";
const WORKFLOW_OPEN: &str = "<workflow>\n";

/// The turn input for a message: the text, each thread it mentions
/// (`mentions`, the message's threads with their projects), then each
/// attachment, then a picked workflow as its own text, the way Codex sends a
/// picked skill.
pub(crate) fn message_input(message: &Message, workflow: Option<&PickedWorkflow>, mentions: &[Mention]) -> Vec<UserInput> {
    let mut input = vec![UserInput::text(message.text.clone())];
    input.extend(mentions.iter().map(|m| UserInput::text(marker::render_ref(m))));
    for attachment in &message.attachments {
        match attachment {
            Attachment::Image { path } => input.push(UserInput::LocalImage { path: path.display().to_string() }),
            Attachment::File { path } => input.push(UserInput::text(format!("{FILE_PREFIX}{}", path.display()))),
        }
    }
    if let Some(w) = workflow {
        input.push(UserInput::text(format!("{WORKFLOW_OPEN}<name>{}</name>\n<path>{}</path>\n{}\n</workflow>", w.name, w.id.0, w.body.trim_end())));
    }
    input
}

/// A thread's title from Codex's preview, which joins the first message's
/// parts: the text comes first, so it is what is kept. A first message from
/// another thread (a brief) gives none: its words are the sender's, and the
/// thread's title is the one its assignment gave.
pub(crate) fn title_from_preview(preview: &str) -> Option<String> {
    if chirality_engine_core::assignment::mark::parse(preview).is_some() {
        return None;
    }
    let parts = [FILE_PREFIX, WORKFLOW_OPEN].iter().filter_map(|marker| preview.find(marker)).min().unwrap_or(preview.len());
    // A mention is a part of its own after the text: only references that run to the next part end it.
    let mentions = preview[..parts].match_indices(marker::REF_OPEN).map(|(at, _)| at).find(|&at| marker::only_refs(&preview[at..parts]));
    let end = mentions.unwrap_or(parts);
    Some(preview[..end].trim().to_string()).filter(|t| !t.is_empty())
}

fn user_message(content: &[p::InputInfo]) -> ItemBody {
    let mut texts = Vec::new();
    let mut attachments = Vec::new();
    let mut workflow = None;
    let mut threads = Vec::new();
    let mut parts = content.iter().peekable();
    // The first text is the message's own, whatever it says; attachments and a workflow follow it.
    if let Some(p::InputInfo::Text { text }) = parts.peek() {
        texts.push(text.as_str());
        parts.next();
    }
    for part in parts {
        match part {
            p::InputInfo::Text { text } if text.starts_with(WORKFLOW_OPEN) => {
                workflow = text
                    .lines()
                    .find_map(|l| l.strip_prefix("<path>").and_then(|l| l.strip_suffix("</path>")))
                    .map(|path| WorkflowId(path.to_string()));
            }
            p::InputInfo::Text { text } if marker::thread_ref(text).is_some() => threads.extend(marker::thread_ref(text)),
            p::InputInfo::Text { text } => match text.strip_prefix(FILE_PREFIX) {
                Some(path) if !path.contains('\n') => attachments.push(Attachment::File { path: path.into() }),
                _ => texts.push(text.as_str()),
            },
            p::InputInfo::LocalImage { path } => attachments.push(Attachment::Image { path: path.into() }),
            p::InputInfo::Image | p::InputInfo::Other => {}
        }
    }
    ItemBody::UserMessage { text: texts.join("\n"), attachments, workflow, threads, from: None }
}

// ---------- items, turns, threads ----------

fn message_phase(phase: &str) -> Option<MessagePhase> {
    match phase {
        "commentary" => Some(MessagePhase::Commentary),
        "partial_answer" => Some(MessagePhase::PartialAnswer),
        "final_answer" => Some(MessagePhase::FinalAnswer),
        _ => None,
    }
}

fn work_status(status: &str) -> Option<WorkStatus> {
    match status {
        "inProgress" => Some(WorkStatus::Running),
        "completed" => Some(WorkStatus::Completed),
        "failed" => Some(WorkStatus::Failed),
        "declined" => Some(WorkStatus::Declined),
        _ => None,
    }
}

pub(crate) fn item(item: &ThreadItem, done: bool) -> Option<Item> {
    let (id, body) = match item {
        ThreadItem::UserMessage { id, content } => (id, user_message(content)),
        ThreadItem::AgentMessage { id, text, phase } => (id, ItemBody::AgentMessage { text: text.clone(), phase: phase.as_deref().and_then(message_phase) }),
        ThreadItem::Plan { id, text } => (id, ItemBody::AgentMessage { text: text.clone(), phase: None }),
        ThreadItem::Reasoning { id, summary } => (id, ItemBody::Reasoning { summary: summary.join("\n\n") }),
        ThreadItem::CommandExecution { id, command, cwd, aggregated_output, exit_code, status } => {
            let output = aggregated_output.clone().unwrap_or_default();
            (id, ItemBody::Command { command: command.clone(), cwd: cwd.into(), output, exit_code: *exit_code, status: status.as_deref().and_then(work_status) })
        }
        ThreadItem::FileChange { id, changes, status } => (id, ItemBody::FileChange { files: file_diffs(changes), status: status.as_deref().and_then(work_status) }),
        ThreadItem::McpToolCall { id, server, tool, arguments, result, error, status } => {
            let (text, images) = result.as_ref().map(mcp_result).unwrap_or_default();
            let body = ItemBody::ToolCall {
                server: Some(server.clone()),
                tool: tool.clone(),
                arguments: arguments.to_string(),
                status: tool_status(*status, error.is_some(), done),
                result: error.as_ref().map(|e| e.message.clone()).or(text),
                images,
            };
            (id, body)
        }
        ThreadItem::DynamicToolCall { id, namespace, tool, arguments, status, content_items } => {
            let (result, images) = dynamic_result(content_items.as_deref().unwrap_or_default());
            let body = ItemBody::ToolCall { server: namespace.clone(), tool: tool.clone(), arguments: arguments.to_string(), status: tool_status(*status, false, done), result, images };
            (id, body)
        }
        ThreadItem::WebSearch { id, query } => (id, ItemBody::WebSearch { query: query.clone() }),
        ThreadItem::SubAgentActivity { id, kind, agent_thread_id, agent_path } => {
            let activity = match kind.as_str() {
                "started" => SubagentActivity::Started,
                "interacted" => SubagentActivity::Messaged,
                "interrupted" => SubagentActivity::Interrupted,
                "completed" => SubagentActivity::Finished,
                _ => return None,
            };
            (id, ItemBody::Subagent { thread: ThreadId(agent_thread_id.clone()), path: agent_path.clone(), activity })
        }
        ThreadItem::CollabAgentToolCall { id, tool, status, receiver_thread_ids, prompt } => {
            let tool = subagent_tool(tool)?;
            let status = match status.as_str() {
                "inProgress" => ToolCallStatus::Running,
                "completed" => ToolCallStatus::Completed,
                _ => ToolCallStatus::Failed,
            };
            let threads = receiver_thread_ids.iter().cloned().map(ThreadId).collect();
            (id, ItemBody::SubagentTool { tool, status, threads, prompt: prompt.clone() })
        }
        ThreadItem::Other => return None,
    };
    Some(Item { id: ItemId(id.clone()), body, done })
}

/// An application tool's answer: its text and images (`data:` URLs); any
/// other item (audio) is kept as its JSON.
fn dynamic_result(items: &[Value]) -> (Option<String>, Vec<String>) {
    let mut texts = Vec::new();
    let mut images = Vec::new();
    for item in items {
        match (item["type"].as_str(), item["text"].as_str(), item["imageUrl"].as_str()) {
            (Some("inputText"), Some(text), _) => texts.push(text.to_string()),
            (Some("inputImage"), _, Some(url)) => images.push(url.to_string()),
            _ => texts.push(item.to_string()),
        }
    }
    ((!texts.is_empty()).then(|| texts.join("\n")), images)
}

/// An MCP result's text and images (`data:` URLs). Text blocks are joined;
/// other blocks, and structured content, are kept as JSON.
fn mcp_result(result: &Value) -> (Option<String>, Vec<String>) {
    let Some(blocks) = result.get("content").and_then(Value::as_array) else {
        return (Some(result.to_string()), Vec::new());
    };
    let mut texts = Vec::new();
    let mut images = Vec::new();
    for block in blocks {
        match (block["type"].as_str(), block["text"].as_str(), block["data"].as_str(), block["mimeType"].as_str()) {
            (Some("text"), Some(text), _, _) => texts.push(text.to_string()),
            (Some("image"), _, Some(data), Some(mime)) => images.push(format!("data:{mime};base64,{data}")),
            _ => texts.push(block.to_string()),
        }
    }
    if let Some(structured) = result.get("structuredContent").filter(|v| !v.is_null()) {
        texts.push(structured.to_string());
    }
    ((!texts.is_empty()).then(|| texts.join("\n")), images)
}

/// Codex's status for a tool call; for history without one, what is known.
fn tool_status(status: Option<p::ToolStatusInfo>, error: bool, done: bool) -> ToolCallStatus {
    match status {
        Some(p::ToolStatusInfo::InProgress) => ToolCallStatus::Running,
        Some(p::ToolStatusInfo::Completed) => ToolCallStatus::Completed,
        Some(p::ToolStatusInfo::Failed) => ToolCallStatus::Failed,
        _ if error => ToolCallStatus::Failed,
        _ if done => ToolCallStatus::Completed,
        _ => ToolCallStatus::Running,
    }
}

pub(crate) fn file_diffs(changes: &[p::FileChangeInfo]) -> Vec<FileDiff> {
    use p::PatchChangeKind as Kind;
    changes.iter().map(|c| {
        let operation = match &c.kind {
            Some(Kind::Add) => Some(FileOperation::Add),
            Some(Kind::Delete) => Some(FileOperation::Delete),
            Some(Kind::Update { move_path }) => Some(FileOperation::Update { move_to: move_path.as_ref().map(PathBuf::from) }),
            None => None,
        };
        FileDiff { path: c.path.clone().into(), diff: c.diff.clone(), operation }
    }).collect()
}

pub(crate) fn turn_state(turn: &p::Turn) -> TurnState {
    match turn.status {
        p::TurnStatus::InProgress => TurnState::Running,
        p::TurnStatus::Completed => TurnState::Completed,
        p::TurnStatus::Interrupted => TurnState::Interrupted,
        p::TurnStatus::Failed => TurnState::Failed { message: turn.error.as_ref().map(|e| e.message.clone()).unwrap_or_else(|| "The turn failed".into()) },
    }
}

pub(crate) fn turn(turn: &p::Turn) -> Turn {
    Turn { id: TurnId(turn.id.clone()), items: turn.items.iter().filter_map(|i| item(i, true)).collect(), state: turn_state(turn) }
}

pub(crate) fn plan(turn: &str, steps: &[p::PlanStepInfo]) -> Item {
    let steps = steps
        .iter()
        .map(|s| PlanStep {
            text: s.step.clone(),
            status: match s.status.as_str() {
                "completed" => PlanStepStatus::Completed,
                "inProgress" => PlanStepStatus::InProgress,
                _ => PlanStepStatus::Pending,
            },
        })
        .collect();
    Item { id: ItemId(format!("plan-{turn}")), body: ItemBody::Plan { steps }, done: true }
}

pub(crate) fn model(info: &p::ModelInfo) -> Model {
    Model {
        id: info.id.clone(),
        name: info.display_name.clone(),
        efforts: info.supported_reasoning_efforts.iter().map(|e| Effort(e.reasoning_effort.clone())).collect(),
        default_effort: info.default_reasoning_effort.clone().map(Effort),
        is_default: info.is_default,
    }
}

pub(crate) fn account(info: Option<p::AccountInfo>) -> Account {
    match info {
        None => Account::SignedOut,
        Some(p::AccountInfo::Chatgpt { email, plan_type }) => Account::SignedIn { email, plan: plan_type },
        Some(p::AccountInfo::Other) => Account::SignedIn { email: None, plan: None },
    }
}

/// What Codex's subagent tool, by its name, does.
fn subagent_tool(name: &str) -> Option<SubagentTool> {
    Some(match name {
        "spawnAgent" => SubagentTool::Start,
        "sendInput" | "sendMessage" | "followupTask" => SubagentTool::Message,
        "wait" => SubagentTool::Wait,
        "interruptAgent" => SubagentTool::Interrupt,
        "closeAgent" => SubagentTool::Close,
        "resumeAgent" => SubagentTool::Resume,
        "listAgents" => SubagentTool::List,
        _ => return None,
    })
}

// ---------- access ----------

/// Codex's own presets: read only, ask (Codex's default), full access. A
/// level the engine does not know runs read only.
pub fn access_policy(access: Access) -> (Value, Value) {
    match access {
        Access::ReadOnly | Access::Unknown => (json!("on-request"), json!({ "type": "readOnly", "networkAccess": false })),
        Access::Ask => (
            json!("on-request"),
            json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false }),
        ),
        Access::FullAccess => (json!("never"), json!({ "type": "dangerFullAccess" })),
    }
}

// ---------- the person's part ----------

fn decode<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

pub(crate) const COMMAND_APPROVAL: &str = "item/commandExecution/requestApproval";
pub(crate) const FILE_APPROVAL: &str = "item/fileChange/requestApproval";
pub(crate) const PERMISSIONS_APPROVAL: &str = "item/permissions/requestApproval";
pub(crate) const QUESTION: &str = "item/tool/requestUserInput";
/// An MCP server's form or URL, or Codex's own approval of an MCP tool call
/// under an approval policy that asks (`elicit.rs`).
pub(crate) const MCP_ELICITATION: &str = "mcpServer/elicitation/request";

/// A server request the person answers, as the API shows it; `None` for one
/// the engine does not show (it is answered as unsupported).
pub(crate) fn request(method: &str, params: &Value, file_changes: impl Fn(&str) -> Vec<FileDiff>) -> Option<(ThreadId, Request)> {
    match method {
        COMMAND_APPROVAL => {
            let r: p::CommandApproval = decode(params)?;
            Some((ThreadId(r.thread_id), Request::Command { command: r.command.unwrap_or_default(), cwd: r.cwd.unwrap_or_default().into(), reason: r.reason }))
        }
        FILE_APPROVAL => {
            let r: p::FileChangeApproval = decode(params)?;
            Some((ThreadId(r.thread_id), Request::FileChange { files: file_changes(&r.item_id), reason: r.reason }))
        }
        PERMISSIONS_APPROVAL => {
            let r: p::PermissionsApproval = decode(params)?;
            Some((ThreadId(r.thread_id), Request::Permissions { reason: r.reason }))
        }
        QUESTION => {
            let r: p::UserInputRequest = decode(params)?;
            let questions = r
                .questions
                .into_iter()
                .map(|q| Question {
                    id: q.id,
                    header: Some(q.header).filter(|h| !h.is_empty()),
                    text: q.question,
                    options: q.options.unwrap_or_default().into_iter().map(|o| o.label).collect(),
                    free_text: q.is_other,
                })
                .collect();
            Some((ThreadId(r.thread_id), Request::Question { questions }))
        }
        MCP_ELICITATION => Some((ThreadId(params.get("threadId")?.as_str()?.to_owned()), crate::elicit::request(params)?)),
        _ => None,
    }
}

/// The reply Codex expects for `answer`, and whether the turn is to stop too.
pub(crate) fn reply(method: &str, params: &Value, answer: &Answer) -> std::result::Result<(Value, bool), EngineError> {
    let invalid = || EngineError::Invalid { message: "that answer does not fit this request".into() };
    match method {
        COMMAND_APPROVAL | FILE_APPROVAL => {
            if let (Answer::AllowForSession, Some(amendment)) = (answer, standing_amendment(params)) {
                return Ok((json!({ "decision": amendment }), false));
            }
            let decision = match answer {
                Answer::Allow => "accept",
                Answer::AllowForSession => "acceptForSession",
                Answer::Decline => "decline",
                Answer::Cancel => "cancel",
                Answer::Form { .. } | Answer::Choice { .. } | Answer::Answers { .. } => return Err(invalid()),
            };
            Ok((json!({ "decision": decision }), false))
        }
        PERMISSIONS_APPROVAL => {
            let asked = params.get("permissions").cloned().unwrap_or(json!({}));
            let granted = |scope| json!({ "permissions": strip_nulls(asked.clone()), "scope": scope });
            match answer {
                Answer::Allow => Ok((granted("turn"), false)),
                Answer::AllowForSession => Ok((granted("session"), false)),
                Answer::Decline => Ok((json!({ "permissions": {}, "scope": "turn" }), false)),
                Answer::Cancel => Ok((json!({ "permissions": {}, "scope": "turn" }), true)),
                Answer::Form { .. } | Answer::Choice { .. } | Answer::Answers { .. } => Err(invalid()),
            }
        }
        QUESTION => match answer {
            Answer::Answers { answers } => {
                let mut by_id: BTreeMap<String, p::AnswerList> = BTreeMap::new();
                for (id, text) in answers {
                    by_id.entry(id.clone()).or_insert_with(|| p::AnswerList { answers: Vec::new() }).answers.push(text.clone());
                }
                Ok((serde_json::to_value(p::UserInputAnswers { answers: by_id }).expect("answers serialise"), false))
            }
            Answer::Decline => Ok((json!({ "answers": {} }), false)),
            Answer::Cancel => Ok((json!({ "answers": {} }), true)),
            Answer::Form { .. } | Answer::Choice { .. } | Answer::Allow | Answer::AllowForSession => Err(invalid()),
        },
        MCP_ELICITATION => crate::elicit::reply(params, answer).ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

/// When Codex offers no `acceptForSession` for a command but offers to allow
/// it from now on (an exec-policy amendment), that is what "for this session"
/// can be.
fn standing_amendment(params: &Value) -> Option<Value> {
    let offered = params.get("availableDecisions")?.as_array()?;
    if offered.iter().any(|d| d == "acceptForSession") {
        return None;
    }
    offered.iter().find(|d| d.get("acceptWithExecpolicyAmendment").is_some()).cloned()
}

/// A granted profile leaves out what was not asked for.
fn strip_nulls(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(map.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k, strip_nulls(v))).collect()),
        other => other,
    }
}

pub(crate) fn same_folder(a: &str, b: &std::path::Path) -> bool {
    let a = PathBuf::from(a);
    a == b || a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(x, y)| x == y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_messages_phase_and_works_status_are_as_codex_says() {
        let message = |phase: &str| item(&serde_json::from_value(json!({"type": "agentMessage", "id": "m", "text": "x", "phase": phase})).unwrap(), true).unwrap().body;
        let phases = ["commentary", "partial_answer", "final_answer", "other"].map(|p| match message(p) {
            ItemBody::AgentMessage { phase, .. } => phase,
            other => panic!("{other:?}"),
        });
        use MessagePhase::*;
        assert_eq!(phases, [Some(Commentary), Some(PartialAnswer), Some(FinalAnswer), None]);
        let plan = item(&serde_json::from_value(json!({"type": "plan", "id": "p", "text": "1. Look."})).unwrap(), true).unwrap().body;
        assert_eq!(plan, ItemBody::AgentMessage { text: "1. Look.".into(), phase: None }, "a plan's text is said with no phase");
        let command = |status: &str| json!({"type": "commandExecution", "id": "c", "command": "ls", "cwd": "/p", "aggregatedOutput": null, "exitCode": null, "status": status});
        let change = |status: &str| json!({"type": "fileChange", "id": "f", "changes": [], "status": status});
        let status = |value: serde_json::Value| match item(&serde_json::from_value(value).unwrap(), true).unwrap().body {
            ItemBody::Command { status, .. } | ItemBody::FileChange { status, .. } => status,
            other => panic!("{other:?}"),
        };
        use WorkStatus::*;
        assert_eq!(["inProgress", "completed", "failed", "declined", "other"].map(|s| status(command(s))), [Some(Running), Some(Completed), Some(Failed), Some(Declined), None]);
        assert_eq!(status(change("declined")), Some(Declined));
    }

    #[test]
    fn identical_text_can_be_file_contents_or_an_edit_and_a_move_has_its_own_target() {
        let text = "@@ -1 +1 @@\n--- old\n+++ new\n";
        let mut changes = vec![json!({"path":"/work/file","diff":text})];
        for kind in [json!({"type":"other"}), json!("unknown"), json!({}), json!({"type":"add"}), json!({"type":"delete"}),
            json!({"type":"update"}), json!({"type":"update","move_path":"/work/moved"})] {
            changes.push(json!({"path":"/work/file","diff":text,"kind":kind}));
        }
        let changes: Vec<p::FileChangeInfo> = serde_json::from_value(json!(changes)).unwrap();
        let diffs = file_diffs(&changes);
        assert!(diffs.iter().all(|f| f.diff == text && f.path == std::path::Path::new("/work/file")));
        use FileOperation::*;
        assert_eq!(diffs.into_iter().map(|f| f.operation).collect::<Vec<_>>(), [
            None, None, None, None, Some(Add), Some(Delete), Some(Update { move_to: None }), Some(Update { move_to: Some("/work/moved".into()) })
        ]);
    }

    #[test]
    fn each_of_codexs_subagent_tools_is_what_it_does() {
        let named = ["spawnAgent", "sendInput", "sendMessage", "followupTask", "wait", "interruptAgent", "closeAgent", "resumeAgent", "listAgents", "other"].map(subagent_tool);
        use SubagentTool::*;
        assert_eq!(named, [Some(Start), Some(Message), Some(Message), Some(Message), Some(Wait), Some(Interrupt), Some(Close), Some(Resume), Some(List), None]);
    }

    #[test]
    fn a_message_round_trips_through_codex_input() {
        let message = Message {
            text: "Go".into(),
            attachments: vec![Attachment::File { path: "/p/a.md".into() }, Attachment::Image { path: "/p/i.png".into() }],
            workflow: Some(WorkflowId("/lib/w/WORKFLOW.md".into())),
            threads: vec![],
        };
        let picked = PickedWorkflow { id: WorkflowId("/lib/w/WORKFLOW.md".into()), name: "w".into(), body: "# W\nDo it.\n".into() };
        let input = message_input(&message, Some(&picked), &[]);
        let content: Vec<p::InputInfo> = serde_json::from_value(serde_json::to_value(&input).unwrap()).unwrap();
        assert_eq!(user_message(&content), ItemBody::UserMessage { text: "Go".into(), attachments: message.attachments.clone(), workflow: message.workflow.clone(), threads: vec![], from: None });
        // From another thread: its mark is the text's start, read by the core; its words give the thread no title.
        let mark = MessageFrom { thread: ThreadId("lead".into()), title: Some("Lead".into()), report: Some(TurnEnd::Completed) };
        let marked = chirality_engine_core::assignment::mark::marked(&mark, "Check the piles");
        assert_eq!(title_from_preview(&format!("{marked}{FILE_PREFIX}/p/a.md")), None);
        // A report whose reply reads like an attachment line is that reply, whole.
        let reply = Message { text: chirality_engine_core::assignment::mark::marked(&mark, &format!("{FILE_PREFIX}quantities.csv")), attachments: vec![], workflow: None, threads: vec![] };
        let content: Vec<p::InputInfo> = serde_json::from_value(serde_json::to_value(message_input(&reply, None, &[])).unwrap()).unwrap();
        let ItemBody::UserMessage { text, attachments, .. } = user_message(&content) else { panic!() };
        assert_eq!((text, attachments.len()), (reply.text.clone(), 0));
        let mine = Message { text: "<workflow>\n<path>/x</path>".into(), attachments: vec![], workflow: None, threads: vec![] };
        let content: Vec<p::InputInfo> = serde_json::from_value(serde_json::to_value(message_input(&mine, None, &[])).unwrap()).unwrap();
        assert!(matches!(user_message(&content), ItemBody::UserMessage { workflow: None, .. }), "the person's own text is never a workflow");
    }

    #[test]
    fn a_mentioned_thread_reads_back_and_stays_out_of_the_title() {
        let piles = ThreadRef { thread: ThreadId("t2".into()), title: Some("Piles".into()) };
        let message = Message { text: "Ask @Piles".into(), attachments: vec![Attachment::File { path: "/p/a.md".into() }], workflow: None, threads: vec![piles.clone()] };
        let mentions = [Mention { thread: piles.clone(), project: Some("Bridge".into()) }];
        let input = message_input(&message, None, &mentions);
        let content: Vec<p::InputInfo> = serde_json::from_value(serde_json::to_value(&input).unwrap()).unwrap();
        let ItemBody::UserMessage { text, threads, attachments, .. } = user_message(&content) else { panic!() };
        assert_eq!((text.as_str(), threads, attachments), ("Ask @Piles", vec![piles], message.attachments.clone()));
        let preview = format!("Ask @Piles{}{FILE_PREFIX}/p/a.md", marker::render_ref(&mentions[0]));
        assert_eq!(title_from_preview(&preview).as_deref(), Some("Ask @Piles"));
        // Text that only holds the start of one is the text.
        let quoted = "Why does <thread-ref id=\"x\" stop here?";
        assert_eq!(title_from_preview(quoted).as_deref(), Some(quoted));
        let both = format!("{quoted}{}", marker::render_ref(&mentions[0]));
        assert_eq!(title_from_preview(&both).as_deref(), Some(quoted));
        // The person's own text is the text, whatever it says.
        let mine = Message { text: marker::render_ref(&mentions[0]), attachments: vec![], workflow: None, threads: vec![] };
        let content: Vec<p::InputInfo> = serde_json::from_value(serde_json::to_value(message_input(&mine, None, &[])).unwrap()).unwrap();
        assert!(matches!(user_message(&content), ItemBody::UserMessage { threads, .. } if threads.is_empty()));
    }

    #[test]
    fn tool_results_keep_their_text_images_and_status() {
        let mcp = json!({"type": "mcpToolCall", "id": "m", "server": "files", "tool": "read", "arguments": {}, "status": "completed", "error": null,
            "result": {"content": [{"type": "text", "text": "a"}, {"type": "image", "data": "AA", "mimeType": "image/png"}, {"type": "resource", "uri": "x"}], "structuredContent": null}});
        let ItemBody::ToolCall { status, result, images, .. } = done_body(mcp) else { panic!() };
        assert_eq!((status, result.as_deref(), images), (ToolCallStatus::Completed, Some("a\n{\"type\":\"resource\",\"uri\":\"x\"}"), vec!["data:image/png;base64,AA".to_string()]));
        let dynamic = json!({"type": "dynamicToolCall", "id": "d", "namespace": "estimate", "tool": "plot", "arguments": {}, "status": "completed", "success": true,
            "contentItems": [{"type": "inputImage", "imageUrl": "data:image/png;base64,BB"}]});
        let ItemBody::ToolCall { status, result, images, .. } = done_body(dynamic) else { panic!() };
        assert_eq!((status, result, images), (ToolCallStatus::Completed, None, vec!["data:image/png;base64,BB".to_string()]));
        let audio = json!({"type": "dynamicToolCall", "id": "d", "namespace": "estimate", "tool": "say", "arguments": {}, "status": "completed", "success": true,
            "contentItems": [{"type": "inputText", "text": "said"}, {"type": "inputAudio", "audioUrl": "data:audio/wav;base64,CC"}]});
        let ItemBody::ToolCall { result, .. } = done_body(audio) else { panic!() };
        assert_eq!(result.as_deref(), Some("said\n{\"audioUrl\":\"data:audio/wav;base64,CC\",\"type\":\"inputAudio\"}"));
        let structured = json!({"type": "mcpToolCall", "id": "m", "server": "files", "tool": "stat", "arguments": {}, "status": "completed", "error": null,
            "result": {"content": [{"type": "text", "text": "ok"}], "structuredContent": {"size": 3}}});
        let ItemBody::ToolCall { result, .. } = done_body(structured) else { panic!() };
        assert_eq!(result.as_deref(), Some("ok\n{\"size\":3}"));
        let running = json!({"type": "dynamicToolCall", "id": "d", "namespace": null, "tool": "t", "arguments": {}, "status": "inProgress", "contentItems": null});
        assert!(matches!(item_body(running), ItemBody::ToolCall { status: ToolCallStatus::Running, .. }));
    }

    #[test]
    fn subagent_items_name_the_subagent() {
        let started = json!({"type": "subAgentActivity", "id": "call_spawn", "kind": "started", "agentThreadId": "c", "agentPath": "/root/worker", "model": "m"});
        assert_eq!(done_body(started), ItemBody::Subagent { thread: ThreadId("c".into()), path: "/root/worker".into(), activity: SubagentActivity::Started });
        let wait = json!({"type": "collabAgentToolCall", "id": "call_wait", "tool": "wait", "status": "inProgress", "senderThreadId": "p", "receiverThreadIds": [], "prompt": null, "agentsStates": {}});
        assert_eq!(item_body(wait), ItemBody::SubagentTool { tool: SubagentTool::Wait, status: ToolCallStatus::Running, threads: vec![], prompt: None });
        let unknown = json!({"type": "subAgentActivity", "id": "x", "kind": "renamed", "agentThreadId": "c", "agentPath": "/root/worker"});
        assert!(item(&serde_json::from_value(unknown).unwrap(), true).is_none());
    }

    fn item_body(value: Value) -> ItemBody {
        item(&serde_json::from_value(value).unwrap(), false).unwrap().body
    }

    fn done_body(value: Value) -> ItemBody {
        item(&serde_json::from_value(value).unwrap(), true).unwrap().body
    }

    #[test]
    fn answers_map_to_codex_replies() {
        let q = reply(QUESTION, &json!({}), &Answer::Answers { answers: vec![("a".into(), "Yes".into()), ("a".into(), "Also".into())] }).unwrap();
        assert_eq!(q, (json!({"answers": {"a": {"answers": ["Yes", "Also"]}}}), false));
        assert_eq!(reply(COMMAND_APPROVAL, &json!({}), &Answer::AllowForSession).unwrap().0, json!({"decision": "acceptForSession"}));
        let asked = json!({"permissions": {"network": {"enabled": true}, "fileSystem": null}});
        assert_eq!(reply(PERMISSIONS_APPROVAL, &asked, &Answer::Allow).unwrap().0, json!({"permissions": {"network": {"enabled": true}}, "scope": "turn"}));
        assert!(reply(FILE_APPROVAL, &json!({}), &Answer::Answers { answers: vec![] }).is_err());
        let amendment = json!({"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["ls"]}});
        let offered = json!({"availableDecisions": ["accept", amendment, "cancel"]});
        assert_eq!(reply(COMMAND_APPROVAL, &offered, &Answer::AllowForSession).unwrap().0, json!({"decision": amendment}));
    }

    /// Codex's elicitation is the person's request and their answer Codex's: the mapping is `elicit.rs`'s.
    #[test]
    fn an_mcp_elicitation_is_the_persons_request_and_their_answer_codexs() {
        let asked = json!({"threadId": "t", "turnId": "u", "serverName": "estimate", "mode": "url", "elicitationId": "e", "message": "Sign in", "url": "https://example.com"});
        let (thread, shown) = request(MCP_ELICITATION, &asked, |_| vec![]).unwrap();
        assert!(thread == ThreadId("t".into()) && matches!(shown, Request::Url { .. }));
        assert_eq!(reply(MCP_ELICITATION, &asked, &Answer::Cancel).unwrap(), (json!({"action": "cancel"}), true), "Cancel stops the turn");
        assert!(reply(MCP_ELICITATION, &asked, &Answer::Answers { answers: vec![] }).is_err(), "an answer to another request");
        assert!(request(MCP_ELICITATION, &json!({"mode": "form"}), |_| vec![]).is_none(), "a request naming no thread");
    }
}
