//! The engine's tests reach a session's slot as the manager does (Cargo
//! feature `testkit`).

use std::sync::Arc;

use super::{Harnesses, Key, Open, Slot};
use crate::api::*;

impl Harnesses {
    pub fn session_key(&self, project: &ProjectId, harness: Harness, thread: Option<&ThreadId>) -> Result<Key> {
        self.key(project, harness, thread)
    }

    pub fn session_slot(&self, key: &Key) -> Result<Arc<Slot>> {
        self.slot(key)
    }

    /// Selects `saved` in the session `open`, as a reopened thread's are.
    pub async fn restore_saved(&self, slot: &Slot, open: Open, saved: super::Selections) -> Result<Open> {
        super::selections::restore(slot, open, saved).await
    }
}

impl Slot {
    pub fn open(&self) -> &tokio::sync::Mutex<Option<Open>> {
        &self.open
    }

    pub fn closed(&self) -> &tokio::sync::watch::Sender<bool> {
        &self.closed
    }
}
