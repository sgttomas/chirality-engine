//! What the managed installs see of the core: each harness's state, changed
//! in the core's one order of changes.

use std::sync::Arc;

use crate::api::*;
use crate::sink::{Gate, InstallChange, SinkMode, Update};

/// The harnesses' part of the store, which managed installs read and change
/// through the core's one order of changes: install state, never threads,
/// requests or the stream's other events.
pub struct HarnessBoard(Arc<Gate>);

impl HarnessBoard {
    pub fn new(gate: Arc<Gate>) -> HarnessBoard {
        HarnessBoard(gate)
    }

    pub fn harness(&self, harness: Harness) -> HarnessState {
        self.0.store().harness(harness)
    }

    /// Changes the harness's install, whether it is managed, and its operation, in the core's order.
    pub fn change_harness(&self, harness: Harness, change: impl FnOnce(&mut HarnessState) + Send + 'static) {
        // The installs' changes are standard ones, which wait for room and are never refused.
        let _ = self.0.sink(harness, SinkMode::Standard).commit(vec![Update::Install(InstallChange::new(change))]);
    }
}
