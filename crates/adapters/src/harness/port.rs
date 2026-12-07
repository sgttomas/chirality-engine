//! Antigravity and Claude Code beneath the harness ports: one session per
//! thread, opened, prompted and stopped by [`Harnesses`].

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use super::Harnesses;
use crate::api::*;
use crate::ports::{HarnessAdapter, History, SessionSettings, unavailable};

/// What a session harness's threads offer: no mid-turn steer, so a message
/// sent while a turn runs waits for it in the core.
pub(crate) fn capabilities(harness: Harness) -> HarnessCapabilities {
    use HarnessAction::*;
    let own = match harness {
        Harness::ClaudeCode => HarnessSetting::PermissionMode,
        _ => HarnessSetting::Mode,
    };
    HarnessCapabilities { actions: vec![Send, Stop, Approve, Question, Resume], settings: vec![HarnessSetting::Model, HarnessSetting::Effort, own] }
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
    async fn send(&self, project: ProjectId, thread: Option<ThreadId>, message: Message, settings: HarnessSettings) -> Result<ThreadId> {
        let (harnesses, harness, roots) = (self.harnesses.clone(), self.harness, self.workflow_roots.clone());
        let task = tokio::spawn(async move {
            let input = super::prompt(&roots, || harnesses.find_project(&project), &message)?;
            harnesses.send(project, harness, thread, message, settings, input).await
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

    fn takes(&self, settings: &SessionSettings) -> bool {
        matches!(settings, SessionSettings::Harness(_))
    }

    async fn open(&self, project: &ProjectId, message: Message, settings: SessionSettings) -> Result<ThreadId> {
        let SessionSettings::Harness(settings) = settings else { return Err(unavailable()) };
        self.send(project.clone(), None, message, settings).await
    }

    async fn prompt(&self, thread: &ThreadId, message: Message, settings: SessionSettings) -> Result<()> {
        let SessionSettings::Harness(settings) = settings else { return Err(unavailable()) };
        let project = self.harnesses.project_of(thread).ok_or_else(|| EngineError::NotFound { what: format!("harness thread {}", thread.0) })?;
        self.send(project, Some(thread.clone()), message, settings).await.map(|_| ())
    }

    async fn interrupt(&self, thread: &ThreadId) -> Result<()> {
        self.harnesses.interrupt(thread).await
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

    fn mark_read(&self, thread: &ThreadId) {
        self.harnesses.mark_read(thread)
    }

    async fn options(&self, project: &ProjectId, thread: Option<&ThreadId>, settings: Option<HarnessSettings>) -> Result<Vec<HarnessOption>> {
        self.harnesses.options(project, self.harness, thread, settings).await
    }

    fn projects_changed(&self, projects: &[Project]) {
        self.harnesses.set_projects(projects.to_vec());
    }

    fn recorded(&self, threads: Vec<ThreadSummary>) {
        self.harnesses.take(threads);
    }

    async fn project_added(&self, _project: &Project) -> Result<()> {
        Ok(())
    }

    async fn project_removed(&self, project: &ProjectId) {
        self.harnesses.close(Some(project)).await;
    }
}
