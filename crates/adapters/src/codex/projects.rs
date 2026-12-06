//! The Codex adapter's part in the projects: their threads taken in and let
//! go, and the workflows a thread of theirs can pick.

use crate::api::*;
use crate::session::Inner;

impl Inner {
    /// A project was added: its Codex threads are listed, or Codex is started to list them.
    pub(crate) async fn project_added(self: &std::sync::Arc<Self>, project: &Project) -> Result<()> {
        if self.session().is_ok() && self.native_in_use() {
            // Discovery in one harness never holds up another, even if Codex stops replying.
            let (inner, listed) = (self.clone(), project.clone());
            tokio::spawn(async move { inner.list_threads(&listed).await });
        } else if self.session().is_ok() {
            self.list_threads(project).await?;
        } else if self.codex_unusable().is_none() {
            // Adding a project starts Codex when it is installed, in the
            // background: its start lists every project's threads.
            let inner = self.clone();
            tokio::spawn(async move { inner.connect().await });
        }
        Ok(())
    }

    /// Antigravity or Claude Code is ready, or still being checked.
    fn native_in_use(&self) -> bool {
        Harness::ALL.into_iter().filter(|h| *h != Harness::Codex).any(|h| matches!(self.store.harness(h).install, InstallState::Ready { .. } | InstallState::Checking))
    }

    /// A project was removed: its Codex threads leave the snapshot.
    pub(crate) fn project_removed(&self, project: &ProjectId) {
        let session = self.session().ok();
        for id in self.store.thread_ids() {
            if self.store.thread(&id).is_some_and(|e| &e.project == project) {
                self.store.remove_thread(&id);
                // Taken in again if the project is added back: read afresh, nothing waiting.
                self.hooks.forget_thread(&id);
                if let Some(session) = &session {
                    session.forget_loaded(&id);
                }
            }
        }
    }

    pub(crate) fn workflows(&self, project: &ProjectId) -> Result<Vec<Workflow>> {
        let project = self.project(project)?;
        Ok(crate::workflows::list(&self.config.workflow_roots, &project.path))
    }
}
