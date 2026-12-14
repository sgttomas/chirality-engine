//! The wire decides whether a new conditional command can start. The same
//! lock orders a claim, the supplier's own init, and authority for tools.

use super::*;

impl Frame {
    pub(in crate::harness::claude) fn occupies_thread(&self) -> bool {
        self.kind == "control_request" || self.subtype.as_deref() == Some("task_started")
    }
}

impl ActiveTurn {
    pub(super) fn command(prompt: &str, live: Option<TurnId>) -> (Self, mpsc::Receiver<Result<TurnFrame>>) {
        let (channel, rx) = mpsc::channel(32);
        let turn =
            Self { prompt: prompt.to_owned(), channel, begun: false, grant: Grant::Waiting, live, lease: None, stopped: false, published: None };
        (turn, rx)
    }
}

impl Dispatch {
    pub(super) fn reserve(&mut self, prompt: &str, id: &TurnId, available: impl FnOnce() -> bool) -> Option<mpsc::Receiver<Result<TurnFrame>>> {
        if self.ended.is_some() || self.turn.is_some() || self.unpublished != 0 || !available() {
            return None;
        }
        let (turn, rx) = ActiveTurn::command(prompt, Some(id.clone()));
        self.turn = Some(turn);
        Some(rx)
    }
}

impl Connection {
    pub(in crate::harness::claude) fn reserve(
        &self,
        prompt: &str,
        id: &TurnId,
        available: impl FnOnce() -> bool,
    ) -> Option<mpsc::Receiver<Result<TurnFrame>>> {
        self.state.try_lock().ok()?.reserve(prompt, id, available)
    }

    pub(in crate::harness::claude) fn published(&self) {
        self.state.lock().unwrap().unpublished -= 1;
    }
}
