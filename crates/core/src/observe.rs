//! What the engine's tests reach of the core (Cargo feature `testkit`, which
//! a release build refuses): the assembly an engine was made with, the order
//! every sink commits into, and what reached the store behind it.

use std::any::Any;
use std::sync::Arc;

use tokio::sync::broadcast;

use crate::api::*;
use crate::ports::HarnessAdapter;
use crate::sink::Gate;
use crate::store::Store;
use crate::Engine;

impl Engine {
    /// This engine, holding `reach` for its tests.
    pub fn with_reach(mut self, reach: Arc<dyn Any + Send + Sync>) -> Engine {
        self.reach = Some(reach);
        self
    }

    /// What its assembly gave it for its tests.
    pub fn reach(&self) -> Option<&Arc<dyn Any + Send + Sync>> {
        self.reach.as_ref()
    }

    /// The core's side of every adapter's sink.
    pub fn gate(&self) -> &Arc<Gate> {
        &self.inner.gate
    }

    /// The adapter of `harness` beneath the core.
    pub fn harness_adapter(&self, harness: Harness) -> &Arc<dyn HarnessAdapter> {
        self.adapter(harness)
    }

    /// Records `thread` in the routing index as `harness`'s adapter would have
    /// told of it in an earlier run: it is routed, and handed to that adapter
    /// when its project is added.
    pub fn record_route(&self, harness: Harness, thread: ThreadSummary) {
        self.inner.store.record_route(harness, thread);
    }

    /// Records that `by` assigned `thread`, as an earlier run would have.
    pub fn record_assignment(&self, thread: &ThreadId, by: &ThreadId) {
        self.inner.store.assigned(thread, by, None);
    }
}

impl Gate {
    /// A gate over a store of its own that admits at most `capacity` batches.
    pub fn empty_with_capacity(capacity: usize) -> Arc<Gate> {
        Gate::with_capacity(Arc::new(Store::new()), capacity)
    }

    /// The store behind this gate, to read.
    pub fn observed(&self) -> Observed {
        Observed(self.store().clone())
    }
}

/// The store behind a gate, read as the core reads it.
#[derive(Clone)]
pub struct Observed(Arc<Store>);

impl Observed {
    pub fn snapshot(&self) -> Snapshot {
        self.0.snapshot()
    }

    pub fn seq(&self) -> u64 {
        self.0.seq()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Numbered> {
        self.0.subscribe()
    }

    pub fn harness(&self, harness: Harness) -> HarnessState {
        self.0.harness(harness)
    }

    pub fn summary(&self, id: &ThreadId) -> Option<ThreadSummary> {
        self.0.summary(id)
    }

    pub fn request_owner(&self, id: &RequestId) -> Option<Harness> {
        self.0.request_owner(id)
    }

    /// Begins delivering the person's message to the idle thread `to`, as the
    /// turn-delivery queue does; none when the queue holds the thread.
    pub fn delivering(&self, to: &ThreadId) -> Option<u64> {
        let message = Message { text: String::new(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let settings = TurnSettings { access: Access::Unknown, values: Default::default() };
        let queued = crate::queue::Queued { to: to.clone(), harness: crate::ports::owner(to), from: crate::queue::Sender::Person, kind: crate::queue::Delivery::Message, message, settings };
        self.0.turns().offer(queued, false).map(|(_, token)| token)
    }

    /// Where the turn-delivery queue stands on the thread.
    pub fn stands(&self, id: &ThreadId) -> String {
        self.0.turns().stands(id)
    }

    /// Holds the store as a long read would, until the guard is dropped.
    pub fn busy(&self) -> impl Drop + '_ {
        self.0.busy()
    }
}
