//! The turn-delivery queue: for each receiving thread, the messages that wait
//! for its running turn to end. When it ends, the first is delivered and
//! starts a turn of its own, then the next once that turn ends, in the order
//! they were sent. It is held in memory only and written nowhere, so what
//! waits when the engine stops is not delivered.

#![deny(clippy::await_holding_lock)]

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, Weak};

use tokio::sync::mpsc;

use crate::api::*;
use crate::engine::Core;
use crate::ports::SessionSettings;

/// Who sent a queued message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sender {
    Person,
    Thread(ThreadId),
}

/// What a queued message carries: a message, or a report of how a turn the
/// receiving thread gave ended. A turn a report starts sends no report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Message,
    Report,
}

/// A message for a thread, kept until its turn can start.
#[derive(Debug)]
pub(crate) struct Queued {
    pub to: ThreadId,
    pub harness: Harness,
    pub from: Sender,
    pub kind: Delivery,
    pub message: Message,
    pub settings: SessionSettings,
}

/// A thread the queue is not idle on: a turn runs, or a delivery is being made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Running,
    Delivering(u64),
}

#[derive(Default)]
struct State {
    waiting: HashMap<ThreadId, VecDeque<Queued>>,
    phases: HashMap<ThreadId, Phase>,
    /// Threads whose turn, starting or running, a report started.
    reported: HashSet<ThreadId>,
    tokens: u64,
}

impl State {
    /// `entry`'s delivery begins: its thread is taken until the delivery ends or its turn does.
    fn begin(&mut self, entry: &Queued) -> u64 {
        self.tokens += 1;
        self.phases.insert(entry.to.clone(), Phase::Delivering(self.tokens));
        match entry.kind {
            Delivery::Report => self.reported.insert(entry.to.clone()),
            Delivery::Message => self.reported.remove(&entry.to),
        };
        self.tokens
    }
}

/// A delivery to make now, and the token that ends it.
pub(crate) struct Due {
    pub entry: Queued,
    pub token: u64,
}

pub(crate) struct TurnQueue {
    state: Mutex<State>,
    due: mpsc::UnboundedSender<Due>,
    receiver: Mutex<Option<mpsc::UnboundedReceiver<Due>>>,
}

impl TurnQueue {
    pub fn new() -> TurnQueue {
        let (due, receiver) = mpsc::unbounded_channel();
        TurnQueue { state: Mutex::default(), due, receiver: Mutex::new(Some(receiver)) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The deliveries that come due, once: for the one task that makes them.
    pub fn deliveries(&self) -> Option<mpsc::UnboundedReceiver<Due>> {
        self.receiver.lock().unwrap().take()
    }

    /// Queues `entry` behind the thread's running turn and anything already
    /// waiting for it (`None`), or, on an idle thread, hands it back to
    /// deliver now with the token that ends its delivery.
    pub fn offer(&self, entry: Queued) -> Option<(Queued, u64)> {
        let mut state = self.lock();
        if state.phases.contains_key(&entry.to) || state.waiting.contains_key(&entry.to) {
            state.waiting.entry(entry.to.clone()).or_default().push_back(entry);
            return None;
        }
        let token = state.begin(&entry);
        Some((entry, token))
    }

    /// The first message waiting for an idle thread comes due.
    fn next(&self, state: &mut State, thread: &ThreadId) {
        let Some(waiting) = state.waiting.get_mut(thread) else { return };
        let entry = waiting.pop_front().expect("a thread's waiting list is never empty");
        if waiting.is_empty() {
            state.waiting.remove(thread);
        }
        let token = state.begin(&entry);
        let _ = self.due.send(Due { entry, token });
    }

    /// A turn of the thread started.
    pub fn started(&self, thread: &ThreadId) {
        self.lock().phases.insert(thread.clone(), Phase::Running);
    }

    /// A turn of the thread ended: the next message waiting for it comes due.
    /// Whether the ended turn sends a report: none when a report started it.
    pub fn ended(&self, thread: &ThreadId) -> bool {
        let mut state = self.lock();
        if state.phases.get(thread) != Some(&Phase::Running) {
            return true;
        }
        state.phases.remove(thread);
        let reports = !state.reported.remove(thread);
        self.next(&mut state, thread);
        reports
    }

    /// The delivery `token` was made: unless its turn started, the thread is idle again.
    pub fn delivered(&self, thread: &ThreadId, token: u64) {
        let mut state = self.lock();
        if state.phases.get(thread) == Some(&Phase::Delivering(token)) {
            state.phases.remove(thread);
            state.reported.remove(thread);
            self.next(&mut state, thread);
        }
    }

    /// The thread was closed: what waits for it is dropped.
    pub fn closed(&self, thread: &ThreadId) {
        self.lock().waiting.remove(thread);
    }

    /// The thread was archived or removed: what waits for it, and what it sent
    /// that waits for any thread, is dropped.
    pub fn archived(&self, thread: &ThreadId) {
        self.closed(thread);
        let mut state = self.lock();
        state.phases.remove(thread);
        state.reported.remove(thread);
        let sender = Sender::Thread(thread.clone());
        state.waiting.retain(|_, waiting| {
            waiting.retain(|entry| entry.from != sender);
            !waiting.is_empty()
        });
    }

    /// The engine stops: everything waiting is dropped.
    pub fn shutdown(&self) {
        self.lock().waiting.clear();
    }

    /// The senders of what waits for the thread, in the order it will be delivered.
    #[cfg(test)]
    pub fn waiting(&self, thread: &ThreadId) -> Vec<(Sender, Delivery)> {
        self.lock().waiting.get(thread).into_iter().flatten().map(|e| (e.from.clone(), e.kind)).collect()
    }
}

/// Makes each delivery as it comes due, each in a task of its own, until the
/// engine is gone or [`Core::deliverer`] is stopped.
pub(crate) async fn deliver(core: Weak<Core>, mut due: mpsc::UnboundedReceiver<Due>) {
    let mut making = tokio::task::JoinSet::new();
    while let Some(next) = due.recv().await {
        while making.try_join_next().is_some() {}
        let Some(core) = core.upgrade() else { return };
        making.spawn(make(core, next));
    }
}

/// Delivers one message as a turn of its own. A delivery its supplier refuses is dropped.
async fn make(core: Arc<Core>, due: Due) {
    let Due { entry, token } = due;
    let adapter = core.adapter(entry.harness);
    let _ = adapter.prompt(&entry.to, entry.message, entry.settings).await;
    core.gate.flush().await;
    core.store.turns().delivered(&entry.to, token);
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
