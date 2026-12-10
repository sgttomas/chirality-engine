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
        if st.closed {
            this.done = true;
            return Poll::Ready(Err(closed(&st)));
        }
        match &mut st.slots[this.slot] {
            Slot::Waiting { waker, .. } => {
                if !waker.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
                    *waker = Some(cx.waker().clone());
                }
                Poll::Pending
            }
            slot => {
                this.done = true;
                match std::mem::replace(slot, Slot::Free) {
                    Slot::Ready { reply, .. } => Poll::Ready(Ok(reply)),
                    _ => Poll::Ready(Err(closed(&st))),
                }
            }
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

pub(crate) enum Reply {
    Connected,
    Opened(OpenedThread),
    Started(TurnId),
    Interrupted,
    Supplier { code: i64, message: String },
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
