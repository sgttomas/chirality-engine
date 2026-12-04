//! Codex's one `app-server` moves to a newly active version (an update, a
//! rollback, another application's promotion) only once no Codex work runs,
//! confirmed with Codex before it stops (`docs/harnesses.md`, Updating Codex).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::*;
use crate::harness::install::{installed_version, stopped, unusable};
use crate::session::{Inner, Session};

/// What an explicit apply says while Codex works.
const BUSY: &str = "Codex is working. The update is applied once it finishes.";
/// How long a stopped Codex has to be reaped before the next starts.
const REAP: Duration = Duration::from_secs(5);
/// How often a pending restart looks again even when no change was heard.
const RECHECK: Duration = Duration::from_secs(5);
/// How long Codex has to confirm that nothing runs; longer, and the restart is abandoned.
const CONFIRM: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Loaded {
    data: Vec<String>,
    next_cursor: Option<String>,
}

/// Why a restart was not made.
enum Refused {
    /// Codex works, or could not confirm that it does not: tried again once the work changes.
    Busy,
    /// The active version is not one to move to: not tried again until it changes.
    Abandoned(EngineError),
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
        match self.restart_codex().await {
            Ok(()) => Ok(()),
            Err(Refused::Busy) => {
                if self.store.harness(Harness::Codex).pending_restart {
                    self.restart_when_idle();
                }
                Err(EngineError::Invalid { message: BUSY.into() })
            }
            Err(Refused::Abandoned(error)) => Err(error),
        }
    }

    /// Restarts Codex once its work has ended, while a restart is pending.
    pub(crate) fn restart_when_idle(self: &Arc<Self>) {
        if self.restart_due.swap(true, Ordering::SeqCst) {
            return;
        }
        let inner = self.clone();
        tokio::spawn(async move {
            let (mut changed, stop) = (inner.work.subscribe(), inner.installs.stop_signal());
            loop {
                if inner.is_shut_down() || !inner.store.harness(Harness::Codex).pending_restart {
                    break;
                }
                // Seen before the work is looked at, so a change from here on wakes the wait below.
                changed.borrow_and_update();
                if inner.work.quiet(&inner.store) && !matches!(inner.restart_codex().await, Err(Refused::Busy)) {
                    break;
                }
                tokio::select! {
                    () = stopped(stop.clone()) => break,
                    _ = tokio::time::timeout(RECHECK, changed.changed()) => {}
                }
            }
            inner.restart_due.store(false, Ordering::SeqCst);
            // A restart that became pending as this one ended is not missed.
            if !inner.is_shut_down() && inner.store.harness(Harness::Codex).pending_restart && inner.session().is_ok() {
                inner.restart_when_idle();
            }
        });
    }

    /// The restart's steps: re-read `active.json`, which must name a usable
    /// version to move to; hold admission unless work runs; confirm with
    /// Codex that none does; only then stop Codex and start it on the active version.
    async fn restart_codex(self: &Arc<Self>) -> std::result::Result<(), Refused> {
        let _one = self.restarting.lock().await;
        let active = self.installs.active_version(Harness::Codex).await;
        if active.as_deref() != installed_version(&self.store.harness(Harness::Codex).install) {
            self.installs.refresh(Harness::Codex).await;
        }
        let state = self.store.harness(Harness::Codex);
        if !state.pending_restart {
            return Ok(());
        }
        match (&active, &state.install) {
            (Some(active), InstallState::Ready { version, .. }) if active == version => {}
            (_, install) => {
                let message = unusable(Harness::Codex, install).unwrap_or_else(|| "Codex's active version cannot be read.".into());
                return Err(Refused::Abandoned(EngineError::Invalid { message }));
            }
        }
        // Not running: its next start runs the active version.
        let Ok(session) = self.session() else { return Ok(()) };
        let hold = self.work.hold(&self.store).ok_or(Refused::Busy)?;
        let activity = self.work.activity();
        let confirmed = self.confirm_idle(&session).await;
        if !confirmed || self.work.activity() != activity || !self.work.quiet(&self.store) {
            return Err(Refused::Busy);
        }
        if !self.retire(&session) {
            return Err(Refused::Abandoned(EngineError::CodexUnavailable { message: "Codex stopped".into() }));
        }
        session.client.close();
        session.stopper.stop();
        let _ = tokio::time::timeout(REAP, session.stopper.reaped()).await;
        self.store.resolve(|p| p.generation == session.generation);
        self.tool_calls.close_session(session.generation);
        self.work.reset();
        let incoming = match self.open().await {
            Ok(incoming) => incoming,
            Err(error) => {
                // No Codex runs now: the next connection starts one, on whatever is active then.
                self.forget_connection();
                return Err(Refused::Abandoned(error));
            }
        };
        tokio::spawn(self.clone().run(incoming));
        drop(hold);
        // Its threads are listed again, as after any restart.
        for project in self.store.projects() {
            let _ = self.list_threads(&project).await;
        }
        Ok(())
    }

    /// Every notification already received is handled, then each thread
    /// Codex has loaded is read and must say it is idle or not loaded; then
    /// the notifications that came meanwhile are handled too. Anything else
    /// (an error, no answer within [`CONFIRM`], shutdown) is not a confirmation.
    async fn confirm_idle(&self, session: &Session) -> bool {
        let confirm = async {
            if !session.client.drained().await || !self.work.quiet(&self.store) {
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
                let Ok(read) = session.call_value("thread/read", json!({ "threadId": thread, "includeTurns": false })).await else { return false };
                if !matches!(read.pointer("/thread/status/type").and_then(Value::as_str), Some("idle" | "notLoaded")) {
                    return false;
                }
            }
            session.client.drained().await
        };
        tokio::select! {
            biased;
            () = stopped(self.installs.stop_signal()) => false,
            confirmed = tokio::time::timeout(CONFIRM, confirm) => confirmed.unwrap_or(false),
        }
    }
}
