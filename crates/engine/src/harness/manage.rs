//! The person's install, update, cancel, roll back and update check for a
//! managed harness (`docs/harnesses.md`, Install and update). Install and
//! update return once accepted; progress and the result are the harness's
//! `operation` and `install`, published as `Event::Harness`.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::{oneshot, watch};

use super::channel::{self, Release};
use super::folder;
use super::http::Http;
use super::install::{Installs, installed_version, minimum, older, parse_version, stopped};
use super::promote::{self, Refused};
use super::stage::{self, Staging};
use crate::api::*;
use crate::embedded::probe::Anchor;

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::Invalid { message: message.into() }
}

/// An install or update in flight: how to cancel it, and that it has ended.
struct Op {
    cancel: watch::Sender<bool>,
    done: watch::Receiver<bool>,
}

#[derive(Default)]
pub(crate) struct Ops(Mutex<HashMap<Harness, Op>>);

/// How an install or update ended short of promotion.
enum Stopped {
    /// Cancelled, or the engine shut down: nothing to report.
    Halted,
    Failed(String),
}

/// Completes once the operation is cancelled or the engine shuts down.
async fn halted(cancel: watch::Receiver<bool>, stop: watch::Receiver<bool>) {
    tokio::select! {
        () = stopped(cancel) => {}
        () = stopped(stop) => {}
    }
}

/// Runs blocking work off the runtime.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> std::result::Result<T, Stopped> {
    tokio::task::spawn_blocking(work).await.map_err(|_| Stopped::Failed("The install could not be completed.".into()))
}

impl Installs {
    fn require_managed(&self, harness: Harness) -> Result<PathBuf> {
        match self.folder(harness) {
            Some(folder) if self.managed(harness) => Ok(folder),
            _ => Err(invalid(format!("{} is not managed by this application.", harness.name()))),
        }
    }

    /// Sets the harness's `operation`.
    fn operation(&self, harness: Harness, operation: Option<HarnessOperation>) {
        self.change(harness, |s| s.operation = operation);
    }

    /// Tells whoever follows promotions that the harness's active version changed.
    fn promoted(&self, harness: Harness) {
        if let Some(promoted) = &*self.promoted.lock().unwrap() {
            promoted(harness);
        }
    }

    /// Installs (`update` false) or updates the harness from its channel;
    /// returns once the channel is read and the download accepted.
    pub async fn install(self: &Arc<Self>, harness: Harness, update: bool) -> Result<()> {
        let name = harness.name();
        self.require_managed(harness)?;
        self.checked(harness).await;
        if self.is_shut() {
            return Err(invalid("The engine has shut down."));
        }
        let installed = installed_version(&self.store().harness(harness).install).map(str::to_string);
        match (update, &installed) {
            (true, None) => return Err(invalid(format!("{name} is not installed."))),
            (false, Some(_)) if matches!(self.store().harness(harness).install, InstallState::Ready { .. }) => return Err(invalid(format!("{name} is already installed."))),
            _ => {}
        }
        let (cancel, cancelled) = watch::channel(false);
        let (done_tx, done) = watch::channel(false);
        {
            let mut ops = self.ops.0.lock().unwrap();
            if ops.contains_key(&harness) {
                return Err(invalid(format!("{name} is already being installed.")));
            }
            ops.insert(harness, Op { cancel, done });
        }
        let (accepted, accept) = oneshot::channel();
        let installs = self.clone();
        tokio::spawn(async move {
            installs.run(harness, update.then_some(installed).flatten(), cancelled, accepted).await;
            installs.ops.0.lock().unwrap().remove(&harness);
            done_tx.send_replace(true);
        });
        accept.await.unwrap_or_else(|_| Err(invalid("The install could not be started.")))
    }

    async fn run(self: &Arc<Self>, harness: Harness, updating: Option<String>, cancelled: watch::Receiver<bool>, accepted: oneshot::Sender<Result<()>>) {
        let halt = || halted(cancelled.clone(), self.stop_signal());
        // The harness is free for the next install before its result is published.
        let end = || {
            self.ops.0.lock().unwrap().remove(&harness);
        };
        let read = async {
            let http = Http::new()?;
            let channels = self.channels.lock().unwrap().clone();
            let release = channel::latest(&http, &channels, harness).await?;
            Ok::<_, String>((http, release))
        };
        let (http, release) = tokio::select! {
            biased;
            () = halt() => {
                end();
                let _ = accepted.send(Err(invalid("The install was cancelled.")));
                return;
            }
            read = read => match read {
                Ok(read) => read,
                Err(message) => {
                    end();
                    self.operation(harness, Some(HarnessOperation::Failed { message: message.clone() }));
                    let _ = accepted.send(Err(invalid(message)));
                    return;
                }
            },
        };
        self.latest.lock().unwrap().insert(harness, release.version.clone());
        if let Some(installed) = &updating
            && !older(installed, &release.version)
        {
            end();
            let _ = accepted.send(Err(invalid(format!("{} {installed} is up to date.", harness.name()))));
            return;
        }
        let to_version = updating.is_some().then(|| release.version.clone());
        let progress = {
            let (installs, to_version) = (self.clone(), to_version.clone());
            move |bytes, total| {
                let operation = match &to_version {
                    Some(to_version) => HarnessOperation::Updating { to_version: to_version.clone(), bytes, total },
                    None => HarnessOperation::Installing { bytes, total },
                };
                installs.operation(harness, Some(operation));
            }
        };
        progress(0, release.size);
        let _ = accepted.send(Ok(()));
        let result = self.stage_and_promote(harness, &http, &release, &cancelled, Box::new(progress)).await;
        end();
        match result {
            Ok(()) => {
                // The new version is shown before the operation ends.
                self.refresh(harness).await;
                self.operation(harness, None);
                self.promoted(harness);
            }
            Err(Stopped::Halted) => self.operation(harness, None),
            Err(Stopped::Failed(message)) => self.operation(harness, Some(HarnessOperation::Failed { message })),
        }
    }

    /// Steps 2 to 5: staged, downloaded and checked, prepared, probed, promoted.
    async fn stage_and_promote(self: &Arc<Self>, harness: Harness, http: &Http, release: &Release, cancelled: &watch::Receiver<bool>, mut progress: Box<dyn FnMut(u64, Option<u64>) + Send>) -> std::result::Result<(), Stopped> {
        let folder = self.folder(harness).ok_or(Stopped::Halted)?;
        let halt = || halted(cancelled.clone(), self.stop_signal());
        let staging = {
            let folder = folder.clone();
            blocking(move || Staging::create(&folder)).await?.map_err(Stopped::Failed)?
        };
        let download = staging.download();
        let downloaded = tokio::select! {
            biased;
            () = halt() => Err(Stopped::Halted),
            done = http.download(&release.url, &download, &release.digest, release.size, &mut *progress) => done.map_err(Stopped::Failed),
        };
        if let Err(stopped) = downloaded {
            blocking(move || staging.discard()).await?;
            return Err(stopped);
        }
        let release_copy = release.clone();
        let (staging, prepared) = blocking(move || {
            let prepared = stage::prepare(harness, &staging, &release_copy);
            (staging, prepared)
        })
        .await?;
        let probed = match prepared {
            Ok(prepared) => self.probe_staged(harness, &staging.dir, release, &prepared, halt()).await.map(|()| prepared),
            Err(message) => Err(Stopped::Failed(message)),
        };
        let prepared = match probed {
            Ok(prepared) if !*cancelled.borrow() && !*self.stop_signal().borrow() => prepared,
            result => {
                blocking(move || staging.discard()).await?;
                return Err(result.err().unwrap_or(Stopped::Halted));
            }
        };
        let stop = self.stop_signal();
        let promoted = blocking(move || promote::promote(harness, &folder, staging, &prepared, &stop)).await?;
        promoted.map_err(|message| if *self.stop_signal().borrow() { Stopped::Halted } else { Stopped::Failed(message) })
    }

    /// Opens the staged executable with its derived digest, and probes its
    /// version through that anchor with the staged `.in-use` leased.
    async fn probe_staged(&self, harness: Harness, dir: &std::path::Path, release: &Release, prepared: &stage::Prepared, halt: impl Future<Output = ()>) -> std::result::Result<(), Stopped> {
        let name = harness.name();
        let (executable, digest, dir) = (dir.join(&prepared.entry.executable), prepared.digest, dir.to_path_buf());
        let opened = blocking(move || Anchor::open(&executable, Some(&digest)).map(|anchor| (anchor, folder::lease(&dir)))).await?;
        let (anchor, lease) = opened.map_err(|e| Stopped::Failed(format!("{name} cannot be used: {e}.")))?;
        let output = anchor.version_with(&[OsStr::new("--version")], lease.as_ref(), halt).await;
        let output = match output {
            Ok(output) => output,
            Err(crate::embedded::probe::AnchorError::VersionStopped) => return Err(Stopped::Halted),
            Err(e) => return Err(Stopped::Failed(format!("{name} did not report its version: {e}."))),
        };
        let version = parse_version(&output).ok_or_else(|| Stopped::Failed(format!("{name} did not report its version.")))?;
        if version != release.version {
            return Err(Stopped::Failed(format!("{name} reported version {version}, not {}.", release.version)));
        }
        if let Some(minimum) = minimum(harness).filter(|m| older(&version, m)) {
            return Err(Stopped::Failed(format!("{name} {version} is older than {minimum}.")));
        }
        Ok(())
    }

    /// Cancels the install or update in flight, and returns once its staging folder is gone.
    pub async fn cancel(&self, harness: Harness) -> Result<()> {
        self.require_managed(harness)?;
        let done = {
            let ops = self.ops.0.lock().unwrap();
            let Some(op) = ops.get(&harness) else { return Ok(()) };
            op.cancel.send_replace(true);
            op.done.clone()
        };
        let mut done = done;
        let _ = done.wait_for(|done| *done).await;
        Ok(())
    }

    /// Waits for every install or update in flight to end; the engine's stop ends them.
    pub async fn settle(&self) {
        let waiting: Vec<_> = self.ops.0.lock().unwrap().values().map(|op| op.done.clone()).collect();
        for mut done in waiting {
            let _ = done.wait_for(|done| *done).await;
        }
    }

    /// Rolls the harness back to its previous version, checked and probed first.
    pub async fn rollback(self: &Arc<Self>, harness: Harness) -> Result<()> {
        let name = harness.name();
        let folder = self.require_managed(harness)?;
        if self.ops.0.lock().unwrap().contains_key(&harness) {
            return Err(invalid(format!("{name} is being installed.")));
        }
        let stop = self.stop_signal();
        let checked = {
            let (folder, stop) = (folder.clone(), stop.clone());
            tokio::task::spawn_blocking(move || promote::check_previous(harness, &folder, &stop)).await.map_err(|_| invalid("The rollback could not be completed."))?
        };
        let rollback = match checked {
            Ok(rollback) => rollback,
            Err(refused) => return Err(self.refuse_rollback(harness, &folder, *refused).await),
        };
        let output = rollback.anchor.version_with(&[OsStr::new("--version")], Some(&rollback.lease), stopped(stop)).await;
        let version = output.ok().as_deref().and_then(parse_version);
        let wanted = rollback.previous.version.clone();
        if version.as_deref() != Some(wanted.as_str()) || minimum(harness).is_some_and(|m| older(&wanted, m)) {
            let refused = rollback.refused(format!("{name} {wanted} can no longer be used."));
            return Err(self.refuse_rollback(harness, &folder, refused).await);
        }
        let committed = {
            let folder = folder.clone();
            tokio::task::spawn_blocking(move || rollback.commit(&folder)).await
        };
        if !matches!(committed, Ok(Ok(()))) {
            let message = format!("{name} could not be rolled back.");
            self.operation(harness, Some(HarnessOperation::Failed { message: message.clone() }));
            return Err(invalid(message));
        }
        self.refresh(harness).await;
        self.operation(harness, None);
        self.promoted(harness);
        Ok(())
    }

    /// A rollback that cannot be made: an unusable `previous` is no longer kept, and the failure is shown.
    async fn refuse_rollback(self: &Arc<Self>, harness: Harness, folder: &std::path::Path, refused: Refused) -> EngineError {
        if let Some(held) = refused.forget {
            let (lock, file) = *held;
            let folder = folder.to_path_buf();
            let _ = tokio::task::spawn_blocking(move || promote::forget_previous(&folder, lock, file)).await;
        }
        self.refresh(harness).await;
        self.operation(harness, Some(HarnessOperation::Failed { message: refused.message.clone() }));
        invalid(refused.message)
    }

    /// Reads each managed harness's `active.json` again, then its channel:
    /// `update_available` is set when the channel offers a newer version. A
    /// channel that cannot be read changes nothing.
    pub async fn check_updates(self: &Arc<Self>) -> Result<()> {
        if !self.config.check_updates {
            return Err(invalid("Update checks are turned off."));
        }
        let http = Http::new().map_err(invalid)?;
        let channels = self.channels.lock().unwrap().clone();
        let checks = Harness::ALL.into_iter().filter(|h| self.managed(*h)).map(|harness| {
            let (http, channels) = (&http, &channels);
            async move {
                self.checked(harness).await;
                let before = installed_version(&self.store().harness(harness).install).map(str::to_string);
                let install = if self.ops.0.lock().unwrap().contains_key(&harness) { self.store().harness(harness).install } else { self.refresh(harness).await };
                let Some(installed) = installed_version(&install).map(str::to_string) else { return };
                if before.as_deref() != Some(installed.as_str()) {
                    self.promoted(harness);
                }
                let Ok(release) = channel::latest(http, channels, harness).await else { return };
                self.latest.lock().unwrap().insert(harness, release.version);
                let newer = self.newer(harness, &installed);
                self.change(harness, |s| {
                    if let InstallState::Ready { update_available, .. } | InstallState::Incompatible { update_available, .. } = &mut s.install {
                        *update_available = newer;
                    }
                    if matches!(s.operation, Some(HarnessOperation::Failed { .. })) {
                        s.operation = None;
                    }
                });
            }
        });
        futures_util::future::join_all(checks).await;
        Ok(())
    }

    /// Reads channels from `channels` (tests: a loopback server).
    #[cfg(all(test, unix))]
    pub fn use_channels(&self, channels: channel::Channels) {
        *self.channels.lock().unwrap() = channels;
    }
}
