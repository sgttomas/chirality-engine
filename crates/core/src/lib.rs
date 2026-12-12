//! Chirality engine core: projects, threads, turns, the numbered events and
//! snapshot, workflows and the person's part, over each harness's adapter on
//! the harness ports. An application gets an [`Engine`] from the desktop
//! assembly (crate `chirality-engine`). See `docs/PRD.md`.
//!
//! Every harness is named in the public API:
//!
//! ```
//! use chirality_engine_core::Harness;
//!
//! assert_eq!(Harness::ALL, [Harness::Codex, Harness::Antigravity, Harness::ClaudeCode]);
//! ```

pub mod api;
#[cfg(test)]
#[path = "api/operations.rs"]
mod operations;
mod assemble;
pub mod assignment;
mod board;
mod engine;
#[cfg(test)]
mod neutrality_tests;
#[cfg(feature = "testkit")]
mod observe;
pub mod ports;
pub mod projects;
pub mod queue;
mod redeliver;
mod routing;
pub mod sink;
mod store;
pub mod workflows;

pub use api::*;
pub use board::HarnessBoard;
#[cfg(feature = "testkit")]
pub use observe::Observed;
pub use ports::{HarnessAdapter, HarnessInstalls, History, TurnsPage, owner, unavailable};
pub use sink::{CAPACITY, EventSink, Exhausted, Fence, ForkPoint, Gate, InstallChange, RuntimePatch, SinkMode, StreamEvent, Update};
pub use store::{now, pending_restart};

use std::sync::Arc;

use engine::Core;

// `core_release` is set by `build.rs` for a release build, with or without debug assertions.
#[cfg(all(feature = "testkit", any(core_release, not(debug_assertions))))]
compile_error!("the `testkit` feature lets tests reach into the core: it is for tests, and never for a release build");

/// The running engine. Cheap to clone; every clone is the same engine.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Core>,
    /// What made this engine, for the engine's tests to reach.
    #[cfg(feature = "testkit")]
    reach: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

impl Engine {
    fn of(core: Core) -> Engine {
        Engine::of_core(Arc::new(core))
    }

    /// The engine over a core it already has, as an engine's own task acts on it.
    pub(crate) fn of_core(inner: Arc<Core>) -> Engine {
        Engine {
            inner,
            #[cfg(feature = "testkit")]
            reach: None,
        }
    }

    /// Starts each harness, independently: one whose supplier runs ahead of
    /// its threads is started and its account, models and threads read once
    /// (every caller waits for the same start); another is checked. `Ok` once
    /// any harness can run, whichever others cannot; with none, the first
    /// harness's error.
    pub async fn connect(&self) -> Result<()> {
        let (mut started, mut refused) = (false, None);
        for harness in Harness::ALL {
            match self.adapter(harness).start().await {
                Ok(()) => started = true,
                Err(error) => refused = refused.or(Some(error)),
            }
        }
        refused.filter(|_| !started).map_or(Ok(()), Err)
    }
}

#[test]
fn export_bindings_operations() {
    let operations = (operations::declaration(), operations::trial());
    if let Some(path) = std::env::var_os("TS_RS_EXPORT_DIR") {
        let dir = std::path::PathBuf::from(path);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("operations.json"), serde_json::to_vec(&operations).unwrap()).unwrap();
    }
}
