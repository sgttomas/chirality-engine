//! The shared folder's files and locks (`docs/harnesses.md`, The shared
//! folder): `active.json`, `.lock`, each version's `.in-use` lease and
//! Codex's `.verified.json`, read-only versions, and pruning.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use chirality_engine_anchor::{Anchor, parse_sha256};

/// `active.json`: the active version and the previous one, kept for rollback.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ActiveFile {
    pub active: Entry,
    pub previous: Option<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub version: String,
    /// Relative to the version folder.
    pub executable: String,
    /// The executable's own SHA-256, in hex.
    pub sha256: String,
}

/// Codex's `.verified.json`: the relative path (`/`-separated) and SHA-256 of
/// every regular file in the release but `.verified.json` and `.in-use`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Verified {
    pub files: Vec<VerifiedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct VerifiedFile {
    pub path: String,
    pub sha256: String,
}

/// Why `.lock` was not taken.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unlocked {
    /// No harness folder.
    Missing,
    /// The folder or its lock cannot be used.
    Unusable,
    /// Shutdown began while waiting for it.
    Stopped,
}

/// The most `.verified.json` may hold: what staging writes and what every
/// later read accepts. A release whose list would be larger is refused while
/// it is staged.
pub(crate) const MAX_VERIFIED_BYTES: u64 = 4 << 20;
/// The most `active.json` may hold.
const MAX_ACTIVE_BYTES: u64 = 1 << 20;

/// How often a wait for `.lock` looks again, and at the stop signal.
const LOCK_POLL: Duration = Duration::from_millis(20);

/// `.lock`, held exclusively while the file lives, taken without blocking
/// the thread for good: another holder is waited for until `stop` turns true.
/// `create` makes the harness folder first (an install).
pub(crate) fn lock(folder: &Path, create: bool, stop: &watch::Receiver<bool>) -> Result<File, Unlocked> {
    lock_unless(folder, create, &|| *stop.borrow())
}

/// [`lock`], waiting for another holder until `halted` is true (shutdown, or an install's Cancel).
pub(crate) fn lock_unless(folder: &Path, create: bool, halted: &dyn Fn() -> bool) -> Result<File, Unlocked> {
    if create {
        std::fs::create_dir_all(folder).map_err(|_| Unlocked::Unusable)?;
    }
    match std::fs::metadata(folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Unlocked::Missing),
        Ok(meta) if meta.is_dir() => {}
        _ => return Err(Unlocked::Unusable),
    }
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(folder.join(".lock")).map_err(|_| Unlocked::Unusable)?;
    loop {
        if halted() {
            return Err(Unlocked::Stopped);
        }
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(LOCK_POLL),
            Err(std::fs::TryLockError::Error(_)) => return Err(Unlocked::Unusable),
        }
    }
}

/// `active.json`, `None` when there is none. Opened without blocking (a FIFO
/// there would otherwise hold `.lock` for good) and read only when it is a
/// regular file. `Err` when it cannot be read.
pub(crate) fn read_active(folder: &Path) -> Result<Option<ActiveFile>, ()> {
    let Some(bytes) = read_small(&folder.join("active.json"), MAX_ACTIVE_BYTES)? else { return Ok(None) };
    let mut active: ActiveFile = serde_json::from_slice(&bytes).map_err(|_| ())?;
    let valid = |e: &Entry| component(&e.version).is_some() && relative(&e.executable).is_some() && parse_sha256(&e.sha256).is_some();
    if !valid(&active.active) {
        return Err(());
    }
    // `previous` is never the active version, nor anything unusable: none is kept then.
    if active.previous.as_ref().is_some_and(|p| !valid(p) || p.version == active.active.version) {
        active.previous = None;
    }
    Ok(Some(active))
}

/// A small control file's bytes, `None` when there is none. Opened as
/// [`open_regular`] does, and `Err` when it cannot be read or holds more than `limit`.
fn read_small(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, ()> {
    let mut file = match open_regular(path, false) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
        Ok(file) => file,
    };
    let mut bytes = Vec::new();
    file.by_ref().take(limit + 1).read_to_end(&mut bytes).map_err(|_| ())?;
    if bytes.len() as u64 > limit {
        return Err(());
    }
    Ok(Some(bytes))
}

/// Opens a control file (`active.json`, `.verified.json`, `.in-use`) for
/// reading only when it is a regular file itself: never through a link, and
/// without blocking on a FIFO or device (which would otherwise hold `.lock`
/// for good). `lease` keeps others from deleting it on Windows while it is open.
pub(crate) fn open_regular(path: &Path, lease: bool) -> std::io::Result<File> {
    let not_regular = || std::io::Error::other("not a regular file");
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, (rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::NOFOLLOW).bits() as i32);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(not_regular());
        }
        // The link itself is opened, never what it points to.
        options.custom_flags(0x0020_0000 /* FILE_FLAG_OPEN_REPARSE_POINT */);
        if lease {
            options.share_mode(1 /* FILE_SHARE_READ */);
        }
    }
    #[cfg(not(windows))]
    let _ = lease;
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    Ok(file)
}

/// Whether this process may run `executable`, a regular file, followed
/// through links as its launch follows them (a release reached through a
/// link is refused before this, by [`open_regular`]). On Unix, its execute
/// permission. On Windows, the file opened for reading, its attributes and
/// execution, which its access control list must allow, and its final path
/// naming an `.exe`, the only file the Windows launch runs.
pub(crate) fn runnable(executable: &Path) -> bool {
    #[cfg(unix)]
    return rustix::fs::access(executable, rustix::fs::Access::EXEC_OK).is_ok() && std::fs::metadata(executable).is_ok_and(|m| m.is_file());
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_READ_DATA: u32 = 0x0001;
        const FILE_EXECUTE: u32 = 0x0020;
        const FILE_READ_ATTRIBUTES: u32 = 0x0080;
        let mut options = std::fs::OpenOptions::new();
        options.access_mode(FILE_READ_DATA | FILE_READ_ATTRIBUTES | FILE_EXECUTE);
        let regular = options.open(executable).and_then(|file| file.metadata()).is_ok_and(|m| m.is_file());
        regular && std::fs::canonicalize(executable).is_ok_and(|path| names_an_exe(&path))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = executable;
        true
    }
}

/// What `active.json` says: the entry it names, or that there is none, or
/// that it cannot be read (not a regular file, not the expected form), or
/// that the folder's `.lock` cannot be taken to read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ActiveRead {
    Entry(Entry),
    Absent,
    Unreadable,
    LockFailed,
}

impl ActiveRead {
    pub fn entry(&self) -> Option<&Entry> {
        match self {
            ActiveRead::Entry(entry) => Some(entry),
            _ => None,
        }
    }

    /// `active.json` in `folder`, read as it is now.
    pub(super) fn of(folder: &Path) -> ActiveRead {
        match read_active(folder) {
            Ok(Some(file)) => ActiveRead::Entry(file.active),
            Ok(None) => ActiveRead::Absent,
            Err(()) => ActiveRead::Unreadable,
        }
    }
}

/// `path` names an `.exe`, in any case: what the Windows launch requires of
/// the final path it runs (`crates/embedded/src/probe.rs`).
#[cfg_attr(not(windows), allow(dead_code, reason = "only the Windows launch calls it"))]
pub(crate) fn names_an_exe(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.len() > 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".exe")
}

/// `dir` is a folder itself, not a link to one.
pub(crate) fn real_dir(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
}

/// Replaces `active.json`: written to a temporary file in the same folder, then renamed over it.
pub(crate) fn write_active(folder: &Path, active: &ActiveFile) -> std::io::Result<()> {
    let temp = folder.join(format!(".active-{}.json", uuid::Uuid::new_v4().simple()));
    let written = (|| {
        let mut file = File::create(&temp)?;
        std::io::Write::write_all(&mut file, &serde_json::to_vec_pretty(active).map_err(std::io::Error::other)?)?;
        file.sync_all()?;
        std::fs::rename(&temp, folder.join("active.json"))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// `<version>/.in-use`, locked shared: the version's lease. `None` unless the
/// version is a real folder and `.in-use` a regular file in it.
pub(crate) fn lease(version_dir: &Path) -> Option<File> {
    if !real_dir(version_dir) {
        return None;
    }
    let file = open_regular(&version_dir.join(".in-use"), true).ok()?;
    file.lock_shared().ok()?;
    Some(file)
}

/// Codex's `.verified.json` in `version_dir` (a real folder), read as
/// [`read_small`] does, at most [`MAX_VERIFIED_BYTES`]; `Err` with what is wrong.
pub(crate) fn read_verified(version_dir: &Path) -> Result<Verified, String> {
    if !real_dir(version_dir) {
        return Err("it is not a folder".into());
    }
    match read_small(&version_dir.join(".verified.json"), MAX_VERIFIED_BYTES) {
        Ok(None) => Err("its file list is missing".into()),
        Err(()) => Err("its file list cannot be read".into()),
        Ok(Some(bytes)) => serde_json::from_slice::<Verified>(&bytes).map_err(|_| "its file list cannot be read".into()),
    }
}

/// Codex's `.verified.json` is present and covers the executable (with the
/// digest `active.json` gives); each file it lists is a regular file with the
/// digest listed there; and the release holds nothing else but folders,
/// `.verified.json` and `.in-use`: no other file, and no link.
pub(crate) fn verify_files(version_dir: &Path, active: &Entry, digest: &[u8; 32]) -> Result<(), String> {
    let unreadable = || "its file list cannot be read".to_string();
    let list = read_verified(version_dir)?;
    let mut listed = BTreeSet::new();
    let mut covers_executable = false;
    for file in &list.files {
        let path = relative(&file.path).ok_or("its file list names a path outside it")?;
        let listed_digest = parse_sha256(&file.sha256).ok_or_else(unreadable)?;
        covers_executable |= Some(path) == relative(&active.executable) && listed_digest == *digest;
        Anchor::open(&version_dir.join(path), Some(&listed_digest)).map_err(|e| format!("{}: {e}", file.path))?;
        listed.insert(file.path.as_str());
    }
    if !covers_executable {
        return Err("its file list does not cover its executable".into());
    }
    for (path, _) in release_files(version_dir)? {
        if !listed.contains(path.as_str()) {
            return Err(format!("{path} is not in its file list"));
        }
    }
    Ok(())
}

/// Every file in a release but `.verified.json` and `.in-use` at its top, by
/// its `/`-separated path inside it, folders followed; `Err` naming the first
/// that is not a regular file (a link), `.verified.json` or `.in-use`
/// included, or a name that is not UTF-8, or when the release itself is not a real folder.
pub(crate) fn release_files(release: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    if !real_dir(release) {
        return Err("it is not a folder".into());
    }
    let mut found = Vec::new();
    files_in(release, &mut found).map_err(|_| "it cannot be read".to_string())?;
    let mut files = Vec::new();
    for path in found {
        let inside = path.strip_prefix(release).map_err(|_| "it cannot be read".to_string())?;
        let name = inside.iter().map(|part| part.to_str()).collect::<Option<Vec<_>>>().ok_or("it holds a name that is not UTF-8")?.join("/");
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            return Err(format!("{name} is not a regular file"));
        }
        if name != ".verified.json" && name != ".in-use" {
            files.push((name, path));
        }
    }
    Ok(files)
}

/// Every entry under `dir` that is not a folder, links included.
pub(crate) fn files_in(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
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
pub(crate) fn component(text: &str) -> Option<&Path> {
    let path = Path::new(text);
    let mut parts = path.components();
    (!text.starts_with('.') && matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None))).then_some(path)
}

/// A relative path of plain components.
pub(crate) fn relative(text: &str) -> Option<&Path> {
    let path = Path::new(text);
    (!text.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))).then_some(path)
}

/// Makes a release read-only: folders and executables `0555`, other files
/// `0444` on Unix; the read-only attribute on Windows. Windows leaves
/// `.in-use` writable, so pruning can delete it first.
pub(crate) fn seal(root: &Path) -> std::io::Result<()> {
    walk(root, &mut |path, dir| {
        let mut perms = std::fs::symlink_metadata(path)?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let executable = dir || perms.mode() & 0o100 != 0;
            perms.set_mode(if executable { 0o555 } else { 0o444 });
        }
        #[cfg(not(unix))]
        {
            if dir || path.file_name().is_some_and(|n| n == ".in-use") {
                return Ok(());
            }
            perms.set_readonly(true);
        }
        std::fs::set_permissions(path, perms)
    })
}

/// Gives the owner write access again, before a version is removed.
pub(crate) fn unseal(root: &Path) -> std::io::Result<()> {
    walk(root, &mut |path, _| {
        let mut perms = std::fs::symlink_metadata(path)?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            perms.set_mode(perms.mode() | 0o700);
        }
        #[cfg(not(unix))]
        #[allow(clippy::permissions_set_readonly_false, reason = "on Windows this clears the read-only attribute; the lint's world-writable concern is Unix's")]
        perms.set_readonly(false);
        std::fs::set_permissions(path, perms)
    })
}

/// Visits `root` and everything under it, folders first (`true` for a folder); links are not followed.
fn walk(root: &Path, visit: &mut dyn FnMut(&Path, bool) -> std::io::Result<()>) -> std::io::Result<()> {
    let kind = std::fs::symlink_metadata(root)?.file_type();
    if kind.is_dir() {
        // Readable before it is listed (an unseal), and sealed after (a seal), so both orders work.
        visit(root, true)?;
        for entry in std::fs::read_dir(root)? {
            walk(&entry?.path(), visit)?;
        }
        Ok(())
    } else if kind.is_file() {
        visit(root, false)
    } else {
        Ok(())
    }
}

/// Removes a folder whatever its permissions.
pub(crate) fn remove(dir: &Path) -> std::io::Result<()> {
    let _ = unseal(dir);
    std::fs::remove_dir_all(dir)
}

/// Removes `<version>/` unless a process holds its lease: on Unix, `.in-use`
/// locked exclusively without waiting; on Windows, `.in-use` deleted first,
/// which fails while any process has it open, before anything else in it
/// changes. `false` when it is in use or cannot be removed.
pub(crate) fn remove_version(dir: &Path) -> bool {
    let in_use = dir.join(".in-use");
    if !real_dir(dir) {
        return false;
    }
    #[cfg(unix)]
    let _held = match open_regular(&in_use, false) {
        Ok(file) => match file.try_lock() {
            Ok(()) => Some(file),
            Err(_) => return false,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return false,
    };
    #[cfg(not(unix))]
    match std::fs::remove_file(&in_use) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    remove(dir).is_ok()
}

/// Removes each staging folder whose `.owner` can be locked without waiting
/// (left by a crash), except `keep`. `.owner` is opened as [`open_regular`]
/// does, so nothing there can hold `.lock`; a folder whose `.owner` is not a
/// regular file is left alone. Under `.lock`.
pub(crate) fn clean_staging(folder: &Path, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let staging = entry.file_name().to_str().is_some_and(|n| n.starts_with(".staging-"));
        if !staging || Some(path.as_path()) == keep || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let abandoned = match open_regular(&path.join(".owner"), false) {
            Ok(owner) => owner.try_lock().is_ok(),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
        if abandoned {
            let _ = remove(&path);
        }
    }
}

/// Removes every version folder (a name that is a release version, as
/// `0.171.0`) other than `keep` that no process leases, and abandoned staging
/// folders; best effort. Anything else in the folder is left alone. Under `.lock`.
pub(crate) fn prune(folder: &Path, keep: &[&str]) {
    clean_staging(folder, None);
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        let version = component(&name).is_some() && super::install::numbers(&name).is_some();
        if !version || keep.contains(&name.as_str()) || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        remove_version(&entry.path());
    }
}
