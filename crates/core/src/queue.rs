//! The turn-delivery queue: for each receiving thread, the messages that wait
//! for its running turn to end. When it ends, the first is delivered and
//! starts a turn of its own, then the next once that turn ends, in the order
//! they were sent. Each message stays here until the moment it is delivered,
//! so one dropped meanwhile is never delivered. It is held in memory only and
//! written nowhere, so what waits when the engine stops is not delivered.

#![deny(clippy::await_holding_lock)]

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, Weak};

use tokio::sync::mpsc;

use crate::api::*;
use crate::engine::Core;
use crate::store::Store;

/// Who sent a queued message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sender {
    Person,
    Thread(ThreadId),
}

/// What a queued message carries: a message, or a report of how a turn the
/// receiving thread gave its sender ended. A turn that another thread's
/// message starts owes that thread a report; a turn a report starts owes none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Message,
    Report(TurnEnd),
}

/// A message for a thread, kept until its turn can start.
#[derive(Debug)]
pub(crate) struct Queued {
    pub to: ThreadId,
    pub harness: Harness,
    pub from: Sender,
    pub kind: Delivery,
    pub message: Message,
    pub settings: TurnSettings,
}

impl Queued {
    fn personal(&self, id: u64) -> Option<QueuedMessage> {
        (self.from == Sender::Person).then(|| QueuedMessage { id, thread: self.to.clone(), message: self.message.clone() })
    }
}

/// Who started a delivered turn, and with what.
type Origin = (Sender, Delivery);

/// Evidence received before the original start resolves. A steer can be
/// acknowledged first, but only the original reply identifies its turn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PendingStart {
    ended: HashSet<TurnId>,
    overlap_running: bool,
}

/// A thread the queue is not idle on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    /// A turn runs, once its supplier has told of its start; its origin is
    /// set when a delivery started it.
    Running(Option<TurnId>, Option<Origin>),
    /// The first message waiting is delivered once the deliverer claims it.
    Due,
    /// A delivery is under way until its token ends it or its turn starts.
    Delivering(u64, Origin, PendingStart),
}

#[derive(Default)]
struct State {
    waiting: HashMap<ThreadId, VecDeque<(u64, Queued)>>,
    /// At most the one personal message being handed to each thread's adapter,
    /// until its turn starts or the delivery resolves, whichever comes first.
    claimed: HashMap<ThreadId, QueuedMessage>,
    phases: HashMap<ThreadId, Phase>,
    /// Ordinary sends that reached a steering adapter during an earlier
    /// personal start. Each already has its own caller and carries no queued
    /// input here. A peer must wait for the result of each such send.
    overlapping: HashMap<ThreadId, VecDeque<u64>>,
    /// Turns still running when a newer one of their thread started, as a
    /// Stop their supplier never settled leaves them, with their origins.
    older: HashMap<ThreadId, HashMap<TurnId, Option<Origin>>>,
    /// Each thread's last turn told to start.
    last: HashMap<ThreadId, TurnId>,
    /// Turns their suppliers began by themselves beside a delivery or a turn
    /// the queue holds the thread for: their ends free nothing and owe nothing.
    beside: HashMap<ThreadId, Vec<TurnId>>,
    tokens: u64,
}

impl State {
    fn person(&mut self, thread: &ThreadId, token: u64) {
        let start = Phase::Delivering(token, (Sender::Person, Delivery::Message), PendingStart::default());
        self.phases.insert(thread.clone(), start);
    }

    fn begin(&mut self, token: u64, entry: &Queued) {
        self.phases.insert(entry.to.clone(), Phase::Delivering(token, (entry.from.clone(), entry.kind), PendingStart::default()));
    }

    fn discard(&mut self, thread: &ThreadId) -> Vec<u64> {
        let claimed = self.claimed.remove(thread).map(|m| m.id);
        let waiting = self.waiting.remove(thread).into_iter().flatten();
        claimed.into_iter().chain(waiting.filter_map(|(id, entry)| (entry.from == Sender::Person).then_some(id))).collect()
    }
}

pub(crate) struct TurnQueue {
    state: Mutex<State>,
    due: mpsc::UnboundedSender<ThreadId>,
    receiver: Mutex<Option<mpsc::UnboundedReceiver<ThreadId>>>,
}

impl TurnQueue {
    pub fn new() -> TurnQueue {
        let (due, receiver) = mpsc::unbounded_channel();
        TurnQueue { state: Mutex::default(), due, receiver: Mutex::new(Some(receiver)) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The threads a delivery comes due on, once: for the one task that makes them.
    pub fn deliveries(&self) -> Option<mpsc::UnboundedReceiver<ThreadId>> {
        self.receiver.lock().unwrap().take()
    }

    pub fn personal(&self) -> Option<Vec<QueuedMessage>> {
        let state = self.lock();
        let waiting = state.waiting.values().flatten().filter_map(|(id, entry)| entry.personal(*id));
        let mut messages: Vec<_> = state.claimed.values().cloned().chain(waiting).collect();
        messages.sort_unstable_by_key(|m| m.id);
        (!messages.is_empty()).then_some(messages)
    }

    #[cfg(test)]
    pub fn offer(&self, entry: Queued, working: bool) -> Option<(Queued, u64)> {
        self.offer_with(entry, working, |_| {})
    }

    /// Queues `entry` behind the thread's running turn and anything already
    /// waiting for it (`None`), or, on an idle thread, hands it back to
    /// deliver now with the token that ends its delivery. A thread its
    /// supplier says is `working` runs a turn though no start was told (one
    /// read from its history): the message waits for that turn's end.
    pub fn offer_with(&self, entry: Queued, working: bool, queued: impl FnOnce(QueuedMessage)) -> Option<(Queued, u64)> {
        let mut state = self.lock();
        state.tokens += 1;
        let token = state.tokens;
        if working && !state.phases.contains_key(&entry.to) {
            state.phases.insert(entry.to.clone(), Phase::Running(None, None));
        }
        if state.phases.contains_key(&entry.to) || state.waiting.contains_key(&entry.to) {
            if let Some(message) = entry.personal(token) {
                queued(message);
            }
            state.waiting.entry(entry.to.clone()).or_default().push_back((token, entry));
            return None;
        }
        state.begin(token, &entry);
        Some((entry, token))
    }

    /// A turn its supplier's history shows running, its start never told: the
    /// thread is taken until it ends, and a newer one leaves it older.
    pub fn found(&self, thread: &ThreadId, turn: &TurnId) {
        let mut state = self.lock();
        if matches!(state.phases.get(thread), None | Some(Phase::Running(None, None))) && state.last.get(thread) != Some(turn) {
            state.phases.insert(thread.clone(), Phase::Running(Some(turn.clone()), None));
        }
    }

    /// The person's message starts a turn on an idle thread now: the thread
    /// is taken as it is by a delivery, so a message from another thread
    /// waits for that turn though its supplier has not told of its start.
    /// `None` when the queue already holds the thread.
    pub fn starting(&self, thread: &ThreadId) -> Option<u64> {
        let mut state = self.lock();
        if state.phases.contains_key(thread) || state.waiting.contains_key(thread) {
            return None;
        }
        state.tokens += 1;
        let token = state.tokens;
        state.person(thread, token);
        Some(token)
    }

    /// The person may send immediately even if the adapter will have to
    /// decide whether this is a new turn or a steer. Record that decision
    /// as outstanding before the earlier start can free the thread.
    pub fn sending(&self, thread: &ThreadId) -> Option<u64> {
        let mut state = self.lock();
        let overlapping = match state.phases.get(thread) {
            None | Some(Phase::Due) => false,
            Some(Phase::Delivering(_, (Sender::Person, _), _)) => true,
            _ => return None,
        };
        state.tokens += 1;
        let token = state.tokens;
        if overlapping {
            state.overlapping.entry(thread.clone()).or_default().push_back(token);
        } else {
            state.person(thread, token);
        }
        Some(token)
    }

    /// An idle thread with a message waiting is due for its delivery.
    fn due(&self, state: &mut State, thread: &ThreadId) {
        if let Some(tokens) = state.overlapping.get_mut(thread) {
            let token = tokens.pop_front().expect("an overlapping send");
            if tokens.is_empty() {
                state.overlapping.remove(thread);
            }
            state.person(thread, token);
        } else if state.waiting.contains_key(thread) {
            state.phases.insert(thread.clone(), Phase::Due);
            let _ = self.due.send(thread.clone());
        }
    }

    /// The first message waiting for a due thread, to deliver now with the
    /// token that ends its delivery; none when what waited was dropped or a
    /// turn started meanwhile.
    pub fn claim(&self, thread: &ThreadId) -> Option<(Queued, u64)> {
        let mut state = self.lock();
        if state.phases.get(thread) != Some(&Phase::Due) {
            return None;
        }
        let Some(waiting) = state.waiting.get_mut(thread) else {
            state.phases.remove(thread);
            return None;
        };
        let (token, entry) = waiting.pop_front().expect("a thread's waiting list is never empty");
        if waiting.is_empty() {
            state.waiting.remove(thread);
        }
        if let Some(message) = entry.personal(token) {
            state.claimed.insert(thread.clone(), message);
        }
        state.begin(token, &entry);
        Some((entry, token))
    }

    /// The thread's turn `turn` started: with the origin of the delivery that
    /// started it, if one did, whether or not its supplier's acceptance came
    /// first. One that starts while another still runs leaves that one older.
    pub fn started(&self, thread: &ThreadId, turn: &TurnId) -> Option<u64> {
        let mut state = self.lock();
        Self::begun(&mut state, thread, turn);
        state.claimed.remove(thread).map(|m| m.id)
    }

    fn begun(state: &mut State, thread: &ThreadId, turn: &TurnId) {
        state.last.insert(thread.clone(), turn.clone());
        let origin = match state.phases.remove(thread) {
            Some(Phase::Running(Some(running), origin)) if &running != turn => {
                state.older.entry(thread.clone()).or_default().insert(running, origin);
                None
            }
            Some(Phase::Delivering(_, origin, _) | Phase::Running(_, Some(origin))) => Some(origin),
            _ => None,
        };
        state.phases.insert(thread.clone(), Phase::Running(Some(turn.clone()), origin));
    }

    /// The thread's turn `turn` started, which its supplier began by itself:
    /// a delivery due, under way or accepted, or a turn running, keeps the
    /// thread and its origin, and this turn's end frees nothing; on a thread
    /// otherwise idle, as [`TurnQueue::started`].
    pub fn supplier_started(&self, thread: &ThreadId, turn: &TurnId) {
        let mut state = self.lock();
        match state.phases.get(thread) {
            None | Some(Phase::Running(None, None)) => Self::begun(&mut state, thread, turn),
            Some(_) => {
                state.last.insert(thread.clone(), turn.clone());
                let beside = state.beside.entry(thread.clone()).or_default();
                beside.retain(|t| t != turn);
                beside.push(turn.clone());
            }
        }
    }

    /// Whether the thread's last turn told to start has ended, with nothing
    /// under way since: a request its supplier asks now is not a turn's.
    pub fn settled(&self, thread: &ThreadId) -> bool {
        let state = self.lock();
        state.last.contains_key(thread) && !state.phases.contains_key(thread)
    }

    /// The thread's turn `turn` ended: unless a newer one still runs, the next
    /// message waiting for it comes due. The thread the ended turn owes a
    /// report: the one whose message started it; none when the person or a report did.
    pub fn ended(&self, thread: &ThreadId, turn: &TurnId) -> Option<ThreadId> {
        let mut state = self.lock();
        let beside = state.beside.get_mut(thread).and_then(|turns| turns.iter().position(|t| t == turn).map(|at| turns.remove(at)));
        state.beside.retain(|_, turns| !turns.is_empty());
        if beside.is_some() {
            return None;
        }
        let older = state.older.get_mut(thread).and_then(|older| older.remove(turn));
        state.older.retain(|_, older| !older.is_empty());
        let still_older = state.older.contains_key(thread);
        let origin = match older {
            // The last older turn ends after the newer one: the thread is free now.
            Some(origin) if !still_older && state.phases.get(thread) == Some(&Phase::Running(None, None)) => {
                state.phases.remove(thread);
                self.due(&mut state, thread);
                origin
            }
            Some(origin) => origin,
            None => {
                if let Some(Phase::Delivering(_, _, start)) = state.phases.get_mut(thread) {
                    start.ended.insert(turn.clone());
                    start.overlap_running = false;
                    return None;
                }
                let Some(Phase::Running(running, origin)) = state.phases.get(thread).cloned() else { return None };
                // A turn the queue does not know of ends while it knows another runs: nothing is freed.
                if running.as_ref().is_some_and(|running| running != turn) {
                    return None;
                }
                // An older turn still runs: the thread stays taken until it ends.
                match still_older {
                    true => state.phases.insert(thread.clone(), Phase::Running(None, None)),
                    false => {
                        state.phases.remove(thread);
                        self.due(&mut state, thread);
                        None
                    }
                };
                origin
            }
        };
        match origin {
            Some((Sender::Thread(from), Delivery::Message)) => Some(from),
            _ => None,
        }
    }

    /// Keep a confirmed conditional start until its own end, including when
    /// the supplier has not sent a start notification. The delivery guard
    /// releases a turn already over and cannot affect a newer reservation.
    pub fn confirm(&self, thread: &ThreadId, token: u64, turn: &TurnId) {
        let mut state = self.lock();
        let Some(Phase::Delivering(at, origin, start)) = state.phases.get(thread) else { return };
        if *at != token {
            return;
        }
        if !start.ended.contains(turn) {
            let held = Phase::Running(Some(turn.clone()), Some(origin.clone()));
            state.phases.insert(thread.clone(), held);
        }
        state.last.insert(thread.clone(), turn.clone());
    }

    /// The delivery `token` ended: unless its turn started, the thread is free
    /// for the next. One its supplier `accepted` runs from now on, with its
    /// origin, though its supplier has not told of its start yet.
    pub fn delivered(&self, thread: &ThreadId, token: u64, accepted: bool) -> Option<u64> {
        let mut state = self.lock();
        // The adapter can answer a later send before the earlier caller's
        // task resumes. A refusal removes just that send. An acceptance
        // keeps the thread occupied even before the start notification.
        if let Some(tokens) = state.overlapping.get_mut(thread)
            && let Some(at) = tokens.iter().position(|t| *t == token)
        {
            tokens.remove(at);
            if tokens.is_empty() {
                state.overlapping.remove(thread);
            }
            if accepted && let Some(Phase::Delivering(_, (Sender::Person, _), start)) = state.phases.get_mut(thread) {
                start.overlap_running = true;
            }
            return None;
        }
        if let Some(Phase::Delivering(at, origin, start)) = state.phases.get(thread)
            && *at == token
        {
            let accepted = accepted || start.overlap_running;
            let origin = origin.clone();
            // Refused while a turn its supplier began runs: that turn holds the thread, and its end frees it.
            let beside = (!accepted).then(|| state.beside.get_mut(thread).and_then(Vec::pop)).flatten();
            state.beside.retain(|_, turns| !turns.is_empty());
            match (accepted, beside) {
                (true, _) => state.phases.insert(thread.clone(), Phase::Running(None, Some(origin))),
                (false, Some(turn)) => state.phases.insert(thread.clone(), Phase::Running(Some(turn), None)),
                (false, None) => {
                    state.phases.remove(thread);
                    self.due(&mut state, thread);
                    None
                }
            };
            return state.claimed.remove(thread).map(|m| m.id);
        }
        None
    }

    /// The thread's last turn told to start.
    pub fn last_turn(&self, thread: &ThreadId) -> Option<TurnId> {
        self.lock().last.get(thread).cloned()
    }

    /// The thread was closed: what waits for it is dropped.
    #[cfg(any(test, feature = "testkit"))]
    pub fn closed(&self, thread: &ThreadId) -> Vec<u64> {
        self.lock().discard(thread)
    }

    /// The reports `from` has waiting for `to` are dropped: `to` closed the assignment.
    pub fn drop_reports(&self, to: &ThreadId, from: &ThreadId) {
        let mut state = self.lock();
        let sender = Sender::Thread(from.clone());
        if let Some(waiting) = state.waiting.get_mut(to) {
            waiting.retain(|(_, entry)| !(entry.from == sender && matches!(entry.kind, Delivery::Report(_))));
            if waiting.is_empty() {
                state.waiting.remove(to);
            }
        }
    }

    /// The thread was archived or removed: what waits for it, and what it sent
    /// that waits for any thread, is dropped.
    pub fn archived(&self, thread: &ThreadId) -> Vec<u64> {
        let mut state = self.lock();
        let discarded = state.discard(thread);
        state.overlapping.remove(thread);
        state.phases.remove(thread);
        state.older.remove(thread);
        state.beside.remove(thread);
        state.last.remove(thread);
        let sender = Sender::Thread(thread.clone());
        state.waiting.retain(|_, waiting| {
            waiting.retain(|(_, entry)| entry.from != sender);
            !waiting.is_empty()
        });
        discarded
    }

    /// The engine stops: everything waiting is dropped.
    pub fn shutdown(&self) -> Vec<(ThreadId, u64)> {
        let mut state = self.lock();
        let mut dropped: Vec<_> = state.claimed.drain().map(|(thread, m)| (thread, m.id)).collect();
        dropped.extend(state.waiting.drain().flat_map(|(_, waiting)| waiting).filter_map(|(id, entry)| (entry.from == Sender::Person).then_some((entry.to, id))));
        dropped.sort_unstable_by_key(|(_, id)| *id);
        dropped
    }

    /// The senders of what waits for the thread, in the order it will be delivered.
    #[cfg(any(test, feature = "testkit"))]
    pub fn waiting(&self, thread: &ThreadId) -> Vec<(Sender, Delivery)> {
        self.lock().waiting.get(thread).into_iter().flatten().map(|(_, e)| (e.from.clone(), e.kind)).collect()
    }

    /// Where the queue stands on the thread: its phase, and the turns of it still running beside it.
    #[cfg(any(test, feature = "testkit"))]
    pub fn stands(&self, thread: &ThreadId) -> String {
        let state = self.lock();
        let phase = state.phases.get(thread).map_or("idle".to_string(), |phase| format!("{phase:?}"));
        format!("{phase}, {} older turns running", state.older.get(thread).map_or(0, HashMap::len))
    }
}

/// A delivery under way. However it ends, refused or abandoned halfway, its
/// thread is free for the next delivery unless its turn started, or its
/// supplier `accepted` it.
pub(crate) struct Ending<'a> {
    pub store: &'a Store,
    pub thread: ThreadId,
    pub token: u64,
    pub accepted: bool,
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        self.store.delivered(&self.thread, self.token, self.accepted);
    }
}

/// Claims and makes each delivery as its thread comes due, each in a task of
/// its own, until the engine is gone or [`Core::deliverer`] is stopped.
pub(crate) async fn deliver(core: Weak<Core>, mut due: mpsc::UnboundedReceiver<ThreadId>) {
    let mut making = tokio::task::JoinSet::new();
    while let Some(thread) = due.recv().await {
        while making.try_join_next().is_some() {}
        let Some(core) = core.upgrade() else { return };
        making.spawn(make(core, thread));
    }
}

/// Delivers one message as a turn of its own, another thread's with the
/// receiving thread's settings as they are now. A delivery its supplier
/// refuses is dropped; another thread's is told on the receiving thread.
async fn make(core: Arc<Core>, thread: ThreadId) {
    let Some((entry, token)) = core.store.turns().claim(&thread) else { return };
    let mut ending = Ending { store: &core.store, thread, token, accepted: false };
    let adapter = core.adapter(entry.harness);
    if entry.from == Sender::Person {
        ending.accepted = adapter.prompt(&entry.to, entry.message, entry.settings).await.is_ok();
        core.gate.flush().await;
        return;
    }
    let settings = core.receiving(&entry.to);
    let after = core.store.turns().last_turn(&entry.to);
    match adapter.prompt(&entry.to, entry.message.clone(), settings).await {
        Ok(()) => ending.accepted = true,
        // Its supplier stopped as it was sent: it stays taken until that is settled.
        Err(error) if crate::redeliver::uncertain(&error) => {
            std::mem::forget(ending);
            crate::redeliver::settle(core.clone(), entry, token, after);
            return;
        }
        Err(error) => core.not_delivered(entry.harness, &entry.to, &error),
    }
    core.gate.flush().await;
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
