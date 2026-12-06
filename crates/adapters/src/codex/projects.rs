//! The Codex adapter's part in the projects: their threads taken in and let
//! go, and the workflows a thread of theirs can pick.

use crate::api::*;
use crate::codex_store::ThreadEntry;
use crate::session::Inner;

impl Inner {
    /// Threads as the core's routing index recorded them. While Codex runs,
    /// they are held for its listing, which follows, to give what it has of
    /// each; otherwise they are taken in as recorded at once.
    pub(crate) fn take_recorded(&self, threads: Vec<ThreadSummary>) {
        if self.live_session().is_some() {
            self.store.hold(threads);
        } else {
            threads.into_iter().for_each(|thread| self.take_as_recorded(thread));
        }
    }

    /// Takes in, as recorded, the threads of `project` still held.
    pub(crate) fn take_held(&self, project: &ProjectId) {
        self.store.unhold_in(project).into_iter().for_each(|thread| self.take_as_recorded(thread));
    }

    /// A thread as recorded, unless the engine has it already: in its project's
    /// folder, under its parent if it is a subagent, with nothing running.
    fn take_as_recorded(&self, thread: ThreadSummary) {
        let Ok(project) = self.project(&thread.project) else { return };
        if let Some(subagent) = &thread.subagent {
            self.store.set_parent(thread.id.clone(), subagent.parent.clone());
        }
        let entry = ThreadEntry {
            project: project.id,
            cwd: project.path.display().to_string(),
            title: thread.title,
            forked_from: None,
            updated_at: thread.updated_at,
            settings: thread.settings,
            access_known: false,
            starting: None,
            active_turn: None,
            last_ended: None,
            unsettled: None,
            failed: None,
            unread: false,
            subagent: thread.subagent,
            assigned_by: None,
        };
        self.store.upsert_thread(thread.id, None, false, |existing| existing.cloned().unwrap_or(entry));
    }

    /// A project was added: its Codex threads are listed, or Codex is started to list them.
    pub(crate) async fn project_added(self: &std::sync::Arc<Self>, project: &Project) -> Result<()> {
        if self.session().is_err() {
            // No listing follows now: what was held for one is taken in as recorded.
            self.take_held(&project.id);
        }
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
        self.store.unhold_in(project);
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
