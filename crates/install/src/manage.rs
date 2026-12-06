//! The person's install, update, cancel, roll back and update check for a
//! managed harness (`docs/harnesses.md`, Install and update). Install and
//! update return once accepted; progress and the result are the harness's
//! `operation` and `install`, published as `Event::Harness`.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{oneshot, watch};

use super::channel::{self, Release};
use super::extract::Unpack;
use super::folder;
use super::http::Http;
use super::install::{Installs, installed_version, older, parse_version, stopped};
use super::promote::{self, Refused};
use super::stage::{self, Staging};
use super::versions::{below_minimum, too_old};
use crate::api::*;
use chirality_engine_anchor::{Anchor, AnchorError};

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::Invalid { message: message.into() }
}

/// An install, update or rollback in flight: which one, how to cancel it
/// (a rollback is not cancelled), and that it has ended.
struct Op {
    id: u64,
    rollback: bool,
    cancel: watch::Sender<bool>,
    done: watch::Receiver<bool>,
}

#[derive(Default)]
pub(crate) struct Ops {
    ops: Mutex<HashMap<Harness, Op>>,
    next: AtomicU64,
}

impl Ops {
    fn busy(&self, harness: Harness) -> bool {
        self.ops.lock().unwrap().contains_key(&harness)
    }

    /// What the harness is busy with, for a refusal: a rollback, or an install or update.
    fn refusal(&self, harness: Harness) -> String {
        let rollback = self.ops.lock().unwrap().get(&harness).is_some_and(|op| op.rollback);
        format!("{} is {}.", harness.name(), if rollback { "being rolled back" } else { "already being installed" })
    }
}

/// An install's or rollback's place in [`Ops`], given up once, and only by the
/// one that took it: a later one for the same harness keeps its own.
pub(crate) struct Registered {
    installs: Arc<Installs>,
    harness: Harness,
    id: Option<u64>,
}

impl Registered {
    /// Frees the harness for the next install.
    fn end(&mut self) {
        self.finish(|| {});
    }

    /// Publishes the install's end (`publish`) and frees the harness, both
    /// under the lock every registration takes: no next install is admitted
    /// before the end is published, and once it is, the harness is free.
    fn finish(&mut self, publish: impl FnOnce()) {
        if let Some(id) = self.id.take() {
            let mut ops = self.installs.ops.ops.lock().unwrap();
            publish();
            if ops.get(&self.harness).is_some_and(|op| op.id == id) {
                ops.remove(&self.harness);
            }
        }
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        self.end();
    }
}

/// How an install or update ended short of promotion.
enum Stopped {
    /// Cancelled, or the engine shut down: nothing to report.
    Halted,
    Failed(String),
}

impl From<Unpack> for Stopped {
    fn from(unpack: Unpack) -> Self {
        match unpack {
            Unpack::Halted => Stopped::Halted,
            Unpack::Failed(message) => Stopped::Failed(message),
        }
    }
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

    /// Takes the harness's place for an install or a `rollback`: its
    /// registration, its cancel signal, and the sender that says it has
    /// ended; `None` while one runs.
    pub(crate) fn register(self: &Arc<Self>, harness: Harness, rollback: bool) -> Option<(Registered, watch::Receiver<bool>, watch::Sender<bool>)> {
        let (cancel, cancelled) = watch::channel(false);
        let (done_tx, done) = watch::channel(false);
        let mut ops = self.ops.ops.lock().unwrap();
        if ops.contains_key(&harness) {
            return None;
        }
        let id = self.ops.next.fetch_add(1, Ordering::SeqCst);
        ops.insert(harness, Op { id, rollback, cancel, done });
        Some((Registered { installs: self.clone(), harness, id: Some(id) }, cancelled, done_tx))
    }

    /// True once the install is cancelled or the engine shuts down; for blocking work to look at.
    fn halt_check(&self, cancelled: &watch::Receiver<bool>) -> impl Fn() -> bool + Send + Clone + 'static {
        let (cancelled, stop) = (cancelled.clone(), self.stop_signal());
        move || *cancelled.borrow() || *stop.borrow()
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
        let Some((mut registered, cancelled, done_tx)) = self.register(harness, false) else {
            return Err(invalid(self.ops.refusal(harness)));
        };
        let (accepted, accept) = oneshot::channel();
        let installs = self.clone();
        tokio::spawn(async move {
            installs.run(harness, update.then_some(installed).flatten(), &mut registered, cancelled, accepted).await;
            drop(registered);
            done_tx.send_replace(true);
        });
        accept.await.unwrap_or_else(|_| Err(invalid("The install could not be started.")))
    }

    /// The install's work. The harness stays taken until its result is
    /// published, the new version's refresh included; [`Registered::finish`]
    /// publishes it and frees the harness together.
    async fn run(self: &Arc<Self>, harness: Harness, updating: Option<String>, registered: &mut Registered, cancelled: watch::Receiver<bool>, accepted: oneshot::Sender<Result<()>>) {
        let halt = || halted(cancelled.clone(), self.stop_signal());
        let read = async {
            let http = Http::new()?;
            let channels = self.channels.lock().unwrap().clone();
            let release = channel::latest(&http, &channels, harness).await?;
            Ok::<_, String>((http, release))
        };
        let (http, release) = tokio::select! {
            biased;
            () = halt() => {
                registered.end();
                let _ = accepted.send(Err(invalid("The install was cancelled.")));
                return;
            }
            read = read => match read {
                Ok(read) => read,
                Err(message) => {
                    registered.finish(|| self.operation(harness, Some(HarnessOperation::Failed { message: message.clone() })));
                    let _ = accepted.send(Err(invalid(message)));
                    return;
                }
            },
        };
        self.latest.lock().unwrap().insert(harness, release.version.clone());
        if let Some(installed) = &updating
            && !older(installed, &release.version)
        {
            registered.end();
            let _ = accepted.send(Err(invalid(format!("{} {installed} is up to date.", harness.name()))));
            return;
        }
        if let Some(minimum) = below_minimum(harness, &release.version) {
            let message = too_old(harness, &release.version, minimum);
            registered.finish(|| self.operation(harness, Some(HarnessOperation::Failed { message: message.clone() })));
            let _ = accepted.send(Err(invalid(message)));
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
        match result {
            Ok(()) => {
                // The new version is shown before the operation ends.
                self.refresh(harness).await;
                registered.finish(|| self.operation(harness, None));
                self.promoted(harness);
            }
            Err(Stopped::Halted) => registered.finish(|| self.operation(harness, None)),
            Err(Stopped::Failed(message)) => registered.finish(|| self.operation(harness, Some(HarnessOperation::Failed { message }))),
        }
    }

    /// Steps 2 to 5: staged, downloaded and checked, prepared, probed, promoted.
    async fn stage_and_promote(self: &Arc<Self>, harness: Harness, http: &Http, release: &Release, cancelled: &watch::Receiver<bool>, mut progress: Box<dyn FnMut(u64, Option<u64>) + Send>) -> std::result::Result<(), Stopped> {
        let folder = self.folder(harness).ok_or(Stopped::Halted)?;
        let halt = || halted(cancelled.clone(), self.stop_signal());
        let is_halted = self.halt_check(cancelled);
        let staging = {
            let (folder, is_halted) = (folder.clone(), is_halted.clone());
            blocking(move || Staging::create(&folder, &is_halted)).await??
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
        let (release_copy, preparing) = (release.clone(), is_halted.clone());
        let (staging, prepared) = blocking(move || {
            let prepared = stage::prepare(harness, &staging, &release_copy, &preparing);
            (staging, prepared)
        })
        .await?;
        let probed = match prepared {
            Ok(prepared) => self.probe_staged(harness, &staging.release(), release, &prepared, halt()).await.map(|()| prepared),
            Err(unpack) => Err(unpack.into()),
        };
        let prepared = match probed {
            Ok(prepared) if !is_halted() => prepared,
            result => {
                blocking(move || staging.discard()).await?;
                return Err(if is_halted() { Stopped::Halted } else { result.err().unwrap_or(Stopped::Halted) });
            }
        };
        // Cancel is honoured up to the moment the promotion holds `.lock` and begins to change the folder.
        let promoting = is_halted.clone();
        let promoted = blocking(move || promote::promote(harness, &folder, staging, &prepared, &promoting)).await?;
        promoted.map_err(|unpack| if is_halted() { Stopped::Halted } else { unpack.into() })
    }

    /// Opens the staged executable with its derived digest, and probes its
    /// version through that anchor with the staged `.in-use` leased: it must
    /// be the channel's, which is not below the minimum.
    async fn probe_staged(&self, harness: Harness, dir: &std::path::Path, release: &Release, prepared: &stage::Prepared, halt: impl Future<Output = ()>) -> std::result::Result<(), Stopped> {
        let name = harness.name();
        let (executable, digest, dir) = (dir.join(&prepared.entry.executable), prepared.digest, dir.to_path_buf());
        let opened = blocking(move || Anchor::open(&executable, Some(&digest)).map(|anchor| (anchor, folder::lease(&dir)))).await?;
        let (anchor, lease) = opened.map_err(|e| Stopped::Failed(format!("{name} cannot be used: {e}.")))?;
        let output = anchor.version_with(&[OsStr::new("--version")], lease.as_ref(), halt).await;
        let output = match output {
            Ok(output) => output,
            Err(AnchorError::VersionStopped) => return Err(Stopped::Halted),
            Err(e) => return Err(Stopped::Failed(format!("{name} did not report its version: {e}."))),
        };
        let version = parse_version(&output).ok_or_else(|| Stopped::Failed(format!("{name} did not report its version.")))?;
        if version != release.version {
            return Err(Stopped::Failed(format!("{name} reported version {version}, not {}.", release.version)));
        }
        Ok(())
    }

    /// Cancels the install or update in flight, and returns once its staging
    /// folder is gone. A rollback is not cancelled: nothing is then done.
    pub async fn cancel(&self, harness: Harness) -> Result<()> {
        self.require_managed(harness)?;
        let done = {
            let ops = self.ops.ops.lock().unwrap();
            let Some(op) = ops.get(&harness).filter(|op| !op.rollback) else { return Ok(()) };
            op.cancel.send_replace(true);
            op.done.clone()
        };
        let mut done = done;
        let _ = done.wait_for(|done| *done).await;
        Ok(())
    }

    /// Waits for every first check, then every install, update or rollback in
    /// flight, to end; the engine's stop ends them.
    pub async fn settle(&self) {
        self.probed().await;
        let waiting: Vec<_> = self.ops.ops.lock().unwrap().values().map(|op| op.done.clone()).collect();
        for mut done in waiting {
            let _ = done.wait_for(|done| *done).await;
        }
    }

    /// Rolls the harness back to its previous version, checked and probed
    /// first. It holds the harness as an install does, until its result is
    /// published, and runs as the engine's own task: a caller that stops
    /// waiting does not stop it halfway.
    pub async fn rollback(self: &Arc<Self>, harness: Harness) -> Result<()> {
        let folder = self.require_managed(harness)?;
        if self.is_shut() {
            return Err(invalid("The engine has shut down."));
        }
        let Some((mut registered, _, done_tx)) = self.register(harness, true) else {
            return Err(invalid(self.ops.refusal(harness)));
        };
        let installs = self.clone();
        let rolled = tokio::spawn(async move {
            let result = installs.roll_back(harness, &folder, &mut registered).await;
            drop(registered);
            done_tx.send_replace(true);
            result
        });
        rolled.await.unwrap_or_else(|_| Err(invalid("The rollback could not be completed.")))
    }

    /// The rollback's work, ended by [`Registered::finish`] with its result.
    async fn roll_back(self: &Arc<Self>, harness: Harness, folder: &std::path::Path, registered: &mut Registered) -> Result<()> {
        let name = harness.name();
        let stop = self.stop_signal();
        let checked = {
            let (folder, stop) = (folder.to_path_buf(), stop.clone());
            tokio::task::spawn_blocking(move || promote::check_previous(harness, &folder, &stop)).await.map_err(|_| invalid("The rollback could not be completed."))?
        };
        let rollback = match checked {
            Ok(rollback) => rollback,
            Err(refused) => return Err(self.refuse_rollback(harness, folder, *refused, registered).await),
        };
        let output = rollback.anchor.version_with(&[OsStr::new("--version")], Some(&rollback.lease), stopped(stop)).await;
        let version = match output {
            // Shut down while `previous` was probed: nothing is known against it, so it is kept as it is.
            Err(AnchorError::VersionStopped) => {
                drop(rollback);
                return Err(invalid("The engine has shut down."));
            }
            output => output.ok().as_deref().and_then(parse_version),
        };
        let wanted = rollback.previous.version.clone();
        if version.as_deref() != Some(wanted.as_str()) {
            let refused = rollback.refused(format!("{name} {wanted} can no longer be used."));
            return Err(self.refuse_rollback(harness, folder, refused, registered).await);
        }
        let committed = {
            let folder = folder.to_path_buf();
            tokio::task::spawn_blocking(move || rollback.commit(&folder)).await
        };
        if !matches!(committed, Ok(Ok(()))) {
            let message = format!("{name} could not be rolled back.");
            registered.finish(|| self.operation(harness, Some(HarnessOperation::Failed { message: message.clone() })));
            return Err(invalid(message));
        }
        self.refresh(harness).await;
        registered.finish(|| self.operation(harness, None));
        self.promoted(harness);
        Ok(())
    }

    /// A rollback that cannot be made: an unusable `previous` is no longer kept, and the failure is shown.
    async fn refuse_rollback(self: &Arc<Self>, harness: Harness, folder: &std::path::Path, refused: Refused, registered: &mut Registered) -> EngineError {
        if let Some(held) = refused.forget {
            let (lock, file) = *held;
            let folder = folder.to_path_buf();
            let _ = tokio::task::spawn_blocking(move || promote::forget_previous(&folder, lock, file)).await;
        }
        self.refresh(harness).await;
        registered.finish(|| self.operation(harness, Some(HarnessOperation::Failed { message: refused.message.clone() })));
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
                let before = (installed_version(&self.store().harness(harness).install).map(str::to_string), self.found_entry(harness));
                let install = if self.ops.busy(harness) { self.store().harness(harness).install } else { self.refresh(harness).await };
                let Some(installed) = installed_version(&install).map(str::to_string) else { return };
                // Another entry at the same version (another executable or digest) is a change too.
                if before.0.as_deref() != Some(installed.as_str()) || before.1 != self.found_entry(harness) {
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
    #[cfg(all(any(test, feature = "testkit"), unix))]
    pub fn use_channels(&self, channels: channel::Channels) {
        *self.channels.lock().unwrap() = channels;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An install that has freed the harness, then ends, leaves alone the
    /// registration of an install started right after it.
    #[tokio::test]
    async fn an_ended_install_never_removes_the_next_ones_registration() {
        let dir = crate::testkit::Scratch::new();
        let installs = Installs::alone(&HarnessesConfig { managed_dir: Some(dir.0.clone()), ..HarnessesConfig::default() });
        let (mut first, _, _) = installs.register(Harness::ClaudeCode, false).unwrap();
        assert!(installs.register(Harness::ClaudeCode, true).is_none(), "one at a time");
        first.end();
        let (second, _, _) = installs.register(Harness::ClaudeCode, false).expect("free once the first ended");
        first.end();
        drop(first);
        assert!(installs.ops.busy(Harness::ClaudeCode), "the retry is still registered");
        assert!(installs.register(Harness::ClaudeCode, false).is_none());
        drop(second);
        assert!(!installs.ops.busy(Harness::ClaudeCode));
    }
}
