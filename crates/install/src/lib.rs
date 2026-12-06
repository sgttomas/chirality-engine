//! The managed installs (`docs/harnesses.md`, Managed harnesses): the shared
//! folder every Chirality application uses (`IF-04`), each harness's release
//! channel, download, checksum and version probe, staging, promotion, roll
//! back, pruning and leases, on the core's `HarnessInstalls` port (`IF-13`).
//! Every staged and active executable is opened through
//! [`chirality_engine_anchor::Anchor`]. Nothing here launches a harness: the
//! assembly that wires these installs launches what [`Installs::launchable`]
//! gives it.

// `install_release` is set by `build.rs` for a release build, with or without debug assertions.
#[cfg(all(feature = "testkit", any(install_release, not(debug_assertions))))]
compile_error!("the `testkit` feature lets tests reach into the installs: it is for tests, and never for a release build");

/// Declares modules the engine's tests reach: public with the `testkit`
/// feature, private without it.
macro_rules! reached {
    ($($(#[$meta:meta])* mod $name:ident;)*) => {$(
        $(#[$meta])* #[cfg(feature = "testkit")] pub mod $name;
        $(#[$meta])* #[cfg(not(feature = "testkit"))] pub(crate) mod $name;
    )*};
}

reached! {
    mod channel;
    mod folder;
    mod install;
}
mod extract;
mod http;
mod launchable;
mod manage;
mod port;
mod promote;
mod stage;
mod start;
mod versions;

#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

#[cfg(test)]
mod graph_tests;

pub use folder::{ActiveRead, Entry};
pub use install::{Installs, Promoted};
pub use launchable::Launchable;
pub use port::InstallsPort;
pub use versions::{Versions, versions};

use chirality_engine_core::api;
use chirality_engine_core::{HarnessBoard, sink};
