//! A user-installed Claude Code binary. Its programmatic CLI owns authentication,
//! tool execution and the session store. Each thread resumes its exact native UUID.
pub mod contained;
mod history;
mod mcp;
mod options;
mod permissions;
mod projection;
mod subagents;
mod turns;
#[cfg(test)]
mod order_tests;
reached! {
    mod access;
}
pub mod wire;

use serde_json::json;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::task::AbortHandle;
use uuid::Uuid;

use super::{NativeSession, NativeThread, Selections, TurnOutput, invalid};
use subagents::Subagents;
use history::Cuts;
use crate::api::*;
use crate::frames::Frames;
use super::start::{Servers, Start};
use crate::external::Wired;
use crate::mcp::Endpoint;
use options::Options;
use projection::CatalogNames;
pub use wire::Begin;
use wire::{Connection, Frame};

struct Session {
    id: String,
    conn: Connection,
    catalog_names: Option<CatalogNames>,
    options: Mutex<Options>,
    launch: access::Launch,
    history: Mutex<Vec<Turn>>,
    /// Where a fork through each turn is cut.
    cuts: Mutex<Cuts>,
    awaiting_first_init: AtomicBool,
    /// For a fork, set once Claude Code has begun its first turn, and so keeps it.
    kept: Option<Arc<AtomicBool>>,
    interrupted: Arc<AtomicBool>,
    /// Its turns' subagents, which go on after the turn that started them.
    subagents: Arc<Mutex<Subagents>>,
    /// The task answering each of Claude Code's requests, in a turn or between
    /// turns, by its request id, with the number it was begun as.
    handlers: Mutex<HashMap<String, (u64, AbortHandle)>>,
    /// Requests Claude Code withdrew before they were taken in, newest last.
    withdrawn: Mutex<std::collections::VecDeque<String>>,
    generation: AtomicU64,
    me: Weak<Session>,
}

impl Drop for Session {
    /// A request still waiting on the person ends with its session.
    fn drop(&mut self) {
        for (_, (_, task)) in self.handlers.get_mut().unwrap().drain() {
            task.abort();
        }
    }
}

/// A session forked from another at a message, which Claude Code keeps only
/// once it is sent a message: until then it is this.
pub struct Fork {
    /// The session forked.
    pub from: String,
    /// The message its conversation ends with.
    pub at: String,
    /// The forked session's turns up to and including that message's, with
    /// their cuts; none for a fork from before a restart, which are read from its source.
    pub held: Option<(Vec<Turn>, Cuts)>,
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
    mode: impl Into<access::Launch>,
) -> Result<Arc<dyn NativeSession>> {
    let mode = mode.into();
    let (id, held) = prepare(project, resume, fork, start.new_session()).await?;
    let thread = ThreadId(format!("{}:{id}", Harness::ClaudeCode.prefix()));
    crate::external::refuse(servers.external, Harness::ClaudeCode, super::port::capabilities(Harness::ClaudeCode).external_mcp_auth)?;
    let external = crate::external::issue(servers.external, Harness::ClaudeCode, &project.id, Some(&thread), None).await?;
    let initialized = servers.endpoint.is_some() || !external.is_empty();
    let begin = begin(fork, resume);
    let frames = start.frames(|launch| wire::launch(launch, &project.path, &id, begin, initialized, approved, mode))?;
    let fresh = !matches!(begin, Begin::Resume);
    session(frames, id, held, fresh, servers.endpoint, &external, mode).await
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
        let (history, cuts) = match &fork.held {
            Some(held) => held.clone(),
            None => through(read(project, &fork.from).await?, &fork.at)?,
        };
        return Ok((id, Held { history, cuts, kept: Some(fork.kept.clone()) }));
    }
    let (history, cuts) = if resume.is_some() { read(project, &id).await? } else { Default::default() };
    Ok((id, Held { history, cuts, kept: None }))
}

/// The session `id`'s history, as Claude Code keeps it for `project`.
async fn read(project: &Project, id: &str) -> Result<(Vec<Turn>, Cuts)> {
    let (path, id) = (project.path.clone(), id.to_owned());
    tokio::task::spawn_blocking(move || history::read(&path, &id)).await.map_err(invalid)?
}

/// `turns` up to and including the one cut at the message `at`, with their cuts.
fn through((mut turns, cuts): (Vec<Turn>, Cuts), at: &str) -> Result<(Vec<Turn>, Cuts)> {
    let end = turns.iter().position(|t| cuts.get(&t.id).is_some_and(|cut| cut == at)).ok_or_else(|| invalid("The conversation this thread was forked from no longer holds where it was forked."))?;
    turns.truncate(end + 1);
    let cuts = cuts.into_iter().filter(|(turn, _)| turns.iter().any(|t| &t.id == turn)).collect();
    Ok((turns, cuts))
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
    session(frames, id, Held { history, cuts: Cuts::new(), kept: None }, fresh, endpoint, external, policy.into()).await
}

async fn session(
    frames: Frames,
    id: String,
    held: Held,
    fresh: bool,
    endpoint: Option<&Endpoint>,
    external: &[Wired],
    launch: access::Launch,
) -> Result<Arc<dyn NativeSession>> {
    let policy = launch.policy();
    let Held { mut history, cuts, kept } = held;
    let conn = Connection::over(frames, &id);
    let between = conn.between();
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
    let options = match Options::new(reply, policy) {
        Ok(options) => Mutex::new(options),
        Err(error) => {
            conn.close().await;
            return Err(error);
        }
    };
    let session = Arc::new_cyclic(|me| Session {
        me: me.clone(),
        handlers: Mutex::default(),
        withdrawn: Mutex::default(),
        generation: AtomicU64::new(0),
        id,
        options,
        launch,
        conn,
        catalog_names,
        history: Mutex::new(history),
        cuts: Mutex::new(cuts),
        awaiting_first_init: AtomicBool::new(fresh),
        kept,
        interrupted: Arc::new(AtomicBool::new(false)),
        subagents: Arc::default(),
    });
    tokio::spawn(turns::between(Arc::downgrade(&session), between));
    Ok(session)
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
    fn confirmed_options(&self) -> Option<Vec<HarnessOption>> {
        let options = self.options.lock().unwrap();
        options.confirmed().then(|| options.view())
    }
    fn allows_full_access(&self) -> bool {
        self.launch == access::Launch::AllowBypass
    }
    fn can_reopen(&self) -> bool {
        self.conn.state.lock().unwrap().turn.is_none()
            && self.handlers.lock().unwrap().is_empty()
            && !self.subagents.lock().unwrap().any_running()
    }
    fn full_access(&self, thread: &ThreadId, turn: &TurnId, project: &ProjectId) -> bool {
        self.allows_full_access() && self.alive() && self.conn.full_access(turn)
            && self.options.lock().unwrap().full_access()
            && self.conn.thread().and_then(|t| t.tools).is_some_and(|tools| tools.active(thread, turn, project))
    }
    async fn configure(&self, settings: Selections) -> Result<Vec<HarnessOption>> {
        if super::selections::bypass(&settings) && !self.allows_full_access() {
            return Err(invalid("This Claude Code session cannot select full access."));
        }
        let mut values: Vec<_> = settings.into_iter().collect();
        values.sort_by_key(|(key, _)| key != "model");
        for (key, value) in values {
            let mut next = self.options.lock().unwrap().clone();
            let result = next.set(&self.conn, &key, &value).await;
            *self.options.lock().unwrap() = next;
            if let Err(error) = result {
                if key == access::OPTION && self.allows_full_access() {
                    self.conn.fail(error.clone()).await;
                }
                return Err(error);
            }
        }
        Ok(self.options())
    }
    async fn prompt(&self, input: String, settings: Selections, out: TurnOutput) -> Result<TurnState> {
        self.configure(settings).await?;
        let prompt_id = Uuid::new_v4().to_string();
        let rx = self.conn.turn_of(&prompt_id, Some(out.turn_id().clone()))?;
        self.write_prompt(input, prompt_id, rx, out).await
    }
    fn reserve(self: Arc<Self>, turn: &TurnId, input: String) -> Option<super::adapter::PreparedPrompt> {
        let prompt = Uuid::new_v4().to_string();
        let rx = self.conn.reserve(&prompt, turn, || {
            self.handlers.try_lock().is_ok_and(|requests| requests.is_empty())
                && self.subagents.try_lock().is_ok_and(|tasks| !tasks.any_running())
        })?;
        Some(Box::new(move |out| Box::pin(async move { self.write_prompt(input, prompt, rx, out).await })))
    }
    fn hosted(&self, thread: NativeThread, turn: &TurnId) -> Result<Option<crate::mcp::TurnLease>> {
        self.conn.hosted(thread, turn);
        Ok(None)
    }
    fn withdraw_tools(&self, turn: Option<&TurnId>) {
        self.conn.withdraw_tools(turn);
    }
    async fn stop_subagent(&self, task: &str) -> Result<()> {
        if !self.subagents.lock().unwrap().running(task) {
            return Err(invalid("That subagent is not running."));
        }
        self.conn.control(json!({"subtype":"stop_task","task_id":task}), None).await?;
        Ok(())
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
    async fn write_prompt(
        &self, input: String, prompt_id: String, rx: tokio::sync::mpsc::Receiver<Result<wire::TurnFrame>>, out: TurnOutput,
    ) -> Result<TurnState> {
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
        self.run(rx, &out).await
    }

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
            return Ok(TurnState::Failed { message: failure_message(message) });
        }
        Ok(TurnState::Completed)
    }
}

fn failure_message(message: String) -> String {
    if message.starts_with("Failed to authenticate:") && message.contains("claude auth login") {
        "Sign in to Claude Code in Harnesses, then try again.".into()
    } else if message.starts_with("Not logged in") && message.contains("/login") {
        "Not logged in. Sign in to Claude Code in Harnesses, then try again.".into()
    } else {
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_logins_point_to_the_suppliers_sign_in() {
        let expired = "Failed to authenticate: this login reached its time limit and cannot be renewed. Run claude auth login to sign in again";
        assert_eq!(failure_message(expired.into()), "Sign in to Claude Code in Harnesses, then try again.");
        assert_eq!(failure_message("Not logged in · Please run /login".into()), "Not logged in. Sign in to Claude Code in Harnesses, then try again.");
        assert_eq!(failure_message("Failed to authenticate: invalid API key".into()), "Failed to authenticate: invalid API key");
    }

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
        let fork = Fork { from: "source".into(), at: "message".into(), held: None, kept: Arc::default() };
        assert!(matches!(begin(Some(&fork), Some("fork")), Begin::Fork { from: "source", at: "message" }));
        assert!(matches!(begin(None, Some("kept")), Begin::Resume));
        assert!(matches!(begin(None, None), Begin::New));
    }

    #[test]
    fn a_fork_read_again_holds_its_source_through_the_turn_cut_where_it_was_forked() {
        let turn = |id: &str| Turn { id: TurnId(id.into()), items: Vec::new(), state: TurnState::Completed };
        let cuts = Cuts::from([(TurnId("one".into()), "m1".into()), (TurnId("two".into()), "m2".into())]);
        let (turns, cuts) = through((vec![turn("one"), turn("two")], cuts.clone()), "m1").unwrap();
        assert_eq!((turns, cuts.len()), (vec![turn("one")], 1));
        assert_eq!(through((vec![turn("one")], Cuts::new()), "m1").err(), Some(invalid("The conversation this thread was forked from no longer holds where it was forked.")));
    }
}
