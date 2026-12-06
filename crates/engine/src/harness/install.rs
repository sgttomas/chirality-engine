//! Where each harness's executable is: a host's `path_override`, or the
//! managed version `<managed_dir>/<harness>/active.json` names
//! (`docs/harnesses.md`, Managed harnesses). Every launch resolves it again,
//! validates it, takes its lease and runs it through that same [`Anchor`].

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::api::*;
use chirality_engine_anchor::{Anchor, AnchorError, parse_sha256};
use crate::sink::Gate;
use crate::store::HarnessBoard;
#[cfg(test)]
use crate::store::Store;

pub(crate) use super::folder::package_tools;
pub(crate) use super::folder::ActiveRead;
use super::folder::{self, ActiveFile, Unlocked, component, relative};

/// Codex's minimum: the pin, at which its protocol types are generated.
pub(crate) const CODEX_MINIMUM: &str = "0.174.0";

/// An executable ready to launch: anchored, with its lease while managed.
pub(crate) struct Launchable {
    pub anchor: Anchor,
    /// The path it was opened at (the version folder's, for a managed one).
    pub path: PathBuf,
    /// The shared lock on `<version>/.in-use`, held until the child is reaped.
    pub lease: Option<File>,
    /// The `active.json` entry it was resolved from (`None` for an override).
    pub entry: Option<folder::Entry>,
}

impl Launchable {
    pub fn managed(&self) -> bool {
        self.lease.is_some()
    }
}

/// What resolution found: the launchable file, and the versions `active.json` names.
pub(crate) struct Resolved {
    pub launch: Launchable,
    pub rollback: Option<String>,
}

/// Why a harness cannot be used now, or `None` when it is ready.
pub(crate) fn unusable(harness: Harness, install: &InstallState) -> Option<String> {
    let name = harness.name();
    match install {
        InstallState::Ready { .. } => None,
        InstallState::Checking => Some(format!("{name} is being checked")),
        InstallState::NotInstalled => Some(format!("{name} is not installed")),
        InstallState::Incompatible { version, minimum, .. } => Some(format!("{name} {version} is older than {minimum}")),
        InstallState::Failed { message } => Some(message.clone()),
    }
}

/// The installed version of a usable or too-old installation.
pub(crate) fn installed_version(install: &InstallState) -> Option<&str> {
    match install {
        InstallState::Ready { version, .. } | InstallState::Incompatible { version, .. } => Some(version),
        _ => None,
    }
}

/// Told the harness whose active version changed.
pub(crate) type Promoted = Box<dyn Fn(Harness) + Send + Sync>;

pub(crate) struct Installs {
    pub(super) config: HarnessesConfig,
    dir: Option<PathBuf>,
    store: HarnessBoard,
    /// Each harness's executable as last probed: its digest and the version it reported.
    probed: Mutex<HashMap<Harness, ([u8; 32], String)>>,
    /// What each published check read of `active.json`, and whether the entry it read was ready.
    found: Mutex<HashMap<Harness, (ActiveRead, bool)>>,
    /// Each harness's first check has finished.
    checked: [watch::Sender<bool>; 3],
    /// True once the engine shuts down: a check stops (its probe killed and
    /// reaped), and nothing found is published. Published under the lock.
    stop: watch::Sender<bool>,
    shut: Mutex<bool>,
    /// The newest version each channel offered at its last read.
    pub(super) latest: Mutex<HashMap<Harness, String>>,
    /// Installs and updates in flight.
    pub(super) ops: super::manage::Ops,
    pub(super) channels: Mutex<super::channel::Channels>,
    /// Told when a harness's active version changed (a promotion or a rollback).
    pub(crate) promoted: Mutex<Option<Promoted>>,
}

impl Installs {
    /// Each harness's state is published through the core's `gate`.
    pub fn new(config: &HarnessesConfig, gate: Arc<Gate>) -> Installs {
        #[cfg(test)]
        assert!(config.managed_dir.is_some(), "a test names a scratch managed folder, never the person's own");
        let dir = config.managed_dir.clone().or_else(default_dir);
        Installs {
            config: config.clone(),
            dir,
            store: HarnessBoard::new(gate),
            probed: Mutex::default(),
            found: Mutex::default(),
            checked: Harness::ALL.map(|_| watch::channel(false).0),
            stop: watch::channel(false).0,
            shut: Mutex::new(false),
            latest: Mutex::default(),
            ops: Default::default(),
            channels: Mutex::default(),
            promoted: Mutex::new(None),
        }
    }

    /// Installs publishing to `store`, every first check done.
    #[cfg(test)]
    pub fn checked_into(config: &HarnessesConfig, gate: Arc<Gate>) -> Arc<Installs> {
        let installs = Installs::new(config, gate);
        for harness in Harness::ALL {
            installs.mark_checked(harness);
        }
        Arc::new(installs)
    }

    /// [`Installs::checked_into`] a store of their own.
    #[cfg(test)]
    pub fn alone(config: &HarnessesConfig) -> Arc<Installs> {
        Installs::checked_into(config, Gate::new(Arc::new(Store::new())))
    }

    /// The harnesses' part of the store these installs publish to.
    pub fn store(&self) -> &HarnessBoard {
        &self.store
    }

    /// The engine installs, updates and rolls back this harness.
    pub fn managed(&self, harness: Harness) -> bool {
        self.config.allow_managed_installs && self.shared(harness)
    }

    /// The harness runs the version the shared folder's `active.json` names
    /// (no `path_override`), whether or not this host installs.
    pub fn shared(&self, harness: Harness) -> bool {
        self.dir.is_some() && self.config.get(harness).path_override.is_none() && target(harness).is_some()
    }

    /// `<managed_dir>/<harness>`.
    pub fn folder(&self, harness: Harness) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(folder_name(harness)))
    }

    /// The signal that turns true when the engine shuts down.
    pub fn stop_signal(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    pub fn is_shut(&self) -> bool {
        *self.shut.lock().unwrap()
    }

    /// Stops every check and every install in flight; nothing is published after this returns.
    pub fn shut(&self) {
        let mut shut = self.shut.lock().unwrap();
        *shut = true;
        self.stop.send_replace(true);
    }

    /// The harness's first check has finished.
    pub fn mark_checked(&self, harness: Harness) {
        self.checked[harness as usize].send_replace(true);
    }

    /// Waits for the harness's first check.
    pub async fn checked(&self, harness: Harness) {
        let _ = self.checked[harness as usize].subscribe().wait_for(|done| *done).await;
    }

    /// Sets the harness's install state, saying so if it changed; nothing once shut.
    pub fn publish(&self, harness: Harness, install: InstallState) {
        self.change(harness, |s| s.install = install);
    }

    /// [`Installs::publish`]es a check's state, remembering with it what that
    /// check read of `active.json` (nothing for an override), and whether it
    /// found the entry it read ready at the version it names.
    pub fn publish_found(&self, harness: Harness, install: InstallState, found: Option<ActiveRead>) {
        let mut known = self.found.lock().unwrap();
        Self::remember(&mut known, harness, &install, found);
        self.publish(harness, install);
    }

    fn remember(known: &mut HashMap<Harness, (ActiveRead, bool)>, harness: Harness, install: &InstallState, found: Option<ActiveRead>) {
        match found {
            Some(read) => {
                let ready = matches!((install, read.entry()), (InstallState::Ready { version, .. }, Some(entry)) if *version == entry.version);
                known.insert(harness, (read, ready));
            }
            None => {
                known.remove(&harness);
            }
        }
    }

    /// Whether `entry` is ready at the version it names, when it is the entry
    /// the last published check read; `None` when it is not (or none was).
    pub fn known(&self, harness: Harness, entry: &folder::Entry) -> Option<bool> {
        self.found.lock().unwrap().get(&harness).filter(|(known, _)| known.entry() == Some(entry)).map(|(_, ready)| *ready)
    }

    /// The `active.json` entry the last published check read, if any.
    pub fn found_entry(&self, harness: Harness) -> Option<folder::Entry> {
        self.found.lock().unwrap().get(&harness).and_then(|(read, _)| read.entry().cloned())
    }

    /// What the last published check read of `active.json`, if it read it.
    pub fn found_read(&self, harness: Harness) -> Option<ActiveRead> {
        self.found.lock().unwrap().get(&harness).map(|(read, _)| read.clone())
    }

    /// Changes the harness's state unless the engine has shut down.
    pub(super) fn change(&self, harness: Harness, change: impl FnOnce(&mut HarnessState) + Send + 'static) {
        let shut = self.shut.lock().unwrap();
        if !*shut {
            self.store.change_harness(harness, change);
        }
    }

    /// What can be known without hashing or running anything: an
    /// unsupported platform, no `active.json`, a missing `path_override`.
    /// `None` when the executable has to be checked.
    pub fn quick(&self, harness: Harness) -> Option<InstallState> {
        let name = harness.name();
        if let Some(path) = &self.config.get(harness).path_override {
            let error = match std::fs::metadata(path) {
                Ok(meta) if meta.is_file() => return None,
                Ok(_) => AnchorError::NotRegularFile,
                Err(_) => AnchorError::Unreadable,
            };
            return Some(InstallState::Failed { message: format!("{name} at {} cannot be used: {error}.", path.display()) });
        }
        if target(harness).is_none() {
            return Some(InstallState::Failed { message: format!("{name} is not supported on this platform.") });
        }
        let Some(folder) = self.folder(harness) else { return Some(InstallState::NotInstalled) };
        // Only an `active.json` known to be absent is quick; anything else, unreadable or not a file, is checked.
        match std::fs::metadata(folder.join("active.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(InstallState::NotInstalled),
            _ => None,
        }
    }

    /// [`Installs::resolve_found`], for tests.
    #[cfg(all(test, unix))]
    pub fn resolve(&self, harness: Harness, stop: &watch::Receiver<bool>) -> std::result::Result<Resolved, InstallState> {
        self.resolve_found(harness, stop, &mut None)
    }

    /// Resolves the executable: the override, or the active version under
    /// `.lock` with its lease taken; opened with its digest. Sets `found` to
    /// what it read of `active.json` (an entry, whether that entry then
    /// resolves or not; none; or one that cannot be read). Hashes, so blocks;
    /// a wait for `.lock` ends when `stop` turns true.
    fn resolve_found(&self, harness: Harness, stop: &watch::Receiver<bool>, found: &mut Option<ActiveRead>) -> std::result::Result<Resolved, InstallState> {
        let name = harness.name();
        let failed = |message: String| InstallState::Failed { message };
        if let Some(path) = &self.config.get(harness).path_override {
            let anchor = Anchor::open(path, None).map_err(|e| failed(format!("{name} at {} cannot be used: {e}.", path.display())))?;
            return Ok(Resolved { launch: Launchable { anchor, path: path.clone(), lease: None, entry: None }, rollback: None });
        }
        if target(harness).is_none() {
            return Err(failed(format!("{name} is not supported on this platform.")));
        }
        let folder = self.folder(harness).ok_or(InstallState::NotInstalled)?;
        let damaged = |what: &str| failed(format!("The installed {name} {what}."));
        let (file, version_dir, lease) = {
            let _lock = folder::lock(&folder, false, stop).map_err(|e| match e {
                Unlocked::Missing => {
                    *found = Some(ActiveRead::Absent);
                    InstallState::NotInstalled
                }
                Unlocked::Stopped => failed(format!("{name} could not be checked.")),
                Unlocked::Unusable => {
                    *found = Some(ActiveRead::LockFailed);
                    damaged("cannot be read")
                }
            })?;
            let file: ActiveFile = match folder::read_active(&folder) {
                Ok(None) => {
                    *found = Some(ActiveRead::Absent);
                    return Err(InstallState::NotInstalled);
                }
                Err(()) => {
                    *found = Some(ActiveRead::Unreadable);
                    return Err(damaged("cannot be read"));
                }
                Ok(Some(file)) => file,
            };
            *found = Some(ActiveRead::Entry(file.active.clone()));
            let version_dir = folder.join(component(&file.active.version).ok_or_else(|| damaged("cannot be read"))?);
            let lease = folder::lease(&version_dir).ok_or_else(|| damaged("is incomplete"))?;
            (file, version_dir, lease)
        };
        let executable = version_dir.join(relative(&file.active.executable).ok_or_else(|| damaged("cannot be read"))?);
        let digest = parse_sha256(&file.active.sha256).ok_or_else(|| damaged("cannot be read"))?;
        let anchor = Anchor::open(&executable, Some(&digest)).map_err(|e| damaged(&format!("cannot be used: {e}")))?;
        if harness == Harness::Codex {
            folder::verify_files(&version_dir, &file.active, &digest).map_err(|e| damaged(&format!("cannot be used: {e}")))?;
        }
        let entry = Some(file.active);
        Ok(Resolved { launch: Launchable { anchor, path: executable, lease: Some(lease), entry }, rollback: file.previous.map(|p| p.version) })
    }

    /// What the shared folder's `active.json` says now, read under `.lock`
    /// without hashing or running anything; `None` for a harness that does
    /// not run from the shared folder (an override), or once shut down.
    pub async fn active_entry(self: &Arc<Self>, harness: Harness) -> Option<ActiveRead> {
        if !self.shared(harness) {
            return None;
        }
        let (folder, stop) = (self.folder(harness)?, self.stop_signal());
        tokio::task::spawn_blocking(move || match folder::lock(&folder, false, &stop) {
            Ok(_lock) => Some(ActiveRead::of(&folder)),
            Err(Unlocked::Missing) => Some(ActiveRead::Absent),
            Err(Unlocked::Unusable) => Some(ActiveRead::LockFailed),
            Err(Unlocked::Stopped) => None,
        })
        .await
        .ok()?
    }

    /// What `active.json` says this moment, read without waiting for `.lock`
    /// (it is only ever replaced whole, by a rename): for a decision that
    /// must not wait on another application. `None` as for [`Installs::active_entry`].
    pub fn active_now(&self, harness: Harness) -> Option<ActiveRead> {
        let folder = self.folder(harness).filter(|_| self.shared(harness))?;
        // As `.lock` is taken: no folder is no `active.json`, anything else there cannot be read.
        Some(match std::fs::metadata(&folder) {
            Ok(meta) if meta.is_dir() => ActiveRead::of(&folder),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ActiveRead::Absent,
            _ => ActiveRead::Unreadable,
        })
    }

    /// Holds what the last checks read, as a publication does.
    #[cfg(all(test, unix))]
    pub fn hold_found(&self) -> std::sync::MutexGuard<'_, HashMap<Harness, (ActiveRead, bool)>> {
        self.found.lock().unwrap()
    }

    /// The installation as it is now: resolved, its version probed through the
    /// anchor (the child holding a managed version's lease) unless these same
    /// bytes were probed before; with the anchor and lease to launch when it
    /// is ready; and the `active.json` entry it read (`None` for an override,
    /// or when none was read). Given up once the engine shuts down.
    /// Publishes nothing.
    async fn check(self: &Arc<Self>, harness: Harness) -> (InstallState, Option<Launchable>, Option<ActiveRead>) {
        let name = harness.name();
        let stop = self.stop_signal();
        let not_checked = || (InstallState::Failed { message: format!("{name} could not be checked.") }, None, None);
        if *stop.borrow() {
            return not_checked();
        }
        let (installs, resolving_stop) = (self.clone(), stop.clone());
        let mut resolving = tokio::task::spawn_blocking(move || {
            let mut found = None;
            (installs.resolve_found(harness, &resolving_stop, &mut found), found)
        });
        let resolved = tokio::select! {
            biased;
            () = stopped(stop.clone()) => {
                // The resolver sees the stop too, and ends promptly: it is joined, never left running.
                let _ = resolving.await;
                return not_checked();
            }
            resolved = &mut resolving => resolved,
        };
        let (resolved, found) = match resolved {
            Ok((Ok(resolved), found)) => (resolved, found),
            Ok((Err(state), found)) => return (state, None, found),
            Err(_) => return not_checked(),
        };
        let (state, launch) = self.probe(harness, resolved, stop).await;
        (state, launch, found)
    }

    /// The resolved executable's version: probed through its anchor unless
    /// these same bytes were probed before. Bytes probed before say nothing
    /// of this file's permissions: it must be one this process may run.
    async fn probe(&self, harness: Harness, resolved: Resolved, stop: watch::Receiver<bool>) -> (InstallState, Option<Launchable>) {
        let name = harness.name();
        if !folder::runnable(&resolved.launch.path) {
            return (InstallState::Failed { message: format!("{name} at {} cannot be run.", resolved.launch.path.display()) }, None);
        }
        let sha256 = resolved.launch.anchor.sha256();
        let known = self.probed.lock().unwrap().get(&harness).filter(|(digest, _)| *digest == sha256).map(|(_, version)| version.clone());
        let version = match known {
            Some(version) => version,
            None => {
                let launch = &resolved.launch;
                let output = match launch.anchor.version_with(&[OsStr::new("--version")], launch.lease.as_ref(), stopped(stop)).await {
                    Ok(output) => output,
                    Err(e) => return (InstallState::Failed { message: format!("{name} did not report its version: {e}.") }, None),
                };
                let Some(version) = parse_version(&output) else {
                    return (InstallState::Failed { message: format!("{name} did not report its version.") }, None);
                };
                self.probed.lock().unwrap().insert(harness, (sha256, version.clone()));
                version
            }
        };
        let path = resolved.launch.path.clone();
        let update_available = self.newer(harness, &version);
        let rollback_version = resolved.rollback;
        match minimum(harness) {
            Some(minimum) if older(&version, minimum) => (InstallState::Incompatible { version, minimum: minimum.into(), path, update_available, rollback_version }, None),
            _ => (InstallState::Ready { version, path, update_available, rollback_version }, Some(resolved.launch)),
        }
    }

    /// The newest version the harness's channel offered, if newer than `version`.
    pub(super) fn newer(&self, harness: Harness, version: &str) -> Option<String> {
        self.latest.lock().unwrap().get(&harness).filter(|latest| older(version, latest)).cloned()
    }

    /// [`Installs::check`]'s state.
    #[cfg(test)]
    pub async fn inspect(self: &Arc<Self>, harness: Harness) -> InstallState {
        self.check(harness).await.0
    }

    /// [`Installs::check`]'s state, with what it read of `active.json`.
    pub async fn inspect_found(self: &Arc<Self>, harness: Harness) -> (InstallState, Option<ActiveRead>) {
        let (state, _, found) = self.check(harness).await;
        (state, found)
    }

    /// [`Installs::check`]'s state, published unless the engine has shut
    /// down or `active.json` changed since it was read (as [`Installs::launch`]).
    pub async fn refresh(self: &Arc<Self>, harness: Harness) -> InstallState {
        let (state, found) = self.inspect_found(harness).await;
        self.publish_current(harness, state.clone(), found);
        state
    }

    /// The executable to launch now, validated as [`Installs::check`] does; the
    /// state found is published, so a launch refused is in the snapshot too,
    /// unless `active.json` has changed since it was read (a rollback, a
    /// promotion): what is published then is the newer state, never this.
    pub async fn launch(self: &Arc<Self>, harness: Harness) -> std::result::Result<Launchable, String> {
        let (state, launch, found) = self.check(harness).await;
        let refused = unusable(harness, &state);
        self.publish_current(harness, state, found);
        match (launch, refused) {
            (Some(launch), None) => Ok(launch),
            (_, refused) => Err(refused.unwrap_or_else(|| format!("{} could not be checked.", harness.name()))),
        }
    }

    /// [`Installs::publish_found`], only while `active.json` still says what
    /// the check read (`false` when it does not, publishing nothing). A change
    /// to `active.json` is written before its own check is published, and this
    /// reads it under the same lock as that publication: a check that read an
    /// older `active.json` never follows it. A `.lock` that cannot be taken is
    /// published whatever `active.json` says: nothing can use the folder.
    pub(crate) fn publish_current(&self, harness: Harness, install: InstallState, found: Option<ActiveRead>) -> bool {
        let mut known = self.found.lock().unwrap();
        if found.as_ref().is_some_and(|f| *f != ActiveRead::LockFailed) && self.active_now(harness) != found {
            return false;
        }
        Self::remember(&mut known, harness, &install, found);
        self.publish(harness, install);
        true
    }

    /// Removes versions other than the active and previous ones that no
    /// process leases, and abandoned staging folders; best effort. With no
    /// `active.json`, every version no process leases is what a crashed first
    /// install left; with one that cannot be read, only staging is cleaned.
    pub async fn prune(self: &Arc<Self>, harness: Harness) {
        let (Some(folder), stop) = (self.folder(harness).filter(|_| self.managed(harness)), self.stop_signal()) else { return };
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(_lock) = folder::lock(&folder, false, &stop) else { return };
            match folder::read_active(&folder) {
                Ok(Some(file)) => {
                    let previous = file.previous.as_ref().map(|p| p.version.as_str());
                    folder::prune(&folder, &[file.active.version.as_str(), previous.unwrap_or_default()]);
                }
                Ok(None) => folder::prune(&folder, &[]),
                Err(()) => folder::clean_staging(&folder, None),
            }
        })
        .await;
    }
}

/// Completes once `stop` is true; never, if its sender is gone first.
pub(crate) async fn stopped(mut stop: watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// The version below which a harness is `Incompatible`; Antigravity's and
/// Claude Code's are recorded at qualification.
pub(crate) fn minimum(harness: Harness) -> Option<&'static str> {
    (harness == Harness::Codex).then_some(CODEX_MINIMUM)
}

pub(super) fn folder_name(harness: Harness) -> &'static str {
    match harness {
        Harness::Codex => "codex",
        Harness::Antigravity => "antigravity",
        Harness::ClaudeCode => "claude-code",
    }
}

/// The first `major.minor.patch` in a version probe's output (`codex-cli 0.171.0`, `2.1.332 (Claude Code)`).
pub(crate) fn parse_version(output: &str) -> Option<String> {
    let bytes = output.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let starts = bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'v');
        if starts {
            let end = bytes[i..].iter().position(|b| !(b.is_ascii_digit() || *b == b'.')).map_or(bytes.len(), |n| i + n);
            let text = output[i..end].trim_end_matches('.');
            if numbers(text).is_some() {
                return Some(text.to_string());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

/// `major.minor.patch`, each ASCII digits only with no leading zero (`0` itself is one).
pub(super) fn numbers(version: &str) -> Option<(u64, u64, u64)> {
    let number = |p: &str| {
        let plain = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'));
        plain.then(|| p.parse::<u64>().ok()).flatten()
    };
    let mut parts = version.split('.').map(number);
    let (major, minor, patch) = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some((major, minor, patch))
}

/// `version` is below `minimum`.
pub(crate) fn older(version: &str, minimum: &str) -> bool {
    match (numbers(version), numbers(minimum)) {
        (Some(v), Some(m)) => v < m,
        _ => true,
    }
}

/// This platform's release target for a harness (`docs/harnesses.md`, Supported targets); `None` off them.
pub(crate) fn target(harness: Harness) -> Option<&'static str> {
    let (codex, claude, antigravity) = platform_targets()?;
    Some(match harness {
        Harness::Codex => codex,
        Harness::ClaudeCode => claude,
        Harness::Antigravity => antigravity,
    })
}

fn platform_targets() -> Option<(&'static str, &'static str, &'static str)> {
    let (os, arch, musl) = (std::env::consts::OS, std::env::consts::ARCH, cfg!(target_env = "musl"));
    Some(match (os, arch, musl) {
        ("macos", "aarch64", _) => ("aarch64-apple-darwin", "darwin-arm64", "darwin_arm64"),
        ("macos", "x86_64", _) => ("x86_64-apple-darwin", "darwin-x64", "darwin_amd64"),
        ("linux", "aarch64", false) => ("aarch64-unknown-linux-musl", "linux-arm64", "linux_arm64"),
        ("linux", "x86_64", false) => ("x86_64-unknown-linux-musl", "linux-x64", "linux_amd64"),
        ("linux", "aarch64", true) => ("aarch64-unknown-linux-musl", "linux-arm64-musl", "linux_arm64_musl"),
        ("linux", "x86_64", true) => ("x86_64-unknown-linux-musl", "linux-x64-musl", "linux_amd64_musl"),
        ("windows", "x86_64", _) => ("x86_64-pc-windows-msvc", "win32-x64", "windows_amd64"),
        ("windows", "aarch64", _) => ("aarch64-pc-windows-msvc", "win32-arm64", "windows_arm64"),
        _ => return None,
    })
}

/// The user's shared folder: `<app-data>/Chirality/harnesses`.
pub(crate) fn default_dir() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let app_data = if cfg!(target_os = "macos") {
        env("HOME").map(|home| home.join("Library/Application Support"))
    } else if cfg!(windows) {
        env("LOCALAPPDATA")
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|home| home.join(".local/share")))
    };
    Some(app_data?.join("Chirality").join("harnesses"))
}

#[cfg(test)]
#[path = "install_tests.rs"]
pub(crate) mod tests;
