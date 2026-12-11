//! The typed, bounded event sink through which an adapter hands its changes
//! to the core (`IF-13`). An adapter holds a sink, never the store: each
//! commit is one batch of typed changes, admitted in one order for every
//! sink and applied in that order, one batch at a time.
//!
//! At most [`CAPACITY`] batches are admitted and not yet applied. In standard
//! mode a commit waits only for room, so nothing is dropped; an adapter also
//! waits at [`EventSink::ready`] before it takes in more of what its supplier
//! sends, and the core flushes before it reads what an adapter's call changed.
//! In contained mode a commit never waits: one that finds no room is refused
//! as [`Exhausted`], which the session's terminal cause reports.

#![deny(clippy::await_holding_lock)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use tokio::sync::Notify;

use crate::api::*;
use crate::store::Store;

/// What one change of the snapshot or the event stream is, as an adapter tells it.
#[derive(Debug)]
pub enum Update {
    /// A thread's summary, whole.
    Thread(ThreadSummary),
    ThreadRemoved(ThreadId),
    /// A supplier's request, waiting on the person.
    Pending(PendingRequest),
    Resolved(RequestId),
    Stream(StreamEvent),
    /// The person's account with the adapter's own harness's supplier.
    Account(Account),
    /// The models the adapter's own harness's supplier lists.
    Models(Vec<Model>),
    /// The adapter's own harness's runtime.
    Runtime(RuntimePatch),
    /// The managed installs' part of a harness's state.
    Install(InstallChange),
    /// A point in the order: the core keeps the number of the last event before it.
    Fence(u64),
    /// Where a thread its supplier has not made yet was forked from another,
    /// kept until its supplier makes it; none once it has.
    Fork(ThreadId, Option<ForkPoint>),
}

/// The thread a fork was made from and its supplier's id of the message it
/// ends with: what the fork's supplier is asked to make it from. No text.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkPoint {
    pub from: ThreadId,
    pub at: String,
}

/// A turn's progress, told as it happens and kept by no snapshot.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    TurnStarted { thread: ThreadId, turn: TurnId },
    /// A turn its supplier began by itself, which no message the engine sent started.
    SupplierTurnStarted { thread: ThreadId, turn: TurnId },
    TurnEnded { thread: ThreadId, turn: TurnId, state: TurnState },
    Item { thread: ThreadId, turn: TurnId, item: Item },
    ItemDelta { thread: ThreadId, turn: TurnId, item: ItemId, kind: TextKind, text: String },
}

impl From<StreamEvent> for Event {
    fn from(event: StreamEvent) -> Event {
        match event {
            StreamEvent::TurnStarted { thread, turn } | StreamEvent::SupplierTurnStarted { thread, turn } => Event::TurnStarted { thread, turn },
            StreamEvent::TurnEnded { thread, turn, state } => Event::TurnEnded { thread, turn, state },
            StreamEvent::Item { thread, turn, item } => Event::Item { thread, turn, item },
            StreamEvent::ItemDelta { thread, turn, item, kind, text } => Event::ItemDelta { thread, turn, item, kind, text },
        }
    }
}

/// The fields of a harness's state its adapter sets; `None` leaves one as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuntimePatch {
    pub runtime: Option<HarnessRuntime>,
    pub running_version: Option<Option<String>>,
}

/// A change the managed installs make to a harness's state; the core keeps
/// only what it does to the install, whether it is managed, the operation,
/// and the harness's version record.
pub struct InstallChange(Box<dyn FnOnce(&mut HarnessState) + Send>);

impl InstallChange {
    pub fn new(change: impl FnOnce(&mut HarnessState) + Send + 'static) -> InstallChange {
        InstallChange(Box::new(change))
    }

    /// Applies the change to `state`'s install, managed, operation and version record only.
    pub fn apply(self, state: &mut HarnessState) {
        let mut changed = state.clone();
        (self.0)(&mut changed);
        state.managed = changed.managed;
        state.install = changed.install;
        state.operation = changed.operation;
        state.minimum_version = changed.minimum_version;
        state.tested_version = changed.tested_version;
    }
}

impl std::fmt::Debug for InstallChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InstallChange")
    }
}

/// How a full sink is met: standard sessions wait, contained sessions end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinkMode {
    Standard,
    Contained,
}

/// A contained session's change that found the sink full; the session ends with it as its cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exhausted;

/// A place in the order of every sink's changes, which only the core can read.
#[derive(Debug, PartialEq, Eq)]
pub struct Fence(u64);

/// The batches admitted and not yet applied, at most.
pub const CAPACITY: usize = 1024;

static FENCES: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct Queue {
    waiting: VecDeque<(Harness, Vec<Update>)>,
    /// A batch taken from `waiting` and being applied.
    applying: bool,
    /// One caller applies the waiting batches, in order, at a time.
    draining: bool,
    paused: bool,
    admitted: u64,
    applied: u64,
}

impl Queue {
    fn held(&self) -> usize {
        self.waiting.len() + usize::from(self.applying)
    }
}

/// The core's side of every sink: one order for all of them.
pub struct Gate {
    store: Arc<Store>,
    capacity: usize,
    queue: Mutex<Queue>,
    changed: Condvar,
    room: Notify,
}

impl Gate {
    /// The one order of a new engine's changes, over a store of its own.
    pub fn empty() -> Arc<Gate> {
        Gate::new(Arc::new(Store::new()))
    }

    pub(crate) fn new(store: Arc<Store>) -> Arc<Gate> {
        Gate::with_capacity(store, CAPACITY)
    }

    pub(crate) fn with_capacity(store: Arc<Store>, capacity: usize) -> Arc<Gate> {
        Arc::new(Gate { store, capacity, queue: Mutex::default(), changed: Condvar::new(), room: Notify::new() })
    }

    pub(crate) fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// A sink for `harness`'s adapter.
    pub fn sink(self: &Arc<Self>, harness: Harness, mode: SinkMode) -> EventSink {
        EventSink { harness, mode, gate: self.clone() }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap()
    }

    fn wake(&self) {
        self.changed.notify_all();
        self.room.notify_waiters();
    }

    fn commit(self: &Arc<Self>, harness: Harness, mode: SinkMode, updates: Vec<Update>) -> std::result::Result<(), Exhausted> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut queue = self.lock();
        while queue.held() >= self.capacity {
            if mode == SinkMode::Contained {
                return Err(Exhausted);
            }
            queue = self.changed.wait(queue).unwrap();
        }
        queue.waiting.push_back((harness, updates));
        queue.admitted += 1;
        let ticket = queue.admitted;
        let drains = !queue.draining && !queue.paused;
        queue.draining |= drains;
        drop(queue);
        match (drains, mode) {
            // No one applies yet: this commit applies through its own batch, so it is in the snapshot when it returns.
            (true, SinkMode::Standard) => self.drain(Some(ticket)),
            // A contained session never waits on the store: its batch is applied on a thread of its own.
            (true, SinkMode::Contained) => self.drain_apart(),
            // Another caller applies, in order, and takes this batch in its turn.
            (false, _) => {}
        }
        Ok(())
    }

    fn drain_apart(self: &Arc<Self>) {
        let gate = self.clone();
        std::thread::spawn(move || gate.drain(None));
    }

    /// Applies the waiting batches in order until none waits, the core is
    /// paused, or the batch `until` is applied; what still waits then is
    /// applied on a thread of its own, so a committer never applies for long.
    fn drain(self: &Arc<Self>, until: Option<u64>) {
        loop {
            let (owner, updates) = {
                let mut queue = self.lock();
                let done = until.is_some_and(|ticket| queue.applied >= ticket);
                if queue.paused || queue.waiting.is_empty() {
                    queue.draining = false;
                    drop(queue);
                    self.wake();
                    return;
                }
                if done {
                    drop(queue);
                    self.drain_apart();
                    return;
                }
                queue.applying = true;
                queue.waiting.pop_front().expect("a batch waits")
            };
            self.store.apply(owner, updates);
            {
                let mut queue = self.lock();
                queue.applying = false;
                queue.applied += 1;
            }
            self.wake();
        }
    }

    /// Returns once every batch admitted before the call has been applied, or at once while the core is paused.
    pub async fn flush(&self) {
        let target = self.lock().admitted;
        loop {
            let room = self.room.notified();
            if self.flushed(target) {
                return;
            }
            room.await;
        }
    }

    fn flushed(&self, target: u64) -> bool {
        let queue = self.lock();
        queue.applied >= target || queue.paused
    }

    /// [`Gate::flush`] for a caller that cannot wait asynchronously; it holds no adapter's lock.
    pub fn flush_now(&self) {
        let mut queue = self.lock();
        let target = queue.admitted;
        while queue.applied < target && !queue.paused {
            queue = self.changed.wait(queue).unwrap();
        }
    }

    /// The number of the last event before `fence`, once it is applied.
    pub fn resolve(&self, fence: Fence) -> Option<u64> {
        self.store.take_fence(fence.0)
    }

    /// The core takes no batch until [`Gate::release`]: admitted batches wait, in order.
    #[cfg(any(test, feature = "testkit"))]
    pub fn hold(&self) {
        self.lock().paused = true;
    }

    /// Applies every batch held, in order, and takes changes as they come again.
    #[cfg(any(test, feature = "testkit"))]
    pub fn release(self: &Arc<Self>) {
        let mut queue = self.lock();
        queue.paused = false;
        let drains = !queue.draining && !queue.waiting.is_empty();
        queue.draining |= drains;
        drop(queue);
        if drains {
            self.drain(None);
        }
        self.wake();
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn waiting(&self) -> usize {
        self.lock().held()
    }
}

/// An adapter's way to the core: typed changes, bounded, and nothing else.
#[derive(Clone)]
pub struct EventSink {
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
    /// its state changed. Standard: waits only for room; the batch is applied
    /// before the commit returns unless another caller is applying, in which
    /// case that caller applies it in its turn. Contained: refused when there
    /// is no room, and never waits.
    pub fn commit(&self, updates: Vec<Update>) -> std::result::Result<(), Exhausted> {
        self.gate.commit(self.harness, self.mode, updates)
    }

    /// A place in the order after every change committed before it, for a
    /// history read in the same step as the fence is taken.
    pub fn fence(&self) -> std::result::Result<Fence, Exhausted> {
        let id = FENCES.fetch_add(1, Ordering::Relaxed);
        self.commit(vec![Update::Fence(id)]).map(|()| Fence(id))
    }

    /// Waits while the sink is full; an adapter waits here before it takes in
    /// more of what its supplier sends, so a full sink holds the supplier back.
    pub async fn ready(&self) {
        loop {
            let room = self.gate.room.notified();
            if self.gate.lock().held() < self.gate.capacity {
                return;
            }
            room.await;
        }
    }
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;
