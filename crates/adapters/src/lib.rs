//! The harness adapters beneath the core's ports (`IF-13`): Codex, Claude
//! Code and Antigravity, each given the application's tools through the tool
//! plane (`IF-10`, crate `chirality-engine-mcp`); the frame transport every
//! adapter reads and writes its supplier through; and thread assignment,
//! which Codex reaches only through [`hooks::EngineHooks`] (`IF-05`). The desktop assembly (crate
//! `chirality-engine`) wires them, the managed installs and the core together.
//!
//! An adapter hands its changes to the core through its event sink and cannot
//! name the core's store:
//!
//! ```compile_fail
//! use chirality_engine_core::store::Store;
//! ```
//!
//! Nor its routing index, which the core alone reads and writes; an adapter
//! is told its threads through [`chirality_engine_core::HarnessAdapter::recorded`]:
//!
//! ```compile_fail,E0603
//! use chirality_engine_core::routing::Routes;
//! ```
//!
//! ```
//! use chirality_engine_core::ports::HarnessAdapter;
//! ```

// `adapters_release` is set by `build.rs` for a release build, with or without debug assertions.
#[cfg(all(feature = "testkit", any(adapters_release, not(debug_assertions))))]
compile_error!("the `testkit` feature lets tests reach into the adapters: it is for tests, and never for a release build");

/// Declares modules the engine's tests reach: public with the `testkit`
/// feature, private without it.
macro_rules! reached {
    ($($(#[$meta:meta])* mod $name:ident;)*) => {$(
        $(#[$meta])* #[cfg(feature = "testkit")] pub mod $name;
        $(#[$meta])* #[cfg(not(feature = "testkit"))] pub(crate) mod $name;
    )*};
}

pub mod assignment;
pub mod ceiling;
pub mod codex;
mod elicitation;
pub mod external;
pub mod frames;
pub mod harness;
pub mod hooks;
pub mod installed;
pub mod launch;
pub use chirality_engine_mcp as mcp;

use chirality_engine_core::api::*;
use chirality_engine_core::{api, ports, sink, workflows};
use codex::{calls, codex_settings, elicit, codex_store, codex_work, mapping, marker, once, plane, protocol, restart, rpc, session, threads, tools, transport, turns};
