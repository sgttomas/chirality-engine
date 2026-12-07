//! Codex beneath the harness ports: one app-server serves every Codex
//! thread, started on the first call that needs it.

#![deny(clippy::await_holding_lock)]

use std::sync::Arc;

use async_trait::async_trait;

use crate::api::*;
use crate::ports::{HarnessAdapter, History, SessionSettings, unavailable};
use crate::session::Inner;

/// What a Codex thread offers.
pub(crate) fn capabilities() -> HarnessCapabilities {
    use HarnessAction::*;
    let actions = vec![Send, Stop, Approve, Question, Resume, Steer, Attach, Mention, Fork, Revert, Rename, Archive];
    HarnessCapabilities { actions, settings: vec![HarnessSetting::Model, HarnessSetting::Effort, HarnessSetting::Access] }
}

fn codex_settings() -> EngineError {
    EngineError::Invalid { message: "Use the Codex thread settings.".into() }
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

    fn takes(&self, settings: &SessionSettings) -> bool {
        matches!(settings, SessionSettings::Turn(_))
    }

    async fn start(&self) -> Result<()> {
        self.ready().await
    }

    async fn open(&self, project: &ProjectId, message: Message, settings: SessionSettings) -> Result<ThreadId> {
        let SessionSettings::Turn(settings) = settings else { return Err(codex_settings()) };
        self.ready().await?;
        self.0.start_thread(project, message, settings).await
    }

    async fn prompt(&self, thread: &ThreadId, message: Message, settings: SessionSettings) -> Result<()> {
        let SessionSettings::Turn(settings) = settings else { return Err(unavailable()) };
        self.ready().await?;
        self.0.send(thread, message, settings).await
    }

    async fn steer(&self, thread: &ThreadId, message: Message, settings: SessionSettings) -> Result<()> {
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

    async fn answer(&self, request: &RequestId, answer: Answer) -> Result<()> {
        self.ready().await?;
        self.0.answer(request, answer).await
    }

    fn mark_read(&self, thread: &ThreadId) {
        self.0.mark_read(thread)
    }

    async fn options(&self, _project: &ProjectId, _thread: Option<&ThreadId>, _settings: Option<HarnessSettings>) -> Result<Vec<HarnessOption>> {
        Err(codex_settings())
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
