//! Where each harness's executable is: a host's `path_override`, or the
//! managed version `<managed_dir>/<harness>/active.json` names
//! (`docs/harnesses.md`, Managed harnesses). Every launch resolves it again,
//! validates it, takes its lease and runs it through that same [`Anchor`].

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fs::File;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::api::*;
use crate::embedded::probe::{Anchor, AnchorError, parse_sha256};
use crate::store::Store;

/// Codex's minimum: the pin, at which its protocol types are generated.
pub(crate) const CODEX_MINIMUM: &str = "0.171.0";

/// `active.json`: the active version and the previous one, kept for rollback.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ActiveFile {
    pub active: Entry,
    pub previous: Option<Entry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub version: String,
    /// Relative to the version folder.
    pub executable: String,
    /// The executable's own SHA-256, in hex.
    pub sha256: String,
}

/// Codex's `.verified.json`: each file's relative path and SHA-256.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Verified {
    pub files: Vec<VerifiedFile>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct VerifiedFile {
    pub path: String,
    pub sha256: String,
}

/// An executable ready to launch: anchored, with its lease while managed.
pub(crate) struct Launchable {
    pub anchor: Anchor,
    /// The path it was opened at (the version folder's, for a managed one).
    pub path: PathBuf,
    /// The shared lock on `<version>/.in-use`, held until the child is reaped.
    pub lease: Option<File>,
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

pub(crate) struct Installs {
    config: HarnessesConfig,
    dir: Option<PathBuf>,
    store: Arc<Store>,
    /// Each harness's executable as last probed: its digest and the version it reported.
    probed: Mutex<HashMap<Harness, ([u8; 32], String)>>,
    /// Each harness's first check has finished.
    checked: [watch::Sender<bool>; 3],
}

impl Installs {
    /// Each harness's state is published to `store`.
    pub fn new(config: &HarnessesConfig, store: Arc<Store>) -> Installs {
        #[cfg(test)]
        assert!(config.managed_dir.is_some(), "a test names a scratch managed folder, never the person's own");
        let dir = config.managed_dir.clone().or_else(default_dir);
        Installs { config: config.clone(), dir, store, probed: Mutex::default(), checked: Harness::ALL.map(|_| watch::channel(false).0) }
    }

    /// Installs publishing to `store`, every first check done.
    #[cfg(test)]
    pub fn checked_into(config: &HarnessesConfig, store: Arc<Store>) -> Arc<Installs> {
        let installs = Installs::new(config, store);
        for harness in Harness::ALL {
            installs.mark_checked(harness);
        }
        Arc::new(installs)
    }

    /// [`Installs::checked_into`] a store of their own.
    #[cfg(test)]
    pub fn alone(config: &HarnessesConfig) -> Arc<Installs> {
        Installs::checked_into(config, Arc::new(Store::new()))
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// The engine installs, updates and rolls back this harness.
    pub fn managed(&self, harness: Harness) -> bool {
        self.dir.is_some() && self.config.allow_managed_installs && self.config.get(harness).path_override.is_none() && target(harness).is_some()
    }

    /// `<managed_dir>/<harness>`.
    pub fn folder(&self, harness: Harness) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(folder_name(harness)))
    }

    /// The harness's first check has finished.
    pub fn mark_checked(&self, harness: Harness) {
        self.checked[harness as usize].send_replace(true);
    }

    /// Waits for the harness's first check.
    pub async fn checked(&self, harness: Harness) {
        let _ = self.checked[harness as usize].subscribe().wait_for(|done| *done).await;
    }

    /// Sets the harness's install state, saying so if it changed.
    pub fn publish(&self, harness: Harness, install: InstallState) {
        self.store.change_harness(harness, |s| s.install = install);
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

    /// Resolves the executable: the override, or the active version under
    /// `.lock` with its lease taken; opened with its digest. Hashes, so blocks.
    pub fn resolve(&self, harness: Harness) -> std::result::Result<Resolved, InstallState> {
        let name = harness.name();
        let failed = |message: String| InstallState::Failed { message };
        if let Some(path) = &self.config.get(harness).path_override {
            let anchor = Anchor::open(path, None).map_err(|e| failed(format!("{name} at {} cannot be used: {e}.", path.display())))?;
            return Ok(Resolved { launch: Launchable { anchor, path: path.clone(), lease: None }, rollback: None });
        }
        if target(harness).is_none() {
            return Err(failed(format!("{name} is not supported on this platform.")));
        }
        let folder = self.folder(harness).ok_or(InstallState::NotInstalled)?;
        let damaged = |what: &str| failed(format!("The installed {name} {what}."));
        let (file, version_dir, lease) = {
            let _lock = lock(&folder).map_err(|e| e.unwrap_or_else(|| damaged("cannot be read")))?;
            let file: ActiveFile = match std::fs::read(folder.join("active.json")) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(InstallState::NotInstalled),
                Err(_) => return Err(damaged("cannot be read")),
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| damaged("cannot be read"))?,
            };
            let version_dir = folder.join(component(&file.active.version).ok_or_else(|| damaged("cannot be read"))?);
            let lease = lease(&version_dir).ok_or_else(|| damaged("is incomplete"))?;
            (file, version_dir, lease)
        };
        let executable = version_dir.join(relative(&file.active.executable).ok_or_else(|| damaged("cannot be read"))?);
        let digest = parse_sha256(&file.active.sha256).ok_or_else(|| damaged("cannot be read"))?;
        let anchor = Anchor::open(&executable, Some(&digest)).map_err(|e| damaged(&format!("cannot be used: {e}")))?;
        if harness == Harness::Codex {
            verify_files(&version_dir, &file.active, &digest, &executable).map_err(|e| damaged(&format!("cannot be used: {e}")))?;
        }
        Ok(Resolved { launch: Launchable { anchor, path: executable, lease: Some(lease) }, rollback: file.previous.map(|p| p.version) })
    }

    /// The installation as it is now: resolved, its version probed through the
    /// anchor (the child holding a managed version's lease) unless these same
    /// bytes were probed before; with the anchor and lease to launch when it
    /// is ready. Publishes nothing.
    pub async fn check(self: &Arc<Self>, harness: Harness) -> (InstallState, Option<Launchable>) {
        self.check_until(harness, watch::channel(false).1).await
    }

    /// [`Installs::check`], given up once `stop` turns true: a version probe
    /// running then is killed and reaped before this returns.
    pub async fn check_until(self: &Arc<Self>, harness: Harness, stop: watch::Receiver<bool>) -> (InstallState, Option<Launchable>) {
        let name = harness.name();
        let not_checked = || (InstallState::Failed { message: format!("{name} could not be checked.") }, None);
        let installs = self.clone();
        let resolving = tokio::task::spawn_blocking(move || installs.resolve(harness));
        let resolved = tokio::select! {
            resolved = resolving => resolved,
            () = stopped(stop.clone()) => return not_checked(),
        };
        let resolved = match resolved {
            Ok(Ok(resolved)) => resolved,
            Ok(Err(state)) => return (state, None),
            Err(_) => return not_checked(),
        };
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
        let (path, update_available, rollback_version) = (resolved.launch.path.clone(), None, resolved.rollback);
        match minimum(harness) {
            Some(minimum) if older(&version, minimum) => (InstallState::Incompatible { version, minimum: minimum.into(), path, update_available, rollback_version }, None),
            _ => (InstallState::Ready { version, path, update_available, rollback_version }, Some(resolved.launch)),
        }
    }

    /// [`Installs::check`]'s state.
    pub async fn inspect(self: &Arc<Self>, harness: Harness) -> InstallState {
        self.check(harness).await.0
    }

    /// [`Installs::check_until`]'s state.
    pub async fn inspect_until(self: &Arc<Self>, harness: Harness, stop: watch::Receiver<bool>) -> InstallState {
        self.check_until(harness, stop).await.0
    }

    /// [`Installs::check`]'s state, published.
    pub async fn refresh(self: &Arc<Self>, harness: Harness) -> InstallState {
        let state = self.inspect(harness).await;
        self.publish(harness, state.clone());
        state
    }

    /// The executable to launch now, validated as [`Installs::check`] does; the
    /// state found is published, so a launch refused is in the snapshot too.
    pub async fn launch(self: &Arc<Self>, harness: Harness) -> std::result::Result<Launchable, String> {
        let (state, launch) = self.check(harness).await;
        let refused = unusable(harness, &state);
        self.publish(harness, state);
        match (launch, refused) {
            (Some(launch), None) => Ok(launch),
            (_, refused) => Err(refused.unwrap_or_else(|| format!("{} could not be checked.", harness.name()))),
        }
    }
}

/// Completes once `stop` is true; never, if its sender is gone first.
async fn stopped(mut stop: watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// The version below which a harness is `Incompatible`; Antigravity's and
/// Claude Code's are recorded at qualification.
pub(crate) fn minimum(harness: Harness) -> Option<&'static str> {
    (harness == Harness::Codex).then_some(CODEX_MINIMUM)
}

fn folder_name(harness: Harness) -> &'static str {
    match harness {
        Harness::Codex => "codex",
        Harness::Antigravity => "antigravity",
        Harness::ClaudeCode => "claude-code",
    }
}

/// `.lock`, held exclusively while it lives. No folder is `NotInstalled`;
/// a folder whose lock cannot be taken is damaged (`None`: the caller's message).
fn lock(folder: &Path) -> std::result::Result<File, Option<InstallState>> {
    match std::fs::metadata(folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Some(InstallState::NotInstalled)),
        Ok(meta) if meta.is_dir() => {}
        _ => return Err(None),
    }
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(folder.join(".lock")).map_err(|_| None)?;
    file.lock().map_err(|_| None)?;
    Ok(file)
}

/// `<version>/.in-use`, locked shared: the version's lease.
fn lease(version_dir: &Path) -> Option<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1 /* FILE_SHARE_READ */);
    let file = options.open(version_dir.join(".in-use")).ok()?;
    file.lock_shared().ok()?;
    Some(file)
}

/// Codex's `.verified.json` is present and covers the executable (with the
/// digest `active.json` gives) and every file in the helper folder put on
/// Codex's `PATH`, and each file it lists has the digest listed there.
fn verify_files(version_dir: &Path, active: &Entry, digest: &[u8; 32], executable: &Path) -> std::result::Result<(), String> {
    let unreadable = || "its file list cannot be read".to_string();
    let list = match std::fs::read(version_dir.join(".verified.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("its file list is missing".into()),
        Err(_) => return Err(unreadable()),
        Ok(bytes) => serde_json::from_slice::<Verified>(&bytes).map_err(|_| unreadable())?,
    };
    let mut listed = BTreeSet::new();
    let mut covers_executable = false;
    for file in &list.files {
        let path = relative(&file.path).ok_or("its file list names a path outside it")?;
        let listed_digest = parse_sha256(&file.sha256).ok_or_else(unreadable)?;
        covers_executable |= Some(path) == relative(&active.executable) && listed_digest == *digest;
        Anchor::open(&version_dir.join(path), Some(&listed_digest)).map_err(|e| format!("{}: {e}", file.path))?;
        listed.insert(path.to_path_buf());
    }
    if !covers_executable {
        return Err("its file list does not cover its executable".into());
    }
    let Some(tools) = package_tools(executable) else { return Ok(()) };
    let root = version_dir.canonicalize().map_err(|_| unreadable())?;
    let mut found = Vec::new();
    files_in(&tools, &mut found).map_err(|_| "its helper folder cannot be read".to_string())?;
    for file in found {
        match file.strip_prefix(&root) {
            Ok(path) if listed.contains(path) => {}
            Ok(path) => return Err(format!("{} is not in its file list", path.display())),
            Err(_) => return Err("its helper folder is outside it".into()),
        }
    }
    Ok(())
}

/// Every entry under `dir` that is not a folder, links included.
fn files_in(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            files_in(&entry.path(), out)?;
        } else {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// `<package>/codex-path` for a binary at `<package>/bin/codex`, if present:
/// the folder put first on Codex's `PATH` (it holds `rg`).
pub(crate) fn package_tools(bin: &Path) -> Option<PathBuf> {
    let package = bin.canonicalize().ok()?.parent()?.parent()?.to_path_buf();
    let tools = package.join("codex-path");
    tools.is_dir().then_some(tools)
}

/// One plain path component (a version), nothing that leaves the folder.
fn component(text: &str) -> Option<&Path> {
    let path = Path::new(text);
    let mut parts = path.components();
    matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None)).then_some(path)
}

/// A relative path of plain components.
fn relative(text: &str) -> Option<&Path> {
    let path = Path::new(text);
    (!text.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))).then_some(path)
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

fn numbers(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(|p| p.parse::<u64>().ok());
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
