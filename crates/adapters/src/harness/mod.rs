//! Routing and admission for independently installed, session-oriented harnesses.
reached! {
    mod adapter;
    mod antigravity;
    mod claude;
    mod completion;
    mod fork;
    mod native_store;
    mod output;
    mod port;
    mod runtime;
    mod selections;
    mod start;
    #[cfg(any(test, feature = "testkit"))]
    mod supplied;
}

#[cfg(feature = "testkit")]
mod reach;

pub use native_store::NativeStore;
pub use port::NativeAdapter;
pub use selections::{Selections, current_settings};

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

use crate::api::*;
use crate::mcp::{Attribution, Bridge};
use crate::ports::owner;
use crate::sink::Fence;
use chirality_engine_core::now;
use adapter::{NativeSession, NativeThread};
use crate::installed::{Installed, Launcher, unusable};
use output::{Live, Replies, TurnOutput};

pub fn invalid(message: impl std::fmt::Display) -> EngineError {
    EngineError::Invalid {
        message: message.to_string(),
    }
}

#[derive(Clone, Hash, Eq, PartialEq)]
pub struct Key {
    project: ProjectId,
    harness: Harness,
    thread: Option<ThreadId>,
}

pub struct Open {
    /// The session's endpoint, closed when the session closes or its process ends.
    pub tools: Option<Arc<Bridge>>,
    pub session: Arc<dyn NativeSession>,
    pub live: Arc<Mutex<Live>>,
    pub worker: Option<JoinHandle<()>>,
    /// Counts the session in its harness's runtime until its process ends or it is dropped.
    pub running: Option<runtime::Counted>,
}

pub struct Slot {
    closed: tokio::sync::watch::Sender<bool>,
    open: tokio::sync::Mutex<Option<Open>>,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            closed: tokio::sync::watch::channel(false).0,
            open: Default::default(),
        }
    }
}

impl Slot {
    /// A shutdown or project removal cancels a handshake/configuration in progress under this
    /// slot's admission lock, so cleanup can take and reap its child immediately.
    pub async fn during<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        let mut closing = self.closed.subscribe();
        tokio::select! {
            biased;
            _ = closing.wait_for(|closed| *closed) => Err(invalid("The session has closed.")),
            result = tokio::time::timeout(Duration::from_secs(45), work) => result.map_err(|_| invalid("The harness did not respond."))?,
        }
    }
}

/// Closes a session's endpoint, if it has one.
async fn closed(tools: Option<Arc<Bridge>>) {
    let Some(tools) = tools else { return };
    tools.close().await;
}

impl Open {
    async fn close(self) {
        if let Some(tools) = &self.tools {
            tools.deactivate();
        }
        self.session.close().await;
        if let Some(worker) = self.worker {
            worker.abort();
            let _ = worker.await;
        }
        closed(self.tools).await;
    }
}

#[derive(Default)]
struct Registry {
    closed: bool,
    slots: HashMap<Key, Arc<Slot>>,
}

pub struct Harnesses {
    /// How each harness is launched.
    config: HarnessesConfig,
    /// What each standard session is served: the engine's own namespace beside the application's.
    served: Option<Arc<Served>>,
    /// The application's own servers, given to each session's supplier directly.
    external: Vec<ExternalServer>,
    installs: Arc<dyn Installed>,
    launcher: Arc<dyn Launcher>,
    runtimes: Arc<runtime::Runtimes>,
    pub store: Arc<NativeStore>,
    registry: Mutex<Registry>,
    replies: Arc<Replies>,
    seen: selections::Seen,
    forks: fork::Forks,
    /// What a test gives a native harness's adapter in place of its launched process's frames.
    #[cfg(any(test, feature = "testkit"))]
    pub suppliers: std::sync::OnceLock<Arc<dyn supplied::Suppliers>>,
}

impl Harnesses {
    pub fn new(
        installs: Arc<dyn Installed>,
        launcher: Arc<dyn Launcher>,
        config: HarnessesConfig,
        served: Option<Arc<Served>>,
        store: Arc<NativeStore>,
    ) -> Self {
        Self {
            config,
            served,
            external: Vec::new(),
            installs,
            launcher,
            runtimes: runtime::Runtimes::new(store.clone()),
            store,
            registry: Mutex::default(),
            replies: Default::default(),
            seen: Default::default(),
            forks: Default::default(),
            #[cfg(any(test, feature = "testkit"))]
            suppliers: Default::default(),
        }
    }

    /// With the application's own servers, which each session's supplier is given.
    /// What each standard session is served, the engine's own namespace among it.
    pub fn served(&self) -> Option<Arc<Served>> {
        self.served.clone()
    }

    pub fn with_external(self, external: Vec<ExternalServer>) -> Self {
        Self { external, ..self }
    }

    /// Takes in threads as the core's routing index recorded them; one already taken in stays as it is.
    pub fn take(&self, threads: Vec<ThreadSummary>) {
        for thread in threads {
            if self.store.native_summary(&thread.id).is_none() {
                self.store.publish_native(thread);
            }
        }
    }

    /// A project as the core has it, for a workflow picked into a message.
    pub fn find_project(&self, id: &ProjectId) -> Result<Project> {
        self.store.projects().into_iter().find(|p| &p.id == id).ok_or_else(|| EngineError::NotFound { what: format!("project {}", id.0) })
    }

    fn project(&self, id: &ProjectId) -> Result<Project> {
        self.store
            .projects()
            .into_iter()
            .find(|p| &p.id == id)
            .ok_or_else(|| invalid("The project is no longer available."))
    }

    fn key(&self, project: &ProjectId, harness: Harness, thread: Option<&ThreadId>) -> Result<Key> {
        if harness == Harness::Codex {
            return Err(invalid("Use the Codex thread settings."));
        }
        if let Some(id) = thread {
            let r = self.record(id)?;
            if r.project != *project || owner(id) != harness {
                return Err(invalid("This session belongs to a different harness or project."));
            }
        }
        Ok(Key {
            project: project.clone(),
            harness,
            thread: thread.cloned(),
        })
    }

    fn record(&self, id: &ThreadId) -> Result<ThreadSummary> {
        self.store.native_summary(id).ok_or_else(|| invalid("Unknown harness thread."))
    }

    fn slot(&self, key: &Key) -> Result<Arc<Slot>> {
        let mut registry = self.registry.lock().unwrap();
        if registry.closed {
            return Err(invalid("The engine has shut down."));
        }
        self.project(&key.project)?;
        Ok(registry.slots.entry(key.clone()).or_default().clone())
    }

    async fn opened<'a>(&self, slot: &'a Slot, key: &Key) -> Result<tokio::sync::MutexGuard<'a, Option<Open>>> {
        // Decided from the declared flag before any header is asked for, endpoint started or supplier launched.
        crate::external::refuse(&self.external, key.harness, port::capabilities(key.harness).external_mcp_auth)?;
        let mut entry = slot.open.lock().await;
        if !self
            .registry
            .lock()
            .unwrap()
            .slots
            .get(key)
            .is_some_and(|s| std::ptr::eq(s.as_ref(), slot))
        {
            return Err(invalid("This session is no longer selected."));
        }
        if entry
            .as_ref()
            .is_some_and(|open| !open.session.alive() && !open.live.lock().unwrap().running())
            && let Some(dead) = entry.take()
        {
            dead.close().await;
        }
        if entry.is_none() {
            // A shutdown or project removal while the first check runs ends the wait, and nothing is checked again.
            let mut closing = slot.closed.subscribe();
            tokio::select! {
                biased;
                _ = closing.wait_for(|closed| *closed) => return Err(invalid("The session has closed.")),
                () = self.installs.checked(key.harness) => {}
            }
            if *slot.closed.borrow() || self.installs.is_shut() {
                return Err(invalid("The session has closed."));
            }
            if key.harness != Harness::Codex && unusable(key.harness, &self.installs.state(key.harness).install).is_some() {
                // Checked again, so an executable put right since is used.
                let install = self.installs.refresh(key.harness).await;
                if let Some(message) = unusable(key.harness, &install) {
                    return Err(invalid(sentence(message)));
                }
            }
            let starting = self.runtimes.starting(key.harness);
            match self.open(slot, key).await {
                Ok(mut open) => {
                    // Counted until its process ends, even with no call to notice; its endpoint ends with it.
                    let (exited, tools) = (open.session.exited(), open.tools.clone());
                    let ended = async move {
                        exited.await;
                        closed(tools).await;
                    };
                    open.running = Some(runtime::Counted::until(starting.opened(), ended));
                    *entry = Some(open);
                }
                Err(error) => {
                    if !*slot.closed.borrow() {
                        starting.failed(error.to_string());
                    }
                    return Err(error);
                }
            }
        }
        Ok(entry)
    }

    /// A new session for the key, its saved settings applied.
    async fn open(&self, slot: &Slot, key: &Key) -> Result<Open> {
        let record = key.thread.as_ref().map(|id| self.record(id)).transpose()?;
        let native = key.thread.as_ref().and_then(|id| id.0.split_once(':')).map(|(_, native)| native);
        let project = self.project(&key.project)?;
        // The restricted launch is the application's catalog alone.
        let catalog = (self.config.get(key.harness).tools == ToolPolicy::ApplicationCatalog).then(|| self.served.as_ref().and_then(|s| s.application_tools().cloned()));
        let tools = match (&self.served, catalog) {
            (Some(served), None) => Some(Arc::new(slot.during(Bridge::serve(served, Attribution::SessionBound)).await?)),
            (_, Some(Some(app))) => Some(Arc::new(slot.during(Bridge::start(Arc::new(app), Attribution::SessionBound)).await?)),
            (None, None) | (_, Some(None)) => None,
        };
        let fork = key.thread.as_ref().and_then(|id| self.unkept(id));
        let connected = slot
            .during(self.connect(key.harness, &project, native, fork.as_deref(), tools.as_deref().map(Bridge::endpoint)))
            .await;
        let session = match connected {
            Ok(session) => session,
            Err(error) => {
                if let Some(tools) = tools {
                    tools.close().await;
                }
                return Err(error);
            }
        };
        let open = Open {
            tools,
            live: Arc::new(Mutex::new(Live {
                turns: session.take_history(),
                ready: tokio::sync::watch::channel(false).0,
            })),
            session,
            worker: None,
            running: None,
        };
        if *slot.closed.borrow() || native.is_some_and(|id| id != open.session.id()) {
            open.close().await;
            return Err(invalid("The requested session could not be opened."));
        }
        match record.and_then(|r| r.settings) {
            Some(saved) => selections::restore(slot, open, saved.values).await,
            None => Ok(open),
        }
    }

    pub async fn options(
        &self,
        project: &ProjectId,
        harness: Harness,
        thread: Option<&ThreadId>,
        settings: Option<Selections>,
    ) -> Result<Vec<HarnessOption>> {
        let key = self.key(project, harness, thread)?;
        let slot = self.slot(&key)?;
        let entry = self.opened(&slot, &key).await?;
        let open = entry.as_ref().unwrap();
        match settings.filter(|s| !s.is_empty()) {
            Some(settings) => {
                if open.live.lock().unwrap().running() {
                    return Err(invalid("Wait for this turn to end before changing its settings."));
                }
                let options = slot.during(open.session.configure(settings)).await?;
                if let Some(id) = thread {
                    self.store.change_native(id, |t| t.settings = Some(current_settings(&options)));
                    self.seen.record(id, &open.session);
                }
                Ok(options)
            }
            None => Ok(open.session.options()),
        }
    }

    /// The thread's turns as its open session holds them, and a fence taken under the same lock as
    /// each change of them: every event they hold is before the fence, and every one they lack after it.
    pub async fn history(&self, id: &ThreadId) -> Result<(Vec<Turn>, Option<Fence>)> {
        let r = self.record(id)?;
        let key = self.key(&r.project, owner(id), Some(id))?;
        let slot = self.slot(&key)?;
        let entry = self.opened(&slot, &key).await?;
        let live = entry.as_ref().unwrap().live.lock().unwrap();
        let taken = (live.turns.clone(), self.store.fence(owner(id)));
        drop(live);
        self.store.native_summary(id).map(|_| taken).ok_or_else(|| invalid("The thread is no longer available."))
    }

    /// The person has looked at the thread.
    pub fn mark_read(&self, id: &ThreadId) {
        self.store.change_native(id, |t| t.unread = false);
    }

    /// The thread's project, for a thread this manager keeps.
    pub fn project_of(&self, id: &ThreadId) -> Option<ProjectId> {
        self.store.native_summary(id).map(|t| t.project)
    }

    pub async fn send(&self, project: ProjectId, harness: Harness, thread: Option<ThreadId>, message: Message, settings: Selections, input: String) -> Result<ThreadId> {
        self.send_within(project, harness, thread, message, settings, input, None).await
    }

    /// [`Harnesses::send`], its turn starting only where the supplier reports a level within `ceiling`.
    #[allow(clippy::too_many_arguments, reason = "a send's own six and the ceiling it is bounded by")]
    pub async fn send_within(
        &self,
        project: ProjectId,
        harness: Harness,
        thread: Option<ThreadId>,
        message: Message,
        settings: Selections,
        input: String,
        ceiling: Option<Access>,
    ) -> Result<ThreadId> {
        let key = self.key(&project, harness, thread.as_ref())?;
        let slot = self.slot(&key)?;
        // A message sent while its supplier runs a turn it began by itself begins its own once that ends.
        let mut entry = loop {
            let entry = self.opened(&slot, &key).await?;
            let live = entry.as_ref().unwrap().live.clone();
            if !live.lock().unwrap().supplier_running() {
                break entry;
            }
            drop(entry);
            output::supplier_idle(&live).await;
        };
        let open = entry.as_mut().unwrap();
        if open.live.lock().unwrap().engine_running() {
            return Err(invalid("A turn is already running."));
        }
        // Validate settings before creating a visible thread. The adapter updates its native
        // session, so the turn below starts with exactly this selection.
        let options = if settings.is_empty() {
            open.session.options()
        } else {
            slot.during(open.session.configure(settings.clone())).await?
        };
        let applied = current_settings(&options);
        // A thread its assigner bounds starts only once its supplier reports a level within.
        if let Some(ceiling) = ceiling.filter(|c| !selections::admits(harness, open.session.as_ref(), *c)) {
            entry.take().unwrap().close().await;
            return Err(EngineError::access_ceiling(harness, ceiling));
        }
        let id = thread
            .clone()
            .unwrap_or_else(|| ThreadId(format!("{}:{}", harness.prefix(), open.session.id())));
        {
            let mut registry = self.registry.lock().unwrap();
            // A concurrent first send or a project removal may have consumed the draft.
            if registry.closed || !registry.slots.get(&key).is_some_and(|s| Arc::ptr_eq(s, &slot)) {
                return Err(invalid("This session is no longer selected."));
            }
            if thread.is_none() && self.store.native_summary(&id).is_some() {
                return Err(invalid("The harness reused an existing session identifier."));
            }
            if thread.is_none() {
                registry.slots.remove(&key);
                registry.slots.insert(
                    Key {
                        thread: Some(id.clone()),
                        ..key
                    },
                    slot.clone(),
                );
                self.store.publish_native(ThreadSummary {
                    harness,
                    id: id.clone(),
                    project: project.clone(),
                    // A first message from another thread (a brief) gives no title: its assignment gives one.
                    title: chirality_engine_core::assignment::mark::parse(&message.text).is_none().then(|| message.text.chars().take(100).collect()),
                    status: ThreadStatus::Idle,
                    unread: false,
                    forked_from: None,
                    subagent: None,
                    assigned_by: None,
                    updated_at: now(),
                    settings: Some(applied),
                });
            } else {
                self.store.change_native(&id, |t| t.settings = Some(applied));
            }
        }
        self.seen.record(&id, &open.session);
        let out = match TurnOutput::begin(self.store.clone(), open.live.clone(), self.replies.clone(), id.clone(), message.clone()) {
            Ok(out) => out,
            // Its supplier began a turn of its own after it was looked at: this one begins once that
            // ends, sent again; a turn the engine began is refused as it is looked at again.
            Err(_) => {
                let live = open.live.clone();
                drop(entry);
                output::supplier_idle(&live).await;
                return Box::pin(self.send_within(project, harness, thread, message, settings, input, ceiling)).await;
            }
        };
        open.session.hosted(NativeThread { host: out.host(), tools: open.tools.clone(), project: project.clone() });
        let session = open.session.clone();
        let mut completion = completion::Completion::new(out.clone(), session.clone(), id.clone());
        if let Some(tools) = &open.tools && let Err(error) = completion.admit_tools(tools, out.turn_id(), project) {
            completion.end(Err(error.clone()));
            return Err(error);
        }
        open.worker = Some(tokio::spawn(async move {
            let result = session.prompt(input, Selections::new(), out).await;
            completion.end(result);
        }));
        Ok(id)
    }

    pub async fn interrupt(&self, id: &ThreadId) -> Result<()> {
        let r = self.record(id)?;
        let key = self.key(&r.project, owner(id), Some(id))?;
        let slot = self.slot(&key)?;
        let entry = slot.open.lock().await;
        if let Some(open) = &*entry
            && open.live.lock().unwrap().running()
        {
            if let Some(tools) = &open.tools {
                tools.deactivate();
            }
            let mut ready = open.live.lock().unwrap().ready.subscribe();
            let stop = async {
                ready.wait_for(|r| *r).await.map_err(invalid)?;
                if open.live.lock().unwrap().running() {
                    open.session.interrupt().await?;
                }
                Ok(())
            };
            tokio::time::timeout(Duration::from_secs(10), slot.during(stop))
                .await
                .map_err(|_| invalid("The harness did not confirm Stop."))??;
        }
        Ok(())
    }

    pub fn answer(&self, id: &RequestId, answer: Answer) -> Result<()> {
        self.replies.answer(id, answer)
    }

    pub async fn close(&self, project: Option<&ProjectId>) {
        let slots = self.closing(project);
        self.closed(slots, project).await;
    }

    /// The projects as the core has them now.
    pub fn set_projects(&self, projects: Vec<Project>) {
        self.store.set_projects(projects);
    }

    /// Admission closed for the project's sessions (every session's, with
    /// `None`): no new one opens, and a call still waiting ends. The sessions
    /// are ended by [`Harnesses::closed`].
    pub fn closing(&self, project: Option<&ProjectId>) -> Vec<Arc<Slot>> {
        let mut registry = self.registry.lock().unwrap();
        registry.closed |= project.is_none();
        let mut slots = Vec::new();
        registry.slots.retain(|k, slot| {
            if project.is_none_or(|id| id == &k.project) {
                slot.closed.send_replace(true);
                slots.push(slot.clone());
                false
            } else {
                true
            }
        });
        slots
    }

    /// Ends the sessions [`Harnesses::closing`] took.
    pub async fn closed(&self, slots: Vec<Arc<Slot>>, project: Option<&ProjectId>) {
        let mut closing = tokio::task::JoinSet::new();
        for slot in slots {
            closing.spawn(async move {
                if let Some(open) = slot.open.lock().await.take() {
                    open.close().await;
                }
            });
        }
        while closing.join_next().await.is_some() {}
        if project.is_none() {
            self.settle_forks();
        }
        if let Some(project) = project {
            for id in self.store.native_ids(project) {
                self.store.remove_native(&id);
            }
        }
    }
}

const WORKFLOW: &str = "\n\n<workflow>\n";
/// What a session harness is sent for a message: its text, and the workflow picked into it.
pub(crate) fn prompt(workflow_roots: &[std::path::PathBuf], project: impl FnOnce() -> Result<Project>, message: &Message) -> Result<String> {
    if !message.attachments.is_empty() || !message.threads.is_empty() {
        return Err(invalid("This harness takes text and a workflow."));
    }
    let mut text = message.text.clone();
    if let Some(id) = &message.workflow {
        let doc = crate::workflows::document(id, workflow_roots, &project()?.path)?;
        text.push_str(&format!(
            "{WORKFLOW}<name>{}</name>\n<path>{}</path>\n{}\n</workflow>",
            doc.workflow.name,
            id.0,
            doc.body.trim_end()
        ));
    }
    Ok(text)
}

/// Recover a workflow chip from the message in supplier-owned history.
pub(super) fn user_message(input: &str) -> ItemBody {
    let parsed = input.strip_suffix("\n</workflow>").and_then(|body| {
        body.rmatch_indices(WORKFLOW).find_map(|(at, mark)| {
            let mut lines = body[at + mark.len()..].lines();
            lines.next()?.strip_prefix("<name>")?.strip_suffix("</name>")?;
            let path = lines.next()?.strip_prefix("<path>")?.strip_suffix("</path>")?;
            Some((&body[..at], Some(WorkflowId(path.to_string()))))
        })
    });
    let (text, workflow) = parsed.unwrap_or((input, None));
    ItemBody::UserMessage {
        text: text.into(),
        workflow,
        attachments: vec![],
        threads: vec![],
        from: None,
    }
}

/// A message ending as a sentence.
pub fn sentence(message: String) -> String {
    if message.ends_with('.') { message } else { format!("{message}.") }
}
