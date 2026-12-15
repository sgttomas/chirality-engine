//! What the Codex adapter keeps of its threads and requests, besides what
//! Codex keeps. Every change is made under one lock and handed to the core,
//! in the same step, through the adapter's sink: the core holds summaries,
//! this holds why they are what they are.

#![deny(clippy::await_holding_lock)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::watch;

use crate::api::*;
use crate::codex_settings::CodexSettings;
use crate::ports::HarnessInstalls;
use crate::sink::{EventSink, RuntimePatch, StreamEvent, Update};
use chirality_engine_core::pending_restart;

/// What the engine keeps about a thread besides what Codex keeps.
#[derive(Clone, Debug)]
pub struct ThreadEntry {
    pub project: ProjectId,
    pub cwd: String,
    pub title: Option<String>,
    pub forked_from: Option<ThreadId>,
    pub updated_at: i64,
    /// The settings of the last turn Codex took. A listing gives the model and
    /// effort only, its access `Unknown`: the access is known once the engine
    /// has started a turn.
    pub settings: Option<CodexSettings>,
    /// Whether `settings.access` is one the engine started a turn with, not a stand-in.
    pub access_known: bool,
    /// The settings of a turn being started, until Codex takes or refuses it.
    pub starting: Option<CodexSettings>,
    pub active_turn: Option<TurnId>,
    /// The last turn Codex ended, so a late `turn/start` answer does not revive it.
    pub last_ended: Option<TurnId>,
    /// A running turn a Stop could not settle: it still shows as running and
    /// can be stopped again, and the next send goes to Codex as a start.
    pub unsettled: Option<TurnId>,
    pub failed: Option<String>,
    pub unread: bool,
    pub subagent: Option<Subagent>,
}

/// A request Codex waits on, with what is needed to answer it.
#[derive(Clone, Debug)]
pub struct Pending {
    pub request: PendingRequest,
    pub generation: u64,
    pub rpc_id: Value,
    pub method: String,
    pub params: Value,
    /// The thread Codex named, which a request shown on an ancestor is still about.
    pub asked_by: ThreadId,
}

impl Pending {
    fn about(&self, thread: &ThreadId) -> bool {
        &self.request.thread == thread || &self.asked_by == thread
    }
}

#[derive(Default)]
struct State {
    projects: Vec<Project>,
    account: Option<Account>,
    /// The models Codex last listed.
    models: Vec<Model>,
    /// Codex's runtime and running version, as the adapter last set them.
    runtime: RuntimePatch,
    threads: HashMap<ThreadId, ThreadEntry>,
    pending: Vec<Pending>,
    /// File changes by Codex item id, for the approval that names only the item.
    file_changes: HashMap<String, Vec<FileDiff>>,
    /// Each subagent's parent, the engine's or not.
    parents: HashMap<ThreadId, ThreadId>,
    /// Counts renames, so a read sent before one does not undo it.
    renames: u64,
    /// Threads an assigner's ceiling bounds: every turn of them runs at the
    /// policy their first turn was started at, whoever's message starts it.
    bounded: std::collections::HashSet<ThreadId>,
    /// The assigner a thread's first message names, where Codex's reply said
    /// it is no fork: an assignment made before the routing index kept them.
    assigners: HashMap<ThreadId, ThreadId>,
}

/// What a snapshot shows of the Codex threads and the projects.
pub struct CodexSnapshot {
    pub threads: Vec<ThreadSummary>,
    pub projects: Vec<Project>,
}

pub struct CodexStore {
    state: Mutex<State>,
    sink: EventSink,
    installs: Arc<dyn HarnessInstalls>,
    changes: watch::Sender<()>,
}

impl CodexStore {
    pub fn new(sink: EventSink, installs: Arc<dyn HarnessInstalls>) -> CodexStore {
        let runtime = RuntimePatch { runtime: Some(HarnessRuntime::Idle), running_version: Some(None) };
        CodexStore { state: Mutex::new(State { runtime, ..State::default() }), sink, installs, changes: watch::channel(()).0 }
    }

    /// The thread runs every turn bounded, as an assigned thread does.
    pub fn bound(&self, thread: &ThreadId) {
        self.state.lock().unwrap().bounded.insert(thread.clone());
    }

    pub fn is_bounded(&self, thread: &ThreadId) -> bool {
        self.state.lock().unwrap().bounded.contains(thread)
    }

    /// `by` assigned the thread, as its first message's mark says; it runs bounded.
    pub fn set_assigner(&self, thread: &ThreadId, by: &ThreadId) {
        let mut state = self.state.lock().unwrap();
        state.bounded.insert(thread.clone());
        let learned = state.assigners.insert(thread.clone(), by.clone()).as_ref() != Some(by);
        if learned && state.threads.contains_key(thread) {
            let told = summary(&state, thread);
            self.commit(&mut state, vec![Update::Thread(told)]);
        }
    }

    /// Hands a step's changes to the core under the state's lock, so they keep the order of the state.
    fn commit(&self, _state: &mut State, updates: Vec<Update>) {
        if updates.is_empty() {
            return;
        }
        // Codex sessions are standard ones, whose commits wait in order and are never refused.
        let _ = self.sink.commit(updates);
        self.changes.send_replace(());
    }

    /// Wakes on each change this store hands to the core.
    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// Waits while the core holds a full queue of changes.
    pub async fn ready(&self) {
        self.sink.ready().await
    }

    /// Codex's state as the snapshot shows it, with the runtime the adapter set.
    pub fn harness(&self, harness: Harness) -> HarnessState {
        let state = self.state.lock().unwrap();
        self.shown(&state, harness)
    }

    fn shown(&self, state: &State, harness: Harness) -> HarnessState {
        let mut shown = self.installs.state(harness);
        if harness == Harness::Codex {
            shown.runtime = state.runtime.runtime.clone().unwrap_or(shown.runtime);
            shown.running_version = state.runtime.running_version.clone().unwrap_or(shown.running_version);
            shown.pending_restart = pending_restart(shown.running_version.as_ref(), &shown.install);
        }
        shown
    }

    /// Changes Codex's runtime and running version; the core tells the change if there is one.
    pub fn change_harness(&self, harness: Harness, change: impl FnOnce(&mut HarnessState)) {
        let mut state = self.state.lock().unwrap();
        let mut shown = self.shown(&state, harness);
        change(&mut shown);
        state.runtime = RuntimePatch { runtime: Some(shown.runtime), running_version: Some(shown.running_version) };
        let patch = state.runtime.clone();
        self.commit(&mut state, vec![Update::Runtime(patch)]);
    }

    pub fn emit(&self, event: StreamEvent) {
        let mut state = self.state.lock().unwrap();
        self.commit(&mut state, vec![Update::Stream(event)]);
    }

    /// An item of a thread's turn, told as it happens.
    pub fn emit_item(&self, thread: ThreadId, turn: TurnId, item: Item) {
        self.emit(StreamEvent::Item { thread, turn, item });
    }

    pub fn set_account(&self, account: Account) {
        let mut state = self.state.lock().unwrap();
        if state.account.as_ref().unwrap_or(&Account::default()) != &account {
            state.account = Some(account.clone());
            self.commit(&mut state, vec![Update::Account(account)]);
        }
    }

    pub fn set_models(&self, models: Vec<Model>) {
        let mut state = self.state.lock().unwrap();
        state.models = models.clone();
        self.commit(&mut state, vec![Update::Models(models)]);
    }

    /// The models Codex last listed.
    pub fn models(&self) -> Vec<Model> {
        self.state.lock().unwrap().models.clone()
    }

    pub fn projects(&self) -> Vec<Project> {
        self.state.lock().unwrap().projects.clone()
    }

    /// The projects as the core has them now.
    pub fn set_projects(&self, projects: Vec<Project>) {
        self.state.lock().unwrap().projects = projects;
    }

    /// How many renames there have been; see [`CodexStore::upsert_thread`].
    pub fn renames(&self) -> u64 {
        self.state.lock().unwrap().renames
    }

    /// A rename is starting, or Codex reported one.
    pub fn renamed(&self) {
        self.state.lock().unwrap().renames += 1;
    }

    pub fn thread(&self, id: &ThreadId) -> Option<ThreadEntry> {
        self.state.lock().unwrap().threads.get(id).cloned()
    }

    pub fn summary(&self, id: &ThreadId) -> Option<ThreadSummary> {
        let state = self.state.lock().unwrap();
        state.threads.contains_key(id).then(|| summary(&state, id))
    }

    /// Check before loading and again at dispatch. The reader cannot finish
    /// handling a request between checking the store and checking the wire.
    pub(super) fn if_idle(
        &self,
        id: &ThreadId,
        project: &ProjectId,
        previous: Option<&TurnId>,
        client: &crate::rpc::RpcClient,
        reserve: impl FnOnce(&mut ThreadEntry),
    ) -> Result<bool> {
        let mut state = self.state.lock().unwrap();
        let Some(entry) = state.threads.get(id).filter(|e| &e.project == project && e.subagent.is_none())
            .filter(|_| state.projects.iter().any(|p| &p.id == project))
        else {
            return Err(EngineError::NotFound { what: "selected conversation".into() });
        };
        if entry.last_ended.as_ref() != previous || summary(&state, id).status != ThreadStatus::Idle
            || client.pending_on(&id.0, |source| shown_on(&state, ThreadId(source.into())) == *id)
        {
            return Ok(false);
        }
        reserve(state.threads.get_mut(id).unwrap());
        Ok(true)
    }

    /// The Codex threads, newest first, and the projects, as a snapshot shows them.
    pub fn snapshot(&self) -> CodexSnapshot {
        let mut threads = self.summaries();
        threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        CodexSnapshot { threads, projects: self.projects() }
    }

    /// Every thread's summary, as the core has it.
    pub fn summaries(&self) -> Vec<ThreadSummary> {
        let state = self.state.lock().unwrap();
        state.threads.keys().map(|id| summary(&state, id)).collect()
    }

    pub fn thread_ids(&self) -> Vec<ThreadId> {
        self.state.lock().unwrap().threads.keys().cloned().collect()
    }

    /// Adds or replaces a thread, built from what is known of it in the same
    /// step (so no change made meanwhile is lost), and announces it if its
    /// summary changed.
    /// `read_at` is [`CodexStore::renames`] when the reply being adopted was asked
    /// for: after a rename since, the known title stays.
    /// With `known_only`, a thread no longer in the snapshot (archived meanwhile) is left out.
    pub fn upsert_thread(&self, id: ThreadId, read_at: Option<u64>, known_only: bool, build: impl FnOnce(Option<&ThreadEntry>) -> ThreadEntry) {
        let mut state = self.state.lock().unwrap();
        if known_only && !state.threads.contains_key(&id) {
            return;
        }
        let before = state.threads.contains_key(&id).then(|| summary(&state, &id));
        let mut entry = build(state.threads.get(&id));
        let renamed_since = read_at.is_some_and(|at| at != state.renames);
        if let Some(title) = state.threads.get(&id).and_then(|e| e.title.clone()).filter(|_| renamed_since) {
            entry.title = Some(title);
        }
        state.threads.insert(id.clone(), entry);
        let after = summary(&state, &id);
        if before.as_ref() != Some(&after) {
            self.commit(&mut state, vec![Update::Thread(after)]);
        }
    }

    /// Changes a known thread and announces it if its summary changed.
    /// Returns what `change` returned, or `None` for an unknown thread.
    pub fn update_thread<R>(&self, id: &ThreadId, change: impl FnOnce(&mut ThreadEntry) -> R) -> Option<R> {
        let mut state = self.state.lock().unwrap();
        let before = state.threads.contains_key(id).then(|| summary(&state, id))?;
        let result = change(state.threads.get_mut(id)?);
        let after = summary(&state, id);
        if after != before {
            self.commit(&mut state, vec![Update::Thread(after)]);
        }
        Some(result)
    }

    /// Removes a thread, and the requests about it, which no one can answer once it is gone.
    pub fn remove_thread(&self, id: &ThreadId) {
        self.drop_requests(id);
        let mut state = self.state.lock().unwrap();
        if state.threads.remove(id).is_some() {
            self.commit(&mut state, vec![Update::ThreadRemoved(id.clone())]);
        }
    }

    /// Drops the requests about a thread Codex has archived, deleted or closed.
    pub fn drop_requests(&self, thread: &ThreadId) {
        self.resolve(|p| p.about(thread));
    }

    pub fn remember_file_change(&self, item: &str, files: Vec<FileDiff>) {
        self.state.lock().unwrap().file_changes.insert(item.to_string(), files);
    }

    pub fn file_change(&self, item: &str) -> Vec<FileDiff> {
        self.state.lock().unwrap().file_changes.get(item).cloned().unwrap_or_default()
    }

    pub fn add_pending(&self, pending: Pending) {
        let mut state = self.state.lock().unwrap();
        let thread = pending.request.thread.clone();
        let mut updates = vec![Update::Pending(pending.request.clone())];
        state.pending.push(pending);
        // A subagent's finishing is its parent's to tell, so its request leaves no mark once answered.
        if let Some(entry) = state.threads.get_mut(&thread).filter(|e| e.subagent.is_none()) {
            entry.unread = true;
        }
        if state.threads.contains_key(&thread) {
            updates.push(Update::Thread(summary(&state, &thread)));
        }
        self.commit(&mut state, updates);
    }

    /// Removes one request and announces it; `None` if it is already gone,
    /// so a request is answered once however often the person presses.
    pub fn take_pending(&self, id: &RequestId) -> Option<Pending> {
        let taken = self.pending(id)?;
        let mut found = false;
        self.resolve(|p| {
            let hit = &p.request.id == id;
            found |= hit;
            hit
        });
        found.then_some(taken)
    }

    /// The top-level threads the engine has in `project`, newest first.
    pub fn roots_in(&self, project: &ProjectId) -> Vec<ThreadId> {
        let state = self.state.lock().unwrap();
        let mut roots: Vec<(&ThreadId, &ThreadEntry)> = state.threads.iter().filter(|(_, e)| &e.project == project && e.subagent.is_none()).collect();
        roots.sort_by(|a, b| b.1.updated_at.cmp(&a.1.updated_at).then_with(|| a.0.cmp(b.0)));
        roots.into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// Records a thread's parent, unless that would make a thread its own ancestor.
    pub fn set_parent(&self, child: ThreadId, parent: ThreadId) {
        let mut state = self.state.lock().unwrap();
        if !ancestors(&state.parents, parent.clone()).any(|a| a == child) {
            state.parents.insert(child, parent);
        }
    }

    /// The thread a request is shown on: its own, or for a subagent the engine
    /// does not have, the nearest ancestor it has.
    pub fn shown_on(&self, thread: ThreadId) -> ThreadId {
        shown_on(&self.state.lock().unwrap(), thread)
    }

    /// The thread an application's tool call shows on: its root ancestor.
    pub fn owner(&self, thread: ThreadId) -> ThreadId {
        let state = self.state.lock().unwrap();
        ancestors(&state.parents, thread.clone()).last().unwrap_or(thread)
    }

    pub fn pending(&self, id: &RequestId) -> Option<Pending> {
        self.state.lock().unwrap().pending.iter().find(|p| &p.request.id == id).cloned()
    }

    /// Removes the requests `matches` selects, announcing each.
    pub fn resolve(&self, mut matches: impl FnMut(&Pending) -> bool) {
        let mut state = self.state.lock().unwrap();
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.pending).into_iter().partition(|p| matches(p));
        state.pending = kept;
        let mut updates = Vec::new();
        for p in gone {
            updates.push(Update::Resolved(p.request.id.clone()));
            if state.threads.contains_key(&p.request.thread) {
                updates.push(Update::Thread(summary(&state, &p.request.thread)));
            }
        }
        self.commit(&mut state, updates);
    }
}

fn shown_on(state: &State, thread: ThreadId) -> ThreadId {
    ancestors(&state.parents, thread.clone()).find(|t| state.threads.contains_key(t)).unwrap_or(thread)
}

/// A thread, then each ancestor in turn; it ends at a thread seen before, so a cycle cannot hold it.
fn ancestors(parents: &HashMap<ThreadId, ThreadId>, thread: ThreadId) -> impl Iterator<Item = ThreadId> + '_ {
    let mut seen = std::collections::HashSet::new();
    std::iter::successors(Some(thread), |t| parents.get(t).cloned()).take_while(move |t| seen.insert(t.clone()))
}

fn summary(state: &State, id: &ThreadId) -> ThreadSummary {
    let entry = &state.threads[id];
    let waiting = |question: bool| state.pending.iter().any(|p| &p.request.thread == id && matches!(p.request.request, Request::Question { .. }) == question);
    let status = if waiting(false) {
        ThreadStatus::NeedsApproval
    } else if waiting(true) {
        ThreadStatus::NeedsAnswer
    } else if entry.active_turn.is_some() {
        ThreadStatus::Working
    } else if let Some(message) = &entry.failed {
        ThreadStatus::Failed { message: message.clone() }
    } else {
        ThreadStatus::Idle
    };
    ThreadSummary {
        harness: Harness::Codex,
        id: id.clone(),
        project: entry.project.clone(),
        title: entry.title.clone(),
        status,
        unread: entry.unread,
        forked_from: entry.forked_from.clone(),
        subagent: entry.subagent.clone(),
        assigned_by: state.assigners.get(id).cloned(),
        updated_at: entry.updated_at,
        settings: entry.starting.as_ref().or(entry.settings.as_ref()).map(CodexSettings::told),
    }
}

#[cfg(test)]
#[path = "codex_store_tests.rs"]
pub(crate) mod tests;
