//! Publish a change to what the person has waiting under the same lock as
//! the snapshot and its number. Claiming a delivery leaves both unchanged.

use super::{State, Store};
use crate::api::*;
use crate::queue::Queued;

impl Store {
    fn working_in(&self, state: &State, thread: &ThreadId) -> bool {
        state.threads.get(thread).is_some_and(|(_, s)| match s.status {
            ThreadStatus::Working => true,
            ThreadStatus::NeedsApproval | ThreadStatus::NeedsAnswer => !self.turns.settled(thread),
            _ => false,
        })
    }

    pub fn working(&self, thread: &ThreadId) -> bool {
        self.working_in(&self.state.lock().unwrap(), thread)
    }

    /// Take the same delivery slot as a send, in the step that checks the
    /// current project and conversation. A route can outlive either.
    pub fn reserve_turn(&self, project: &ProjectId, thread: &ThreadId) -> Result<Option<u64>> {
        let state = self.state.lock().unwrap();
        if state.deliveries_stopped {
            return Err(EngineError::Invalid { message: "The engine has shut down.".into() });
        }
        let Some((_, summary)) = state.threads.get(thread).filter(|(_, s)| &s.project == project)
            .filter(|_| state.projects.iter().any(|p| &p.id == project))
        else {
            return Err(EngineError::NotFound { what: "selected conversation".into() });
        };
        if summary.subagent.is_some() {
            return Err(EngineError::Invalid { message: "A subagent takes its messages from the agent that started it.".into() });
        }
        if summary.status != ThreadStatus::Idle || state.requests.iter().any(|(_, r)| &r.thread == thread) {
            return Ok(None);
        }
        Ok(self.turns.starting(thread))
    }

    pub fn offer(&self, entry: Queued) -> Result<Option<(Queued, u64)>> {
        let mut state = self.state.lock().unwrap();
        if state.deliveries_stopped {
            return Err(EngineError::Invalid { message: "The engine has shut down.".into() });
        }
        let working = self.working_in(&state, &entry.to);
        Ok(self.turns.offer_with(entry, working, |queued| self.publish(&mut state, Event::Queued { queued })))
    }

    pub fn delivered(&self, thread: &ThreadId, token: u64, accepted: bool) {
        let mut state = self.state.lock().unwrap();
        self.dequeued(&mut state, thread, self.turns.delivered(thread, token, accepted));
    }

    pub(super) fn dequeued(&self, state: &mut State, thread: &ThreadId, ids: impl IntoIterator<Item = u64>) {
        for id in ids {
            self.publish_about(state, Some(thread.clone()), Event::Dequeued { id });
        }
    }

    pub fn archived(&self, thread: &ThreadId) {
        let mut state = self.state.lock().unwrap();
        self.dequeued(&mut state, thread, self.turns.archived(thread));
    }

    #[cfg(feature = "testkit")]
    pub fn receiver_closed(&self, thread: &ThreadId) {
        let mut state = self.state.lock().unwrap();
        self.dequeued(&mut state, thread, self.turns.closed(thread));
    }

    pub fn stop_deliveries(&self) {
        let mut state = self.state.lock().unwrap();
        state.deliveries_stopped = true;
        for (thread, id) in self.turns.shutdown() {
            self.publish_about(&mut state, Some(thread), Event::Dequeued { id });
        }
    }
}
