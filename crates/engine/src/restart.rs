//! Codex's one `app-server` moves to a newly active version (an update, a
//! rollback, another application's promotion) only once no Codex work runs,
//! confirmed with Codex before it stops (`docs/harnesses.md`, Updating Codex).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::*;
use crate::harness::install::installed_version;
use crate::session::{Inner, Session};

/// What an explicit apply says while Codex works.
const BUSY: &str = "Codex is working. The update is applied once it finishes.";
/// How long a stopped Codex has to be reaped before the next starts.
const REAP: Duration = Duration::from_secs(5);
/// How often a pending restart looks again even when no change was heard.
const RECHECK: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Loaded {
    data: Vec<String>,
    next_cursor: Option<String>,
}

fn busy() -> EngineError {
    EngineError::Invalid { message: BUSY.into() }
}

impl Inner {
    /// Re-reads Codex's `active.json`: a version other than the one installed
    /// is checked and published, which marks a restart pending while it
    /// differs from the version running.
    pub(crate) async fn notice_codex(self: &Arc<Self>) {
        let Some(active) = self.installs.active_version(Harness::Codex).await else { return };
        let install = self.store.harness(Harness::Codex).install;
        if installed_version(&install) != Some(active.as_str()) {
            self.installs.refresh(Harness::Codex).await;
        }
        if self.store.harness(Harness::Codex).pending_restart {
            self.restart_when_idle();
        }
    }

    /// `apply_harness_update(Codex)`: restarts Codex on the active version
    /// now, or is `Invalid` while Codex works, stopping nothing (the restart
    /// then follows once the work ends).
    pub(crate) async fn apply_codex(self: &Arc<Self>) -> Result<()> {
        let applied = self.restart_codex().await;
        if applied.is_err() && self.store.harness(Harness::Codex).pending_restart {
            self.restart_when_idle();
        }
        applied
    }

    /// Restarts Codex once its work has ended, while a restart is pending.
    pub(crate) fn restart_when_idle(self: &Arc<Self>) {
        if self.restart_due.swap(true, Ordering::SeqCst) {
            return;
        }
        let inner = self.clone();
        tokio::spawn(async move {
            let mut changed = inner.work.subscribe();
            loop {
                if inner.is_shut_down() || !inner.store.harness(Harness::Codex).pending_restart {
                    break;
                }
                if inner.work.quiet(&inner.store) {
                    match inner.restart_codex().await {
                        Err(EngineError::Invalid { .. }) => {}
                        _ => break,
                    }
                }
                // Tried again on the next change of Codex's work, not on the attempt's own.
                changed.borrow_and_update();
                let _ = tokio::time::timeout(RECHECK, changed.changed()).await;
            }
            inner.restart_due.store(false, Ordering::SeqCst);
            // A restart that became pending as this one ended is not missed.
            if !inner.is_shut_down() && inner.store.harness(Harness::Codex).pending_restart && inner.session().is_ok() {
                inner.restart_when_idle();
            }
        });
    }

    /// The restart's steps: re-read `active.json`; hold admission unless work
    /// runs; confirm with Codex that none does; only then stop Codex and
    /// start it on the active version. `Invalid` while work runs.
    async fn restart_codex(self: &Arc<Self>) -> Result<()> {
        let _one = self.restarting.lock().await;
        if let Some(active) = self.installs.active_version(Harness::Codex).await
            && installed_version(&self.store.harness(Harness::Codex).install) != Some(active.as_str())
        {
            self.installs.refresh(Harness::Codex).await;
        }
        if !self.store.harness(Harness::Codex).pending_restart {
            return Ok(());
        }
        // Not running: its next start runs the active version.
        let Ok(session) = self.session() else { return Ok(()) };
        let hold = self.work.hold(&self.store).ok_or_else(busy)?;
        let activity = self.work.activity();
        let confirmed = self.confirm_idle(&session).await;
        if !confirmed || self.work.activity() != activity || !self.work.quiet(&self.store) {
            return Err(busy());
        }
        if !self.retire(&session) {
            return Err(EngineError::CodexUnavailable { message: "Codex stopped".into() });
        }
        session.client.close();
        session.stopper.stop();
        let _ = tokio::time::timeout(REAP, session.stopper.reaped()).await;
        self.store.resolve(|p| p.generation == session.generation);
        self.tool_calls.close_session(session.generation);
        self.work.reset();
        let incoming = self.open().await?;
        tokio::spawn(self.clone().run(incoming));
        drop(hold);
        // Its threads are listed again, as after any restart.
        for project in self.store.projects() {
            let _ = self.list_threads(&project).await;
        }
        Ok(())
    }

    /// Every notification already received is handled, then each thread
    /// Codex has loaded is read and must be idle or not loaded; then the
    /// notifications that came meanwhile are handled too.
    async fn confirm_idle(&self, session: &Session) -> bool {
        session.client.drained().await;
        if !self.work.quiet(&self.store) {
            return false;
        }
        let mut threads = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let Ok(page) = session.call::<Loaded>("thread/loaded/list", json!({ "cursor": cursor })).await else { return false };
            threads.extend(page.data);
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        for thread in threads {
            // A thread that cannot be read is no longer loaded.
            if let Ok(read) = session.call_value("thread/read", json!({ "threadId": thread, "includeTurns": false })).await
                && read.pointer("/thread/status/type").and_then(Value::as_str) == Some("active")
            {
                return false;
            }
        }
        session.client.drained().await;
        true
    }
}
