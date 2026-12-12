//! What the Antigravity and Claude Code adapters keep of their threads and
//! requests. Every change is made under one lock and handed to the core, in
//! the same step, through the sink of the harness the thread belongs to.

#![deny(clippy::await_holding_lock)]

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::api::*;
use crate::ports::owner;
use crate::sink::{EventSink, Fence, RuntimePatch, StreamEvent, Update};

#[derive(Default)]
struct State {
    threads: HashMap<ThreadId, ThreadSummary>,
    requests: HashSet<RequestId>,
    projects: Vec<Project>,
}

pub struct NativeStore {
    state: Mutex<State>,
    sinks: Vec<EventSink>,
}

impl NativeStore {
    /// One sink for each harness whose threads it keeps.
    pub fn new(sinks: Vec<EventSink>) -> NativeStore {
        NativeStore { state: Mutex::default(), sinks }
    }

    fn sink(&self, harness: Harness) -> &EventSink {
        self.sinks.iter().find(|s| s.harness() == harness).expect("a sink for every session harness")
    }

    /// Hands a step's changes to the core under the state's lock, so they keep the order of the state.
    fn commit(&self, _state: &mut State, harness: Harness, updates: Vec<Update>) {
        // Session harnesses run standard sessions, whose commits wait in order and are never refused.
        let _ = self.sink(harness).commit(updates);
    }

    /// Waits while the core holds a full queue of changes.
    pub async fn ready(&self, harness: Harness) {
        self.sink(harness).ready().await
    }

    /// A place in the core's order after every change this store has handed over;
    /// `None` when a contained session's sink is full.
    pub fn fence(&self, harness: Harness) -> Option<Fence> {
        self.sink(harness).fence().ok()
    }

    pub fn projects(&self) -> Vec<Project> {
        self.state.lock().unwrap().projects.clone()
    }

    /// The projects as the core has them now.
    pub fn set_projects(&self, projects: Vec<Project>) {
        self.state.lock().unwrap().projects = projects;
    }

    pub(super) fn set_account(&self, harness: Harness, account: Account) {
        self.commit(&mut self.state.lock().unwrap(), harness, vec![Update::Account(account)]);
    }

    pub fn set_runtime(&self, harness: Harness, runtime: HarnessRuntime) {
        let mut state = self.state.lock().unwrap();
        self.commit(&mut state, harness, vec![Update::Runtime(RuntimePatch { runtime: Some(runtime), running_version: None })]);
    }

    pub fn native_summary(&self, thread: &ThreadId) -> Option<ThreadSummary> {
        self.state.lock().unwrap().threads.get(thread).cloned()
    }

    /// The threads it keeps in `project`.
    pub fn native_ids(&self, project: &ProjectId) -> Vec<ThreadId> {
        self.state.lock().unwrap().threads.values().filter(|t| &t.project == project).map(|t| t.id.clone()).collect()
    }

    pub fn publish_native(&self, thread: ThreadSummary) {
        let mut state = self.state.lock().unwrap();
        if state.threads.get(&thread.id) != Some(&thread) {
            state.threads.insert(thread.id.clone(), thread.clone());
            self.commit(&mut state, owner(&thread.id), vec![Update::Thread(thread)]);
        }
    }

    pub fn change_native(&self, id: &ThreadId, change: impl FnOnce(&mut ThreadSummary)) {
        let mut state = self.state.lock().unwrap();
        if let Some(thread) = state.threads.get_mut(id) {
            change(thread);
            let thread = thread.clone();
            self.commit(&mut state, owner(id), vec![Update::Thread(thread)]);
        }
    }

    /// Where the thread was forked, kept until its supplier has made it; none once it has.
    pub fn fork_point(&self, id: &ThreadId, point: Option<chirality_engine_core::ForkPoint>) {
        let mut state = self.state.lock().unwrap();
        self.commit(&mut state, owner(id), vec![Update::Fork(id.clone(), point)]);
    }

    pub fn remove_native(&self, id: &ThreadId) {
        let mut state = self.state.lock().unwrap();
        if state.threads.remove(id).is_some() {
            self.commit(&mut state, owner(id), vec![Update::ThreadRemoved(id.clone())]);
        }
    }

    pub fn native_request(&self, request: PendingRequest) {
        let mut state = self.state.lock().unwrap();
        state.requests.insert(request.id.clone());
        let harness = owner(&request.thread);
        self.commit(&mut state, harness, vec![Update::Pending(request)]);
    }

    pub fn resolve_native(&self, thread: &ThreadId, request: &RequestId) {
        let mut state = self.state.lock().unwrap();
        if state.requests.remove(request) {
            self.commit(&mut state, owner(thread), vec![Update::Resolved(request.clone())]);
        }
    }

    pub fn emit(&self, event: StreamEvent) {
        let thread = match &event {
            StreamEvent::TurnStarted { thread, .. } | StreamEvent::SupplierTurnStarted { thread, .. } | StreamEvent::TurnEnded { thread, .. } | StreamEvent::Item { thread, .. } | StreamEvent::ItemDelta { thread, .. } => thread.clone(),
        };
        let mut state = self.state.lock().unwrap();
        self.commit(&mut state, owner(&thread), vec![Update::Stream(event)]);
    }
}

/// A store over a core of its own: the core, and the store.
#[cfg(any(test, feature = "testkit"))]
pub fn detached() -> (chirality_engine_core::Observed, std::sync::Arc<NativeStore>) {
    let gate = crate::sink::Gate::empty();
    let core = gate.observed();
    let sinks = [Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, crate::sink::SinkMode::Standard)).to_vec();
    (core, std::sync::Arc::new(NativeStore::new(sinks)))
}

#[cfg(test)]
#[path = "native_store_tests.rs"]
mod commit_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_change_reaches_the_core_through_its_harness() {
        let (core, store) = detached();
        let id = ThreadId("claudeCode:s".into());
        let summary = ThreadSummary {
            id: id.clone(),
            harness: Harness::ClaudeCode,
            project: ProjectId("p".into()),
            title: None,
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: None,
            subagent: None,
            assigned_by: None,
            updated_at: 1,
            settings: None,
        };
        store.publish_native(summary.clone());
        store.publish_native(summary);
        assert_eq!(core.seq(), 1, "the same summary is told once");
        let request = RequestId("harness-request-1".into());
        store.native_request(PendingRequest { id: request.clone(), thread: id.clone(), request: Request::Permissions { reason: None } });
        assert_eq!(core.request_owner(&request), Some(Harness::ClaudeCode));
        store.resolve_native(&id, &request);
        store.resolve_native(&id, &request);
        store.set_runtime(Harness::Antigravity, HarnessRuntime::Starting);
        assert_eq!(core.harness(Harness::Antigravity).runtime, HarnessRuntime::Starting);
        store.remove_native(&id);
        store.remove_native(&id);
        assert_eq!((core.seq(), core.snapshot().threads.len()), (5, 0));
    }
}
