//! What an adapter needs of its harness's installation, from the assembly
//! that wires it: install state and lifecycle on the harness ports
//! ([`HarnessInstalls`], `IF-13`), with what a running supplier reads to
//! follow its active version ([`Installed`]), and the launcher seam
//! ([`Launcher`], `IF-01`) that gives it the anchored executable to run.

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use chirality_engine_anchor::Anchor;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::api::*;
use crate::ports::HarnessInstalls;

/// An entry of `active.json`: a release the shared folder names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub version: String,
    /// Relative to the version folder.
    pub executable: String,
    /// The executable's own SHA-256, in hex.
    pub sha256: String,
}

/// What `active.json` says: the entry it names, or that there is none, or
/// that it cannot be read (not a regular file, not the expected form), or
/// that the folder's `.lock` cannot be taken to read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveRead {
    Entry(Entry),
    Absent,
    Unreadable,
    LockFailed,
}

impl ActiveRead {
    pub fn entry(&self) -> Option<&Entry> {
        match self {
            ActiveRead::Entry(entry) => Some(entry),
            _ => None,
        }
    }
}

/// An executable ready to launch: anchored, with its lease while managed.
pub struct Launchable {
    pub anchor: Anchor,
    /// The path it was opened at (the version folder's, for a managed one).
    pub path: PathBuf,
    /// The shared lock on `<version>/.in-use`, held until the child is reaped.
    pub lease: Option<File>,
    /// The `active.json` entry it was resolved from (`None` for an override).
    pub entry: Option<Entry>,
}

impl Launchable {
    pub fn managed(&self) -> bool {
        self.lease.is_some()
    }
}

/// Why a harness cannot be used now, or `None` when it is ready.
pub fn unusable(harness: Harness, install: &InstallState) -> Option<String> {
    let name = harness.name();
    match install {
        InstallState::Ready { .. } => None,
        InstallState::Checking => Some(format!("{name} is being checked")),
        InstallState::NotInstalled => Some(format!("{name} is not installed")),
        InstallState::Incompatible { version, minimum, .. } => Some(format!("{name} {version} is older than {minimum}")),
        InstallState::Failed { message } => Some(message.clone()),
    }
}

/// Completes once `stop` is true; never, if its sender is gone first.
pub async fn stopped(mut stop: watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// A harness's installation as an adapter follows it while its supplier runs.
#[async_trait]
pub trait Installed: HarnessInstalls {
    /// The harness runs from the shared folder, not a host's override.
    fn shared(&self, harness: Harness) -> bool;

    /// The signal that turns true when the engine shuts down.
    fn stop_signal(&self) -> watch::Receiver<bool>;

    fn is_shut(&self) -> bool;

    /// Stops every check and every install in flight; nothing is published after this returns.
    fn shut(&self);

    /// Waits for every check and install in flight to end.
    async fn settle(&self);

    /// The harness's first check has finished.
    fn mark_checked(&self, harness: Harness);

    /// Waits for the harness's first check.
    async fn checked(&self, harness: Harness);

    /// Whether `entry` is ready at the version it names, when it is the entry
    /// the last published check read; `None` when it is not (or none was).
    fn known(&self, harness: Harness, entry: &Entry) -> Option<bool>;

    /// What the last published check read of `active.json`, if it read it.
    fn found_read(&self, harness: Harness) -> Option<ActiveRead>;

    /// What `active.json` says now, read under `.lock`; `None` for a harness
    /// that does not run from the shared folder, or once shut down.
    async fn active_entry(&self, harness: Harness) -> Option<ActiveRead>;

    /// What `active.json` says this moment, read without waiting for `.lock`.
    fn active_now(&self, harness: Harness) -> Option<ActiveRead>;

    /// The installation checked now, and published unless `active.json` changed since it was read.
    async fn refresh(&self, harness: Harness) -> InstallState;
}

/// The launcher seam: the executable to run for a harness now, anchored and
/// validated, its state published as it was found.
#[async_trait]
pub trait Launcher: Send + Sync {
    async fn launch(self: Arc<Self>, harness: Harness) -> std::result::Result<Launchable, String>;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn a_stop_comes_once_signalled_and_never_once_its_sender_is_gone() {
        let (tx, rx) = watch::channel(false);
        tx.send_replace(true);
        tokio::time::timeout(Duration::from_secs(1), stopped(rx)).await.expect("signalled");
        let (tx, rx) = watch::channel(false);
        drop(tx);
        assert!(tokio::time::timeout(Duration::from_millis(50), stopped(rx)).await.is_err(), "a stop whose sender is gone never comes");
    }
}
