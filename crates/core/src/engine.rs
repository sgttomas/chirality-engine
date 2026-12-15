//! What an application does through the [`Engine`]: each call reaches a
//! harness only through its adapter on the harness ports.

#![deny(clippy::await_holding_lock)]

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::broadcast;

use crate::api::*;
use crate::assignment::{Assignments, mark};
use crate::ports::{HarnessAdapter, HarnessInstalls, History};
use crate::queue::{Delivery, Ending, Queued, Sender};
use crate::sink::{Gate, SinkMode, Update};
use crate::store::Store;
use crate::{Engine, projects, workflows};

/// What became of a message another thread sent.
#[derive(Debug, PartialEq)]
pub(crate) enum Posted {
    /// It started a turn.
    Now,
    /// It waits for the turn running there to end, or for those before it.
    Later,
}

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
    /// What the engine holds of assignments while it runs.
    pub assignments: Assignments,
    /// The task that reports ended turns, from the engine's start.
    pub reporter: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Core {
    pub(crate) fn adapter(&self, harness: Harness) -> &Arc<dyn HarnessAdapter> {
        self.adapters.iter().find(|a| a.harness() == harness).expect("an adapter for every harness")
    }

    /// `Unsupported` unless the harness's adapter declares `action`.
    pub(crate) fn declares(&self, harness: Harness, action: HarnessAction) -> Result<()> {
        match self.store.harness(harness).capabilities.offers(action) {
            true => Ok(()),
            false => Err(EngineError::unsupported(harness, action)),
        }
    }

    /// `Unsupported` unless the harness declares sending, and attaching and
    /// mentioning threads where the message does either.
    pub(crate) fn admits(&self, harness: Harness, message: &Message) -> Result<()> {
        self.declares(harness, HarnessAction::Send)?;
        if !message.attachments.is_empty() {
            self.declares(harness, HarnessAction::Attach)?;
        }
        if !message.threads.is_empty() {
            self.declares(harness, HarnessAction::Mention)?;
        }
        Ok(())
    }

    /// The settings a turn another thread's message starts runs with: the
    /// receiving thread's own as they are when it starts, read only where
    /// its access is not known.
    pub(crate) fn receiving(&self, thread: &ThreadId) -> TurnSettings {
        let own = self.store.summary(thread).and_then(|s| s.settings).unwrap_or(TurnSettings { access: Access::Unknown, values: Default::default() });
        let access = if own.access == Access::Unknown { Access::ReadOnly } else { own.access };
        self.adapter(crate::ports::owner(thread)).delivery_settings(TurnSettings { access, ..own })
    }

    /// Whether the thread's supplier says a turn of it runs. One that asks the
    /// person something once its last turn has ended asks between turns.
    pub(crate) fn working(&self, thread: &ThreadId) -> bool {
        self.store.working(thread)
    }

    /// A message from another thread its supplier refused, told on the receiving thread.
    pub(crate) fn not_delivered(&self, harness: Harness, thread: &ThreadId, error: &EngineError) {
        let Some(mut summary) = self.store.summary(thread) else { return };
        summary.status = ThreadStatus::Failed { message: format!("A message from another thread was not delivered: {error}") };
        let _ = self.gate.sink(harness, SinkMode::Standard).commit(vec![Update::Thread(summary)]);
    }
}

impl Engine {
    pub(crate) fn core(&self) -> &Core {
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
        let (recorded, forks) = (self.core().store.recorded(project), self.core().store.forks(project));
        for adapter in self.core().adapters.iter() {
            let threads = recorded.iter().filter(|(h, _)| *h == adapter.harness()).map(|(_, t)| t.clone()).collect();
            adapter.recorded(threads);
            adapter.forks(forks.iter().filter(|(h, _, _)| *h == adapter.harness()).map(|(_, t, p)| (t.clone(), p.clone())).collect());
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

    /// A supplier whose one process serves every thread: restarts it on the
    /// active version when none of its work runs (`Invalid`, stopping
    /// nothing, while some does). One with a process per thread: nothing (a
    /// new session runs the active version).
    pub async fn apply_harness_update(&self, harness: Harness) -> Result<()> {
        self.flushed(self.adapter(harness).apply_update().await).await
    }

    /// Ends every harness's supplier processes (one still starting too) and
    /// every turn in them, once; every caller returns when that is done, and
    /// what the routing index could not write before is written once more.
    pub async fn shutdown(&self) {
        self.core().store.stop_deliveries();
        for task in [&self.core().deliverer, &self.core().reporter] {
            if let Some(task) = task.lock().unwrap().take() {
                task.abort();
            }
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

    // Accounts

    /// Starts supplier sign-in. For `SigningIn` the caller opens the supplied URL.
    /// For `BrowserSignIn` the supplier opens the browser and this call waits
    /// until it finishes or the person cancels it.
    pub async fn sign_in(&self, harness: Harness) -> Result<()> {
        self.core().declares(harness, HarnessAction::SignIn)?;
        self.flushed(self.adapter(harness).sign_in().await).await
    }

    pub async fn cancel_sign_in(&self, harness: Harness) -> Result<()> {
        self.core().declares(harness, HarnessAction::SignIn)?;
        self.flushed(self.adapter(harness).cancel_sign_in().await).await
    }

    pub async fn sign_out(&self, harness: Harness) -> Result<()> {
        self.core().declares(harness, HarnessAction::SignOut)?;
        self.flushed(self.adapter(harness).sign_out().await).await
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
        let turns = crate::assignment::shaped(turns);
        // A turn the history shows running, still running as far as its supplier has told.
        if let Some(turn) = turns.last().filter(|t| t.state == TurnState::Running && self.core().working(thread)) {
            self.core().store.turns().found(thread, &turn.id);
        }
        let summary = self.core().store.summary(thread).ok_or_else(|| EngineError::NotFound { what: format!("thread {}", thread.0) })?;
        Ok(ThreadView { summary, turns, seq })
    }

    /// The models and settings the harness's supplier offers for a new
    /// thread in the project or for an existing thread. Passing settings
    /// applies their selections and returns the resulting (possibly different)
    /// choices.
    pub async fn harness_options(&self, project: &ProjectId, harness: Harness, thread: Option<&ThreadId>, settings: Option<TurnSettings>) -> Result<Vec<HarnessOption>> {
        self.flushed(self.adapter(harness).options(project, thread, settings).await).await
    }

    /// Starts a thread on `harness` in a project and sends its first message;
    /// the harness takes the project's prepared session where it has one.
    pub async fn start_thread(&self, project: &ProjectId, harness: Harness, message: Message, settings: TurnSettings) -> Result<ThreadId> {
        self.core().admits(harness, &message)?;
        self.flushed(self.adapter(harness).open(project, message, settings).await).await
    }

    /// Sends a message, through the harness the thread runs on; starts a
    /// turn, or steers the running one where the harness declares steer.
    /// Without it, the message waits in memory for the running turn to end and
    /// then starts a turn of its own, after any that wait before it; one still
    /// waiting when the engine stops is not delivered. A subagent takes none:
    /// it takes its messages only from its parent's agent.
    pub async fn send(&self, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<()> {
        let harness = self.adapter_for(thread)?.harness();
        self.message(thread, harness, message, settings).await
    }

    /// Start a new turn on the selected existing thread only while idle.
    /// Unlike [`Self::send`], this never steers or queues the message. Where
    /// [`HarnessCapabilities::session_settings`] is true, prepare the session
    /// separately. Supplied values must match and Full access must be explicit.
    ///
    /// A refusal leaves the message with the host. After a lost reply, check
    /// the conversation and any host effect before deciding whether to retry.
    /// A leased call can precede the reply. The ID identifies a turn in this
    /// engine, without proving intent, exclusive use, authority or completion.
    pub async fn try_start_turn(&self, project: &ProjectId, thread: &ThreadId, message: Message, settings: TurnSettings) -> Result<TurnAdmission> {
        self.core().gate.flush().await;
        let adapter = self.adapter_for(thread)?.clone();
        self.core().admits(adapter.harness(), &message)?;
        let Some(token) = self.core().store.reserve_turn(project, thread)? else { return Ok(TurnAdmission::NotIdle) };

        // The reservation belongs to the attempt even when its caller leaves.
        let (engine, project, thread) = (self.clone(), project.clone(), thread.clone());
        tokio::spawn(async move {
            let store = &engine.core().store;
            let _reservation = Ending { store, thread: thread.clone(), token, accepted: false };
            let result = adapter.try_start_turn(&project, &thread, message, settings).await;
            engine.core().gate.flush().await;
            if let Ok(TurnAdmission::Accepted { turn }) = &result {
                store.turns().confirm(&thread, token, turn);
            }
            result
        }).await.map_err(|e| EngineError::Invalid { message: e.to_string() })?
    }

    /// A message or report another thread sends, marked as from it: it starts
    /// a turn on an idle thread, or waits behind the running turn and what
    /// waits before it; it never steers.
    pub(crate) async fn deliver(&self, thread: &ThreadId, from: MessageFrom, kind: Delivery, text: &str) -> Result<Posted> {
        // Whether the thread runs is as every adapter has told it so far.
        self.core().gate.flush().await;
        let harness = self.adapter_for(thread)?.harness();
        let message = Message { text: mark::marked(&from, text), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        self.core().admits(harness, &message)?;
        let sender = from.thread.clone();
        let queued = Queued { to: thread.clone(), harness, from: Sender::Thread(from.thread), kind, message, settings: self.core().receiving(thread) };
        let offered = self.offer(queued)?;
        // A report on an assignment closed as it was queued is withdrawn: the close found nothing to drop.
        let closed = matches!(kind, Delivery::Report(_)) && matches!(self.core().store.assignment(&sender), (Some(by), true) if &by == thread);
        if closed {
            self.core().store.turns().drop_reports(thread, &sender);
        }
        let Some((entry, token)) = offered else { return Ok(Posted::Later) };
        let mut ending = Ending { store: &self.core().store, thread: thread.clone(), token, accepted: false };
        if closed {
            return Ok(Posted::Later);
        }
        let after = self.core().store.turns().last_turn(thread);
        let result = self.adapter(harness).prompt(thread, entry.message.clone(), self.core().receiving(thread)).await;
        if result.as_ref().is_err_and(crate::redeliver::uncertain) {
            // Its supplier stopped as it was sent: settled once it is back, the thread taken until then.
            std::mem::forget(ending);
            crate::redeliver::settle(self.inner.clone(), entry, token, after);
            return Ok(Posted::Later);
        }
        ending.accepted = result.is_ok();
        self.core().gate.flush().await;
        result.map(|()| Posted::Now)
    }

    /// The person's message to the thread, refused before it is steered,
    /// sent or queued when its harness does not declare what it needs.
    async fn message(&self, thread: &ThreadId, harness: Harness, message: Message, settings: TurnSettings) -> Result<()> {
        self.core().admits(harness, &message)?;
        let adapter = self.adapter(harness);
        if self.core().declares(harness, HarnessAction::Steer).is_ok() {
            return match self.core().store.summary(thread).is_some_and(|s| s.status == ThreadStatus::Working) {
                true => self.flushed(adapter.steer(thread, message, settings).await).await,
                false => {
                    let token = self.core().store.turns().sending(thread);
                    let (engine, thread) = (self.clone(), thread.clone());
                    tokio::spawn(async move {
                        let mut ending = token.map(|token| Ending { store: &engine.core().store, thread: thread.clone(), token, accepted: false });
                        let result = engine.adapter(harness).prompt(&thread, message, settings).await;
                        engine.core().gate.flush().await;
                        if let Some(ending) = &mut ending {
                            // A successful steer can be acknowledged after
                            // its turn ended. It starts no further turn.
                            ending.accepted = result.is_ok() && engine.core().working(&thread);
                        }
                        result
                    }).await.map_err(|e| EngineError::Invalid { message: e.to_string() })?
                }
            };
        }
        let queued = Queued { to: thread.clone(), harness, from: Sender::Person, kind: Delivery::Message, message, settings };
        let Some((entry, token)) = self.offer(queued)? else { return Ok(()) };
        let mut ending = Ending { store: &self.core().store, thread: thread.clone(), token, accepted: false };
        let result = adapter.prompt(thread, entry.message, entry.settings).await;
        ending.accepted = result.is_ok();
        self.core().gate.flush().await;
        result
    }

    /// A message another thread sends, or its report, as the turn-delivery queue carries it.
    #[cfg(feature = "testkit")]
    pub async fn send_from(&self, thread: &ThreadId, from: ThreadId, report: Option<TurnEnd>, message: Message) -> Result<()> {
        let kind = report.map_or(Delivery::Message, Delivery::Report);
        let title = self.core().store.summary(&from).and_then(|s| s.title);
        self.deliver(thread, MessageFrom { thread: from, title, report }, kind, &message.text).await.map(|_| ())
    }

    /// How many messages wait for the thread's running turn to end, and for every thread's.
    #[cfg(feature = "testkit")]
    pub fn waiting(&self, thread: Option<&ThreadId>) -> usize {
        let queue = self.core().store.turns();
        match thread {
            Some(thread) => queue.waiting(thread).len(),
            None => self.snapshot().threads.iter().map(|t| queue.waiting(&t.id).len()).sum(),
        }
    }

    /// What holds the thread's turns and what is delivered to it: for a test that waited on one in vain.
    #[cfg(feature = "testkit")]
    pub fn delivery_state(&self, thread: &ThreadId) -> String {
        let core = self.core();
        let ordering = std::sync::atomic::Ordering::SeqCst;
        let (holding, held) = core.store.holding();
        format!(
            "queue {}, waiting {:?}, working {}; turn ends looked at for a report {} of {}; assigns opening from {:?}; events held of {holding:?}: {held}",
            core.store.turns().stands(thread),
            core.store.turns().waiting(thread),
            core.working(thread),
            core.assignments.looked.load(ordering),
            core.store.told_ends.load(ordering),
            core.assignments.openers(),
        )
    }

    /// Whether every turn that has ended has been looked at for a report, and what it reported posted.
    #[cfg(feature = "testkit")]
    pub fn reports_settled(&self) -> bool {
        let ordering = std::sync::atomic::Ordering::SeqCst;
        self.core().assignments.looked.load(ordering) >= self.core().store.told_ends.load(ordering)
    }

    /// `read` as `caller`'s agent calls it with `arguments`.
    #[cfg(feature = "testkit")]
    pub async fn read_as(&self, caller: &ThreadId, arguments: serde_json::Value) -> std::result::Result<serde_json::Value, String> {
        crate::assignment::read_as(self, caller, arguments).await
    }

    /// What the core does when a thread that sent queued messages is archived.
    #[cfg(feature = "testkit")]
    pub fn sender_archived(&self, thread: &ThreadId) {
        self.core().store.archived(thread);
    }

    /// What the core does when a thread is closed: what waits for it is dropped.
    #[cfg(feature = "testkit")]
    pub fn receiver_closed(&self, thread: &ThreadId) {
        self.core().store.receiver_closed(thread);
    }

    /// Takes the recipient recorded for this exact turn when it ended.
    #[cfg(feature = "testkit")]
    pub fn take_owed_report(&self, thread: &ThreadId, turn: &TurnId) -> Option<ThreadId> {
        self.core().store.take_owed(thread, turn)
    }

    /// Keep the task slot through admission so shutdown either takes the
    /// deliverer or has already stopped the queue and the offer fails.
    fn offer(&self, queued: Queued) -> Result<Option<(Queued, u64)>> {
        let mut deliverer = self.core().deliverer.lock().unwrap();
        let offered = self.core().store.offer(queued)?;
        if let Some(due) = self.core().store.turns().deliveries() {
            *deliverer = Some(tokio::spawn(crate::queue::deliver(Arc::downgrade(&self.inner), due)));
        }
        Ok(offered)
    }

    /// Stops the thread's running turn; a subagent's too (its parent's agent is not told).
    pub async fn interrupt(&self, thread: &ThreadId) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Stop)?.interrupt(thread).await).await
    }

    /// Stops one of the harness's own subagents in the thread, by its supplier's
    /// id ([`ItemBody::NativeSubagent`]); the thread's turn goes on.
    pub async fn stop_subagent(&self, thread: &ThreadId, subagent: &str) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::StopSubagent)?.stop_subagent(thread, subagent).await).await
    }

    /// A new thread holding this one's history up to and including `through`.
    pub async fn fork(&self, thread: &ThreadId, through: &TurnId) -> Result<ThreadId> {
        self.flushed(self.offering(thread, HarnessAction::Fork)?.fork(thread, through).await).await
    }

    /// Removes the turns from `from` onward from the conversation. Their file
    /// changes stay where the supplier does not undo them.
    pub async fn revert(&self, thread: &ThreadId, from: &TurnId) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Revert)?.revert(thread, from).await).await
    }

    pub async fn rename(&self, thread: &ThreadId, title: String) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Rename)?.rename(thread, title).await).await
    }

    /// Archives the thread, and its subagents with it where its supplier
    /// does. What waits for it, and what it sent that waits, is dropped.
    pub async fn archive(&self, thread: &ThreadId) -> Result<()> {
        self.flushed(self.offering(thread, HarnessAction::Archive)?.close(thread).await).await?;
        self.core().store.archived(thread);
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

#[cfg(test)]
#[path = "engine_between_tests.rs"]
mod between_tests;

#[cfg(test)]
#[path = "engine_neutral_tests.rs"]
mod neutral_tests;

#[cfg(test)]
#[path = "engine_queued_message_tests.rs"]
mod queued_message_tests;

#[cfg(test)]
#[path = "engine_admission_tests.rs"]
mod admission_tests;
