//! Where each harness's executable is: a host's `path_override`, or the
//! managed version `<managed_dir>/<harness>/active.json` names
//! (`docs/harnesses.md`, Managed harnesses). Every launch resolves it again,
//! takes its lease and runs it through an [`Anchor`].

use std::ffi::OsStr;
use std::fs::File;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::api::*;
use crate::embedded::probe::{Anchor, parse_sha256};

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

/// Why a harness has nothing to launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unavailable {
    NotInstalled,
    Failed(String),
}

impl Unavailable {
    pub fn message(&self, harness: Harness) -> String {
        match self {
            Unavailable::NotInstalled => format!("{} is not installed.", harness.name()),
            Unavailable::Failed(message) => message.clone(),
        }
    }
}

/// What resolution found: the launchable file, and the versions `active.json` names.
pub(crate) struct Resolved {
    pub launch: Launchable,
    pub rollback: Option<String>,
}

pub(crate) struct Installs {
    config: HarnessesConfig,
    dir: Option<PathBuf>,
}

impl Installs {
    pub fn new(config: &HarnessesConfig) -> Installs {
        #[cfg(test)]
        assert!(config.managed_dir.is_some(), "a test names a scratch managed folder, never the person's own");
        Installs { config: config.clone(), dir: config.managed_dir.clone().or_else(default_dir) }
    }

    /// The engine installs, updates and rolls back this harness.
    pub fn managed(&self, harness: Harness) -> bool {
        self.config.allow_managed_installs && self.config.get(harness).path_override.is_none() && target(harness).is_some()
    }

    /// `<managed_dir>/<harness>`.
    pub fn folder(&self, harness: Harness) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(folder_name(harness)))
    }

    /// Resolves the executable to launch now: the override, or the active
    /// version under `.lock` with its lease taken; opened with its digest.
    pub fn launch(&self, harness: Harness) -> std::result::Result<Launchable, Unavailable> {
        self.resolve(harness).map(|r| r.launch)
    }

    /// [`Installs::launch`], off the runtime's threads: it hashes the executable.
    pub async fn launch_blocking(self: &std::sync::Arc<Self>, harness: Harness) -> std::result::Result<Launchable, Unavailable> {
        let installs = self.clone();
        tokio::task::spawn_blocking(move || installs.launch(harness)).await.unwrap_or_else(|_| Err(Unavailable::Failed(format!("{} could not be checked.", harness.name()))))
    }

    pub fn resolve(&self, harness: Harness) -> std::result::Result<Resolved, Unavailable> {
        let name = harness.name();
        if let Some(path) = &self.config.get(harness).path_override {
            let anchor = Anchor::open(path, None).map_err(|e| Unavailable::Failed(format!("{name} at {} cannot be used: {e}.", path.display())))?;
            return Ok(Resolved { launch: Launchable { anchor, path: path.clone(), lease: None }, rollback: None });
        }
        if target(harness).is_none() {
            return Err(Unavailable::Failed(format!("{name} is not supported on this platform.")));
        }
        let folder = self.folder(harness).ok_or(Unavailable::NotInstalled)?;
        let damaged = |what: &str| Unavailable::Failed(format!("The installed {name} {what}."));
        let (file, version_dir, lease) = {
            let Some(_lock) = lock(&folder) else { return Err(Unavailable::NotInstalled) };
            let file: ActiveFile = match std::fs::read(folder.join("active.json")) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Unavailable::NotInstalled),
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
            verify_files(&version_dir).map_err(|e| damaged(&format!("cannot be used: {e}")))?;
        }
        Ok(Resolved { launch: Launchable { anchor, path: executable, lease: Some(lease) }, rollback: file.previous.map(|p| p.version) })
    }

    /// The usable installation: resolved, then its version probed through the anchor.
    pub async fn inspect(&self, harness: Harness) -> InstallState {
        let resolved = match self.resolve(harness) {
            Ok(resolved) => resolved,
            Err(Unavailable::NotInstalled) => return InstallState::NotInstalled,
            Err(Unavailable::Failed(message)) => return InstallState::Failed { message },
        };
        let name = harness.name();
        let output = match resolved.launch.anchor.version(&[OsStr::new("--version")]).await {
            Ok(output) => output,
            Err(e) => return InstallState::Failed { message: format!("{name} did not report its version: {e}.") },
        };
        let Some(version) = parse_version(&output) else {
            return InstallState::Failed { message: format!("{name} did not report its version.") };
        };
        let path = resolved.launch.path.clone();
        let (update_available, rollback_version) = (None, resolved.rollback);
        match minimum(harness) {
            Some(minimum) if older(&version, minimum) => InstallState::Incompatible { version, minimum: minimum.into(), path, update_available, rollback_version },
            _ => InstallState::Ready { version, path, update_available, rollback_version },
        }
    }
}

/// Inspects each harness at once, each on a thread with a runtime of its own,
/// so making the engine never waits on any other runtime and one slow probe
/// holds up no other.
pub(crate) fn inspect_all(installs: &Installs, harnesses: &[Harness]) -> Vec<(Harness, InstallState)> {
    let failed = |harness: Harness| InstallState::Failed { message: format!("{} could not be checked.", harness.name()) };
    std::thread::scope(|scope| {
        let checks: Vec<_> = harnesses
            .iter()
            .map(|&harness| {
                let check = scope.spawn(move || match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(runtime) => runtime.block_on(installs.inspect(harness)),
                    Err(_) => failed(harness),
                });
                (harness, check)
            })
            .collect();
        checks.into_iter().map(|(harness, check)| (harness, check.join().unwrap_or_else(|_| failed(harness)))).collect()
    })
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

/// `.lock`, held exclusively while it lives; `None` without the harness's folder.
fn lock(folder: &Path) -> Option<File> {
    if !folder.is_dir() {
        return None;
    }
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(folder.join(".lock")).ok()?;
    file.lock().ok()?;
    Some(file)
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

/// Each file Codex's `.verified.json` lists has the digest listed there.
fn verify_files(version_dir: &Path) -> std::result::Result<(), String> {
    let list = match std::fs::read(version_dir.join(".verified.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err("its file list cannot be read".into()),
        Ok(bytes) => serde_json::from_slice::<Verified>(&bytes).map_err(|_| "its file list cannot be read".to_string())?,
    };
    for file in list.files {
        let path = relative(&file.path).map(|p| version_dir.join(p)).ok_or("its file list names a path outside it")?;
        let digest = parse_sha256(&file.sha256).ok_or("its file list cannot be read")?;
        Anchor::open(&path, Some(&digest)).map_err(|e| format!("{}: {e}", file.path))?;
    }
    Ok(())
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
mod tests;
