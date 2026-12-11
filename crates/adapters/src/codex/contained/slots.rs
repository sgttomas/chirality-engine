//! The methods' reply slots, and a caller's wait in one.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use super::shared::{Shared, closed};
use super::start::OpenedThread;
use crate::api::TurnId;
use crate::contained::ContainedError;
use crate::contained::budget::Charge;

/// A caller's wait for its method's reply. Dropped before the reply, it
/// leaves the method in flight until the reply comes and is discarded.
pub(crate) struct Wait<'e> {
    pub(crate) shared: &'e Shared,
    pub(crate) slot: usize,
    pub(crate) done: bool,
}

impl Future for Wait<'_> {
    type Output = Result<Reply, ContainedError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let mut st = this.shared.lock_state();
        // The close step frees every slot as it closes, so a slot still
        // waiting or ready means the session is open.
        let slot = &mut st.slots[this.slot];
        if let Slot::Waiting { waker, .. } = slot {
            if !waker.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
                *waker = Some(cx.waker().clone());
            }
            return Poll::Pending;
        }
        this.done = true;
        match std::mem::replace(slot, Slot::Free) {
            Slot::Ready { reply, .. } => Poll::Ready(Ok(reply)),
            _ => Poll::Ready(Err(closed(&st))),
        }
    }
}

impl Drop for Wait<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let mut st = self.shared.lock_state();
        let slot = &mut st.slots[self.slot];
        match slot {
            Slot::Waiting { abandoned, waker, .. } => {
                *abandoned = true;
                *waker = None;
            }
            Slot::Ready { .. } => *slot = Slot::Free,
            Slot::Free => {}
        }
    }
}

/// A method's slot: free, holding its RPC id until the reply, or holding the
/// reply until its future takes it. A reply being handled has taken the id
/// (`None`), so no second reply matches it.
pub(crate) enum Slot {
    Free,
    Waiting { id: Option<i64>, waker: Option<Waker>, abandoned: bool },
    Ready { reply: Reply, _charge: Option<Charge> },
}

/// A method's reply: what it carries, or the supplier's error.
pub(crate) enum Reply {
    /// A thread for `thread/start`, a turn for `turn/start`, nothing for the others.
    Done { opened: Option<OpenedThread>, started: Option<TurnId> },
    Supplier { code: i64, message: String },
}

impl Reply {
    /// What the method carries, or the supplier's error as the caller's.
    pub(crate) fn done(self) -> Result<(Option<OpenedThread>, Option<TurnId>), ContainedError> {
        match self {
            Reply::Done { opened, started } => Ok((opened, started)),
            Reply::Supplier { code, message } => Err(ContainedError::Supplier { code, message }),
        }
    }
}

impl Slot {
    pub(crate) fn waiting(id: i64) -> Slot {
        Slot::Waiting { id: Some(id), waker: None, abandoned: false }
    }

    pub(crate) fn waits_for(&self, rpc: i64) -> bool {
        matches!(self, Slot::Waiting { id: Some(id), .. } if *id == rpc)
    }

    /// Its reply matched: the id is taken, the waker kept for `fill` or the
    /// close step.
    pub(crate) fn take_id(&mut self) {
        if let Slot::Waiting { id, .. } = self {
            *id = None;
        }
    }

    /// The reply arrived: held for its caller, or discarded when the caller
    /// gave up, which frees the slot.
    pub(crate) fn fill(&mut self, reply: Reply, charge: Option<Charge>) {
        match std::mem::replace(self, Slot::Free) {
            Slot::Waiting { waker, abandoned: false, .. } => {
                *self = Slot::Ready { reply, _charge: charge };
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
            _ => {
                drop(reply);
                drop(charge);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply that comes before its caller first waited is held for it; only
    /// a waiting slot gives up its id.
    #[test]
    fn a_slot_holds_a_reply_its_caller_has_not_yet_awaited() {
        let mut slot = Slot::waiting(7);
        assert!(slot.waits_for(7));
        slot.fill(Reply::Done { opened: None, started: None }, None);
        assert!(matches!(slot, Slot::Ready { reply: Reply::Done { .. }, .. }));
        let mut taken = Slot::waiting(7);
        taken.take_id();
        assert!(matches!(taken, Slot::Waiting { id: None, .. }) && !taken.waits_for(7), "a matched reply's id is taken");
        let mut free = Slot::Free;
        free.take_id();
        assert!(matches!(free, Slot::Free) && !free.waits_for(7));
    }
}
