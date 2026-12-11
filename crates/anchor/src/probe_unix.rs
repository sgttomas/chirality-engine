//! Unix: the anchor holds a descriptor, and what runs is the inode behind it
//! (`docs/embedding.md`, Verified launch).

use std::fs::File;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::{Anchor, AnchorError};

/// What `fstat` says of the held file; any write changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    mode: u32,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Identity {
    pub fn of(meta: &std::fs::Metadata) -> Identity {
        Identity {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.size(),
            mode: meta.mode(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        }
    }

    /// Whether `path` resolves to the inode this names.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only the macOS launch asks"))]
    pub fn is_at(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|meta| meta.dev() == self.dev && meta.ino() == self.ino)
    }
}

pub(super) fn open(path: &Path) -> Result<File, AnchorError> {
    // Non-blocking, so a FIFO is opened (and refused as not a regular file) rather than waited on.
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(|_| AnchorError::Unreadable)
}

/// Darwin's volume file system resolves the inode the anchor holds, not a name.
/// (Below, `mutants::skip` is never applied: the mutation run reads it as
/// written, and builds for macOS only.)
#[cfg(target_os = "macos")]
pub(super) fn program(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
    let path = PathBuf::from(format!("/.vol/{}/{}", anchor.identity.dev, anchor.identity.ino));
    if anchor.identity.is_at(&path) { Ok(path) } else { Err(AnchorError::Unsupported) }
}

/// The held descriptor, so no path is resolved at `execve`. The kernel runs a
/// script from a descriptor only through a path the interpreter opens again,
/// so a script is refused before any process is created.
#[cfg(target_os = "linux")]
#[cfg_attr(false, mutants::skip)]
pub(super) fn program(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
    use std::os::unix::io::AsRawFd;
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
#[cfg_attr(false, mutants::skip)]
pub(super) fn program(_: &Anchor) -> Result<PathBuf, AnchorError> {
    Err(AnchorError::Unsupported)
}

/// A wrapper may run the held file: the held-file name is the `/.vol` name
/// [`program`] gives.
#[cfg(target_os = "macos")]
pub(super) fn wrappable() -> Result<(), AnchorError> {
    Ok(())
}

/// The path the held descriptor resolves to (`F_GETPATH`). The identity is
/// checked after it is read: a file unlinked or renamed keeps the name it had,
/// which another file may have taken, and either changes its ctime. A file
/// with another name has none of its own: executed through `/.vol`, it is
/// checked by whichever name the kernel last looked it up by.
#[cfg(target_os = "macos")]
pub(super) fn canonical_path(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: `F_GETPATH` writes at most `PATH_MAX` bytes, a terminating NUL included, into `buf`.
    let read = unsafe { libc::fcntl(anchor.file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == 0;
    if super::unchanged(&anchor.file, &anchor.identity)?.nlink() > 1 {
        return Err(AnchorError::HardLinked);
    }
    let path = PathBuf::from(OsStr::from_bytes(buf.split(|b| *b == 0).next().unwrap_or_default()));
    read.then_some(path).ok_or(AnchorError::Unsupported)
}

/// No held-file name: Linux's `/proc/self/fd` names the descriptor in the
/// process that reads it, which a wrapper is not.
#[cfg(not(target_os = "macos"))]
#[cfg_attr(false, mutants::skip)]
pub(super) fn wrappable() -> Result<(), AnchorError> {
    Err(AnchorError::NoHeldFileName)
}

#[cfg(not(target_os = "macos"))]
#[cfg_attr(false, mutants::skip)]
pub(super) fn canonical_path(_: &Anchor) -> Result<PathBuf, AnchorError> {
    Err(AnchorError::NoHeldFileName)
}
