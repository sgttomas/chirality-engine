//! The engine's public contract: every type an application sees.
//!
//! Applications read a [`Snapshot`], follow [`Event`]s to keep it current, and
//! act through [`crate::Engine`]'s methods. TypeScript bindings for these types
//! are generated (`cargo test -p chirality-engine-core export_bindings`), so an
//! interface never builds or parses engine data by hand.
//!
//! These types are ours, not any supplier's: each adapter maps its supplier's
//! protocol into them, so an application never depends on a protocol's shape,
//! and every harness is reached through the same operations.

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
    /// Where each harness is found, and how each is launched.
    pub harnesses: HarnessesConfig,
    /// Where the engine keeps its own small state (the projects list).
    pub state_dir: PathBuf,
    /// Folders searched for workflows, besides each project's own.
    pub workflow_roots: Vec<PathBuf>,
    /// The application tools offered to every harness's threads.
    pub tools: Option<AppTools>,
    /// The application's own MCP servers, which each standard session's
    /// supplier reaches directly ([`ExternalServer`]).
    pub external: Vec<ExternalServer>,
}

mod harness;
pub use harness::*;

mod app_tools;
pub use app_tools::*;

mod external;
pub use external::*;

mod settings;
mod subagent;
pub use subagent::*;
pub use settings::*;

/// Everything an interface shows, at one moment: every harness, in
/// [`Harness`] order, with its account and models, and the rest. `seq` is the
/// [`Numbered::seq`] of the last event it includes (0 before any).
/// `queued` holds the person's waiting messages in id order, absent when empty.
#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Snapshot {
    pub harnesses: Vec<HarnessState>,
    pub projects: Vec<Project>,
    pub threads: Vec<ThreadSummary>,
    pub pending: Vec<PendingRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub queued: Option<Vec<QueuedMessage>>,
    #[ts(type = "number")]
    pub seq: u64,
}

/// The person's account with a harness's supplier.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Account {
    #[default]
    Unknown,
    SignedOut,
    /// A sign-in with the supplier is under way; the person finishes it at `url`.
    SigningIn { url: String },
    /// The supplier opens and completes sign-in in the person's browser itself.
    BrowserSignIn,
    SignedIn { email: Option<String>, plan: Option<String> },
}

/// A model a harness offers, with the reasoning levels it accepts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<Effort>,
    pub default_effort: Option<Effort>,
    pub is_default: bool,
}

/// A reasoning level, as the supplier names it (`low`, `medium`, `high`, ...).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Effort(pub String);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub path: PathBuf,
}

/// A thread on its harness, as the snapshot lists it.
/// `unread`: something happened the person has not looked at yet.
/// `forked_from`: the thread this one was forked from.
/// `subagent`: set when the thread is a subagent another thread's agent started.
/// `assigned_by`: the thread whose agent assigned this one (its first message, the brief, came from there);
/// the threads a thread assigned are those that name it here.
/// `updated_at`: seconds since the Unix epoch.
/// `settings`: what its turns run with, once known.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub harness: Harness,
    pub id: ThreadId,
    pub project: ProjectId,
    pub title: Option<String>,
    pub status: ThreadStatus,
    pub unread: bool,
    pub forked_from: Option<ThreadId>,
    pub subagent: Option<Subagent>,
    pub assigned_by: Option<ThreadId>,
    #[ts(type = "number")]
    pub updated_at: i64,
    pub settings: Option<TurnSettings>,
}

/// A subagent: a thread of its own, which its parent's agent started and
/// directs. It takes no message from the person; it can be read, followed and
/// stopped like any thread, and its approvals are its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    /// The thread whose agent started it.
    pub parent: ThreadId,
    /// Its task path as the supplier gives it (`/root/worker`), the last part its name.
    pub path: String,
    /// The nickname the supplier gave it, once the engine has read or listed it.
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

/// A person's message waiting for delivery. Its id is unique within this engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct QueuedMessage {
    #[ts(type = "number")]
    pub id: u64,
    pub thread: ThreadId,
    pub message: Message,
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
    /// view is the supplier's history, which holds that and every event before it.
    /// Apply each event after it: an item the view has as done stays done,
    /// with its text whole, and text for an item it lacks begins that item.
    /// History lacks a reply still streaming, and can name the items of a turn
    /// that ended while it was read differently from its events: when a turn
    /// of the thread in view completes, read it again. Text the supplier has not kept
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
    /// Markdown. `phase` is set when the supplier says what the message is.
    AgentMessage {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        phase: Option<MessagePhase>,
    },
    Reasoning { summary: String },
    Plan { steps: Vec<PlanStep> },
    /// `status` is set when the supplier says how the work went.
    Command {
        command: String,
        cwd: PathBuf,
        output: String,
        exit_code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        status: Option<WorkStatus>,
    },
    FileChange {
        files: Vec<FileDiff>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        status: Option<WorkStatus>,
    },
    /// An MCP tool (`server` names it) or an application's tool (`server` is
    /// its namespace). `result` is its text; `images` are `data:` URLs.
    ToolCall { server: Option<String>, tool: String, arguments: String, status: ToolCallStatus, result: Option<String>, images: Vec<String> },
    WebSearch { query: String },
    /// The agent's work with a subagent: `thread` is the subagent's.
    Subagent { thread: ThreadId, path: String, activity: SubagentActivity },
    /// One of the agent's own tools for its subagents: a wait (on whichever
    /// finishes; `threads` empty), or a start that failed. The supplier gives
    /// `prompt` only for some.
    SubagentTool { tool: SubagentTool, status: ToolCallStatus, threads: Vec<ThreadId>, prompt: Option<String> },
    /// One of the harness's own subagents, started in this turn and not a
    /// thread of its own: `id` is its supplier's, `task` what it was asked,
    /// `items` what it has sent so far ([`keep_subagent_item`]'s bounds, the
    /// `omitted` oldest let go), `result` its supplier's once given.
    NativeSubagent {
        id: String,
        task: String,
        status: NativeSubagentStatus,
        items: Vec<Item>,
        #[serde(default)]
        omitted: u32,
        #[serde(default)]
        result: Option<String>,
    },
    /// The agent's work with another thread (the engine's own tools): `thread` is the other
    /// thread once known, `text` the brief or message sent.
    ThreadTool { tool: ThreadTool, thread: Option<ThreadId>, text: Option<String>, status: ToolCallStatus },
    Error { message: String },
}

/// What an agent's message is, as its supplier says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum MessagePhase {
    /// Said along the way; never the turn's reply.
    Commentary,
    PartialAnswer,
    FinalAnswer,
}

/// How a command or file change went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum WorkStatus {
    Running,
    Completed,
    Failed,
    /// Not run: its approval was declined.
    Declined,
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

/// What one of the agent's own tools for its subagents does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum SubagentTool {
    /// Starts a subagent.
    Start,
    /// Gives a subagent a message or a further task.
    Message,
    /// Waits for a subagent to finish.
    Wait,
    /// Stops a subagent's running turn.
    Interrupt,
    /// Ends a subagent.
    Close,
    /// Takes up a subagent again.
    Resume,
    /// Lists the subagents.
    List,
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

/// Something a supplier waits on the person for.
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
    /// A web page the harness asks the person to open; Allow opens it.
    Url { title: String, url: String },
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
    /// A harness changed: its installation, runtime, account or models.
    Harness { state: HarnessState },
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
    /// The person's message is waiting for a turn of its own.
    Queued { queued: QueuedMessage },
    /// No longer waiting, whether delivered or dropped. The turn's user item shows delivery.
    Dequeued {
        #[ts(type = "number")]
        id: u64,
    },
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
    /// The harness's supplier is not running, so nothing reached it.
    #[error("{} is not running: {message}", harness.name())]
    Unavailable { harness: Harness, message: String },
    /// The supplier refused or failed the call, in its own words.
    #[error("{message}")]
    Supplier { harness: Harness, message: String },
    #[error("not found: {what}")]
    NotFound { what: String },
    #[error("{message}")]
    Invalid { message: String },
    /// The thread's harness does not declare the action; nothing reached its supplier.
    #[error("{message}")]
    Unsupported { harness: Harness, action: HarnessAction, message: String },
    /// The harness does not declare `externalMcpAuth`, and the session would
    /// have an authenticated external server: no header was asked for and
    /// nothing reached its supplier.
    #[error("{message}")]
    ExternalAuthUnsupported { harness: Harness, namespace: String, message: String },
    /// No level of the harness is known to grant nothing beyond `ceiling`,
    /// the access of the thread that assigned it: no thread was started.
    #[error("{message}")]
    AccessCeiling { harness: Harness, ceiling: Access, message: String },
}

impl EngineError {
    pub fn external_auth_unsupported(harness: Harness, namespace: &str) -> EngineError {
        let message = format!("{} cannot be given the {namespace} server's header.", harness.name());
        EngineError::ExternalAuthUnsupported { harness, namespace: namespace.into(), message }
    }

    pub fn access_ceiling(harness: Harness, ceiling: Access) -> EngineError {
        let message = format!("{} has no access level known to stay within the assigning thread's.", harness.name());
        EngineError::AccessCeiling { harness, ceiling, message }
    }

    pub fn unsupported(harness: Harness, action: HarnessAction) -> EngineError {
        let message = format!("{} does not offer {}.", harness.name(), action.name());
        EngineError::Unsupported { harness, action, message }
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;
