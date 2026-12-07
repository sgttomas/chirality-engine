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
mod assemble;
mod board;
mod engine;
#[cfg(test)]
mod neutrality_tests;
#[cfg(feature = "testkit")]
mod observe;
pub mod ports;
pub mod projects;
pub mod queue;
mod routing;
pub mod sink;
mod store;
pub mod workflows;

pub use api::*;
pub use board::HarnessBoard;
#[cfg(feature = "testkit")]
pub use observe::Observed;
pub use ports::{HarnessAdapter, HarnessInstalls, History, owner, unavailable};
pub use sink::{CAPACITY, EventSink, Exhausted, Fence, Gate, InstallChange, RuntimePatch, SinkMode, StreamEvent, Update};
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
        Engine {
            inner: Arc::new(core),
            #[cfg(feature = "testkit")]
            reach: None,
        }
    }

    /// Starts each harness whose supplier runs ahead of its threads, and
    /// reads its account, models and threads, once: every caller waits for
    /// the same start, and has its result.
    pub async fn connect(&self) -> Result<()> {
        for harness in Harness::ALL {
            self.adapter(harness).start().await?;
        }
        Ok(())
    }
}
