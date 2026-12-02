//! The engine's public contract: every type an application sees.
//!
//! Applications read a [`Snapshot`], follow [`Event`]s to keep it current, and
//! act through [`crate::Engine`]'s methods. TypeScript bindings for these types
//! are generated (`cargo test -p chirality-engine export_bindings`), so an
//! interface never builds or parses engine data by hand.
//!
//! These types are ours, not Codex's: the engine maps the app-server protocol
//! into them, so an application never depends on the protocol's shape.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

macro_rules! id {
    ($($name:ident),*) => {$(
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub struct $name(pub String);
    )*};
}
id!(ProjectId, ThreadId, TurnId, ItemId, RequestId, WorkflowId);

/// How the engine is set up by the application that embeds it.
#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// The pinned `codex` binary.
    pub codex_bin: PathBuf,
    /// The Codex home; `None` uses the person's own (`$CODEX_HOME` or `~/.codex`).
    pub codex_home: Option<PathBuf>,
    /// Where the engine keeps its own small state (the projects list).
    pub state_dir: PathBuf,
    /// Folders searched for workflows, besides each project's own.
    pub workflow_roots: Vec<PathBuf>,
    /// Extra `-c key=value` settings passed to `codex app-server`.
    pub codex_settings: Vec<String>,
    /// The application's own tools, given to the agent in every thread the engine starts,
    /// beside the engine's own for working with other threads (namespace `chirality`).
    pub tools: Option<AppTools>,
}

mod harness;
pub use harness::*;

mod app_tools;
pub use app_tools::*;

/// Everything an interface shows, at one moment.
#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Snapshot {
    /// Additional harnesses configured by the host application.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub harnesses: Option<Vec<Harness>>,
    #[serde(default, rename = "harnessCapabilities", skip_serializing_if = "Option::is_none")]
    #[ts(optional, rename = "harnessCapabilities")]
    pub harness_capabilities: Option<std::collections::BTreeMap<Harness, Vec<HarnessAction>>>,
    pub codex: CodexStatus,
    pub account: Account,
    pub models: Vec<Model>,
    pub projects: Vec<Project>,
    pub threads: Vec<ThreadSummary>,
    pub pending: Vec<PendingRequest>,
    /// The [`Numbered::seq`] of the last event it includes (0 before any).
    #[ts(type = "number")]
    pub seq: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CodexStatus {
    #[default]
    Starting,
    Ready { version: String },
    Failed { message: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Account {
    #[default]
    Unknown,
    SignedOut,
    /// A ChatGPT sign-in is under way; the person finishes it at `url`.
    SigningIn { url: String },
    SignedIn { email: Option<String>, plan: Option<String> },
}

/// A model Codex offers, with the reasoning levels it accepts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<Effort>,
    pub default_effort: Option<Effort>,
    pub is_default: bool,
}

/// A reasoning level, as Codex names it (`low`, `medium`, `high`, `xhigh`, ...).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Effort(pub String);

/// Codex's own access levels, nothing added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    /// Read-only sandbox; asks before anything else.
    ReadOnly,
    /// Writes inside the project; asks before going further.
    #[default]
    Ask,
    /// No sandbox, no asking.
    FullAccess,
}

/// What a turn runs with. Sent on every turn, so a thread can change them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TurnSettings {
    pub model: String,
    pub effort: Option<Effort>,
    pub access: Access,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    /// Absent on existing Codex threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub harness: Option<Harness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub harness_settings: Option<HarnessSettings>,
    pub id: ThreadId,
    pub project: ProjectId,
    pub title: Option<String>,
    pub status: ThreadStatus,
    /// Something happened the person has not looked at yet.
    pub unread: bool,
    /// The thread this one was forked from.
    pub forked_from: Option<ThreadId>,
    /// Set when the thread is a subagent another thread's agent started.
    pub subagent: Option<Subagent>,
    /// The thread whose agent assigned this one (its first message, the brief, came from there).
    /// The threads a thread assigned are those that name it here.
    pub assigned_by: Option<ThreadId>,
    /// Seconds since the Unix epoch.
    #[ts(type = "number")]
    pub updated_at: i64,
    pub settings: Option<TurnSettings>,
}

/// A subagent: a thread of its own, which its parent's agent started and
/// directs. Codex takes no message from the person for it; it can be read,
/// followed and stopped like any thread, and its approvals are its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    /// The thread whose agent started it.
    pub parent: ThreadId,
    /// Its task path as Codex gives it (`/root/worker`), the last part its name.
    pub path: String,
    /// The nickname Codex gave it, once the engine has read or listed it.
    pub nickname: Option<String>,
}

/// One status per thread, highest first: what the person most needs to know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ThreadStatus {
    NeedsApproval,
    NeedsAnswer,
    Working,
    Failed { message: String },
    Idle,
}

/// What the person sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// A workflow the agent is to follow, from [`Workflow::id`].
    pub workflow: Option<WorkflowId>,
    /// Threads the message mentions, so the agent can reach them.
    pub threads: Vec<ThreadRef>,
}

/// A thread a message mentions: its id, and its title when it was mentioned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRef {
    pub thread: ThreadId,
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Attachment {
    Image { path: PathBuf },
    /// A file in or outside the project, referenced so the agent reads it.
    File { path: PathBuf },
}

/// A thread's full contents, for showing it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    pub summary: ThreadSummary,
    pub turns: Vec<Turn>,
    /// The [`Numbered::seq`] of the last event before the read began: the
    /// view is Codex's history, which holds that and every event before it.
    /// Apply each event after it: an item the view has as done stays done,
    /// with its text whole, and text for an item it lacks begins that item.
    /// History lacks a reply still streaming, and can name the items of a turn
    /// that ended while it was read differently from its events: when a turn
    /// of the thread in view completes, read it again. Text Codex has not kept
    /// (of a reply a Stop cut short) is in no read: a stopped turn's view keeps
    /// it until the thread is read again later.
    #[ts(type = "number")]
    pub seq: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: TurnId,
    pub items: Vec<Item>,
    pub state: TurnState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TurnState {
    Running,
    Completed,
    Interrupted,
    Failed { message: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: ItemId,
    pub body: ItemBody,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ItemBody {
    /// `from` is set when another thread's agent sent it, not the person; `threads` are the threads it mentions.
    UserMessage { text: String, attachments: Vec<Attachment>, workflow: Option<WorkflowId>, threads: Vec<ThreadRef>, from: Option<MessageFrom> },
    /// Markdown.
    AgentMessage { text: String },
    Reasoning { summary: String },
    Plan { steps: Vec<PlanStep> },
    Command { command: String, cwd: PathBuf, output: String, exit_code: Option<i32> },
    FileChange { files: Vec<FileDiff> },
    /// An MCP tool (`server` names it) or an application's tool (`server` is
    /// its namespace). `result` is its text; `images` are `data:` URLs.
    ToolCall { server: Option<String>, tool: String, arguments: String, status: ToolCallStatus, result: Option<String>, images: Vec<String> },
    WebSearch { query: String },
    /// The agent's work with a subagent: `thread` is the subagent's.
    Subagent { thread: ThreadId, path: String, activity: SubagentActivity },
    /// One of the agent's own tools for its subagents: a wait (on whichever
    /// finishes; `threads` empty), or a start that failed. Codex gives
    /// `prompt` only for some.
    SubagentTool { tool: SubagentTool, status: ToolCallStatus, threads: Vec<ThreadId>, prompt: Option<String> },
    /// The agent's work with another thread (the engine's own tools): `thread` is the other
    /// thread once known, `text` the brief or message sent.
    ThreadTool { tool: ThreadTool, thread: Option<ThreadId>, text: Option<String>, status: ToolCallStatus },
    Error { message: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum SubagentActivity {
    Started,
    /// Sent a message, or a further task.
    Messaged,
    Interrupted,
    /// Ended a turn; its answer is the subagent's last message.
    Finished,
}

/// The agent's subagent tools, as Codex names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum SubagentTool {
    SpawnAgent,
    SendInput,
    ResumeAgent,
    Wait,
    CloseAgent,
    SendMessage,
    FollowupTask,
    InterruptAgent,
    ListAgents,
}

/// The thread another thread's message came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct MessageFrom {
    pub thread: ThreadId,
    /// Its title when it sent the message.
    pub title: Option<String>,
    /// Set when the message reports how a turn the receiving thread gave it ended; the text is
    /// that turn's last reply.
    pub report: Option<TurnEnd>,
}

/// How a reported turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum TurnEnd {
    Completed,
    Stopped,
    Failed,
}

/// The engine's tools for working with other threads (namespace `chirality`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ThreadTool {
    /// Started a thread with a brief.
    Assign,
    /// Sent a message to a thread.
    Message,
    /// Listed the threads it can address.
    Threads,
    /// Ended an assignment it made.
    Close,
    /// Read another thread, without waking it.
    Read,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ToolCallStatus {
    Running,
    Completed,
    /// The tool failed, or the call was cancelled before it answered.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub text: String,
    pub status: PlanStepStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum PlanStepStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub path: PathBuf,
    /// Unified diff.
    pub diff: String,
}

/// Something Codex waits on the person for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PendingRequest {
    pub id: RequestId,
    pub thread: ThreadId,
    pub request: Request,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    Form { title: String, fields: Vec<FormField> },
    Choice { title: String, detail: Option<String>, options: Vec<HarnessChoice> },
    Command { command: String, cwd: PathBuf, reason: Option<String> },
    FileChange { files: Vec<FileDiff>, reason: Option<String> },
    Permissions { reason: Option<String> },
    Question { questions: Vec<Question> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub header: Option<String>,
    pub text: String,
    pub options: Vec<String>,
    /// The person may write their own answer.
    pub free_text: bool,
}

/// The person's answer to a [`PendingRequest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Answer {
    Form { values: std::collections::BTreeMap<String, FormValue> },
    Choice { id: String },
    Allow,
    AllowForSession,
    Decline,
    /// Decline and stop the turn.
    Cancel,
    /// One entry per question answered, by [`Question::id`].
    Answers { answers: Vec<(String, String)> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Workflow {
    pub id: WorkflowId,
    pub name: String,
    pub summary: String,
    /// Where it was found: a workflow root, or the project's own.
    pub source: String,
    pub path: PathBuf,
}

/// A workflow's metadata and full `WORKFLOW.md` text from one read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDocument {
    pub workflow: Workflow,
    pub body: String,
}

/// A change to the [`Snapshot`] or to a thread being shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    Codex { status: CodexStatus },
    Account { account: Account },
    Models { models: Vec<Model> },
    Projects { projects: Vec<Project> },
    Thread { thread: ThreadSummary },
    ThreadRemoved { thread: ThreadId },
    TurnStarted { thread: ThreadId, turn: TurnId },
    TurnEnded { thread: ThreadId, turn: TurnId, state: TurnState },
    /// An item appeared or changed; the whole item, so no state is lost.
    Item { thread: ThreadId, turn: TurnId, item: Item },
    /// Text appended to an item while it streams; `kind` is what the text is,
    /// so a view that does not have the item yet can begin it.
    ItemDelta { thread: ThreadId, turn: TurnId, item: ItemId, kind: TextKind, text: String },
    Pending { request: PendingRequest },
    Resolved { request: RequestId },
}

/// What streamed text extends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum TextKind {
    /// An agent message's text.
    AgentMessage,
    /// A reasoning summary.
    Reasoning,
    /// A command's output.
    Command,
    /// A plan's text, which the plan's steps replace.
    Plan,
}

/// An [`Event`] with its place in the engine's stream: numbered from 1, each
/// one more than the one before. A gap means events were missed: read the
/// snapshot (and any thread shown) again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Numbered {
    #[ts(type = "number")]
    pub seq: u64,
    pub event: Event,
}

/// Why an engine call failed, in words an interface can show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, thiserror::Error)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EngineError {
    #[error("Codex is not running: {message}")]
    CodexUnavailable { message: String },
    #[error("{message}")]
    Codex { message: String },
    #[error("not found: {what}")]
    NotFound { what: String },
    #[error("{message}")]
    Invalid { message: String },
}

pub type Result<T> = std::result::Result<T, EngineError>;
