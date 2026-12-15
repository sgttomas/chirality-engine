//! Codex beneath the harness ports: one app-server serves every Codex
//! thread, started on the first call that needs it.

#![deny(clippy::await_holding_lock)]

use std::sync::Arc;

use async_trait::async_trait;

use crate::api::*;
use crate::codex_settings::{self, CodexSettings};
use crate::ports::{AssignmentCeiling, HarnessAdapter, History, TurnsPage};
use crate::session::Inner;

/// What a Codex thread offers. A tool is pre-approved by its own
/// `approval_mode` in the thread's `mcp_servers` (`plane.rs`). Codex 0.174.0
/// holds an external server's header, given in a request's `config`, in
/// memory while the thread is loaded and writes it to no file.
pub(crate) fn capabilities() -> HarnessCapabilities {
    use HarnessAction::*;
    let actions = vec![Send, Stop, Approve, Question, Resume, Steer, Attach, Mention, Fork, Revert, Rename, Archive, SignIn, SignOut];
    HarnessCapabilities { actions, settings: vec![HarnessSetting::Model, HarnessSetting::Effort, HarnessSetting::Access], session_settings: false, tool_pre_approval: true, external_mcp_auth: true }
}

pub struct CodexAdapter(pub Arc<Inner>);

impl CodexAdapter {
    /// A call addressed to Codex waits while the sink is full, then starts
    /// Codex first (or waits for its start); with Codex not installed, too old
    /// or unusable, it fails at once.
    async fn ready(&self) -> Result<()> {
        self.0.store.ready().await;
        self.0.connect().await
    }
}

#[async_trait]
impl HarnessAdapter for CodexAdapter {
    fn harness(&self) -> Harness {
        Harness::Codex
    }

    fn capabilities(&self) -> HarnessCapabilities {
        capabilities()
    }

    async fn start(&self) -> Result<()> {
        self.ready().await
    }

    async fn open(&self, project: &ProjectId, message: Message, settings: TurnSettings) -> Result<ThreadId> {
        self.ready().await?;
        self.0.start_thread(project, message, CodexSettings::of(&settings)).await
    }

    /// At the access `settings` ask for where it is within `ceiling`, else
    /// at the most within it: never refused, as Codex's read only is within
    /// every ceiling.
    async fn open_bounded(&self, project: &ProjectId, message: Message, settings: TurnSettings, ceiling: Access) -> Result<ThreadId> {
        self.open_assigned(project, message, settings, ceiling.into()).await
    }

    async fn open_assigned(&self, project: &ProjectId, message: Message, settings: TurnSettings, ceiling: AssignmentCeiling) -> Result<ThreadId> {
        ceiling.check(Harness::Codex)?;
        let requested = Some(settings.access).filter(|a| *a != Access::Unknown);
        let access = crate::ceiling::start(&crate::codex::access::OFFERED, requested, ceiling.level).unwrap_or(Access::ReadOnly);
        self.ready().await?;
        self.0.start_bounded(project, message, CodexSettings { access, ..CodexSettings::of(&settings) }, ceiling).await
    }

    async fn prompt(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
        self.ready().await?;
        self.0.send(thread, message, CodexSettings::of(&settings)).await
    }

    async fn try_start_turn(&self, project: &ProjectId, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<TurnAdmission> {
        let mode = crate::turns::Sending::IfIdle(project.clone());
        let started = self.0.send_as(thread, message, CodexSettings::of(&settings), mode).await?;
        Ok(match started {
            Some(turn) => TurnAdmission::Accepted { turn },
            None => TurnAdmission::NotIdle,
        })
    }

    async fn steer(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
        self.prompt(thread, message, settings).await
    }

    async fn interrupt(&self, thread: &ThreadId) -> Result<()> {
        self.ready().await?;
        self.0.interrupt(thread).await
    }

    async fn fork(&self, thread: &ThreadId, through: &TurnId) -> Result<ThreadId> {
        self.ready().await?;
        self.0.fork(thread, through).await
    }

    async fn revert(&self, thread: &ThreadId, from: &TurnId) -> Result<()> {
        self.ready().await?;
        self.0.revert(thread, from).await
    }

    async fn rename(&self, thread: &ThreadId, title: String) -> Result<()> {
        self.ready().await?;
        self.0.rename(thread, title).await
    }

    async fn close(&self, thread: &ThreadId) -> Result<()> {
        self.ready().await?;
        self.0.archive(thread).await
    }

    async fn history(&self, thread: &ThreadId) -> Result<History> {
        self.ready().await?;
        self.0.history(thread).await
    }

    async fn turns(&self, thread: &ThreadId, page: Option<String>) -> Result<TurnsPage> {
        self.ready().await?;
        self.0.turns_page(thread, page).await
    }

    async fn answer(&self, request: &RequestId, answer: Answer) -> Result<()> {
        self.ready().await?;
        self.0.answer(request, answer).await
    }

    fn mark_read(&self, thread: &ThreadId) {
        self.0.mark_read(thread)
    }

    /// The models Codex lists and the chosen model's reasoning levels, from
    /// the thread's own settings where it has them, with `settings`'
    /// selections over them. Codex takes a turn's settings with each turn, so
    /// choosing applies nothing.
    async fn options(&self, _project: &ProjectId, thread: Option<&ThreadId>, settings: Option<TurnSettings>) -> Result<Vec<HarnessOption>> {
        self.ready().await?;
        let own = thread.and_then(|t| self.0.store.thread(t)).and_then(|e| e.starting.or(e.settings));
        let mut chosen = own.map_or_else(|| TurnSettings { access: Access::Unknown, values: Default::default() }, |s| s.told());
        chosen.values.extend(settings.map(|s| s.values).unwrap_or_default());
        Ok(codex_settings::options(&self.0.store.models(), Some(&chosen)))
    }

    fn projects_changed(&self, projects: &[Project]) {
        self.0.store.set_projects(projects.to_vec());
    }

    fn recorded(&self, threads: Vec<ThreadSummary>) {
        self.0.take_recorded(threads)
    }

    async fn project_added(&self, project: &Project) -> Result<()> {
        self.0.project_added(project).await
    }

    async fn project_removed(&self, project: &ProjectId) {
        self.0.project_removed(project)
    }

    async fn sign_in(&self) -> Result<()> {
        self.ready().await?;
        self.0.sign_in().await
    }

    async fn cancel_sign_in(&self) -> Result<()> {
        self.ready().await?;
        self.0.cancel_sign_in().await
    }

    async fn sign_out(&self) -> Result<()> {
        self.ready().await?;
        self.0.sign_out().await
    }

    /// Restarts Codex on the active version when no Codex work runs
    /// (`Invalid`, stopping nothing, while some does).
    async fn apply_update(&self) -> Result<()> {
        self.0.apply_codex().await
    }

    /// Ends Codex (one still starting too) and every turn in it, the session
    /// harnesses and the installs' checks, in that order, once.
    async fn shutdown(&self) {
        self.0.shutdown().await
    }

    /// The assigner's access where the engine knows it, else read only: a
    /// listed thread's access is a stand-in until the engine starts a turn.
    fn access_ceiling(&self, assigner: &ThreadId) -> Option<Access> {
        let entry = self.0.store.thread(assigner)?;
        let known = entry.access_known || entry.starting.is_some();
        let access = entry.starting.or(entry.settings)?.access;
        Some(if known { access } else { Access::ReadOnly })
    }

    fn subagent_caller(&self, thread: &ThreadId) -> Option<ThreadId> {
        let caller = self.0.store.owner(thread.clone());
        (&caller != thread).then_some(caller)
    }
}
