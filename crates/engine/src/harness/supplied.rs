//! Tests' hold on a native harness's supplier: recorded frames stand where its
//! process would, or a launched process's frames are watched as they pass.
//! Either way the adapter opens its session as it always does
//! (`super::start::Start`), and reads and writes the frames at the frame
//! transport seam.

use crate::api::Harness;
use crate::frames::Frames;

pub(crate) trait Suppliers: Send + Sync {
    /// Frames standing where `harness`'s process would; `None` launches it.
    fn instead(&self, harness: Harness) -> Option<Frames>;
    /// The frames of a launched `harness`, as its adapter is to read them.
    fn launched(&self, harness: Harness, frames: Frames) -> Frames;
    /// The id a new Claude Code session takes in place of a random one.
    fn new_session(&self) -> Option<String>;
}
