//! Unpacks a verified `.tar.gz` into a staging folder, writing only regular
//! files and folders inside it. An entry with `..`, an absolute path, a link
//! that leads outside the folder, or any other kind of entry (a device, a
//! FIFO) fails the whole unpacking. A link to a file unpacked before it,
//! inside the folder, is written as a copy of that file.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use tar::EntryType;

/// No release unpacks to more than this, or has more entries.
const MAX_BYTES: u64 = 8 << 30;
const MAX_ENTRIES: usize = 100_000;

/// Unpacks `archive` into `root`, which exists and is empty.
pub(crate) fn unpack(archive: &Path, root: &Path) -> Result<(), String> {
    let unreadable = |_| "The download could not be unpacked.".to_string();
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive).map_err(unreadable)?));
    // Each regular file written, by its path in the archive, with whether it is executable.
    let mut written: HashMap<PathBuf, bool> = HashMap::new();
    let (mut bytes, mut count) = (0u64, 0usize);
    for entry in archive.entries().map_err(unreadable)? {
        let mut entry = entry.map_err(unreadable)?;
        count += 1;
        if count > MAX_ENTRIES {
            return Err("The download has too many files.".into());
        }
        let path = inside(&entry.path().map_err(unreadable)?, Path::new(""))?;
        let kind = entry.header().entry_type();
        if path.as_os_str().is_empty() {
            if kind.is_dir() {
                continue; // The archive's own root, `./`.
            }
            return Err(refused());
        }
        let dest = root.join(&path);
        match kind {
            EntryType::Directory => std::fs::create_dir_all(&dest).map_err(unreadable)?,
            EntryType::Regular | EntryType::Continuous => {
                let executable = entry.header().mode().map_err(unreadable)? & 0o111 != 0;
                let mut file = create(&dest, executable)?;
                let limit = MAX_BYTES - bytes;
                let copied = std::io::copy(&mut (&mut entry).take(limit + 1), &mut file).map_err(unreadable)?;
                if copied > limit {
                    return Err("The download unpacks to more than a release can be.".into());
                }
                bytes += copied;
                written.insert(path, executable);
            }
            EntryType::Symlink | EntryType::Link => {
                let target = entry.link_name().map_err(unreadable)?.ok_or_else(refused)?;
                // A hard link names a path in the archive; a symbolic one, a path from its own folder.
                let from = if kind == EntryType::Link { Path::new("") } else { path.parent().unwrap_or(Path::new("")) };
                let source = inside(&target, from)?;
                let Some(&executable) = written.get(&source) else { return Err(refused()) };
                let mut file = create(&dest, executable)?;
                std::io::copy(&mut File::open(root.join(&source)).map_err(unreadable)?, &mut file).map_err(unreadable)?;
            }
            EntryType::XGlobalHeader => {}
            _ => return Err(refused()),
        }
    }
    Ok(())
}

pub(crate) fn refused() -> String {
    "The download holds an entry the engine does not unpack.".into()
}

/// A new regular file, private to the user while it is staged (executable or not).
fn create(dest: &Path, executable: bool) -> Result<File, String> {
    let failed = |_| "The download could not be unpacked.".to_string();
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if executable { 0o700 } else { 0o600 });
    #[cfg(not(unix))]
    let _ = executable;
    options.open(dest).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { "The download lists a file twice.".to_string() } else { failed(e) })
}

/// `path` taken from folder `from` (both inside the root), as a path inside the
/// root of plain components; refused when it is absolute or leads outside.
fn inside(path: &Path, from: &Path) -> Result<PathBuf, String> {
    let mut parts: Vec<OsString> = from.components().map(|c| c.as_os_str().to_os_string()).collect();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop().ok_or_else(refused)?;
            }
            Component::RootDir | Component::Prefix(_) => return Err(refused()),
        }
    }
    Ok(parts.iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_the_folder() {
        assert_eq!(inside(Path::new("./bin/codex"), Path::new("")).unwrap(), PathBuf::from("bin/codex"));
        assert_eq!(inside(Path::new("../rg"), Path::new("bin")).unwrap(), PathBuf::from("rg"));
        assert!(inside(Path::new("../x"), Path::new("")).is_err());
        assert!(inside(Path::new("a/../../x"), Path::new("")).is_err());
        assert!(inside(Path::new("/etc/passwd"), Path::new("")).is_err());
    }
}
