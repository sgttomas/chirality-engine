//! The harness ports (`IF-13`): the only way the core reaches a harness.
//! [`HarnessAdapter`] carries a harness's sessions and its supplier's
//! requests; the adapter hands every change back through its
//! [`crate::sink::EventSink`]. [`HarnessInstalls`] carries install state and
//! lifecycle operations only: launches come from the launcher seam the
//! assembly wires, never from it.

#![deny(clippy::await_holding_lock)]

use async_trait::async_trait;

use crate::api::*;
use crate::sink::Fence;

/// What a thread's supplier holds of it. Unless fenced, the core reads its
/// own number before it asks, and every event after that number is applied over this.
#[derive(Debug, PartialEq)]
pub enum History {
    Turns(Vec<Turn>),
    /// Turns read in the same step as `fence` was taken: every event they
    /// hold is before it, and every one they lack after it.
    Fenced { turns: Vec<Turn>, fence: Fence },
    /// The supplier has not kept the thread yet: no turns, and every event
    /// about it is after the core's number before it first told of the
    /// thread. Tests name another number in `since`; no adapter can.
    Unkept {
        #[cfg(any(test, feature = "testkit"))]
        since: Option<u64>,
    },
}

impl History {
    /// The number a test names for an unkept thread; none outside tests.
    pub fn named_since(&self) -> Option<u64> {
        match self {
            #[cfg(any(test, feature = "testkit"))]
            History::Unkept { since } => *since,
            _ => None,
        }
    }
}

/// Some of a thread's turns, newest first, and where the older ones go on.
#[derive(Debug, Default, PartialEq)]
pub struct TurnsPage {
    pub turns: Vec<Turn>,
    /// The page after this one, in the supplier's own words; none when this is the last.
    pub next: Option<String>,
}

pub fn unavailable() -> EngineError {
    EngineError::Invalid { message: "This action is unavailable for this harness.".into() }
}

/// The ceiling of a tool caller. A grant tied to a running turn is checked
/// again after an assigned session's handshake, before its first message.
pub struct AssignmentCeiling {
    pub level: Access,
    pub active: Option<Box<dyn Fn() -> bool + Send + Sync>>,
}

impl From<Access> for AssignmentCeiling {
    fn from(level: Access) -> Self {
        Self { level, active: None }
    }
}

impl AssignmentCeiling {
    pub fn check(&self, target: Harness) -> Result<()> {
        if self.active.as_ref().is_some_and(|active| !active()) {
            return Err(EngineError::access_ceiling(target, Access::Unknown));
        }
        Ok(())
    }
}

/// One harness beneath the core. An action its supplier does not offer is
/// refused as unavailable; the adapter never makes up what its supplier does
/// not do. A supplier's request reaches the person through the sink, and the
/// person's answer reaches the supplier as given.
#[async_trait]
pub trait HarnessAdapter: Send + Sync {
    fn harness(&self) -> Harness;

    /// What its threads offer: only what its supplier offers at its Tested
    /// Version and the adapter carries out end to end. The core forwards no
    /// other action.
    fn capabilities(&self) -> HarnessCapabilities;

    /// Starts the supplier ahead of a call that needs it.
    async fn start(&self) -> Result<()> {
        Ok(())
    }

    /// A new thread in `project`, with its first message.
    async fn open(&self, project: &ProjectId, message: Message, settings: TurnSettings) -> Result<ThreadId>;

    /// A message to a thread: a new turn, or for a supplier that takes it, the running turn steered.
    async fn prompt(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()>;

    /// Check again at the supplier boundary. A refusal leaves no prompt or
    /// settings change behind. Only an accepted start carries a turn ID.
    async fn try_start_turn(&self, _project: &ProjectId, _thread: &ThreadId, _message: Message, _settings: TurnSettings) -> Result<TurnAdmission> {
        Err(unavailable())
    }

    /// A message to the running turn only.
    async fn steer(&self, _thread: &ThreadId, _message: Message, _settings: TurnSettings) -> Result<()> {
        Err(unavailable())
    }

    async fn interrupt(&self, thread: &ThreadId) -> Result<()>;

    /// Stops `subagent`, one of the harness's own subagents in `thread`, by its
    /// supplier's id; the turn it is in goes on.
    async fn stop_subagent(&self, _thread: &ThreadId, _subagent: &str) -> Result<()> {
        Err(unavailable())
    }

    async fn fork(&self, _thread: &ThreadId, _through: &TurnId) -> Result<ThreadId> {
        Err(unavailable())
    }

    async fn revert(&self, _thread: &ThreadId, _from: &TurnId) -> Result<()> {
        Err(unavailable())
    }

    async fn rename(&self, _thread: &ThreadId, _title: String) -> Result<()> {
        Err(unavailable())
    }

    /// Ends the thread with its supplier; it leaves the snapshot.
    async fn close(&self, _thread: &ThreadId) -> Result<()> {
        Err(unavailable())
    }

    async fn history(&self, thread: &ThreadId) -> Result<History>;

    /// The thread's turns newest first, from `page` (a `next` an earlier
    /// page gave), for a reader who wants only the latest. Nothing changes
    /// about the thread. One page of the whole history, unless the supplier
    /// reads its history a page at a time.
    async fn turns(&self, thread: &ThreadId, _page: Option<String>) -> Result<TurnsPage> {
        let turns = match self.history(thread).await? {
            History::Turns(turns) | History::Fenced { turns, .. } => turns,
            History::Unkept { .. } => Vec::new(),
        };
        Ok(TurnsPage { turns: turns.into_iter().rev().collect(), next: None })
    }

    /// The person's answer to a request the adapter told of, unaltered.
    async fn answer(&self, request: &RequestId, answer: Answer) -> Result<()>;

    /// The person has looked at the thread.
    fn mark_read(&self, thread: &ThreadId);

    /// The models and settings the supplier offers, with `settings`' selections applied if given.
    async fn options(&self, project: &ProjectId, thread: Option<&ThreadId>, settings: Option<TurnSettings>) -> Result<Vec<HarnessOption>>;

    /// The projects as the core has them now.
    fn projects_changed(&self, projects: &[Project]);

    /// This harness's threads in a project the engine starts with or has
    /// just added, as the core's routing index recorded them, newest first;
    /// told before [`HarnessAdapter::project_added`]. The adapter takes them
    /// in; besides them, it takes in only the threads the engine makes and
    /// its supplier's subagents of those, never another client's.
    fn recorded(&self, threads: Vec<ThreadSummary>);

    /// The points its threads in a project were forked at that its supplier
    /// has not made yet, as the routing index recorded them; told after
    /// [`HarnessAdapter::recorded`].
    fn forks(&self, _forks: Vec<(ThreadId, crate::sink::ForkPoint)>) {}


    /// A project was added: its threads are taken in.
    async fn project_added(&self, project: &Project) -> Result<()>;

    /// A project was removed: its threads leave the snapshot and its sessions end.
    async fn project_removed(&self, project: &ProjectId);

    /// Signs the person in with the supplier's own account flow.
    async fn sign_in(&self) -> Result<()> {
        Err(unavailable())
    }

    async fn cancel_sign_in(&self) -> Result<()> {
        Err(unavailable())
    }

    async fn sign_out(&self) -> Result<()> {
        Err(unavailable())
    }

    /// Moves to the active version where the supplier needs a restart for it.
    async fn apply_update(&self) -> Result<()> {
        Ok(())
    }

    /// Ends the supplier and what the adapter started, once; every caller
    /// returns when that is done.
    async fn shutdown(&self) {}

    /// The highest access a thread assigned by `assigner` may start with: the
    /// assigner's own, where the adapter knows it.
    fn access_ceiling(&self, _assigner: &ThreadId) -> Option<Access> {
        None
    }

    /// A thread opened as by [`HarnessAdapter::open`] for an assigner whose
    /// access is `ceiling`: it starts at a level of this harness's own that
    /// grants nothing `ceiling` does not, whatever `settings` select, and
    /// rises only through the harness's own request to the person. Where the
    /// harness has no such level it is refused, with nothing started.
    async fn open_bounded(&self, _project: &ProjectId, _message: Message, _settings: TurnSettings, ceiling: Access) -> Result<ThreadId> {
        Err(EngineError::access_ceiling(self.harness(), ceiling))
    }

    /// Selections safe to reuse on a message or report from another thread.
    fn delivery_settings(&self, saved: TurnSettings) -> TurnSettings {
        saved
    }

    /// The ceiling of this call, with any live grant bound to its caller.
    fn assignment_ceiling(&self, call: &ToolCall) -> AssignmentCeiling {
        self.access_ceiling(&call.thread).unwrap_or(Access::Unknown).into()
    }

    async fn open_assigned(&self, project: &ProjectId, message: Message, settings: TurnSettings, ceiling: AssignmentCeiling) -> Result<ThreadId> {
        ceiling.check(self.harness())?;
        self.open_bounded(project, message, settings, ceiling.level).await
    }

    /// The thread a subagent's tool calls are made for: its root caller.
    fn subagent_caller(&self, _thread: &ThreadId) -> Option<ThreadId> {
        None
    }
}

/// Install state and lifecycle operations of the managed harnesses.
#[async_trait]
pub trait HarnessInstalls: Send + Sync {
    /// The harness's state as the snapshot shows it.
    fn state(&self, harness: Harness) -> HarnessState;
    async fn check_updates(&self) -> Result<()>;
    async fn install(&self, harness: Harness, update: bool) -> Result<()>;
    async fn cancel(&self, harness: Harness) -> Result<()>;
    async fn rollback(&self, harness: Harness) -> Result<()>;
}

/// The harness a thread belongs to: a session harness's thread is named
/// `<harness>:<its session>`, and any other thread is Codex's.
pub fn owner(thread: &ThreadId) -> Harness {
    let prefix = thread.0.split_once(':').map(|(prefix, _)| prefix);
    Harness::ALL.into_iter().filter(|h| *h != Harness::Codex).find(|h| Some(h.prefix()) == prefix).unwrap_or(Harness::Codex)
}

impl Harness {
    /// The part before `:` of a session harness's thread id.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::ClaudeCode => "claudeCode",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_belongs_to_the_harness_its_name_says() {
        let id = |s: &str| ThreadId(s.into());
        assert_eq!(owner(&id("claudeCode:abc")), Harness::ClaudeCode);
        assert_eq!(owner(&id("antigravity:abc")), Harness::Antigravity);
        assert_eq!(owner(&id("019a-thread")), Harness::Codex);
        assert_eq!(owner(&id("other:abc")), Harness::Codex);
    }
}
