//! Unix: the anchor holds a descriptor, and what runs is the inode behind it
//! (`docs/embedding.md`, Step 3).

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
