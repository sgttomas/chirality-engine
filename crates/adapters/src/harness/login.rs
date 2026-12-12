//! Explicit supplier sign-in. No project, tools or conversation is opened.
//! Only the supplier handles the browser, callback and account storage.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::{Arc, Mutex, atomic::Ordering};
use std::time::Duration;

use chirality_engine_anchor::{Pipe, SpawnSpec};
use tokio::sync::watch;

use super::{Harnesses, Open, Slot, antigravity, invalid};
use crate::api::*;
use crate::installed::{Launchable, stopped};

const LOGIN_LIMIT: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(super) struct Logins {
    active: Mutex<HashMap<Harness, watch::Sender<bool>>>,
}

impl Logins {
    pub(super) async fn shutdown(&self) {
        let attempts: Vec<_> = self.active.lock().unwrap().values().cloned().collect();
        for cancel in &attempts {
            cancel.send_replace(true);
        }
        for cancel in attempts {
            cancel.closed().await;
        }
    }
}

impl Slot {
    // Refresh an idle supplier process on its next use, never during a turn or
    // while Claude Code is handling a request or running a background task.
    pub(super) fn renew_session(&self, open: &Open) -> bool {
        self.renew.load(Ordering::Acquire) && open.session.can_reopen()
    }
}

impl Harnesses {
    pub(super) async fn sign_in(self: &Arc<Self>, harness: Harness) -> Result<()> {
        let (cancel, mut cancelled) = watch::channel(false);
        {
            let mut active = self.logins.active.lock().unwrap();
            if self.registry.lock().unwrap().closed || self.installs.is_shut() {
                return Err(invalid("The engine has shut down."));
            }
            if active.contains_key(&harness) {
                return Err(invalid(format!("{} sign-in is already in progress.", harness.name())));
            }
            active.insert(harness, cancel);
        }
        // A dropped IPC caller must not strand the login or lose its cancellation handle.
        let owner = self.clone();
        tokio::spawn(async move {
            owner.store.set_account(harness, Account::BrowserSignIn);
            let result = owner.login(harness, cancelled.clone()).await;
            let cancelled_now = *cancelled.borrow_and_update();
            let account = if !cancelled_now && result.is_ok() {
                for (key, slot) in &owner.registry.lock().unwrap().slots {
                    if key.harness == harness {
                        slot.renew.store(true, Ordering::Release);
                    }
                }
                Account::SignedIn { email: None, plan: None }
            } else {
                Account::Unknown
            };
            owner.store.set_account(harness, account);
            owner.logins.active.lock().unwrap().remove(&harness);
            drop(cancelled);
            if cancelled_now { Ok(()) } else { result }
        }).await.map_err(|_| invalid("The sign-in task stopped."))?
    }

    pub(super) async fn cancel_sign_in(&self, harness: Harness) {
        let current = self.logins.active.lock().unwrap().get(&harness).cloned();
        if let Some(cancel) = current {
            cancel.send_replace(true);
            cancel.closed().await;
        }
    }

    async fn login(&self, harness: Harness, cancel: watch::Receiver<bool>) -> Result<()> {
        let mut launch = tokio::select! {
            biased;
            () = stopped(cancel.clone()) => return Ok(()),
            launch = self.launch(harness) => launch?,
        };
        // A filename-only override has an empty parent. Use the executable's
        // directory for login even then. The anchor still selects what runs.
        launch.path = std::path::absolute(&launch.path).map_err(|_| invalid("Cannot locate the sign-in directory."))?;
        let name = harness.name();
        let failed = || invalid(format!("{name} sign-in failed. Try again."));
        let timed_out = || invalid(format!("{name} sign-in timed out. Try again."));
        if harness == Harness::Antigravity {
            let conn = antigravity::login_connection(launch)?;
            let result = tokio::select! {
                biased;
                () = stopped(cancel) => Ok(()),
                result = tokio::time::timeout(LOGIN_LIMIT, antigravity::authenticate(&conn)) =>
                    result.map_err(|_| timed_out()).and_then(|ok| if ok { Ok(()) } else { Err(failed()) }),
            };
            conn.close().await;
            result
        } else {
            let child = claude_login(&launch)?;
            let stop = child.stop_handle();
            let result = tokio::select! {
                biased;
                () = stopped(cancel) => Ok(()),
                () = tokio::time::sleep(LOGIN_LIMIT) => Err(timed_out()),
                exit = stop.exited() => return if exit.success() { Ok(()) } else { Err(failed()) },
            };
            stop.stop();
            stop.exited().await;
            result
        }
    }
}

/// The CLI opens the browser. Keep stdin open without writing to it. Never
/// pipe the supplier's login output into the application.
fn claude_login(launch: &Launchable) -> Result<chirality_engine_anchor::SupervisedChild> {
    let env = [(OsStr::new("DISABLE_AUTOUPDATER"), Some(OsStr::new("1")))];
    let spec = SpawnSpec {
        args: &[OsStr::new("auth"), OsStr::new("login")],
        env: if launch.managed() { &env } else { &[] },
        stdin: Pipe::Piped,
        current_dir: launch.path.parent(),
        lease: launch.lease.as_ref(),
        ..SpawnSpec::default()
    };
    launch.anchor.spawn(&spec).map_err(|_| invalid("Could not start Claude Code sign-in."))
}
