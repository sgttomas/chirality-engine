//! An executable resolved for launch: anchored, with its version's lease
//! while it is a managed one.

use std::fs::File;
use std::path::PathBuf;

use chirality_engine_anchor::Anchor;
use tokio::sync::watch;

use crate::folder::Entry;

/// An executable ready to launch: anchored, with its lease while managed.
pub struct Launchable {
    pub anchor: Anchor,
    /// The path it was opened at (the version folder's, for a managed one).
    pub path: PathBuf,
    /// The shared lock on `<version>/.in-use`, to hold until the child is reaped.
    pub lease: Option<File>,
    /// The `active.json` entry it was resolved from (`None` for an override).
    pub entry: Option<Entry>,
}

impl Launchable {
    pub fn managed(&self) -> bool {
        self.lease.is_some()
    }
}

/// Completes once `stop` is true; never, if its sender is gone first.
pub async fn stopped(mut stop: watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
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
