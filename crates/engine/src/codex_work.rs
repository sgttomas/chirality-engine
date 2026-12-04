//! What Codex work is running, so its `app-server` moves to another version
//! only when none is (`docs/harnesses.md`, Updating Codex). Work is running
//! while any of these holds:
//! 1. an engine request that starts or stops work (`thread/start`,
//!    `turn/start`, `turn/interrupt`) is sent and not yet answered;
//! 2. a Codex thread, top-level or subagent, is active or waits on the person,
//!    or has a turn started and not completed;
//! 3. a subagent item (`subAgentActivity`, `collabAgentToolCall`) has started
//!    and not completed;
//! 4. a subagent has been announced and has not yet completed its first turn
//!    (the gap between its start and its own status or turn).
//!
//! A restart holds admission: no request of (1) is sent while it is held.

use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::Value;
use tokio::sync::watch;

use crate::api::{Harness, ThreadStatus};
use crate::store::Store;

#[derive(Default)]
struct State {
    requests: usize,
    held: bool,
    /// Threads whose status is active.
    active: HashSet<String>,
    /// Turns started and not completed, by thread and turn.
    turns: HashSet<(String, String)>,
    /// Subagent items started and not completed, by thread and item.
    items: HashSet<(String, String)>,
    /// Subagents announced and not yet through their first turn.
    announced: HashSet<String>,
    /// Counts each sign of work starting: a confirmation that sees it change is abandoned.
    activity: u64,
}

impl State {
    fn busy(&self) -> bool {
        self.requests > 0 || !self.active.is_empty() || !self.turns.is_empty() || !self.items.is_empty() || !self.announced.is_empty()
    }

    fn settle(&mut self, thread: &str) {
        self.active.remove(thread);
        self.turns.retain(|(t, _)| t != thread);
    }
}

pub(crate) struct CodexWork {
    state: Mutex<State>,
    /// Bumped on every change, for whoever waits for work to end or admission to open.
    changed: watch::Sender<u64>,
}

impl Default for CodexWork {
    fn default() -> Self {
        CodexWork { state: Mutex::default(), changed: watch::channel(0).0 }
    }
}

/// A request of (1), counted until it is dropped.
pub(crate) struct Request<'a>(&'a CodexWork);

impl Drop for Request<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().requests -= 1;
        self.0.bump();
    }
}

/// Admission held by a restart: requests of (1) wait until it is dropped.
pub(crate) struct Hold<'a>(&'a CodexWork);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().held = false;
        self.0.bump();
    }
}

impl CodexWork {
    fn bump(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Changes from now on.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Waits while a restart holds admission, then counts a request until the guard is dropped.
    pub async fn request(&self) -> Request<'_> {
        let mut changed = self.subscribe();
        loop {
            {
                let mut state = self.state.lock().unwrap();
                if !state.held {
                    state.requests += 1;
                    break;
                }
            }
            if changed.changed().await.is_err() {
                // The sender lives as long as `self`.
                unreachable!("the work tracker outlives its requests");
            }
        }
        self.bump();
        Request(self)
    }

    /// Holds admission when no work runs, by this tracker and by the
    /// snapshot's Codex threads (running, or waiting on the person); `None` when some does.
    pub fn hold(&self, store: &Store) -> Option<Hold<'_>> {
        let mut state = self.state.lock().unwrap();
        if state.held || state.busy() || threads_busy(store) {
            return None;
        }
        state.held = true;
        drop(state);
        self.bump();
        Some(Hold(self))
    }

    /// No work runs.
    pub fn quiet(&self, store: &Store) -> bool {
        !self.state.lock().unwrap().busy() && !threads_busy(store)
    }

    pub fn activity(&self) -> u64 {
        self.state.lock().unwrap().activity
    }

    /// A Codex process has ended, and with it the work it ran; requests still out stay counted.
    pub fn reset(&self) {
        let mut state = self.state.lock().unwrap();
        state.active.clear();
        state.turns.clear();
        state.items.clear();
        state.announced.clear();
        state.activity = state.activity.wrapping_add(1);
        drop(state);
        self.bump();
    }

    /// Follows a Codex notification.
    pub fn note(&self, method: &str, params: &Value) {
        let text = |pointer: &str| params.pointer(pointer).and_then(Value::as_str).map(str::to_string);
        let mut state = self.state.lock().unwrap();
        let mut started = false;
        match method {
            "thread/started" => {
                if let Some(thread) = text("/thread/id")
                    && params.pointer("/thread/source/subAgent").is_some()
                {
                    started |= state.announced.insert(thread);
                }
            }
            "thread/status/changed" => {
                let Some(thread) = text("/threadId") else { return };
                match text("/status/type").as_deref() {
                    Some("active") => started |= state.active.insert(thread),
                    Some("idle") => state.settle(&thread),
                    _ => {
                        state.settle(&thread);
                        state.announced.remove(&thread);
                    }
                }
            }
            "turn/started" => {
                if let (Some(thread), Some(turn)) = (text("/threadId"), text("/turn/id")) {
                    started |= state.turns.insert((thread, turn));
                }
            }
            "turn/completed" => {
                if let (Some(thread), Some(turn)) = (text("/threadId"), text("/turn/id")) {
                    state.turns.remove(&(thread.clone(), turn));
                    state.announced.remove(&thread);
                }
            }
            "thread/closed" | "thread/archived" | "thread/deleted" => {
                if let Some(thread) = text("/threadId") {
                    state.settle(&thread);
                    state.announced.remove(&thread);
                }
            }
            "item/started" | "item/completed" => {
                let kind = text("/item/type");
                if !matches!(kind.as_deref(), Some("subAgentActivity" | "collabAgentToolCall")) {
                    return;
                }
                let (Some(thread), Some(item)) = (text("/threadId"), text("/item/id")) else { return };
                if method == "item/started" {
                    started |= state.items.insert((thread, item));
                } else {
                    state.items.remove(&(thread, item));
                }
                // A subagent's start announces its thread before it has a status or a turn.
                if kind.as_deref() == Some("subAgentActivity")
                    && text("/item/kind").as_deref() == Some("started")
                    && let Some(child) = text("/item/agentThreadId")
                {
                    started |= state.announced.insert(child);
                }
            }
            _ => return,
        }
        if started {
            state.activity = state.activity.wrapping_add(1);
        }
        drop(state);
        self.bump();
    }
}

/// A Codex thread of the snapshot is running or waits on the person.
fn threads_busy(store: &Store) -> bool {
    store.snapshot().threads.iter().any(|t| {
        t.harness.is_none_or(|h| h == Harness::Codex) && matches!(t.status, ThreadStatus::Working | ThreadStatus::NeedsApproval | ThreadStatus::NeedsAnswer)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn work_is_followed_from_requests_threads_turns_items_and_announced_subagents() {
        let (work, store) = (CodexWork::default(), Store::new());
        assert!(work.quiet(&store));
        let request = work.request().await;
        assert!(work.hold(&store).is_none(), "a request is out");
        drop(request);
        work.note("turn/started", &json!({ "threadId": "p", "turn": { "id": "t1" } }));
        assert!(!work.quiet(&store));
        work.note("turn/completed", &json!({ "threadId": "p", "turn": { "id": "t1" } }));
        assert!(work.quiet(&store));
        let spawn = json!({ "threadId": "p", "turnId": "t2", "item": { "type": "subAgentActivity", "id": "call_spawn", "kind": "started", "agentThreadId": "c" } });
        work.note("item/started", &spawn);
        work.note("item/completed", &spawn);
        work.note("thread/status/changed", &json!({ "threadId": "c", "status": { "type": "idle" } }));
        assert!(!work.quiet(&store), "the announced subagent has not run its first turn");
        work.note("turn/started", &json!({ "threadId": "c", "turn": { "id": "c1" } }));
        work.note("turn/completed", &json!({ "threadId": "c", "turn": { "id": "c1" } }));
        assert!(work.quiet(&store));
        work.note("thread/status/changed", &json!({ "threadId": "c", "status": { "type": "active", "activeFlags": [] } }));
        assert!(!work.quiet(&store));
        work.note("thread/status/changed", &json!({ "threadId": "c", "status": { "type": "idle" } }));
        let wait = json!({ "threadId": "p", "turnId": "t3", "item": { "type": "collabAgentToolCall", "id": "call_wait" } });
        work.note("item/started", &wait);
        assert!(!work.quiet(&store));
        work.note("item/completed", &wait);
        assert!(work.quiet(&store));
    }

    #[tokio::test]
    async fn a_request_waits_while_admission_is_held() {
        let (work, store) = (std::sync::Arc::new(CodexWork::default()), Store::new());
        let hold = work.hold(&store).expect("nothing runs");
        let waiting = tokio::spawn({
            let work = work.clone();
            async move {
                let _request = work.request().await;
            }
        });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(!waiting.is_finished(), "held");
        drop(hold);
        tokio::time::timeout(std::time::Duration::from_secs(2), waiting).await.expect("admitted once released").unwrap();
    }
}
