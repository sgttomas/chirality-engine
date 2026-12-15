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

use crate::api::ThreadStatus;
use crate::codex_store::CodexStore;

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

    /// The thread has ended or is no longer loaded: nothing of it runs.
    fn forget(&mut self, thread: &str) {
        self.active.remove(thread);
        self.turns.retain(|(t, _)| t != thread);
        self.items.retain(|(t, _)| t != thread);
        self.announced.remove(thread);
    }
}

pub struct CodexWork {
    state: Mutex<State>,
    /// Bumped on every change of the work itself, for whoever waits for it to end.
    changed: watch::Sender<u64>,
    /// Bumped when admission opens, for the requests waiting on it. A restart's
    /// own hold is not a change of the work, so it never wakes the restart again.
    admitted: watch::Sender<u64>,
}

impl Default for CodexWork {
    fn default() -> Self {
        CodexWork { state: Mutex::default(), changed: watch::channel(0).0, admitted: watch::channel(0).0 }
    }
}

/// A request of (1), counted until it is dropped.
pub struct Request<'a>(&'a CodexWork);

impl Drop for Request<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().requests -= 1;
        self.0.bump();
    }
}

/// Admission held by a restart: requests of (1) wait until it is dropped.
pub struct Hold<'a>(&'a CodexWork);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().held = false;
        self.0.admitted.send_modify(|n| *n = n.wrapping_add(1));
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

    /// A conditional start must never wait for a restart to release admission.
    pub(super) fn try_request(&self) -> Option<Request<'_>> {
        let mut state = self.state.lock().unwrap();
        if state.held {
            return None;
        }
        state.requests += 1;
        drop(state);
        self.bump();
        Some(Request(self))
    }

    /// Waits while a restart holds admission, then counts a request until the guard is dropped.
    pub async fn request(&self) -> Request<'_> {
        let mut admitted = self.admitted.subscribe();
        loop {
            if let Some(request) = self.try_request() {
                return request;
            }
            admitted.changed().await.expect("the work tracker outlives its requests");
        }
    }

    /// Holds admission when no work runs, by this tracker and by the
    /// snapshot's Codex threads (running, or waiting on the person); `None` when some does.
    pub fn hold(&self, store: &CodexStore) -> Option<Hold<'_>> {
        let mut state = self.state.lock().unwrap();
        if state.held || state.busy() || threads_busy(store) {
            return None;
        }
        state.held = true;
        Some(Hold(self))
    }

    /// A restart holds admission now.
    #[cfg(all(any(test, feature = "testkit"), unix))]
    pub fn is_held(&self) -> bool {
        self.state.lock().unwrap().held
    }

    /// No work runs.
    pub fn quiet(&self, store: &CodexStore) -> bool {
        !self.state.lock().unwrap().busy() && !threads_busy(store)
    }

    #[cfg(test)]
    pub(super) fn occupied(&self, thread: &str) -> bool {
        !self.while_idle(thread, || Ok(true)).unwrap()
    }

    /// Keep notification processing on the same side of admission as
    /// its update to the work tracker. Lock order matches `while_quiet`.
    pub(super) fn while_idle(&self, thread: &str, check: impl FnOnce() -> crate::Result<bool>) -> crate::Result<bool> {
        let state = self.state.lock().unwrap();
        if state.active.contains(thread) || state.turns.iter().any(|(t, _)| t == thread) || state.items.iter().any(|(t, _)| t == thread) {
            return Ok(false);
        }
        check()
    }

    pub fn activity(&self) -> u64 {
        self.state.lock().unwrap().activity
    }

    /// `decide`'s result, made while no notification can be noted, when no
    /// work runs and none has started since `activity`; `None` otherwise.
    /// Locks taken: this tracker's, then the store's, then whatever `decide`
    /// takes (never this tracker's).
    pub fn while_quiet<R>(&self, store: &CodexStore, activity: u64, decide: impl FnOnce() -> R) -> Option<R> {
        let state = self.state.lock().unwrap();
        if state.activity != activity || state.busy() || threads_busy(store) {
            return None;
        }
        let decided = decide();
        drop(state);
        Some(decided)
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
                    // At the Tested Version, idle mostly comes before the turn's own
                    // `turn/completed`: the turn runs until that arrives.
                    Some("idle") => {
                        state.active.remove(&thread);
                    }
                    // `notLoaded`, `systemError`: nothing of the thread runs any more.
                    _ => state.forget(&thread),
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
                    state.forget(&thread);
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
                // A subagent's start announces its thread before it has a status or a turn;
                // its completion does not, since the subagent may already have run its first turn.
                if method == "item/started"
                    && kind.as_deref() == Some("subAgentActivity")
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

/// A Codex thread is running or waits on the person.
fn threads_busy(store: &CodexStore) -> bool {
    store.summaries().iter().any(|t| matches!(t.status, ThreadStatus::Working | ThreadStatus::NeedsApproval | ThreadStatus::NeedsAnswer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_selected_threads_ongoing_activity_precludes_an_idle_start() {
        let work = CodexWork::default();
        for (begin, end, body) in [
            ("turn/started", "turn/completed", json!({"threadId":"busy","turn":{"id":"one"}})),
            ("item/started", "item/completed", json!({"threadId":"busy","item":{"id":"activity","type":"subAgentActivity"}})),
        ] {
            assert!(!work.occupied("busy"));
            work.note(begin, &body);
            assert!(work.occupied("busy"));
            assert!(!work.occupied("other"));
            work.note(end, &body);
            assert!(!work.occupied("busy"));
        }
        work.note("thread/status/changed", &json!({"threadId":"busy","status":{"type":"active"}}));
        assert!(work.occupied("busy"));
        assert!(!work.occupied("other"));
        work.note("thread/status/changed", &json!({"threadId":"busy","status":{"type":"idle"}}));
        assert!(!work.occupied("busy"));
    }

    #[tokio::test]
    async fn conditional_work_never_waits_for_a_restart() {
        let (work, store) = (CodexWork::default(), crate::codex_store::tests::detached().1);
        let held = work.hold(&store).unwrap();
        assert!(work.try_request().is_none());
        drop(held);
        let claim = work.try_request().unwrap();
        assert!(work.hold(&store).is_none());
        drop(claim);
        assert!(work.hold(&store).is_some());
    }

    async fn idle_request(work: &CodexWork) -> Request<'_> {
        tokio::time::timeout(std::time::Duration::from_secs(2), work.request()).await.expect("idle Codex did not admit work")
    }

    #[tokio::test]
    async fn work_is_followed_from_requests_threads_turns_items_and_announced_subagents() {
        let (work, store) = (CodexWork::default(), crate::codex_store::tests::detached().1);
        assert!(work.quiet(&store));
        let request = idle_request(&work).await;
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

    /// At the Tested Version `thread/status/changed` to idle mostly comes before the
    /// turn's `turn/completed`: the turn still runs until its completion.
    #[test]
    fn a_turn_runs_until_its_completion_even_after_idle() {
        let (work, store) = (CodexWork::default(), crate::codex_store::tests::detached().1);
        work.note("thread/status/changed", &json!({ "threadId": "p", "status": { "type": "active", "activeFlags": [] } }));
        work.note("turn/started", &json!({ "threadId": "p", "turn": { "id": "t1" } }));
        work.note("thread/status/changed", &json!({ "threadId": "p", "status": { "type": "idle" } }));
        assert!(!work.quiet(&store), "turn/completed has not arrived");
        work.note("turn/completed", &json!({ "threadId": "p", "turn": { "id": "t1" } }));
        assert!(work.quiet(&store));
        work.note("turn/started", &json!({ "threadId": "p", "turn": { "id": "t2" } }));
        work.note("thread/status/changed", &json!({ "threadId": "p", "status": { "type": "notLoaded" } }));
        assert!(work.quiet(&store), "an unloaded thread runs nothing");
    }

    /// A subagent that ran its first turn before its parent's spawn item
    /// completed is not announced again by that completion.
    #[test]
    fn a_fast_subagent_is_not_announced_again_by_its_spawns_completion() {
        let (work, store) = (CodexWork::default(), crate::codex_store::tests::detached().1);
        let spawn = json!({ "threadId": "p", "turnId": "t", "item": { "type": "subAgentActivity", "id": "call_spawn", "kind": "started", "agentThreadId": "c" } });
        work.note("item/started", &spawn);
        work.note("turn/started", &json!({ "threadId": "c", "turn": { "id": "c1" } }));
        work.note("turn/completed", &json!({ "threadId": "c", "turn": { "id": "c1" } }));
        work.note("item/completed", &spawn);
        assert!(work.quiet(&store), "the subagent's first turn is over");
    }

    /// A closed thread's open items, turns and announcement end with it.
    #[test]
    fn a_closed_thread_leaves_no_work_behind() {
        let (work, store) = (CodexWork::default(), crate::codex_store::tests::detached().1);
        let wait = json!({ "threadId": "p", "turnId": "t", "item": { "type": "collabAgentToolCall", "id": "call_wait" } });
        work.note("item/started", &wait);
        work.note("turn/started", &json!({ "threadId": "p", "turn": { "id": "t" } }));
        work.note("thread/started", &json!({ "thread": { "id": "c", "source": { "subAgent": {} } } }));
        assert!(!work.quiet(&store));
        work.note("thread/closed", &json!({ "threadId": "p" }));
        work.note("thread/archived", &json!({ "threadId": "c" }));
        assert!(work.quiet(&store));
    }

    /// A Codex thread that runs or waits on the person is work, whatever the notes say.
    #[test]
    fn a_running_thread_is_work() {
        let (work, store) = (CodexWork::default(), crate::codex_store::tests::detached().1);
        let entry = crate::codex_store::ThreadEntry {
            project: crate::api::ProjectId("p".into()),
            cwd: "/p".into(),
            title: None,
            forked_from: None,
            updated_at: 1,
            settings: None,
            access_known: false,
            starting: None,
            active_turn: Some(crate::api::TurnId("t".into())),
            last_ended: None,
            unsettled: None,
            failed: None,
            unread: false,
            subagent: None,
        };
        store.upsert_thread(crate::api::ThreadId("a".into()), None, false, |_| entry);
        assert!(!work.quiet(&store));
        assert!(work.hold(&store).is_none());
    }

    /// A hold and its release open admission without counting as a change of the work.
    #[tokio::test]
    async fn a_hold_is_not_a_change_of_the_work() {
        let (work, store) = (CodexWork::default(), crate::codex_store::tests::detached().1);
        let changed = work.subscribe();
        drop(work.hold(&store).expect("nothing runs"));
        assert!(!changed.has_changed().unwrap());
        drop(idle_request(&work).await);
        assert!(changed.has_changed().unwrap());
    }

    #[tokio::test]
    async fn a_request_waits_while_admission_is_held() {
        let (work, store) = (std::sync::Arc::new(CodexWork::default()), crate::codex_store::tests::detached().1);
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
