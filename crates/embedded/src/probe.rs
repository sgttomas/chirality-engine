//! The shared executable probe and launch anchor (`docs/embedding.md`, Step 3).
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
use std::process::Stdio;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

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
}

impl Default for SpawnSpec<'_> {
    fn default() -> Self {
        SpawnSpec { args: &[], env: &[], env_clear: false, current_dir: None, stdin: Pipe::Null, stdout: Pipe::Null, stderr: Pipe::Null, lease: None }
    }
}

/// An open, hashed executable: what runs is the file it holds.
#[derive(Clone)]
pub struct Anchor {
    file: Arc<File>,
    identity: Identity,
    sha256: [u8; 32],
    /// The first bytes, so a script is told from a binary.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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
        let now = Identity::of(&file.metadata().map_err(|_| AnchorError::Unreadable)?);
        if now != identity {
            return Err(AnchorError::Changed);
        }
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

    /// Runs the file with `args` and no input; its output, trimmed and cut to 256 bytes.
    pub async fn version(&self, args: &[&OsStr]) -> Result<String, AnchorError> {
        self.version_with(args, None, std::future::pending()).await
    }

    /// [`Anchor::version`], the child holding `lease` as [`SpawnSpec::lease`]
    /// gives it. When `stop` completes first, the child is killed and reaped
    /// before this returns [`AnchorError::VersionStopped`]. Dropped while it
    /// runs, the child is killed and reaped in the background.
    pub async fn version_with(&self, args: &[&OsStr], lease: Option<&File>, stop: impl Future<Output = ()>) -> Result<String, AnchorError> {
        self.version_within(args, lease, VERSION_TIMEOUT, stop).await
    }

    pub(crate) async fn version_within(&self, args: &[&OsStr], lease: Option<&File>, limit: Duration, stop: impl Future<Output = ()>) -> Result<String, AnchorError> {
        let spec = SpawnSpec { args, stdout: Pipe::Piped, lease, ..SpawnSpec::default() };
        let mut child = Reaping(Some(self.spawn(&spec)?));
        let running = child.0.as_mut().ok_or(AnchorError::VersionFailed)?;
        let mut stdout = running.stdout.take().ok_or(AnchorError::VersionFailed)?;
        let mut stop = pin!(stop);
        let end = {
            let mut work = pin!(async move {
                let mut out = Vec::with_capacity(VERSION_READ as usize);
                let read = (&mut stdout).take(VERSION_READ).read_to_end(&mut out).await;
                drop(stdout);
                let status = running.wait().await;
                (read, status, out)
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
        let (read, status, out) = match end {
            Ok(done) => done,
            Err(error) => {
                if let Some(mut running) = child.0.take() {
                    let _ = running.start_kill();
                    let _ = running.wait().await;
                }
                return Err(error);
            }
        };
        if read.is_err() || !status.is_ok_and(|s| s.success()) {
            return Err(AnchorError::VersionFailed);
        }
        let text = String::from_utf8_lossy(&out);
        let text = text.trim();
        if text.is_empty() {
            return Err(AnchorError::VersionFailed);
        }
        let mut end = text.len().min(VERSION_KEEP);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Ok(text[..end].trim_end().to_string())
    }

    /// Launches the held file. Immediately before creating the child it checks
    /// the file's identity again ([`AnchorError::Changed`] on any difference),
    /// and it never looks the original path up again. The child is killed if
    /// its handle is dropped.
    pub fn spawn(&self, spec: &SpawnSpec) -> Result<Child, AnchorError> {
        let now = Identity::of(&self.file.metadata().map_err(|_| AnchorError::Changed)?);
        if now != self.identity {
            return Err(AnchorError::Changed);
        }
        let program = platform::program(self)?;
        let mut command = Command::new(&program);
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
        command.stdin(spec.stdin.stdio()).stdout(spec.stdout.stdio()).stderr(spec.stderr.stdio()).kill_on_drop(true);
        platform::spawn(command, spec.lease)
    }
}

/// A version probe's child: one still running when this is dropped is killed
/// and reaped in the background, never left behind.
struct Reaping(Option<Child>);

impl Drop for Reaping {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else { return };
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        let _ = child.start_kill();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = child.wait().await;
            });
        }
    }
}

fn digest(mut file: &File) -> Result<([u8; 32], [u8; 2]), AnchorError> {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    mode: u32,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

#[cfg(unix)]
impl Identity {
    fn of(meta: &std::fs::Metadata) -> Identity {
        use std::os::unix::fs::MetadataExt;
        Identity {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.size(),
            mode: meta.mode(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    size: u64,
    written: u64,
    attributes: u32,
}

#[cfg(windows)]
impl Identity {
    fn of(meta: &std::fs::Metadata) -> Identity {
        use std::os::windows::fs::MetadataExt;
        Identity { size: meta.file_size(), written: meta.last_write_time(), attributes: meta.file_attributes() }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;

    pub fn open(path: &Path) -> Result<File, AnchorError> {
        // Non-blocking, so a FIFO is opened (and refused as not a regular file) rather than waited on.
        std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(|_| AnchorError::Unreadable)
    }

    /// Darwin's volume file system resolves the inode the anchor holds, not a name.
    #[cfg(target_os = "macos")]
    pub fn program(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
        use std::os::unix::fs::MetadataExt;
        let path = PathBuf::from(format!("/.vol/{}/{}", anchor.identity.dev, anchor.identity.ino));
        match std::fs::metadata(&path) {
            Ok(meta) if meta.dev() == anchor.identity.dev && meta.ino() == anchor.identity.ino => Ok(path),
            _ => Err(AnchorError::Unsupported),
        }
    }

    /// The held descriptor, so no path is resolved at `execve`. The kernel runs a
    /// script from a descriptor only through a path the interpreter opens again,
    /// so a script is refused before any process is created.
    #[cfg(target_os = "linux")]
    pub fn program(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
        if anchor.script {
            return Err(AnchorError::Unsupported);
        }
        let path = PathBuf::from(format!("/proc/self/fd/{}", anchor.file.as_raw_fd()));
        if std::fs::symlink_metadata(&path).is_err() {
            return Err(AnchorError::Unsupported);
        }
        Ok(path)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn program(_: &Anchor) -> Result<PathBuf, AnchorError> {
        Err(AnchorError::Unsupported)
    }

    pub fn spawn(mut command: Command, lease: Option<&File>) -> Result<Child, AnchorError> {
        if let Some(lease) = lease {
            let fd = lease.as_raw_fd();
            // In the child only, after fork: the parent's descriptor keeps `CLOEXEC`.
            unsafe {
                command.pre_exec(move || {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        command.spawn().map_err(|e| AnchorError::Spawn(e.kind()))
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_GUID};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
    use windows_sys::Win32::System::Threading::{CREATE_SUSPENDED, GetCurrentProcess, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME, WaitForSingleObject};

    /// Shared for reading only: while the handle is held, no one can open the file
    /// to write, rename or delete it.
    pub fn open(path: &Path) -> Result<File, AnchorError> {
        std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).map_err(|_| match std::fs::metadata(path) {
            Ok(meta) if !meta.is_file() => AnchorError::NotRegularFile,
            _ => AnchorError::Unreadable,
        })
    }

    /// The final path in the volume GUID namespace, resolved once, so a drive
    /// letter mapped again later changes nothing.
    pub fn final_path(file: &File) -> Result<PathBuf, AnchorError> {
        let handle = file.as_raw_handle() as HANDLE;
        let mut buf = vec![0u16; 512];
        loop {
            let n = unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, FILE_NAME_NORMALIZED | VOLUME_NAME_GUID) } as usize;
            if n == 0 {
                return Err(AnchorError::Unsupported);
            }
            if n < buf.len() {
                return Ok(PathBuf::from(OsString::from_wide(&buf[..n])));
            }
            buf.resize(n + 1, 0);
        }
    }

    /// The final path, only when it names an `.exe`: Rust's process creation
    /// completes a name without one and runs a batch file through `cmd.exe`,
    /// either of which would run something other than the anchored file.
    pub fn program(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
        if !names_an_exe(&anchor.final_path) {
            return Err(AnchorError::Unsupported);
        }
        Ok(anchor.final_path.clone())
    }

    /// Nothing is made inheritable. With a lease, the child is created
    /// suspended, a copy of the lease handle is placed in it alone, and only
    /// then is it resumed: it runs no instruction without its lease, and no
    /// other child created meanwhile can take one. A child that cannot be
    /// given its lease or resumed is ended and waited for, having run nothing.
    pub fn spawn(mut command: Command, lease: Option<&File>) -> Result<Child, AnchorError> {
        let Some(lease) = lease else {
            return command.spawn().map_err(|e| AnchorError::Spawn(e.kind()));
        };
        command.creation_flags(CREATE_SUSPENDED);
        let mut child = command.spawn().map_err(|e| AnchorError::Spawn(e.kind()))?;
        if let Err(kind) = hand_over(&child, lease).and_then(|()| resume(&child)) {
            let _ = child.start_kill();
            if let Some(process) = child.raw_handle() {
                unsafe { WaitForSingleObject(process as HANDLE, 5000) };
            }
            return Err(AnchorError::Spawn(kind));
        }
        Ok(child)
    }

    fn last_error() -> std::io::ErrorKind {
        std::io::Error::last_os_error().kind()
    }

    /// Duplicates the lease handle into the (suspended) child, not inheritable.
    fn hand_over(child: &Child, lease: &File) -> Result<(), std::io::ErrorKind> {
        let process = child.raw_handle().ok_or(std::io::ErrorKind::Other)? as HANDLE;
        let mut copy: HANDLE = std::ptr::null_mut();
        let me = unsafe { GetCurrentProcess() };
        let ok = unsafe { DuplicateHandle(me, lease.as_raw_handle() as HANDLE, process, &mut copy, 0, 0, DUPLICATE_SAME_ACCESS) };
        if ok == 0 { Err(last_error()) } else { Ok(()) }
    }

    /// Resumes each thread of the child, found by its process id.
    fn resume(child: &Child) -> Result<(), std::io::ErrorKind> {
        let pid = child.id().ok_or(std::io::ErrorKind::Other)?;
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let (mut resumed, mut failed) = (0usize, None);
        let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if thread.is_null() {
                    failed = Some(last_error());
                } else {
                    if unsafe { ResumeThread(thread) } == u32::MAX {
                        failed = Some(last_error());
                    } else {
                        resumed += 1;
                    }
                    unsafe { CloseHandle(thread) };
                }
            }
            more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
        }
        unsafe { CloseHandle(snapshot) };
        match failed {
            Some(kind) => Err(kind),
            None if resumed == 0 => Err(std::io::ErrorKind::NotFound),
            None => Ok(()),
        }
    }
}

/// The path ends in `.exe`, in any case.
#[cfg_attr(not(windows), allow(dead_code))]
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
