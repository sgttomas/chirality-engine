//! Tests' hold on a native harness's supplier: recorded frames stand where its
//! process would, or a launched process's frames are watched as they pass.
//! Either way the adapter opens its session as it always does
//! (`super::start::Start`), and reads and writes the frames at the frame
//! transport seam.

use std::sync::Arc;

use super::install::Launchable;
use super::start::{Start, Through};
use crate::api::{Harness, Result};
use crate::frames::Frames;

pub(crate) trait Suppliers: Send + Sync {
    /// Frames standing where `harness`'s process would; `None` launches it.
    fn instead(&self, harness: Harness) -> Option<Frames>;
    /// The frames of a launched `harness`, as its adapter is to read them.
    fn launched(&self, harness: Harness, frames: Frames) -> Frames;
    /// The id a new Claude Code session takes in place of a random one.
    fn new_session(&self) -> Option<String>;
}

/// The supplier of a new session of `harness` as `suppliers` give it: their
/// recorded frames, or the executable `launch` resolves with its frames watched.
pub(super) async fn start(suppliers: Arc<dyn Suppliers>, harness: Harness, launch: impl Future<Output = Result<Launchable>>) -> Result<Start> {
    let session = suppliers.new_session();
    if let Some(frames) = suppliers.instead(harness) {
        return Ok(Start::through(None, Box::new(move |_| frames), session));
    }
    let watched: Through = Box::new(move |launched| suppliers.launched(harness, launched.expect("the supplier was launched")));
    Ok(Start::through(Some(launch.await?), watched, None))
}
