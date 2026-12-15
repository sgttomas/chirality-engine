//! Threads, which Codex keeps: listed per project folder, read, started,
//! resumed, forked, reverted, renamed and archived.

use std::sync::Arc;

use serde_json::json;

use crate::api::*;
use crate::codex_settings::CodexSettings;
use crate::ports::{AssignmentCeiling, History, TurnsPage};
use crate::protocol as p;
use crate::rpc::RpcError;
use crate::session::{Inner, Loaded, Session, engine_error};
use crate::turns::Sending;

const PAGE: u32 = 100;

/// The settings ceiling of a load, or activity the conditional caller
/// must see before any prompt can be dispatched.
pub(super) enum Load {
    Ready(Option<Access>),
    NotIdle,
}
/// Turns asked of Codex at a time by a reader who wants only the latest.
const READ_PAGE: u32 = 5;

pub(crate) async fn list_turns(session: &Session, thread: &ThreadId) -> std::result::Result<Vec<Turn>, RpcError> {
    let mut turns = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let params = json!({ "threadId": thread.0, "cursor": cursor, "limit": PAGE, "sortDirection": "asc", "itemsView": "full" });
        let page: p::TurnsListResponse = session.client.request("thread/turns/list", params).await?;
        let empty = page.data.is_empty();
        turns.extend(page.data.iter().map(crate::mapping::turn));
        match page.next_cursor {
            Some(next) if !empty => cursor = Some(next),
            _ => return Ok(turns),
        }
    }
}

fn idle_response(selected: &ThreadId, response: &p::Thread) -> Result<bool> {
    if response.id != selected.0 {
        return Err(EngineError::Supplier { harness: Harness::Codex, message: "Codex returned another thread.".into() });
    }
    Ok(matches!(response.status, p::ThreadStatus::Idle))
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
        self.load(session, thread, false).await.map(|_| ())
    }

    /// Loads a thread as [`Inner::ensure_loaded`] does, and gives the access
    /// Codex resumed or forked it with, if it did (see
    /// [`p::LoadResponse::access`]), which bounds an access the engine does not know.
    /// Concurrent loads of one thread wait for the first, which alone resumes
    /// it; each runs as a task of its own, so a caller that stops waiting
    /// leaves its load to finish, and the next caller finds the thread loaded.
    pub(super) async fn load(self: &Arc<Self>, session: &Arc<Session>, thread: &ThreadId, idle_only: bool) -> Result<Load> {
        let (inner, session, thread, loading) = (self.clone(), session.clone(), thread.clone(), session.loading(thread));
        let load = tokio::spawn(async move {
            let _loading = if idle_only {
                let Ok(guard) = loading.try_lock_owned() else { return Ok(Load::NotIdle) };
                guard
            } else {
                loading.lock_owned().await
            };
            inner.resume(&session, &thread, idle_only).await
        });
        load.await.map_err(|e| EngineError::Invalid { message: e.to_string() })?
    }

    /// Resumes a thread this Codex has not loaded, under its load's lock.
    async fn resume(&self, session: &Session, thread: &ThreadId, idle_only: bool) -> Result<Load> {
        if let Some(loaded) = session.loaded(thread) {
            if idle_only && loaded.awaiting_end.is_some() {
                return Ok(Load::NotIdle);
            }
            if idle_only && !loaded.idle_seen {
                // Recheck on the same connection without issuing external headers twice.
                let read: p::ThreadResponse = session.call("thread/read", json!({"threadId":thread.0})).await?;
                if !idle_response(thread, &read.thread)? {
                    return Ok(Load::NotIdle);
                }
                session.mark_loaded(thread, loaded.access);
            }
            return Ok(Load::Ready(loaded.access));
        }
        let entry = self.known_thread(thread)?;
        let config = self.thread_config(session.generation, &entry.project, Some(thread), None).await?;
        let params = p::ThreadResumeParams { thread_id: thread.0.clone(), cwd: entry.cwd, exclude_turns: true, config };
        let resumed: p::LoadResponse = session.call("thread/resume", params).await?;
        let idle_seen = idle_response(thread, &resumed.thread)?;
        let access = Some(resumed.access());
        session.remember_load(thread, Loaded { access, idle_seen, awaiting_end: None });
        Ok(if idle_only && !idle_seen { Load::NotIdle } else { Load::Ready(access) })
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
            list_turns(&session, thread).await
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

    /// The thread's turns newest first, a few at a time with their items
    /// whole, from Codex's own `page`.
    pub(crate) async fn turns_page(&self, thread: &ThreadId, page: Option<String>) -> Result<TurnsPage> {
        let session = self.session()?;
        let entry = self.known_thread(thread)?;
        let newest = page.is_none();
        let params = json!({ "threadId": thread.0, "cursor": page, "limit": READ_PAGE, "sortDirection": "desc", "itemsView": "full" });
        match session.client.request::<p::TurnsListResponse>("thread/turns/list", params).await {
            Ok(listed) => Ok(TurnsPage { turns: listed.data.iter().map(crate::mapping::turn).collect(), next: listed.next_cursor }),
            // Not kept yet: it has no turns.
            Err(_) if newest && entry.last_ended.is_none() && session.unkept_since(thread).is_some() => Ok(TurnsPage::default()),
            Err(e) => Err(engine_error(e)),
        }
    }

    pub(crate) async fn start_thread(self: &Arc<Self>, project: &ProjectId, message: Message, settings: CodexSettings) -> Result<ThreadId> {
        self.start_thread_from(project, message, settings, None).await
    }

    /// Starts a thread at `settings`' access, which is within `ceiling`, and
    /// runs its first turn only once Codex reports it started within it.
    pub(crate) async fn start_bounded(self: &Arc<Self>, project: &ProjectId, message: Message, settings: CodexSettings, ceiling: AssignmentCeiling) -> Result<ThreadId> {
        self.start_thread_from(project, message, settings, Some(ceiling)).await
    }

    /// `ceiling`: the access Codex must report the thread started within.
    async fn start_thread_from(self: &Arc<Self>, project: &ProjectId, message: Message, settings: CodexSettings, ceiling: Option<AssignmentCeiling>) -> Result<ThreadId> {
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
            config: self.thread_config(session.generation, &project.id, None, None).await?,
            bound: ceiling.as_ref().map(|_| crate::codex::access::Bound::at(settings.access)),
        };
        if let Some(limit) = &ceiling {
            limit.check(Harness::Codex)?;
        }
        let started: crate::codex::access::Started = session.call("thread/start", params).await?;
        // A caller can lose its grant while Codex prepares the thread.
        if let Some(limit) = &ceiling {
            let allowed = limit.check(Harness::Codex).and_then(|()| {
                if started.access().within(limit.level) { Ok(()) } else { Err(EngineError::access_ceiling(Harness::Codex, limit.level)) }
            });
            if let Err(error) = allowed {
                let _ = session.call_value("thread/unsubscribe", json!({ "threadId": started.thread.id })).await;
                return Err(error);
            }
        }
        // Unkept before anyone hears of it: a read made on the news of it is the empty one.
        session.mark_unborn(&ThreadId(started.thread.id.clone()));
        let id = self.adopt_thread(&started.thread, None).ok_or_else(|| EngineError::Supplier { harness: Harness::Codex, message: "Codex started the thread in another folder".into() })?;
        session.mark_loaded(&id, None);
        if ceiling.is_some() {
            self.store.bound(&id);
        }
        // Started lower than asked, its first turn runs there: higher only through Codex's own request.
        let (settings, sending) = match ceiling {
            Some(limit) => (CodexSettings { access: settings.access.at_most(started.access()), ..settings }, Sending::Bounded(limit)),
            None => (settings, Sending::MaySteer),
        };
        if let Err(e) = self.send_as(&id, message, settings, sending).await {
            self.unlist(&session, &id);
            return Err(e);
        }
        Ok(id)
    }

    /// No turn started: the thread the engine just made is not listed.
    fn unlist(&self, session: &crate::session::Session, id: &ThreadId) {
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
        // The fork runs at the access Codex reports for it, which may be below its parent's.
        let reported = forked.access();
        self.store.update_thread(&id, |e| {
            e.forked_from = Some(thread.clone());
            if let Some(parent) = &parent {
                e.settings = parent.settings.clone().map(|s| CodexSettings { access: s.access.at_most(reported), ..s });
                e.access_known = true;
                if let Some(title) = &parent.title {
                    e.title.get_or_insert_with(|| title.clone());
                }
            }
        });
        session.remember_load(&id, Loaded {
            access: Some(forked.access()),
            idle_seen: matches!(forked.thread.status, p::ThreadStatus::Idle),
            awaiting_end: None,
        });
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
        self.store.remove_thread(thread);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_load_can_confirm_idle_only_for_the_requested_thread() {
        let chosen = ThreadId("chosen".into());
        let status = |thread: &str, state: &str| {
            let response = serde_json::from_value(json!({"id":thread,"cwd":"/project","status":{"type":state}})).unwrap();
            idle_response(&chosen, &response)
        };
        assert_eq!(status("chosen", "idle"), Ok(true));
        for busy in ["notLoaded", "active", "systemError"] {
            assert_eq!(status("chosen", busy), Ok(false));
        }
        for state in ["idle", "active"] {
            assert!(matches!(status("other", state), Err(EngineError::Supplier { harness: Harness::Codex, .. })));
        }
    }
}
