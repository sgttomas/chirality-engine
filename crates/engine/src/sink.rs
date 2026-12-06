//! The typed, bounded event sink through which an adapter hands its changes
//! to the core (`IF-13`). An adapter holds a sink, never the store: each
//! commit is one batch of typed changes, applied in commit order and numbered
//! by the core. While the core takes changes, a batch is applied in the
//! commit itself, so the snapshot holds it when the commit returns. While the
//! core holds its changes, batches wait in order: in standard mode a full
//! queue makes the adapter wait at [`EventSink::ready`], so no change is
//! dropped and no session ends; in contained mode a commit to a full queue is
//! refused as [`Exhausted`], which the session's terminal cause reports.

#![deny(clippy::await_holding_lock)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

use crate::api::*;
use crate::store::Store;

/// What one change of the snapshot or the event stream is, as an adapter tells it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Update {
    /// A thread's summary, whole.
    Thread(ThreadSummary),
    ThreadRemoved(ThreadId),
    /// A supplier's request, waiting on the person.
    Pending(PendingRequest),
    Resolved(RequestId),
    Stream(StreamEvent),
    Account(Account),
    Models(Vec<Model>),
    /// The adapter's own harness's runtime.
    Runtime(RuntimePatch),
}

/// A turn's progress, told as it happens and kept by no snapshot.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StreamEvent {
    TurnStarted { thread: ThreadId, turn: TurnId },
    TurnEnded { thread: ThreadId, turn: TurnId, state: TurnState },
    Item { thread: ThreadId, turn: TurnId, item: Item },
    ItemDelta { thread: ThreadId, turn: TurnId, item: ItemId, kind: TextKind, text: String },
}

impl From<StreamEvent> for Event {
    fn from(event: StreamEvent) -> Event {
        match event {
            StreamEvent::TurnStarted { thread, turn } => Event::TurnStarted { thread, turn },
            StreamEvent::TurnEnded { thread, turn, state } => Event::TurnEnded { thread, turn, state },
            StreamEvent::Item { thread, turn, item } => Event::Item { thread, turn, item },
            StreamEvent::ItemDelta { thread, turn, item, kind, text } => Event::ItemDelta { thread, turn, item, kind, text },
        }
    }
}

/// The fields of a harness's state its adapter sets; `None` leaves one as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RuntimePatch {
    pub runtime: Option<HarnessRuntime>,
    pub running_version: Option<Option<String>>,
}

/// How a full sink is met: standard sessions wait, contained sessions end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SinkMode {
    Standard,
    Contained,
}

/// A contained session's change that found the sink full; the session ends with it as its cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exhausted;

/// The batches a sink holds while the core holds its changes; each waits in order.
pub(crate) const CAPACITY: usize = 1024;

struct Queue {
    held: bool,
    waiting: VecDeque<(Harness, Vec<Update>)>,
}

/// The core's side of every adapter's sink: one order for all of them.
pub(crate) struct Gate {
    store: Arc<Store>,
    capacity: usize,
    queue: Mutex<Queue>,
    room: Notify,
}

impl Gate {
    pub fn new(store: Arc<Store>) -> Arc<Gate> {
        Gate::with_capacity(store, CAPACITY)
    }

    pub fn with_capacity(store: Arc<Store>, capacity: usize) -> Arc<Gate> {
        Arc::new(Gate { store, capacity, queue: Mutex::new(Queue { held: false, waiting: VecDeque::new() }), room: Notify::new() })
    }

    /// A sink for `harness`'s adapter.
    pub fn sink(self: &Arc<Self>, harness: Harness, mode: SinkMode) -> EventSink {
        EventSink { harness, mode, gate: self.clone() }
    }

    /// Returns once every batch committed before the call has been applied.
    pub async fn settled(&self) {
        loop {
            let room = self.room.notified();
            if self.queue.lock().unwrap().waiting.is_empty() {
                return;
            }
            room.await;
        }
    }

    /// The core holds its changes: batches wait, in order, until [`Gate::release`].
    #[cfg(test)]
    pub fn hold(&self) {
        self.queue.lock().unwrap().held = true;
    }

    /// Applies every batch held, in order, and takes changes as they come again.
    #[cfg(test)]
    pub fn release(&self) {
        let mut queue = self.queue.lock().unwrap();
        while let Some((owner, updates)) = queue.waiting.pop_front() {
            self.store.apply(owner, updates);
        }
        queue.held = false;
        self.room.notify_waiters();
    }

    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.queue.lock().unwrap().waiting.len()
    }
}

/// An adapter's way to the core: typed changes, bounded, and nothing else.
#[derive(Clone)]
pub(crate) struct EventSink {
    harness: Harness,
    mode: SinkMode,
    gate: Arc<Gate>,
}

impl EventSink {
    pub fn harness(&self) -> Harness {
        self.harness
    }

    /// Hands one batch to the core, in the order of every other commit. An
    /// adapter commits under its own lock, so the core's order is the order
    /// its state changed. Never waits: in standard mode a batch the core
    /// cannot take yet waits in the queue; in contained mode a full queue
    /// refuses it.
    pub fn commit(&self, updates: Vec<Update>) -> std::result::Result<(), Exhausted> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut queue = self.gate.queue.lock().unwrap();
        if !queue.held && queue.waiting.is_empty() {
            self.gate.store.apply(self.harness, updates);
            return Ok(());
        }
        if self.mode == SinkMode::Contained && queue.waiting.len() >= self.gate.capacity {
            return Err(Exhausted);
        }
        queue.waiting.push_back((self.harness, updates));
        Ok(())
    }

    /// Waits while the queue is full; an adapter waits here before it takes in
    /// more of what its supplier sends, so a full sink holds the supplier back
    /// and drops nothing.
    pub async fn ready(&self) {
        loop {
            let room = self.gate.room.notified();
            if self.gate.queue.lock().unwrap().waiting.len() < self.gate.capacity {
                return;
            }
            room.await;
        }
    }
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;
