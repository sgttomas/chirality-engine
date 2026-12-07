//! Windows: the anchor holds a handle opened with `FILE_SHARE_READ` only, and
//! what runs is the final path that handle resolves to
//! (`docs/embedding.md`, Step 3).

use std::ffi::OsString;
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_GUID};

use super::{Anchor, AnchorError, names_an_exe};

/// What the held handle says of the file; a write changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    size: u64,
    written: u64,
    attributes: u32,
}

impl Identity {
    pub fn of(meta: &std::fs::Metadata) -> Identity {
        Identity { size: meta.file_size(), written: meta.last_write_time(), attributes: meta.file_attributes() }
    }
}

/// Shared for reading only: while the handle is held, no one can open the file
/// to write, rename or delete it.
pub(super) fn open(path: &Path) -> Result<File, AnchorError> {
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).map_err(|_| match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => AnchorError::NotRegularFile,
        _ => AnchorError::Unreadable,
    })
}

/// The final path in the volume GUID namespace, resolved once, so a drive
/// letter mapped again later changes nothing.
pub(super) fn final_path(file: &File) -> Result<PathBuf, AnchorError> {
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
pub(super) fn program(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
    if !names_an_exe(&anchor.final_path) {
        return Err(AnchorError::Unsupported);
    }
    Ok(anchor.final_path.clone())
}

/// No held-file name: a wrapper given the final path would open it again.
pub(super) fn held_name(_: &Anchor) -> Result<PathBuf, AnchorError> {
    Err(AnchorError::NoHeldFileName)
}

pub(super) fn canonical_path(_: &Anchor) -> Result<PathBuf, AnchorError> {
    Err(AnchorError::NoHeldFileName)
}
