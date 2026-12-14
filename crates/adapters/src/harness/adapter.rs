//! Supplier implementations own their child, prompts, native history and wire messages.
use std::sync::Arc;

use super::Selections;
use super::output::{Host, TurnOutput};
use crate::api::*;
use crate::mcp::{Bridge, TurnLease};

/// The thread a session runs for, as a turn its supplier begins by itself
/// and a request it makes between turns need it.
#[derive(Clone)]
pub struct NativeThread {
    pub host: Host,
    /// Its session's tool endpoint, and the project its calls are made in.
    pub tools: Option<Arc<Bridge>>,
    pub project: ProjectId,
}

impl NativeThread {
    pub(super) fn lease(&self, turn: &TurnId) -> Result<Option<TurnLease>> {
        self.tools.as_ref().map(|tools| tools.begin(self.host.thread().clone(), turn.clone(), self.project.clone())).transpose()
    }
}

/// A prompt reserved at the transport before its turn is published.
pub type PreparedPrompt = Box<dyn FnOnce(TurnOutput) -> std::pin::Pin<Box<dyn Future<Output = Result<TurnState>> + Send>> + Send>;

#[async_trait::async_trait]
pub trait NativeSession: Send + Sync + 'static {
    fn alive(&self) -> bool;
    /// Resolves once the session's process has ended and been reaped.
    fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::pending())
    }
    fn id(&self) -> &str;
    fn options(&self) -> Vec<HarnessOption>;
    /// Whether the supplier itself reported the level its options show.
    fn confirmed_options(&self) -> Option<Vec<HarnessOption>> {
        Some(self.options())
    }
    /// Whether the supplier confirms full access on this leased turn.
    fn full_access(&self, _thread: &ThreadId, _turn: &TurnId, _project: &ProjectId) -> bool {
        false
    }
    /// Whether the current process can take a person's full-access selection.
    fn allows_full_access(&self) -> bool {
        false
    }
    fn can_reopen(&self) -> bool {
        true
    }
    fn take_history(&self) -> Vec<Turn>;
    /// The supplier's message a fork through `turn` ends with, where the session can be forked there.
    fn fork_point(&self, _turn: &TurnId) -> Option<String> {
        None
    }
    async fn configure(&self, settings: Selections) -> Result<Vec<HarnessOption>>;
    async fn prompt(&self, input: String, settings: Selections, events: TurnOutput) -> Result<TurnState>;
    /// A session with no supplier-initiated turns is held by its open slot.
    /// A supplier that can start a turn must also reserve its frame channel.
    fn reserve(self: Arc<Self>, _id: &TurnId, input: String) -> Option<PreparedPrompt> {
        Some(Box::new(move |out| Box::pin(async move { self.prompt(input, Selections::new(), out).await })))
    }
    async fn interrupt(&self) -> Result<()>;
    /// The thread and turn this prompt runs for. A supplier that starts its
    /// own turns takes the lease when it identifies the running command.
    fn hosted(&self, thread: NativeThread, turn: &TurnId) -> Result<Option<TurnLease>> {
        thread.lease(turn)
    }
    /// Withdraw current or pending authority for this turn on worker exit,
    /// or for the entire session on Stop and close.
    fn withdraw_tools(&self, _turn: Option<&TurnId>) {}
    /// Stops the supplier's own subagent `task`; its turn goes on.
    async fn stop_subagent(&self, _task: &str) -> Result<()> {
        Err(crate::ports::unavailable())
    }
    async fn close(&self);
}
