//! The shared executable probe and launch anchor (`docs/embedding.md`, Verified launch).
//!
//! [`Anchor::open`] opens an executable once, checks it is a regular file and
//! hashes it from that open file; nothing runs before its digest is checked.
//! [`Anchor::version`], [`Anchor::version_with`] and [`Anchor::spawn`] execute the file the anchor holds
//! (by descriptor, by file identity, or through a handle that refuses writers,
//! per platform), never a path looked up again. Where a platform cannot
//! establish that, the call fails with an [`AnchorError`] and launches nothing.

use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;

use crate::supervisor::{self, SupervisedChild};
use platform::Identity;

/// The longest a version probe may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
/// The most version output read.
const VERSION_READ: u64 = 4096;
/// The most version output kept.
const VERSION_KEEP: usize = 256;

/// Why an executable could not be anchored, probed or launched. Fixed codes only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AnchorError {
    #[error("not a regular file")]
    NotRegularFile,
    #[error("the file cannot be read")]
    Unreadable,
    #[error("the file does not match its expected digest")]
    DigestMismatch,
    #[error("the file changed after it was checked")]
    Changed,
    #[error("the version probe failed")]
    VersionFailed,
    #[error("the version probe did not finish in time")]
    VersionTimedOut,
    #[error("the version probe was stopped")]
    VersionStopped,
    #[error("this platform cannot launch the checked file")]
    Unsupported,
    #[error("this platform cannot name the checked file to a wrapper")]
    NoHeldFileName,
    #[error("the file has more than one name, so no one path is its own")]
    HardLinked,
    #[error("the process could not be started ({0:?})")]
    Spawn(std::io::ErrorKind),
}

/// How a child's standard stream is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pipe {
    Piped,
    Null,
    Inherit,
}

impl Pipe {
    fn stdio(self) -> Stdio {
        match self {
            Pipe::Piped => Stdio::piped(),
            Pipe::Null => Stdio::null(),
            Pipe::Inherit => Stdio::inherit(),
        }
    }
}

/// What [`Anchor::spawn`] launches with.
#[derive(Clone, Copy, Debug)]
pub struct SpawnSpec<'a> {
    pub args: &'a [&'a OsStr],
    /// `None` removes the variable.
    pub env: &'a [(&'a OsStr, Option<&'a OsStr>)],
    pub env_clear: bool,
    pub current_dir: Option<&'a Path>,
    pub stdin: Pipe,
    pub stdout: Pipe,
    pub stderr: Pipe,
    /// Held by the child: on Unix the descriptor, without `CLOEXEC` in the
    /// child only; on Windows a copy of the handle placed in that child alone.
    pub lease: Option<&'a File>,
    /// Run in place of the supplier, in its process group and with its
    /// environment, given the held-file name and then `args`.
    pub wrapper: Option<Wrapper<'a>>,
}

impl Default for SpawnSpec<'_> {
    fn default() -> Self {
        SpawnSpec { args: &[], env: &[], env_clear: false, current_dir: None, stdin: Pipe::Null, stdout: Pipe::Null, stderr: Pipe::Null, lease: None, wrapper: None }
    }
}

/// A host launch wrapper, such as `sandbox-exec`: `program` runs with `args`,
/// then the held-file name, then the supplier's arguments. The held-file name
/// names the hashed file itself, never the path it was opened by: on macOS
/// `/.vol/<dev>/<ino>`. No other platform has one yet, and there a wrapped
/// launch is [`AnchorError::NoHeldFileName`] before any process starts.
///
/// The wrapper binary is trusted by the host and lies outside the digest
/// claim: `Anchor` checks only the file it holds, and `program` is started as
/// named.
#[derive(Clone, Copy, Debug)]
pub struct Wrapper<'a> {
    pub program: &'a Path,
    pub args: &'a [&'a OsStr],
}

/// An open, hashed executable: what runs is the file it holds.
#[derive(Clone)]
pub struct Anchor {
    file: Arc<File>,
    identity: Identity,
    sha256: [u8; 32],
    /// The first bytes, so a script is told from a binary.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code, reason = "only the Linux launch reads it"))]
    script: bool,
    /// The path resolved once at `open`, through a handle that refuses writers.
    #[cfg(windows)]
    final_path: PathBuf,
}

impl std::fmt::Debug for Anchor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Anchor").field("sha256", &hex(&self.sha256)).finish_non_exhaustive()
    }
}

/// An executable anchored and probed.
#[derive(Clone, Debug)]
pub struct Probe {
    pub path: PathBuf,
    pub sha256: [u8; 32],
    /// The version output, trimmed and cut to 256 bytes.
    pub version: String,
    pub anchor: Anchor,
}

/// [`Anchor::open`], then [`Anchor::version`].
pub async fn probe(path: &Path, expected_sha256: Option<&[u8; 32]>, version_args: &[&OsStr]) -> Result<Probe, AnchorError> {
    let owned = (path.to_path_buf(), expected_sha256.copied());
    let anchor = tokio::task::spawn_blocking(move || Anchor::open(&owned.0, owned.1.as_ref())).await.map_err(|_| AnchorError::Unreadable)??;
    let version = anchor.version(version_args).await?;
    Ok(Probe { path: path.to_path_buf(), sha256: anchor.sha256(), version, anchor })
}

impl Anchor {
    /// Opens `path` once (following symlinks), requires a regular file, and
    /// hashes it from that open file. With `expected_sha256`, another digest is
    /// [`AnchorError::DigestMismatch`]. Runs nothing.
    pub fn open(path: &Path, expected_sha256: Option<&[u8; 32]>) -> Result<Anchor, AnchorError> {
        let file = platform::open(path)?;
        let meta = file.metadata().map_err(|_| AnchorError::Unreadable)?;
        if !meta.is_file() {
            return Err(AnchorError::NotRegularFile);
        }
        let identity = Identity::of(&meta);
        let (sha256, head) = digest(&file)?;
        if expected_sha256.is_some_and(|expected| *expected != sha256) {
            return Err(AnchorError::DigestMismatch);
        }
        unchanged(&file, &identity)?;
        Ok(Anchor {
            #[cfg(windows)]
            final_path: platform::final_path(&file)?,
            file: Arc::new(file),
            identity,
            sha256,
            script: head.starts_with(b"#!"),
        })
    }

    /// The SHA-256 of the file as it was opened.
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    /// The path the operating system resolves the held file to now, read from
    /// the held descriptor: the one path a deny-by-default sandbox profile
    /// must allow for a wrapped launch to run it. It is read again on each
    /// call, so a host reads it after the last move of a folder on that path
    /// and just before [`Anchor::spawn`]; a move between the two leaves the
    /// profile allowing a path that no longer names the held file, and the
    /// wrapped launch is denied. [`AnchorError::NoHeldFileName`] where no
    /// wrapped launch is possible; otherwise [`AnchorError::Changed`] as
    /// [`Anchor::spawn`] gives it (the file renamed, unlinked or written), and
    /// [`AnchorError::HardLinked`] for a file with more than one name, whose
    /// path as the sandbox sees it follows whichever name was last looked up.
    pub fn canonical_path(&self) -> Result<PathBuf, AnchorError> {
        platform::canonical_path(self)
    }

    /// Runs the file with `args` and no input; its output, trimmed and cut to 256 bytes.
    pub async fn version(&self, args: &[&OsStr]) -> Result<String, AnchorError> {
        self.version_with(args, None, std::future::pending()).await
    }

    /// [`Anchor::version`], the child holding `lease` as [`SpawnSpec::lease`]
    /// gives it. When `stop` completes first, the child is stopped and reaped
    /// before this returns [`AnchorError::VersionStopped`]. Dropped while it
    /// runs, the child is stopped and reaped by its supervisor.
    pub async fn version_with(&self, args: &[&OsStr], lease: Option<&File>, stop: impl Future<Output = ()>) -> Result<String, AnchorError> {
        self.version_within(args, lease, VERSION_TIMEOUT, stop).await
    }

    pub(crate) async fn version_within(&self, args: &[&OsStr], lease: Option<&File>, limit: Duration, stop: impl Future<Output = ()>) -> Result<String, AnchorError> {
        let spec = SpawnSpec { args, stdout: Pipe::Piped, lease, ..SpawnSpec::default() };
        let mut child = self.spawn(&spec)?;
        let mut stdout = child.stdout.take().ok_or(AnchorError::VersionFailed)?;
        let supplier = child.stop_handle();
        let mut stop = pin!(stop);
        let end = {
            let mut work = pin!(async {
                let mut out = Vec::with_capacity(VERSION_READ as usize);
                let read = (&mut stdout).take(VERSION_READ).read_to_end(&mut out).await;
                drop(stdout);
                (read, supplier.exited().await, out)
            });
            let mut limit = pin!(tokio::time::sleep(limit));
            std::future::poll_fn(|cx| {
                if let Poll::Ready(done) = work.as_mut().poll(cx) {
                    return Poll::Ready(Ok(done));
                }
                if stop.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Err(AnchorError::VersionStopped));
                }
                limit.as_mut().poll(cx).map(|()| Err(AnchorError::VersionTimedOut))
            })
            .await
        };
        let (read, exit, out) = match end {
            Ok(done) => done,
            Err(error) => {
                supplier.stop();
                supplier.exited().await;
                return Err(error);
            }
        };
        if read.is_err() || !exit.success() {
            return Err(AnchorError::VersionFailed);
        }
        let text = String::from_utf8_lossy(&out);
        let text = text.trim();
        if text.is_empty() {
            return Err(AnchorError::VersionFailed);
        }
        Ok(text[..text.floor_char_boundary(VERSION_KEEP)].trim_end().to_string())
    }

    /// The launcher seam: launches the held file in a process group of its
    /// own, under a supervisor. Immediately before creating the child it
    /// checks the file's identity again ([`AnchorError::Changed`] on any
    /// difference), and it never looks the original path up again. With a
    /// [`Wrapper`], the wrapper is what starts, and runs the held file by its
    /// held-file name; the group is the same. Where there is no held-file
    /// name, a wrapped launch is [`AnchorError::NoHeldFileName`] whatever
    /// else holds. The supervisor keeps the held file open until the child
    /// has been reaped, so the inode a wrapper runs by name is not freed and
    /// its number given to another file while the child may still run it.
    pub fn spawn(&self, spec: &SpawnSpec) -> Result<SupervisedChild, AnchorError> {
        spec.wrapper.map(|_| platform::wrappable()).transpose()?;
        unchanged(&self.file, &self.identity)?;
        // Where a wrapper may run, what the platform launches names the held file itself.
        let program = platform::program(self)?;
        let mut command = match spec.wrapper {
            None => Command::new(program),
            Some(wrapper) => {
                let mut command = Command::new(wrapper.program);
                command.args(wrapper.args).arg(program);
                command
            }
        };
        command.args(spec.args);
        if spec.env_clear {
            command.env_clear();
        }
        for (key, value) in spec.env {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        if let Some(dir) = spec.current_dir {
            command.current_dir(dir);
        }
        command.stdin(spec.stdin.stdio()).stdout(spec.stdout.stdio()).stderr(spec.stderr.stdio());
        supervisor::launch(command, spec.lease, self.file.clone())
    }
}

/// The held file's metadata, when it is as it was when `identity` was read; otherwise [`AnchorError::Changed`].
fn unchanged(file: &File, identity: &Identity) -> Result<std::fs::Metadata, AnchorError> {
    file.metadata().ok().filter(|meta| Identity::of(meta) == *identity).ok_or(AnchorError::Changed)
}

/// The SHA-256 of everything `file` reads, and its first two bytes.
fn digest(mut file: impl Read) -> Result<([u8; 32], [u8; 2]), AnchorError> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut head = [0u8; 2];
    let mut total = 0usize;
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(AnchorError::Unreadable),
        };
        for (i, b) in buf[..n].iter().enumerate().take(2usize.saturating_sub(total)) {
            head[total + i] = *b;
        }
        total += n;
        hasher.update(&buf[..n]);
    }
    Ok((hasher.finalize().into(), head))
}

/// Lower-case hex of a digest.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A digest from 64 hex characters.
pub fn parse_sha256(text: &str) -> Option<[u8; 32]> {
    let text = text.trim();
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(unix)]
#[path = "probe_unix.rs"]
mod platform;
// `mutants::skip` is never applied: the mutation run reads it as written, and cannot build Windows code.
#[cfg(windows)]
#[cfg_attr(false, mutants::skip)]
#[path = "probe_windows.rs"]
mod platform;

/// The path ends in `.exe`, in any case.
#[cfg_attr(not(windows), allow(dead_code, reason = "only the Windows launch calls it"))]
fn names_an_exe(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.len() > 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".exe")
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;

/// Windows launches only a final path naming an `.exe`: anything else is
/// completed or interpreted by process creation, so it is not the anchored file.
#[test]
fn only_an_exe_is_launched_on_windows() {
    assert!(names_an_exe(Path::new(r"\\?\Volume{0}\tools\codex.EXE")));
    assert!(names_an_exe(Path::new("claude.exe")));
    for other in ["codex", "run.bat", "run.cmd", "tool.exe.txt", ".exe"] {
        assert!(!names_an_exe(Path::new(other)), "{other}");
    }
}
