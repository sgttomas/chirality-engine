//! Verified launch (`docs/embedding.md`, Verified launch): an executable is opened once
//! and hashed, what runs is the file that was hashed, and one supervisor owns
//! the process it becomes. Nothing here is specific to a harness.
//!
//! [`Anchor::open`] checks a digest and runs nothing. [`Anchor::spawn`] is the
//! launcher seam: the only way to launch, and the only maker of a
//! [`SupervisedChild`], which gives the supplier's pipes and a [`Stop`], and no
//! way to wait on, kill or reap the process. The supervisor starts each
//! supplier in a process group of its own, ends that group while the supplier
//! is still unreaped, and only then reaps it.
//!
//! A launch may name a host launch [`Wrapper`] (a sandbox, say), which runs
//! the held file by a name for the file itself, and [`Anchor::canonical_path`]
//! tells the host, before the launch, the one path its profile must allow. The
//! wrapper binary is trusted by the host and lies outside the digest claim.

#[cfg(feature = "test-double")]
mod double;
mod probe;
mod supervisor;

#[cfg(unix)]
#[path = "group_unix.rs"]
mod group;
// `mutants::skip` is never applied: the mutation run reads it as written, and cannot build Windows code.
#[cfg(windows)]
#[cfg_attr(false, mutants::skip)]
#[path = "group_windows.rs"]
mod group;

// `anchor_release` is set by `build.rs` for a release build, with or without debug assertions.
#[cfg(all(feature = "test-double", any(anchor_release, not(debug_assertions))))]
compile_error!("the `test-double` feature builds a `SupervisedChild` without a launch: it is for tests, and never for a release build");

#[cfg(feature = "test-double")]
pub use double::Double;
pub use probe::{Anchor, AnchorError, Pipe, Probe, SpawnSpec, Wrapper, hex, parse_sha256, probe};
pub use supervisor::{Exit, Stop, SupervisedChild};
