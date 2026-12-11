//! Charges, their guards, the event ring and `finished`: every byte a
//! contained session holds of its own is charged before it is allocated, at
//! its class (the next power of two of at least 16 bytes).

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::task::{Context, Poll};

use tokio::sync::Notify;
use tokio::sync::futures::OwnedNotified;

use super::cause::Fault;
use super::events::{ContainedEvent, event_bytes};
use super::limits::FIXED;

/// The price of one allocation of `size` bytes: max(16, next power of two),
/// 0 for 0.
pub const fn class(size: u64) -> u64 {
    match size {
        0 => 0,
        _ => match size.checked_next_power_of_two() {
            Some(p) if p < 16 => 16,
            Some(p) => p,
            None => u64::MAX,
        },
    }
}

/// What a session has charged, and whether it has finished: closed, its tasks
/// ended, and nothing outside the fixed row held.
pub(crate) struct Ledger {
    used: AtomicU64,
    events: AtomicU64,
    max: u64,
    event_max: u64,
    closed: AtomicBool,
    tasks: AtomicUsize,
    finished: AtomicBool,
    notify: Arc<Notify>,
}

impl Ledger {
    /// A ledger of `max` bytes, `event_max` of them for unread events.
    pub(crate) fn new(max: u64, event_max: u64) -> Arc<Ledger> {
        Arc::new(Ledger {
            used: AtomicU64::new(FIXED),
            events: AtomicU64::new(0),
            max,
            event_max,
            closed: AtomicBool::new(false),
            tasks: AtomicUsize::new(0),
            finished: AtomicBool::new(false),
            notify: Arc::new(Notify::new()),
        })
    }

    /// Charges `bytes`, or refuses a charge past the maximum.
    pub(crate) fn charge(self: &Arc<Self>, bytes: u64) -> Result<Charge, Fault> {
        add(&self.used, bytes, self.max)?;
        Ok(Charge { ledger: self.clone(), bytes, event: false })
    }

    /// Charges an unread event's strings, against the events' share too.
    pub(crate) fn charge_event(self: &Arc<Self>, bytes: u64) -> Result<Charge, Fault> {
        add(&self.events, bytes, self.event_max)?;
        if let Err(fault) = add(&self.used, bytes, self.max) {
            self.events.fetch_sub(bytes, SeqCst);
            return Err(fault);
        }
        Ok(Charge { ledger: self.clone(), bytes, event: true })
    }

    /// Releases an unread event's strings, charged by [`Ledger::charge_event`]
    /// and kept by the ring since.
    pub(crate) fn release_event(&self, bytes: u64) {
        self.events.fetch_sub(bytes, SeqCst);
        self.release(bytes);
    }

    fn release(&self, bytes: u64) {
        self.used.fetch_sub(bytes, SeqCst);
        self.check_finished();
    }

    pub(crate) fn mark_closed(&self) {
        self.closed.store(true, SeqCst);
        self.check_finished();
    }

    /// A task of the session's has started; [`Task`] tells its end.
    pub(crate) fn task(self: &Arc<Self>) -> Task {
        self.tasks.fetch_add(1, SeqCst);
        Task(self.clone())
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.finished.load(SeqCst)
    }

    /// Bytes charged now, the fixed row included.
    #[cfg(test)]
    pub(crate) fn used(&self) -> u64 {
        self.used.load(SeqCst)
    }

    fn check_finished(&self) {
        let done = self.closed.load(SeqCst) && self.tasks.load(SeqCst) == 0 && self.used.load(SeqCst) == FIXED;
        if done && !self.finished.swap(true, SeqCst) {
            self.notify.notify_waiters();
        }
    }
}

fn add(counter: &AtomicU64, bytes: u64, max: u64) -> Result<(), Fault> {
    counter.try_update(SeqCst, SeqCst, |used| used.checked_add(bytes).filter(|total| *total <= max)).map(|_| ()).map_err(|_| Fault::OverBudget)
}

/// A session task's end: dropped, even by an abort before the task first
/// runs, it tells the ledger.
pub(crate) struct Task(Arc<Ledger>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.tasks.fetch_sub(1, SeqCst);
        self.0.check_finished();
    }
}

/// A charge, released when dropped.
pub(crate) struct Charge {
    ledger: Arc<Ledger>,
    bytes: u64,
    event: bool,
}

impl Charge {
    /// Hands an event's charge to the ring, which releases it when the event
    /// is read or dropped; returns its bytes.
    pub(crate) fn into_ring(mut self) -> u64 {
        std::mem::take(&mut self.bytes)
    }

    pub(crate) fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        if self.bytes == 0 {
            return;
        }
        if self.event {
            self.ledger.release_event(self.bytes);
        } else {
            self.ledger.release(self.bytes);
        }
    }
}

/// The preallocated event ring, which never grows, and the unread events'
/// charged bytes.
pub(crate) struct Ring {
    events: VecDeque<ContainedEvent>,
    slots: usize,
    unread: u64,
    buffer: Charge,
}

impl Ring {
    pub(crate) fn new(ledger: &Arc<Ledger>, slots: usize) -> Result<Ring, Fault> {
        let buffer = ledger.charge(class(slots as u64 * super::events::EVENT_SLOT as u64))?;
        Ok(Ring { events: VecDeque::with_capacity(slots), slots, unread: 0, buffer })
    }

    pub(crate) fn is_full(&self) -> bool {
        self.events.len() >= self.slots
    }

    /// The ring's capacity in events, as reserved.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.events.capacity()
    }

    pub(crate) fn push(&mut self, event: ContainedEvent, charge: Charge) {
        debug_assert!(!self.is_full());
        self.unread += charge.into_ring();
        self.events.push_back(event);
    }

    pub(crate) fn pop(&mut self) -> Option<ContainedEvent> {
        let event = self.events.pop_front()?;
        let bytes = event_bytes(&event);
        self.unread -= bytes;
        self.buffer.ledger().release_event(bytes);
        Some(event)
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        self.events.clear();
        self.buffer.ledger().release_event(self.unread);
    }
}

/// Resolves once its session has finished: closed, its tasks ended, and
/// every charge outside the fixed row released. Holding it holds the fixed row.
pub struct Finished {
    _session: Arc<dyn Send + Sync>,
    ledger: Arc<Ledger>,
    notified: Pin<Box<OwnedNotified>>,
    /// Work its session left for the first to await it, holding a task of the ledger's.
    closing: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl Finished {
    pub(crate) fn new(session: Arc<dyn Send + Sync>, ledger: Arc<Ledger>, closing: Option<Pin<Box<dyn Future<Output = ()> + Send>>>) -> Finished {
        let notified = Box::pin(ledger.notify.clone().notified_owned());
        Finished { _session: session, ledger, notified, closing }
    }
}

impl Clone for Finished {
    fn clone(&self) -> Finished {
        Finished::new(self._session.clone(), self.ledger.clone(), None)
    }
}

impl Future for Finished {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if let Some(closing) = self.closing.as_mut() {
            std::task::ready!(closing.as_mut().poll(cx));
            self.closing = None;
        }
        // Registered before the check, so a finish between the two still wakes it.
        self.notified.as_mut().enable();
        if self.ledger.is_finished() {
            return Poll::Ready(());
        }
        self.notified.as_mut().poll(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_the_next_power_of_two_of_at_least_sixteen() {
        assert_eq!([class(0), class(1), class(16), class(17), class(131_071), class(131_072), class(131_073)], [0, 16, 16, 32, 131_072, 131_072, 262_144]);
        assert_eq!(class(u64::MAX), u64::MAX);
    }

    #[tokio::test]
    async fn a_finished_clone_resolves_with_its_original() {
        let ledger = Ledger::new(FIXED + 4096, 1024);
        let charge = ledger.charge(16).unwrap();
        let finished = Finished::new(Arc::new(()), ledger.clone(), None);
        let clone = finished.clone();
        let waiting = tokio::spawn(async move { tokio::join!(finished, clone) });
        tokio::task::yield_now().await;
        ledger.mark_closed();
        drop(charge);
        tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.expect("both resolve").unwrap();
    }

    #[test]
    fn charges_past_the_maximum_are_refused_and_released_on_drop() {
        let ledger = Ledger::new(FIXED + 4096, 1024);
        let all = ledger.charge(4096).unwrap();
        assert_eq!(ledger.charge(1).err(), Some(Fault::OverBudget));
        drop(all);
        assert_eq!(ledger.used(), FIXED);
        let event = ledger.charge_event(1024).unwrap();
        assert_eq!(ledger.charge_event(16).err(), Some(Fault::OverBudget), "past the events' share");
        let bytes = event.into_ring();
        ledger.release_event(bytes);
        assert_eq!(ledger.used(), FIXED);
        let held = ledger.charge(4096 - 16).unwrap();
        assert_eq!(ledger.charge_event(32).err(), Some(Fault::OverBudget), "within the events' share, past the whole");
        drop(held);
        assert!(ledger.charge_event(16).is_ok());
    }

    #[test]
    fn finished_once_closed_every_task_ended_and_released() {
        let ledger = Ledger::new(FIXED + 4096, 1024);
        let held = ledger.charge(100).unwrap();
        let (one, two) = (ledger.task(), ledger.task());
        ledger.mark_closed();
        drop(one);
        assert!(!ledger.is_finished());
        drop(two);
        assert!(!ledger.is_finished());
        drop(held);
        assert!(ledger.is_finished());
    }

    #[test]
    fn the_ring_holds_its_slots_and_releases_what_it_held() {
        let ledger = Ledger::new(FIXED + 64 * 1024, 4096);
        let mut ring = Ring::new(&ledger, 2).unwrap();
        let capacity = ring.capacity();
        let note = || ContainedEvent::Notification { method: super::super::events::Method::RateLimits, turn: None, item: None, activity: None, status: None, json: "{}".into() };
        for _ in 0..2 {
            ring.push(note(), ledger.charge_event(16).unwrap());
        }
        assert!(ring.is_full());
        assert!(ring.pop().is_some());
        ring.push(note(), ledger.charge_event(16).unwrap());
        assert_eq!(ring.capacity(), capacity, "never grown");
        drop(ring);
        assert_eq!(ledger.used(), FIXED);
    }
}
