//! What an application does through the [`Engine`]: each call reaches a
//! harness only through its adapter on the harness ports.

#![deny(clippy::await_holding_lock)]

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::broadcast;

use crate::api::*;
use crate::ports::{HarnessAdapter, HarnessInstalls, History, SessionSettings, unavailable};
use crate::queue::{Delivery, Ending, Queued, Sender};
use crate::sink::Gate;
use crate::store::Store;
use crate::{Engine, projects, workflows};

/// The harness-agnostic core: the store, the one order every adapter's
/// changes take, the adapters and the installs it reaches through the ports.
pub(crate) struct Core {
    pub store: Arc<Store>,
    pub gate: Arc<Gate>,
    /// Each harness's adapter.
    pub adapters: Vec<Arc<dyn HarnessAdapter>>,
    pub installs: Arc<dyn HarnessInstalls>,
    pub config: Arc<EngineConfig>,
    /// One change of the projects at a time, told to every adapter before the next.
    pub projects: tokio::sync::Mutex<()>,
    /// The task that makes the turn-delivery queue's deliveries, from the first message on.
    pub deliverer: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Core {
    pub(crate) fn adapter(&self, harness: Harness) -> &Arc<dyn HarnessAdapter> {
        self.adapters.iter().find(|a| a.harness() == harness).expect("an adapter for every harness")
    }

    /// `Unsupported` unless the harness's adapter declares `action`.
    fn declares(&self, harness: Harness, action: HarnessAction) -> Result<()> {
        match self.store.harness(harness).capabilities.offers(action) {
            true => Ok(()),
            false => Err(EngineError::unsupported(harness, action)),
        }
    }

    /// `Unsupported` unless the harness declares sending, and attaching and
    /// mentioning threads where the message does either.
    fn admits(&self, harness: Harness, message: &Message) -> Result<()> {
        self.declares(harness, HarnessAction::Send)?;
        if !message.attachments.is_empty() {
            self.declares(harness, HarnessAction::Attach)?;
        }
        if !message.threads.is_empty() {
            self.declares(harness, HarnessAction::Mention)?;
        }
        Ok(())
    }
}

impl Engine {
    fn core(&self) -> &Core {
        &self.inner
    }

    pub(crate) fn adapter(&self, harness: Harness) -> &Arc<dyn HarnessAdapter> {
        self.core().adapter(harness)
    }

    /// `result`, once every change the call made is applied: what it changed is in the snapshot.
    async fn flushed<T>(&self, result: T) -> T {
        self.core().gate.flush().await;
        result
    }

    /// The adapter of the harness the routing index routes the thread to.
    fn adapter_for(&self, thread: &ThreadId) -> Result<&Arc<dyn HarnessAdapter>> {
        let harness = self.core().store.routed(thread).ok_or_else(|| EngineError::NotFound { what: format!("thread {}", thread.0) })?;
        Ok(self.adapter(harness))
    }

    /// The adapter of the thread's harness, which declares `action`; nothing
    /// reaches a supplier for an action its harness does not declare.
    fn offering(&self, thread: &ThreadId, action: HarnessAction) -> Result<&Arc<dyn HarnessAdapter>> {
        let adapter = self.adapter_for(thread)?;
        self.core().declares(adapter.harness(), action)?;
        Ok(adapter)
    }

    /// Tells each adapter its threads in `project`, as the routing index recorded them.
    pub(crate) fn take_recorded(&self, project: &ProjectId) {
        let recorded = self.core().store.recorded(project);
        for adapter in self.core().adapters.iter() {
            let threads = recorded.iter().filter(|(h, _)| *h == adapter.harness()).map(|(_, t)| t.clone()).collect();
            adapter.recorded(threads);
        }
    }

    /// The adapters in turn, the session harnesses first: their threads are taken in as they were.
    fn adapters_in_turn(&self) -> impl Iterator<Item = &Arc<dyn HarnessAdapter>> {
        self.core().adapters.iter().rev()
    }

    // Harnesses

    /// Reads each managed harness's `active.json` again, then its release
    /// channel: `update_available` is set where a newer version is offered. A
    /// channel that cannot be read changes nothing. `Invalid` with update checks off.
    pub async fn check_harness_updates(&self) -> Result<()> {
        self.flushed(self.core().installs.check_updates().await).await
    }

    /// Installs a managed harness from its official channel; returns once
    /// accepted, its progress and result arriving as `Event::Harness`.
    pub async fn install_harness(&self, harness: Harness) -> Result<()> {
        self.flushed(self.core().installs.install(harness, false).await).await
    }

    /// Updates a managed harness to its channel's newest version, as [`Engine::install_harness`].
    pub async fn update_harness(&self, harness: Harness) -> Result<()> {
        self.flushed(self.core().installs.install(harness, true).await).await
    }

    /// Cancels an install or update in flight; the installation is as it was.
    pub async fn cancel_harness_install(&self, harness: Harness) -> Result<()> {
        self.flushed(self.core().installs.cancel(harness).await).await
    }

    /// Makes the previous version active again, checked and probed first.
    pub async fn rollback_harness(&self, harness: Harness) -> Result<()> {
        self.flushed(self.core().installs.rollback(harness).await).await
    }

    /// Codex: restarts it on the active version when no Codex work runs
    /// (`Invalid`, stopping nothing, while some does). Antigravity and Claude
    /// Code: nothing (a new session runs the active version).
    pub async fn apply_harness_update(&self, harness: Harness) -> Result<()> {
        self.flushed(self.adapter(harness).apply_update().await).await
    }

    /// Ends Codex (one still starting too) and every turn in it, once; every
    /// caller returns when that is done, and what the routing index could not
    /// write before is written once more.
    pub async fn shutdown(&self) {
        self.core().store.turns().shutdown();
        if let Some(deliverer) = self.core().deliverer.lock().unwrap().take() {
            deliverer.abort();
        }
        for adapter in self.core().adapters.iter() {
            adapter.shutdown().await;
        }
        self.core().gate.flush().await;
        self.core().store.save_routes();
    }

    pub fn snapshot(&self) -> Snapshot {
        self.core().store.snapshot()
    }

    /// Every change from now on, in order and numbered ([`Numbered`]); a
    /// receiver that lags has missed some and reads the snapshot again.
    pub fn subscribe(&self) -> broadcast::Receiver<Numbered> {
        self.core().store.subscribe()
    }

    // Account

    /// Starts a ChatGPT sign-in; the account becomes `SigningIn { url }`.
    pub async fn sign_in(&self) -> Result<()> {
        self.flushed(self.adapter(Harness::Codex).sign_in().await).await
    }

    pub async fn cancel_sign_in(&self) -> Result<()> {
        self.flushed(self.adapter(Harness::Codex).cancel_sign_in().await).await
    }

    pub async fn sign_out(&self) -> Result<()> {
        self.flushed(self.adapter(Harness::Codex).sign_out().await).await
    }

    // Projects

    pub async fn add_project(&self, path: PathBuf) -> Result<Project> {
        let project = projects::project_for(&path)?;
        let _one = self.core().projects.lock().await;
        let mut projects = self.core().store.projects();
        if let Some(existing) = projects.iter().find(|p| p.id == project.id) {
            return Ok(existing.clone());
        }
        projects.push(project.clone());
        projects::save(&self.core().config.state_dir, &projects)?;
        self.core().store.set_projects(projects.clone());
        for adapter in self.core().adapters.iter() {
            adapter.projects_changed(&projects);
        }
        self.take_recorded(&project.id);
        for adapter in self.adapters_in_turn() {
            self.flushed(adapter.project_added(&project).await).await?;
        }
        Ok(project)
    }

    pub async fn remove_project(&self, project: &ProjectId) -> Result<()> {
        let _one = self.core().projects.lock().await;
        let mut projects = self.core().store.projects();
        let before = projects.len();
        projects.retain(|p| &p.id != project);
        if projects.len() == before {
            return Err(EngineError::NotFound { what: format!("project {}", project.0) });
        }
        projects::save(&self.core().config.state_dir, &projects)?;
        self.core().store.set_projects(projects.clone());
        for adapter in self.core().adapters.iter() {
            adapter.projects_changed(&projects);
        }
        for adapter in self.adapters_in_turn() {
            adapter.project_removed(project).await;
            self.core().gate.flush().await;
        }
        Ok(())
    }

    fn project(&self, id: &ProjectId) -> Result<Project> {
        self.core().store.projects().into_iter().find(|p| &p.id == id).ok_or_else(|| EngineError::NotFound { what: format!("project {}", id.0) })
    }

    // Workflows

    /// The workflows available in a project: the configured roots and its own.
    pub async fn workflows(&self, project: &ProjectId) -> Result<Vec<Workflow>> {
        let project = self.project(project)?;
        Ok(workflows::list(&self.core().config.workflow_roots, &project.path))
    }

    /// A workflow's instructions, its `WORKFLOW.md`, for the person to read, with its name, summary
    /// and source from the same read; only one of the project's workflows (the configured roots and
    /// its own) is read.
    pub async fn read_workflow(&self, project: &ProjectId, workflow: &WorkflowId) -> Result<WorkflowDocument> {
        let project = self.project(project)?;
        workflows::document(workflow, &self.core().config.workflow_roots, &project.path)
    }

    // Threads

    /// The thread's history from its supplier, numbered by the last event
    /// before it was asked for: every event after that number is applied over it.
    pub async fn read_thread(&self, thread: &ThreadId) -> Result<ThreadView> {
        let adapter = self.adapter_for(thread)?;
        adapter.start().await?;
        self.core().gate.flush().await;
        let seq = self.core().store.seq();
        let history = adapter.history(thread).await?;
        self.core().gate.flush().await;
        let named = history.named_since();
        let (turns, seq) = match history {
            History::Turns(turns) => (turns, seq),
            History::Fenced { turns, fence } => (turns, self.core().gate.resolve(fence).unwrap_or(seq)),
            History::Unkept { .. } => (Vec::new(), named.or_else(|| self.core().store.born(thread)).unwrap_or(seq)),
        };
        let turns = self.core().store.marked(thread, turns);
        let summary = self.core().store.summary(thread).ok_or_else(|| EngineError::NotFound { what: format!("thread {}", thread.0) })?;
        Ok(ThreadView { summary, turns, seq })
    }

    /// The model and settings the runtime offers for this project draft or existing thread.
    /// Passing a selection applies it and returns the resulting (possibly different) choices.
    pub async fn harness_options(&self, project: &ProjectId, harness: Harness, thread: Option<&ThreadId>, settings: Option<HarnessSettings>) -> Result<Vec<HarnessOption>> {
        self.flushed(self.adapter(harness).options(project, thread, settings).await).await
    }

    /// Starts a thread with a session-oriented harness, taking the project's prepared session if present.
    pub async fn start_harness_thread(&self, project: &ProjectId, harness: Harness, message: Message, settings: HarnessSettings) -> Result<ThreadId> {
        self.core().admits(harness, &message)?;
        self.flushed(self.adapter(harness).open(project, message, SessionSettings::Harness(settings)).await).await
    }

    /// Sends through the harness that owns the thread, as [`Engine::send`].
    pub async fn send_harness(&self, thread: &ThreadId, message: Message, settings: HarnessSettings) -> Result<()> {
        let harness = self.core().store.summary(thread).and_then(|s| s.harness).ok_or_else(|| EngineError::NotFound { what: format!("harness thread {}", thread.0) })?;
        self.message(thread, harness, Sender::Person, Delivery::Message, message, SessionSettings::Harness(settings)).await
    }

    /// Starts a thread in a project and sends its first message.
    pub async fn start_thread(&self, project: &ProjectId, message: Message, settings: TurnSettings) -> Result<ThreadId> {
        self.core().admits(Harness::Codex, &message)?;
        self.flushed(self.adapter(Harness::Codex).open(project, message, SessionSettings::Turn(settings)).await).await
    }

    /// Sends a message; starts a turn, or steers the running one where the
    /// thread's harness declares steer. Without it, the message waits in
    /// memory for the running turn to end and then starts a turn of its own,
    /// after any that wait before it; one still waiting when the engine stops
    /// is not delivered. A subagent takes none: Codex takes its messages only
    /// from its parent's agent.
    pub async fn send(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
        let harness = self.adapter_for(thread)?.harness();
        self.message(thread, harness, Sender::Person, Delivery::Message, message, SessionSettings::Turn(settings)).await
    }

    /// A message from `from` to the thread, refused before it is steered,
    /// sent or queued when its harness does not declare what it needs or
    /// takes other settings.
    async fn message(&self, thread: &ThreadId, harness: Harness, from: Sender, kind: Delivery, message: Message, settings: SessionSettings) -> Result<()> {
        self.core().admits(harness, &message)?;
        let adapter = self.adapter(harness);
        if !adapter.takes(&settings) {
            return Err(unavailable());
        }
        if self.core().declares(harness, HarnessAction::Steer).is_ok() {
            return match self.core().store.summary(thread).is_some_and(|s| s.status == ThreadStatus::Working) {
                true => self.flushed(adapter.steer(thread, message, settings).await).await,
                false => self.flushed(adapter.prompt(thread, message, settings).await).await,
            };
        }
        self.start_deliverer();
        let queued = Queued { to: thread.clone(), harness, from, kind, message, settings };
        let Some((entry, token)) = self.core().store.turns().offer(queued) else { return Ok(()) };
        let _ending = Ending { queue: self.core().store.turns(), thread: thread.clone(), token };
        let result = adapter.prompt(thread, entry.message, entry.settings).await;
        self.core().gate.flush().await;
        result
    }

    /// A message another thread sends, or its report, as the turn-delivery queue carries it.
    #[cfg(feature = "testkit")]
    pub async fn send_from(&self, thread: &ThreadId, from: ThreadId, report: Option<TurnEnd>, message: Message, settings: SessionSettings) -> Result<()> {
        let harness = self.adapter_for(thread)?.harness();
        let kind = report.map_or(Delivery::Message, Delivery::Report);
        self.message(thread, harness, Sender::Thread(from), kind, message, settings).await
    }

    /// What the core does when a thread that sent queued messages is archived.
    #[cfg(feature = "testkit")]
    pub fn sender_archived(&self, thread: &ThreadId) {
        self.core().store.turns().archived(thread);
    }

    /// What the core does when a thread is closed: what waits for it is dropped.
    #[cfg(feature = "testkit")]
    pub fn receiver_closed(&self, thread: &ThreadId) {
        self.core().store.turns().closed(thread);
    }

    /// The thread the thread's last ended turn owes a report.
    #[cfg(feature = "testkit")]
    pub fn owed_report(&self, thread: &ThreadId) -> Option<ThreadId> {
        self.core().store.owed(thread)
    }

    /// Starts the task that makes the queue's deliveries, once.
    fn start_deliverer(&self) {
        if let Some(due) = self.core().store.turns().deliveries() {
            let task = tokio::spawn(crate::queue::deliver(Arc::downgrade(&self.inner), due));
            *self.core().deliverer.lock().unwrap() = Some(task);
        }
    }

    /// Stops the thread's running turn; a subagent's too (its parent's agent is not told).
    pub async fn interrupt(&self, thread: &ThreadId) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Stop)?.interrupt(thread).await).await
    }

    /// A new thread holding this one's history up to and including `through`.
    pub async fn fork(&self, thread: &ThreadId, through: &TurnId) -> Result<ThreadId> {
        self.flushed(self.offering(thread, HarnessAction::Fork)?.fork(thread, through).await).await
    }

    /// Removes the turns from `from` onward from the conversation. Codex does
    /// not undo their file changes.
    pub async fn revert(&self, thread: &ThreadId, from: &TurnId) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Revert)?.revert(thread, from).await).await
    }

    pub async fn rename(&self, thread: &ThreadId, title: String) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Rename)?.rename(thread, title).await).await
    }

    /// Archives the thread; Codex archives its subagents with it. What waits
    /// for it, and what it sent that waits, is dropped.
    pub async fn archive(&self, thread: &ThreadId) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Archive)?.close(thread).await).await?;
        self.core().store.turns().archived(thread);
        Ok(())
    }

    /// The person has looked at the thread.
    pub fn mark_read(&self, thread: &ThreadId) {
        if let Ok(adapter) = self.adapter_for(thread) {
            adapter.mark_read(thread);
        }
        self.core().gate.flush_now();
    }

    // The person's part

    /// The person's answer, passed to the supplier that asked as it is given.
    pub async fn answer(&self, request: &RequestId, answer: Answer) -> Result<()> {
        self.core().gate.flush().await;
        let harness = self.core().store.request_owner(request).ok_or_else(|| EngineError::NotFound { what: format!("request {}", request.0) })?;
        self.flushed(self.adapter(harness).answer(request, answer).await).await
    }

    /// A text file inside the project folder, for a preview; a path outside it is refused.
    pub async fn read_file(&self, project: &ProjectId, path: PathBuf) -> Result<String> {
        let project = self.project(project)?;
        projects::read_file(&project, path)
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "engine_queue_tests.rs"]
mod queue_tests;
