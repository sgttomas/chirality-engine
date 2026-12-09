//! Threads, which Codex keeps: listed per project folder, read, started,
//! resumed, forked, reverted, renamed and archived.

use std::sync::Arc;

use serde_json::json;

use crate::api::*;
use crate::codex_settings::CodexSettings;
use crate::hooks::EngineHooks;
use crate::marker::Marker;
use crate::ports::History;
use crate::protocol as p;
use crate::rpc::RpcError;
use crate::session::{Inner, Session, engine_error};
use crate::turns::Sending;

const PAGE: u32 = 100;

pub(crate) async fn list_turns(session: &Session, thread: &ThreadId, hooks: &dyn EngineHooks) -> std::result::Result<Vec<Turn>, RpcError> {
    let mut turns = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let params = json!({ "threadId": thread.0, "cursor": cursor, "limit": PAGE, "sortDirection": "asc", "itemsView": "full" });
        let page: p::TurnsListResponse = session.client.request("thread/turns/list", params).await?;
        let empty = page.data.is_empty();
        turns.extend(page.data.iter().map(|t| crate::mapping::turn(t, hooks)));
        match page.next_cursor {
            Some(next) if !empty => cursor = Some(next),
            _ => return Ok(turns),
        }
    }
}

/// The turn Codex runs on a thread it lists as active: a listing leaves its turns out.
async fn running_turn(session: &Session, thread: &ThreadId) -> Option<TurnId> {
    let params = json!({ "threadId": thread.0, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" });
    let page: p::TurnsListResponse = session.client.request("thread/turns/list", params).await.ok()?;
    page.data.into_iter().next().filter(|t| t.status == p::TurnStatus::InProgress).map(|t| TurnId(t.id))
}

impl Inner {
    /// Reads what Codex has of a project's threads the engine routes into the
    /// snapshot, then the subagents of each top-level one, whether or not
    /// Codex's listing gave it, which Codex lists only by the thread they
    /// descend from. A thread another client made is passed over.
    pub(crate) async fn list_threads(&self, project: &Project) -> Result<()> {
        let mut roots = Vec::new();
        let folder = Some(vec![project.path.display().to_string()]);
        let listed = self.list_pages(|cursor| p::ThreadListParams { cwd: folder.clone(), ancestor_thread_id: None, limit: PAGE, cursor }, Some(&mut roots)).await;
        for root in self.store.roots_in(&project.id) {
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        for root in roots {
            let ancestor = Some(root.0);
            // A thread whose subagents cannot be listed is still listed itself.
            let _ = self.list_pages(|cursor| p::ThreadListParams { cwd: None, ancestor_thread_id: ancestor.clone(), limit: PAGE, cursor }, None).await;
        }
        listed
    }

    /// Takes in every page of a listing. With `roots`, a listing of top-level
    /// threads: only those the engine routes are taken in, and `roots` gets
    /// them in the listing's order. Without, a listing of a routed thread's
    /// descendants, all taken in.
    async fn list_pages(&self, params: impl Fn(Option<String>) -> p::ThreadListParams, mut roots: Option<&mut Vec<ThreadId>>) -> Result<()> {
        let session = self.session()?;
        let mut cursor = None;
        loop {
            let read_at = self.store.renames();
            let page: p::ThreadListResponse = session.call("thread/list", params(cursor)).await?;
            // Every parent first: a subagent can come before the one that started it.
            for thread in &page.data {
                if let Some(parent) = &thread.parent_thread_id {
                    self.store.set_parent(ThreadId(thread.id.clone()), ThreadId(parent.clone()));
                }
            }
            for thread in &page.data {
                if roots.is_some() && self.store.thread(&ThreadId(thread.id.clone())).is_none() {
                    continue;
                }
                let Some(id) = self.adopt_listed(thread, read_at) else { continue };
                if self.needs_confirming(thread) {
                    // Whether it is a fork, which the listing leaves out; a thread that cannot be read is not taken as assigned.
                    let read_at = self.store.renames();
                    if let Ok(read) = session.call::<p::ThreadResponse>("thread/read", json!({ "threadId": id.0 })).await {
                        self.refresh_thread(&read.thread, read_at);
                    }
                }
                let unknown_turn = matches!(thread.status, p::ThreadStatus::Active) && self.store.thread(&id).is_some_and(|e| e.active_turn.is_none());
                if unknown_turn && let Some(turn) = running_turn(&session, &id).await {
                    self.take_running(&id, turn);
                }
                if let Some(roots) = roots.as_deref_mut() {
                    roots.push(id);
                }
            }
            match page.next_cursor {
                Some(next) if !page.data.is_empty() => cursor = Some(next),
                _ => return Ok(()),
            }
        }
    }

    /// A turn Codex says runs, unless the engine already has one running or has
    /// since seen this one end.
    fn take_running(&self, thread: &ThreadId, turn: TurnId) {
        self.store.update_thread(thread, |e| {
            if e.active_turn.is_none() && e.last_ended.as_ref() != Some(&turn) {
                e.active_turn = Some(turn);
            }
        });
    }

    pub(crate) fn project(&self, id: &ProjectId) -> Result<Project> {
        self.store.projects().into_iter().find(|p| &p.id == id).ok_or_else(|| EngineError::NotFound { what: format!("project {}", id.0) })
    }

    pub(crate) fn known_thread(&self, id: &ThreadId) -> Result<crate::codex_store::ThreadEntry> {
        self.store.thread(id).ok_or_else(|| EngineError::NotFound { what: format!("thread {}", id.0) })
    }

    /// Loads a thread into this Codex process if it is not yet, so turns can run on it.
    pub(crate) async fn ensure_loaded(self: &Arc<Self>, session: &Arc<Session>, thread: &ThreadId) -> Result<()> {
        self.load(session, thread).await.map(|_| ())
    }

    /// Loads a thread as [`Inner::ensure_loaded`] does, and gives the access
    /// Codex resumed or forked it with, if it did (see
    /// [`p::LoadResponse::access`]), which bounds an access the engine does not know.
    /// Concurrent loads of one thread wait for the first, which alone resumes
    /// it; each runs as a task of its own, so a caller that stops waiting
    /// leaves its load to finish, and the next caller finds the thread loaded.
    pub(crate) async fn load(self: &Arc<Self>, session: &Arc<Session>, thread: &ThreadId) -> Result<Option<Access>> {
        let (inner, session, thread, loading) = (self.clone(), session.clone(), thread.clone(), session.loading(thread));
        let load = tokio::spawn(async move {
            let _loading = loading.lock_owned().await;
            inner.resume(&session, &thread).await
        });
        load.await.map_err(|e| EngineError::Invalid { message: e.to_string() })?
    }

    /// Resumes a thread this Codex has not loaded, under its load's lock.
    async fn resume(&self, session: &Session, thread: &ThreadId) -> Result<Option<Access>> {
        if let Some(access) = session.loaded_access(thread) {
            return Ok(access);
        }
        let entry = self.known_thread(thread)?;
        let config = self.thread_config(session.generation, &entry.project, Some(thread), None).await?;
        let params = p::ThreadResumeParams { thread_id: thread.0.clone(), cwd: entry.cwd, exclude_turns: true, config };
        let resumed: p::LoadResponse = session.call("thread/resume", params).await?;
        self.tool_calls.reopen_thread(&thread.0);
        let access = resumed.access();
        session.mark_loaded(thread, Some(access));
        Ok(Some(access))
    }

    /// The thread's history as Codex keeps it; for a thread Codex has not kept
    /// yet, before any turn of it has ended, whatever Codex answers: none, and
    /// every event since it started is after the number it was started after.
    pub(crate) async fn history(&self, thread: &ThreadId) -> Result<History> {
        let session = self.session()?;
        self.known_thread(thread)?;
        let read_at = self.store.renames();
        let history = async {
            let read: p::ThreadResponse = session.client.request("thread/read", json!({ "threadId": thread.0 })).await?;
            self.refresh_thread(&read.thread, read_at);
            list_turns(&session, thread, &*self.hooks).await
        };
        match history.await {
            Ok(turns) => {
                session.mark_kept(thread);
                if let Some(turn) = turns.last().filter(|t| t.state == TurnState::Running) {
                    self.take_running(thread, turn.id.clone());
                }
                Ok(History::Turns(turns))
            }
            Err(e) => match session.unkept_since(thread) {
                Some(_since) if self.known_thread(thread)?.last_ended.is_none() => Ok(History::Unkept {
                    #[cfg(any(test, feature = "testkit"))]
                    since: _since,
                }),
                _ => Err(engine_error(e)),
            },
        }
    }

    pub(crate) async fn start_thread(self: &Arc<Self>, project: &ProjectId, message: Message, settings: CodexSettings) -> Result<ThreadId> {
        self.start_thread_from(project, message, settings, None, None).await
    }

    /// Starts a thread at `settings`' access, which is within `ceiling`, and
    /// runs its first turn only once Codex reports it started within it.
    pub(crate) async fn start_bounded(self: &Arc<Self>, project: &ProjectId, message: Message, settings: CodexSettings, ceiling: Access) -> Result<ThreadId> {
        self.start_thread_from(project, message, settings, None, Some(ceiling)).await
    }

    /// Starts a thread another thread assigned, with its brief marked as from that thread, and
    /// gives it its title once its first turn has started.
    pub(crate) async fn start_assigned(self: &Arc<Self>, project: &ProjectId, brief: Message, settings: CodexSettings, from: Marker, title: String) -> Result<ThreadId> {
        let id = self.start_thread_from(project, brief, settings, Some((from, title.clone())), None).await?;
        // Codex keeps the title once the thread has its first turn; one it does not take leaves the brief's own when listed.
        self.store.renamed();
        if let Ok(session) = self.session() {
            let _ = session.call_value("thread/name/set", json!({ "threadId": id.0, "name": title })).await;
        }
        Ok(id)
    }

    /// `assigned`: the assigning thread's mark and the title it gave, which the thread has from the start.
    /// `ceiling`: the access Codex must report the thread started within.
    async fn start_thread_from(self: &Arc<Self>, project: &ProjectId, message: Message, settings: CodexSettings, assigned: Option<(Marker, String)>, ceiling: Option<Access>) -> Result<ThreadId> {
        let project = self.project(project)?;
        // Counted as Codex work until Codex answers; waits while Codex moves to another version.
        let _work = self.work.request().await;
        self.notice_codex().await;
        let session = self.session()?;
        // A first message that cannot be made makes no thread.
        if let Some(id) = &message.workflow {
            crate::workflows::pick(id, &self.config.workflow_roots, &project.path)?;
        }
        let params = p::ThreadStartParams {
            cwd: project.path.display().to_string(),
            model: settings.model.clone(),
            dynamic_tools: Some(self.hooks.tool_spec().into_iter().collect()),
            config: self.thread_config(session.generation, &project.id, None, None).await?,
            bound: ceiling.map(|_| crate::codex::access::Bound::at(settings.access)),
        };
        let started: crate::codex::access::Started = session.call("thread/start", params).await?;
        // Above the ceiling: never taken in, and Codex keeps it loaded no longer.
        if let Some(ceiling) = ceiling.filter(|c| !started.access().within(*c)) {
            let _ = session.call_value("thread/unsubscribe", json!({ "threadId": started.thread.id })).await;
            return Err(EngineError::access_ceiling(Harness::Codex, ceiling));
        }
        // Unkept before anyone hears of it: a read made on the news of it is the empty one.
        session.mark_unborn(&ThreadId(started.thread.id.clone()));
        let id = self.adopt_thread(&started.thread, None).ok_or_else(|| EngineError::Supplier { harness: Harness::Codex, message: "Codex started the thread in another folder".into() })?;
        session.mark_loaded(&id, None);
        if let Some((from, title)) = &assigned {
            self.store.update_thread(&id, |e| {
                e.assigned_by = Some(from.from.clone());
                e.title = Some(title.clone());
            });
        }
        // Started lower than asked, its first turn runs there: higher only through Codex's own request.
        let (settings, sending) = match ceiling {
            Some(_) => (CodexSettings { access: settings.access.at_most(started.access()), ..settings }, Sending::Bounded),
            None => (settings, Sending::MaySteer),
        };
        if let Err(e) = self.send_from(&id, message, settings, assigned.map(|(from, _)| from), sending).await {
            self.unlist(&session, &id);
            return Err(e);
        }
        Ok(id)
    }

    /// No turn started: the thread the engine just made is not listed.
    fn unlist(&self, session: &crate::session::Session, id: &ThreadId) {
        self.hooks.forget_thread(id);
        self.store.remove_thread(id);
        session.forget_loaded(id);
    }

    pub(crate) async fn fork(self: &Arc<Self>, thread: &ThreadId, through: &TurnId) -> Result<ThreadId> {
        let session = self.session()?;
        if self.known_thread(thread)?.active_turn.as_ref() == Some(through) {
            return Err(EngineError::Invalid { message: "A turn can be forked once it has ended.".into() });
        }
        self.ensure_loaded(&session, thread).await?;
        let config = self.thread_config(session.generation, &self.known_thread(thread)?.project, None, Some(thread)).await?;
        let params = p::ThreadForkParams { thread_id: thread.0.clone(), last_turn_id: through.0.clone(), exclude_turns: true, config };
        let forked: p::LoadResponse = session.call("thread/fork", params).await?;
        let id = self.adopt_thread(&forked.thread, None).ok_or_else(|| EngineError::Supplier { harness: Harness::Codex, message: "Codex forked the thread into another folder".into() })?;
        let parent = self.store.thread(thread);
        self.store.update_thread(&id, |e| {
            e.forked_from = Some(thread.clone());
            // A fork is not an assignment, though it has the same first message.
            e.assigned_by = None;
            if let Some(parent) = &parent {
                e.settings = parent.settings.clone();
                e.access_known = parent.access_known;
                if let Some(title) = &parent.title {
                    e.title.get_or_insert_with(|| title.clone());
                }
            }
        });
        session.mark_loaded(&id, Some(forked.access()));
        Ok(id)
    }

    pub(crate) async fn revert(self: &Arc<Self>, thread: &ThreadId, from: &TurnId) -> Result<()> {
        let session = self.session()?;
        self.ensure_loaded(&session, thread).await?;
        let _: p::ThreadResponse = session.call("thread/revert", json!({ "threadId": thread.0, "beforeTurnId": from.0 })).await?;
        self.store.update_thread(thread, |e| e.updated_at = chirality_engine_core::now());
        Ok(())
    }

    pub(crate) async fn rename(&self, thread: &ThreadId, title: String) -> Result<()> {
        let session = self.session()?;
        self.known_thread(thread)?;
        self.store.renamed();
        session.call_value("thread/name/set", json!({ "threadId": thread.0, "name": title })).await?;
        self.store.update_thread(thread, |e| e.title = Some(title));
        Ok(())
    }

    pub(crate) async fn archive(&self, thread: &ThreadId) -> Result<()> {
        let session = self.session()?;
        self.known_thread(thread)?;
        session.call_value("thread/archive", json!({ "threadId": thread.0 })).await?;
        self.hooks.forget_thread(thread);
        self.store.remove_thread(thread);
        self.tool_calls.close_thread(&thread.0, false);
        self.plane.end(thread);
        session.forget_loaded(thread);
        Ok(())
    }

    /// What a thread's start, resume or fork on the Codex process
    /// `generation` carries: the engine's endpoint, and each external server,
    /// an authenticated one with the header its callback issues for this
    /// request alone. Codex names a thread it starts or forks only in its
    /// answer, so those are asked for with none.
    async fn thread_config(&self, generation: u64, project: &ProjectId, thread: Option<&ThreadId>, forked_from: Option<&ThreadId>) -> Result<Option<p::ThreadConfig>> {
        crate::external::refuse(&self.config.external, Harness::Codex, crate::codex::codex_port::capabilities().external_mcp_auth)?;
        let mut config = self.plane.config(generation);
        for server in crate::external::issue(&self.config.external, Harness::Codex, project, thread, forked_from).await? {
            let http_headers = server.header.into_iter().map(|h| (h.name().to_owned(), h.value().to_owned())).collect();
            let wired = p::McpServer { url: server.url, http_headers, tools: Default::default() };
            config.get_or_insert_with(Default::default).mcp_servers.insert(server.namespace, wired);
        }
        Ok(config)
    }

    pub(crate) fn mark_read(&self, thread: &ThreadId) {
        self.store.update_thread(thread, |e| e.unread = false);
    }
}
