//! Tests' hold on a native harness's supplier: recorded frames stand where its
//! process would, or a launched process's frames are watched as they pass.
//! Either way the adapter reads and writes them at the frame transport seam.

use std::sync::Arc;

use super::{Harnesses, NativeSession, antigravity, claude, invalid};
use crate::api::*;
use crate::frames::Frames;
use crate::mcp::Endpoint;

pub(crate) trait Suppliers: Send + Sync {
    /// Frames standing where `harness`'s process would; `None` launches it.
    fn instead(&self, harness: Harness) -> Option<Frames>;
    /// The frames of a launched `harness`, as its adapter is to read them.
    fn launched(&self, harness: Harness, frames: Frames) -> Frames;
    /// The id a new Claude Code session takes in place of a random one.
    fn new_session(&self) -> Option<String>;
}

/// A supplier's frames as a test gives them, or the executable to launch for them.
enum Supply {
    Frames(Frames),
    Launch(super::install::Launchable),
}

impl Harnesses {
    async fn supply(&self, suppliers: &dyn Suppliers, harness: Harness) -> Result<Supply> {
        match suppliers.instead(harness) {
            Some(frames) => Ok(Supply::Frames(frames)),
            None => Ok(Supply::Launch(self.installs.launch(harness).await.map_err(|message| invalid(super::sentence(message)))?)),
        }
    }

    /// [`Harnesses::connect`] with `suppliers` given the supplier's frames.
    pub(super) async fn supplied(&self, suppliers: &dyn Suppliers, harness: Harness, project: &Project, native: Option<&str>, endpoint: Option<&Endpoint>) -> Result<Arc<dyn NativeSession>> {
        match harness {
            Harness::Antigravity => {
                let frames = match self.supply(suppliers, harness).await? {
                    Supply::Frames(frames) => frames,
                    Supply::Launch(launch) => suppliers.launched(harness, antigravity::launch(launch, &project.path, self.native_options.antigravity_agent.as_deref())?),
                };
                antigravity::over(frames, project, native, endpoint).await
            }
            _ => {
                let policy = self.native_options.claude_code_tool_policy;
                let (mut id, history) = claude::prepare(project, native).await?;
                if native.is_none()
                    && let Some(chosen) = suppliers.new_session()
                {
                    id = chosen;
                }
                let frames = match self.supply(suppliers, harness).await? {
                    Supply::Frames(frames) => frames,
                    Supply::Launch(launch) => suppliers.launched(harness, claude::launch(launch, &project.path, &id, native.is_some(), endpoint.is_some(), policy)?),
                };
                claude::over(frames, id, history, native.is_none(), endpoint, policy).await
            }
        }
    }
}
