//! Antigravity and Claude Code beneath the harness ports: one session per
//! thread, opened, prompted and stopped by [`Harnesses`].

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use super::Harnesses;
use crate::api::*;
use crate::installed::unusable;
use crate::ports::{AssignmentCeiling, HarnessAdapter, History};

/// What a session harness's threads offer: no mid-turn steer, so a message
/// sent while a turn runs waits for it in the core. Claude Code pre-approves
/// a tool named in `--allowedTools`; Antigravity 1.5.22 takes a per-tool rule
/// only from its saved settings, not for one session, so it has none. Claude
/// Code 2.1.337 holds the MCP servers its `initialize` names in memory alone;
/// Antigravity 1.5.22 keeps a session's servers, headers included, in its
/// live-session database (`0o600`), so it takes no external server's header.
/// Claude Code 2.1.337 forks a session at a message (`--fork-session
/// --resume-session-at`) and stops one of its subagents (`stop_task`);
/// Antigravity 1.5.22's ACP offers neither.
pub(crate) fn capabilities(harness: Harness) -> HarnessCapabilities {
    use HarnessAction::*;
    let (own, tool_pre_approval, external_mcp_auth, fork) = match harness {
        Harness::ClaudeCode => (HarnessSetting::PermissionMode, true, true, vec![Fork, StopSubagent]),
        _ => (HarnessSetting::Mode, false, false, vec![]),
    };
    let settings = vec![HarnessSetting::Model, HarnessSetting::Effort, own];
    let actions = [Send, Stop, Approve, Question, Resume, SignIn].into_iter().chain(fork).collect();
    HarnessCapabilities { actions, settings, session_settings: true, tool_pre_approval, external_mcp_auth }
}

pub struct NativeAdapter {
    harness: Harness,
    harnesses: Arc<Harnesses>,
    workflow_roots: Vec<PathBuf>,
}

impl NativeAdapter {
    pub fn new(harness: Harness, harnesses: Arc<Harnesses>, workflow_roots: Vec<PathBuf>) -> NativeAdapter {
        NativeAdapter { harness, harnesses, workflow_roots }
    }

    /// Sends in a task of its own, so a caller that stops waiting does not stop the send halfway.
    async fn send(&self, project: ProjectId, thread: Option<ThreadId>, message: Message, settings: TurnSettings, ceiling: Option<AssignmentCeiling>) -> Result<ThreadId> {
        let (harnesses, harness, roots) = (self.harnesses.clone(), self.harness, self.workflow_roots.clone());
        let task = tokio::spawn(async move {
            let input = super::prompt(&roots, || harnesses.find_project(&project), &message)?;
            harnesses.send_within(project, harness, thread, message, settings.values, input, ceiling).await
        });
        task.await.map_err(|e| EngineError::Invalid { message: e.to_string() })?
    }
}

#[async_trait]
impl HarnessAdapter for NativeAdapter {
    fn harness(&self) -> Harness {
        self.harness
    }

    fn capabilities(&self) -> HarnessCapabilities {
        capabilities(self.harness)
    }

    /// Waits for the harness's first check; `Unavailable` when its installation cannot run.
    async fn start(&self) -> Result<()> {
        let installs = &self.harnesses.installs;
        installs.checked(self.harness).await;
        match unusable(self.harness, &installs.state(self.harness).install) {
            Some(message) => Err(EngineError::Unavailable { harness: self.harness, message }),
            None => Ok(()),
        }
    }

    /// The settings' selections apply; the supplier's own selections set the
    /// access a session runs with, which its threads report as unknown.
    async fn open(&self, project: &ProjectId, message: Message, settings: TurnSettings) -> Result<ThreadId> {
        self.send(project.clone(), None, message, settings, None).await
    }

    /// Refused before any supplier starts where the harness has no level
    /// within `ceiling`; otherwise its turn starts only once the supplier
    /// reports the level it was set to (`super::selections`).
    async fn open_bounded(&self, project: &ProjectId, message: Message, settings: TurnSettings, ceiling: Access) -> Result<ThreadId> {
        self.open_assigned(project, message, settings, ceiling.into()).await
    }

    fn delivery_settings(&self, mut saved: TurnSettings) -> TurnSettings {
        super::selections::forget_full_access(&mut saved.values);
        saved
    }

    fn assignment_ceiling(&self, call: &ToolCall) -> AssignmentCeiling {
        self.harnesses.assignment_ceiling(call)
    }

    async fn open_assigned(&self, project: &ProjectId, message: Message, settings: TurnSettings, ceiling: AssignmentCeiling) -> Result<ThreadId> {
        ceiling.check(self.harness)?;
        let values = super::selections::bounded(self.harness, &settings, ceiling.level).ok_or_else(|| EngineError::access_ceiling(self.harness, ceiling.level))?;
        self.send(project.clone(), None, message, TurnSettings { values, ..settings }, Some(ceiling)).await
    }

    async fn prompt(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
        let project = self.harnesses.project_of(thread).ok_or_else(|| EngineError::NotFound { what: format!("harness thread {}", thread.0) })?;
        self.send(project, Some(thread.clone()), message, settings, None).await.map(|_| ())
    }

    async fn try_start_turn(&self, project: &ProjectId, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<TurnAdmission> {
        let input = super::prompt(&self.workflow_roots, || self.harnesses.find_project(project), &message)?;
        self.harnesses.try_start(project, self.harness, thread, message, &settings.values, input)
    }

    async fn interrupt(&self, thread: &ThreadId) -> Result<()> {
        self.harnesses.interrupt(thread).await
    }

    async fn stop_subagent(&self, thread: &ThreadId, subagent: &str) -> Result<()> {
        self.harnesses.stop_subagent(thread, subagent).await
    }

    async fn fork(&self, thread: &ThreadId, through: &TurnId) -> Result<ThreadId> {
        if !self.capabilities().offers(HarnessAction::Fork) {
            return Err(crate::ports::unavailable());
        }
        self.harnesses.fork(thread, through).await
    }

    async fn history(&self, thread: &ThreadId) -> Result<History> {
        let (turns, fence) = self.harnesses.history(thread).await?;
        Ok(match fence {
            Some(fence) => History::Fenced { turns, fence },
            None => History::Turns(turns),
        })
    }

    async fn answer(&self, request: &RequestId, answer: Answer) -> Result<()> {
        self.harnesses.answer(request, answer)
    }

    async fn sign_in(&self) -> Result<()> {
        self.harnesses.sign_in(self.harness).await
    }

    async fn cancel_sign_in(&self) -> Result<()> {
        self.harnesses.cancel_sign_in(self.harness).await;
        Ok(())
    }

    fn mark_read(&self, thread: &ThreadId) {
        self.harnesses.mark_read(thread)
    }

    async fn options(&self, project: &ProjectId, thread: Option<&ThreadId>, settings: Option<TurnSettings>) -> Result<Vec<HarnessOption>> {
        self.harnesses.options(project, self.harness, thread, settings.map(|s| s.values)).await
    }

    fn projects_changed(&self, projects: &[Project]) {
        self.harnesses.set_projects(projects.to_vec());
    }

    fn recorded(&self, threads: Vec<ThreadSummary>) {
        self.harnesses.take(threads);
    }

    /// Only Claude Code makes a fork once it is sent a message: its forks wait to be made.
    fn forks(&self, forks: Vec<(ThreadId, chirality_engine_core::ForkPoint)>) {
        if self.harness == Harness::ClaudeCode {
            self.harnesses.restore_forks(forks);
        }
    }

    async fn project_added(&self, _project: &Project) -> Result<()> {
        Ok(())
    }

    async fn project_removed(&self, project: &ProjectId) {
        self.harnesses.close(Some(project)).await;
    }

    /// The level the assigner's supplier reported in this run; unknown before it has.
    fn access_ceiling(&self, assigner: &ThreadId) -> Option<Access> {
        self.harnesses.access_of(assigner).filter(|_| crate::ports::owner(assigner) == self.harness)
    }
}
