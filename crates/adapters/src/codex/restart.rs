//! Codex's one `app-server` moves to a newly active version (an update, a
//! rollback, another application's promotion) only once no Codex work runs,
//! confirmed with Codex before it stops (`docs/harnesses.md`, Updating Codex).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::*;
use crate::installed::{ActiveRead, Entry, stopped, unusable};
use crate::session::{Inner, Session};

/// What an explicit apply says while Codex works.
const BUSY: &str = "Codex is working. The update is applied once it finishes.";
/// How long a stopped Codex has to be reaped before the next starts.
const REAP: Duration = Duration::from_secs(5);
/// How often a pending restart looks again even when no change was heard.
const RECHECK: Duration = Duration::from_secs(5);
/// How long Codex has to confirm that nothing runs; longer, and the restart is abandoned.
const CONFIRM: Duration = Duration::from_secs(10);
/// How many times a restart decides again when `active.json` changes under it, before it waits for the next change.
pub const PASSES: usize = 4;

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

/// What `active.json` says of a move prepared for an entry.
enum Move {
    /// It still names that entry, a ready version other than the running one.
    Make,
    /// It names another entry now: the move is decided again for that.
    Again,
    /// It names that entry, now the running version: nothing to move to.
    Done,
}

impl Inner {
    /// Re-reads Codex's `active.json` and checks the entry it names, unless
    /// that entry was the last checked: a version other than the one running
    /// marks a restart pending, which follows once Codex is idle. An entry
    /// found unusable (failed, too old, or reporting another version) is
    /// neither checked nor restarted to again until `active.json` changes.
    pub async fn notice_codex(self: &Arc<Self>) {
        for _ in 0..PASSES {
            match self.read_codex().await {
                // Superseded as it was checked: what `active.json` names now is read.
                (Some(_), None) => continue,
                (Some(_), Some(true)) if self.store.harness(Harness::Codex).pending_restart => self.restart_when_idle(),
                _ => {}
            }
            return;
        }
    }

    /// The entry `active.json` names now, and whether it is a version to run
    /// ([`Inner::verify_codex`]; `None` when its check was superseded). When
    /// it names none, or cannot be read, and the last check read something
    /// else of it, the installation is checked again, so its absence or
    /// damage is what the snapshot says (and no restart is pending). An
    /// override reads no `active.json`.
    async fn read_codex(&self) -> (Option<Entry>, Option<bool>) {
        match self.installs.active_entry(Harness::Codex).await {
            Some(ActiveRead::Entry(active)) => {
                let ready = self.verify_codex(&active).await;
                (Some(active), ready)
            }
            Some(read) => {
                if self.installs.found_read(Harness::Codex).is_some_and(|last| last != read) {
                    let _one = self.verifying.lock().await;
                    self.installs.refresh(Harness::Codex).await;
                }
                (None, Some(false))
            }
            None => (None, Some(false)),
        }
    }

    /// Whether `active` is a version to run: known from the check that last
    /// read exactly this entry (version, executable and digest), or checked
    /// and published now. A check of a changed entry is a changed active
    /// version, and revives a start that no longer holds. `None` when
    /// `active.json` named another entry before the check was published (it
    /// was not): the move is decided for that entry instead.
    async fn verify_codex(&self, active: &Entry) -> Option<bool> {
        let _one = self.verifying.lock().await;
        if let Some(ready) = self.installs.known(Harness::Codex, active) {
            return Some(ready);
        }
        self.installs.refresh(Harness::Codex).await;
        self.revive_connection();
        self.installs.known(Harness::Codex, active)
    }

    /// Before a connection is made: a restart or replacement under way, while
    /// no Codex runs or the one running has ended, is waited for until it has
    /// a live Codex or has failed. Then, while no Codex runs after a start
    /// that ended, the shared folder's `active.json` is read again (also on a
    /// host that installs nothing), so an entry another application made
    /// active meanwhile is the one started. An override's start stays as it
    /// ended (one that keeps dying stays stopped).
    pub(crate) async fn before_connect(self: &Arc<Self>) {
        self.join_recovery().await;
        if self.live_session().is_none()
            && self.connected.ended().is_some()
            && self.installs.shared(Harness::Codex)
            && let Some(ActiveRead::Entry(active)) = self.installs.active_entry(Harness::Codex).await
        {
            self.verify_codex(&active).await;
        }
    }

    /// Unless a live Codex runs: a running Codex whose connection has ended
    /// is waited for until its loop has handled that end (its replacement
    /// runs, or none will), and then a restart or replacement under way.
    pub(crate) async fn join_recovery(&self) {
        if let Ok(session) = self.session()
            && session.client.has_ended()
            && !session.retired.load(Ordering::SeqCst)
        {
            let mut done = session.done.subscribe();
            tokio::select! {
                _ = done.wait_for(|done| *done) => {}
                () = stopped(self.installs.stop_signal()) => {}
            }
        }
        if self.live_session().is_none() {
            drop(self.restarting.lock().await);
        }
    }

    /// Codex's active version changed: a start that failed, or one whose
    /// Codex has since stopped for good (its runtime `Failed`, nothing
    /// restarting it), no longer holds, and the next connection starts the
    /// version active then. A running Codex is left alone; a start under way
    /// is too, but if it fails, its failure is not kept for later callers.
    /// Whether Codex stopped for good is asked only of a start that had
    /// already ended, so a start that succeeds meanwhile is never dropped.
    pub fn revive_connection(&self) {
        if self.is_shut_down() {
            return;
        }
        self.connected.reset_if(Result::is_err);
        self.connected.reset_ended_if(|_| self.session().is_err() && matches!(self.store.harness(Harness::Codex).runtime, HarnessRuntime::Failed { .. }));
    }

    /// No Codex runs after a move to another version stopped it and its
    /// replacement did not start: the next [`Inner::connect`] starts it again.
    pub(crate) fn forget_connection(&self) {
        self.connected.reset();
    }

    /// `apply_harness_update(Codex)`: restarts Codex on the active version
    /// now, or is `Invalid` while Codex works, stopping nothing (the restart
    /// then follows once the work ends). The restart is the engine's own
    /// task: a caller that stops waiting does not stop it halfway (nor the
    /// restart that follows the work, when Codex says it works), and callers
    /// at once take turns on it, the later finding nothing left pending.
    pub(crate) async fn apply_codex(self: &Arc<Self>) -> Result<()> {
        let inner = self.clone();
        let restarted = tokio::spawn(async move {
            let restarted = inner.restart_codex().await;
            if matches!(restarted, Err(Refused::Busy)) && inner.store.harness(Harness::Codex).pending_restart {
                inner.restart_when_idle();
            }
            restarted
        })
        .await;
        match restarted {
            Ok(Ok(())) => Ok(()),
            Ok(Err(Refused::Busy)) => Err(EngineError::Invalid { message: BUSY.into() }),
            Ok(Err(Refused::Abandoned(error))) => Err(error),
            Err(_) => Err(EngineError::Unavailable { harness: Harness::Codex, message: "Codex could not be restarted".into() }),
        }
    }

    /// Restarts Codex once its work has ended, while a restart is pending.
    pub fn restart_when_idle(self: &Arc<Self>) {
        if self.restart_due.swap(true, Ordering::SeqCst) {
            return;
        }
        let inner = self.clone();
        tokio::spawn(async move {
            let (mut changed, stop) = (inner.work.subscribe(), inner.installs.stop_signal());
            let mut abandoned = false;
            loop {
                if inner.is_shut_down() || !inner.store.harness(Harness::Codex).pending_restart {
                    break;
                }
                // Seen before the work is looked at, so a change from here on wakes the wait below.
                changed.borrow_and_update();
                if inner.work.quiet(&inner.store) {
                    match inner.restart_codex().await {
                        Err(Refused::Busy) => {}
                        Err(Refused::Abandoned(_)) => {
                            abandoned = true;
                            break;
                        }
                        Ok(()) => break,
                    }
                }
                tokio::select! {
                    () = stopped(stop.clone()) => break,
                    _ = tokio::time::timeout(RECHECK, changed.changed()) => {}
                }
            }
            inner.restart_due.store(false, Ordering::SeqCst);
            // A restart that became pending as this one ended is not missed. One
            // abandoned waits for `active.json` to change (a promotion, a
            // rollback, an update check, a turn's re-read) before it is tried again.
            if !abandoned && !inner.is_shut_down() && inner.store.harness(Harness::Codex).pending_restart && inner.session().is_ok() {
                inner.restart_when_idle();
            }
        });
    }

    /// The restart's steps: re-read `active.json`, whose entry must be
    /// verified as a usable version to move to (one found unusable is
    /// remembered with its entry); prepare the exact release to launch
    /// (resolved, verified, probed and leased) while nothing is held, so Send
    /// and Stop wait on none of it; hold admission unless work runs; then
    /// [`Inner::confirm_and_retire`]. When `active.json` names another entry
    /// (also when a preparation failed after it changed), nothing is stopped
    /// and the move is decided again for that one (none, when it is the
    /// running version).
    async fn restart_codex(self: &Arc<Self>) -> std::result::Result<(), Refused> {
        let _one = self.restarting.lock().await;
        // Once a move was found due, an entry that cannot be moved to is refused, not passed over.
        let mut due = false;
        for _ in 0..PASSES {
            // Its check was superseded by a newer entry (a promotion, a rollback): decided again for that one.
            let (active, Some(ready)) = self.read_codex().await else { continue };
            // A `.lock` that cannot be taken: nothing of the folder can be read, nor moved to.
            if self.installs.found_read(Harness::Codex) == Some(ActiveRead::LockFailed) {
                let message = unusable(Harness::Codex, &self.store.harness(Harness::Codex).install);
                return Err(Refused::Abandoned(EngineError::Invalid { message: message.unwrap_or_else(|| "Codex's installation cannot be read.".into()) }));
            }
            if !self.still_due(active.as_ref(), ready, due)? {
                return Ok(());
            }
            due = true;
            // Not running: its next start runs the active version.
            let Ok(session) = self.session() else { return Ok(()) };
            if !self.work.quiet(&self.store) {
                return Err(Refused::Busy);
            }
            let prepared = match self.connector.prepare().await {
                Ok(prepared) => prepared,
                // Its entry was superseded meanwhile (a rollback, a promotion): its failure says nothing of the move now.
                Err(_) if self.installs.active_now(Harness::Codex).as_ref().and_then(ActiveRead::entry) != active.as_ref() => continue,
                Err(message) => return Err(Refused::Abandoned(EngineError::Invalid { message })),
            };
            // The entry prepared; for a connector that prepares nothing, the one verified.
            let target = match &prepared {
                Some(prepared) => prepared.entry.clone(),
                None => active,
            };
            match self.still_target_off(target.as_ref()).await? {
                Move::Make => {}
                Move::Again => continue,
                Move::Done => return Ok(()),
            }
            let hold = self.work.hold(&self.store).ok_or(Refused::Busy)?;
            match self.confirm_and_retire(&session, target.as_ref()).await? {
                Move::Make => {}
                Move::Again => {
                    drop((hold, prepared));
                    continue;
                }
                Move::Done => return Ok(()),
            }
            // Until its replacement runs, no start is held for a Codex that is gone,
            // however this ends (a failed start, or this task's end).
            let mut forget = Forget(Some(self));
            session.client.close();
            session.stopper.stop();
            let _ = tokio::time::timeout(REAP, session.stopper.reaped()).await;
            self.store.resolve(|p| p.generation == session.generation);
            self.tool_calls.close_session(session.generation);
            self.plane.close(session.generation);
            self.work.reset();
            // No Codex runs if this fails: the next connection starts one, on whatever is active then.
            let (next, incoming) = self.open(prepared).await.map_err(Refused::Abandoned)?;
            forget.0 = None;
            tokio::spawn(self.clone().run(next, incoming));
            drop(hold);
            // Its threads are listed again, as after any restart.
            for project in self.store.projects() {
                let _ = self.list_threads(&project).await;
            }
            return Ok(());
        }
        // `active.json` kept changing: the next change, or the next look, decides again.
        Err(Refused::Busy)
    }

    /// Whether the move to `target` (the entry prepared) is still to be made,
    /// from `active.json` as it is this moment, read without waiting on
    /// another application's `.lock`, and what was verified of `target`.
    fn still_target(&self, target: Option<&Entry>) -> std::result::Result<Move, Refused> {
        let Some(target) = target else {
            return self.still_due(None, false, true).map(|_| Move::Done);
        };
        if self.installs.active_now(Harness::Codex).as_ref().and_then(ActiveRead::entry) != Some(target) {
            return Ok(Move::Again);
        }
        let ready = self.installs.known(Harness::Codex, target) == Some(true);
        Ok(if self.still_due(Some(target), ready, true)? { Move::Make } else { Move::Done })
    }

    /// [`Inner::still_target`] on a blocking thread, so a slow file or a held
    /// lock of the installs never holds an awaiting caller past its deadline.
    async fn still_target_off(self: &Arc<Self>, target: Option<&Entry>) -> std::result::Result<Move, Refused> {
        let (inner, target) = (self.clone(), target.cloned());
        tokio::task::spawn_blocking(move || inner.still_target(target.as_ref())).await.unwrap_or(Err(Refused::Busy))
    }

    /// The snapshot still has the move to `target` pending: its version is
    /// the one installed and ready, and not the one running. Takes the
    /// store's lock only.
    fn still_pending(&self, target: Option<&Entry>) -> bool {
        let state = self.store.harness(Harness::Codex);
        state.pending_restart && matches!((&state.install, target), (InstallState::Ready { version, .. }, Some(target)) if *version == target.version)
    }

    /// Whether the move to `active` (`ready`: verified as a version to run) is
    /// to be made: `Ok(false)` when none is pending. Refused when `active` is
    /// not a ready version to move to; before a move was found `due`, only while one is pending.
    fn still_due(&self, active: Option<&Entry>, ready: bool, due: bool) -> std::result::Result<bool, Refused> {
        let state = self.store.harness(Harness::Codex);
        if !due && !state.pending_restart {
            return Ok(false);
        }
        match (active, &state.install) {
            (Some(active), InstallState::Ready { version, .. }) if ready && &active.version == version => Ok(state.pending_restart),
            (_, install) => {
                let message = unusable(Harness::Codex, install).unwrap_or_else(|| "Codex's active version cannot be used.".into());
                Err(Refused::Abandoned(EngineError::Invalid { message }))
            }
        }
    }

    /// Within one [`CONFIRM`] deadline, raced with shutdown, so admission is
    /// never held longer: Codex confirms that nothing runs
    /// ([`Inner::confirm_idle`]); every notification received meanwhile is
    /// handled; then `active.json` must still name `target` (read after that
    /// drain, so a rollback or promotion that completed during it is seen).
    /// Then one decision, waiting on nothing (no lock of the installs, no
    /// file, not the running session's lock): before the deadline, with no
    /// work running or started since the confirmation began, the move still
    /// pending in the snapshot, and every frame Codex sent handled, `session`
    /// takes no more frames ([`RpcClient::try_freeze`]) and is retired. Only
    /// then is it taken from being the running Codex. `Make` once it is;
    /// `Busy` for anything that is not a confirmation.
    ///
    /// [`RpcClient::try_freeze`]: crate::rpc::RpcClient::try_freeze
    async fn confirm_and_retire(self: &Arc<Self>, session: &Arc<Session>, target: Option<&Entry>) -> std::result::Result<Move, Refused> {
        let activity = self.work.activity();
        let deadline = tokio::time::Instant::now() + self.confirm_for();
        let confirm = async {
            if !self.confirm_idle(session).await || !session.client.drained().await {
                return Err(Refused::Busy);
            }
            self.still_target_off(target).await
        };
        let confirmed = tokio::select! {
            biased;
            () = stopped(self.installs.stop_signal()) => Err(Refused::Busy),
            decided = tokio::time::timeout_at(deadline, confirm) => decided.unwrap_or(Err(Refused::Busy)),
        };
        match confirmed? {
            Move::Make => {}
            other => return Ok(other),
        }
        let retiring = self.work.while_quiet(&self.store, activity, || {
            let decided = tokio::time::Instant::now() < deadline && self.still_pending(target) && session.client.try_freeze();
            if decided {
                session.retired.store(true, Ordering::SeqCst);
            }
            decided
        });
        if retiring != Some(true) {
            return Err(Refused::Busy);
        }
        if self.retire(session) { Ok(Move::Make) } else { Err(Refused::Abandoned(EngineError::Unavailable { harness: Harness::Codex, message: "Codex stopped".into() })) }
    }

    /// How long Codex has to confirm that nothing runs.
    fn confirm_for(&self) -> Duration {
        #[cfg(any(test, feature = "testkit"))]
        if let Some(confirm) = *self.confirm.lock().unwrap() {
            return confirm;
        }
        CONFIRM
    }

    /// Takes `old`, already retired, from being the running Codex; `false`
    /// when it no longer is (the engine shut down and took it).
    pub fn retire(&self, old: &Arc<Session>) -> bool {
        let mut current = self.current.lock().unwrap();
        if self.is_shut_down() || !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, old)) {
            return false;
        }
        current.take();
        true
    }

    /// Ends the Codex process as if it had died.
    #[cfg(any(test, feature = "testkit"))]
    pub fn kill_codex(&self) {
        if let Some(session) = self.current.lock().unwrap().as_ref() {
            session.stopper.kill();
        }
    }

    /// Every notification already received is handled, then each thread
    /// Codex has loaded is read and must say it is idle or not loaded.
    /// Anything else (an error) is not a confirmation.
    async fn confirm_idle(&self, session: &Session) -> bool {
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
        true
    }

    /// What a dead process leaves: its requests can no longer be answered and
    /// its running turns have ended.
    pub(crate) fn after_death(&self, generation: u64) {
        self.store.resolve(|p| p.generation == generation);
        self.tool_calls.close();
        self.hooks.codex_stopped();
        let message = "Codex stopped during this turn".to_string();
        for id in self.store.thread_ids() {
            let ended = self.store.update_thread(&id, |entry| {
                let turn = entry.active_turn.take()?;
                entry.last_ended = Some(turn.clone());
                entry.failed = Some(message.clone());
                Some(turn)
            });
            if let Some(Some(turn)) = ended {
                self.store.emit(crate::sink::StreamEvent::TurnEnded { thread: id, turn, state: TurnState::Failed { message: message.clone() } });
            }
        }
    }
}

/// Marks a session's end handled when dropped.
pub(crate) struct Handled(pub Arc<Session>);

impl Drop for Handled {
    fn drop(&mut self) {
        self.0.done.send_replace(true);
    }
}

/// Forgets Codex's start when dropped, unless taken.
struct Forget<'a>(Option<&'a Inner>);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        if let Some(inner) = self.0 {
            inner.forget_connection();
        }
    }
}
