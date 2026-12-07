//! The tool plane's bearer reaches a supplier only through its request or its
//! input, never a file: a run's whole scratch folder (the supplier's profile or
//! home, the project, the temporary folder, the engine's state) is searched for
//! each bearer the run issued, after each step of the run.

use std::io::ErrorKind;
use std::path::Path;

/// Fails if any file under `root` holds the token of any of `bearers`, or
/// cannot be read. Only a file or folder that went away while it was searched
/// (a supplier's temporary file) is passed over; sockets and other entries
/// that hold no bytes are not files.
pub fn assert_off_disk(root: &Path, bearers: &[String], step: &str) {
    let mut stack = vec![root.to_path_buf()];
    let mut files = 0;
    let gone = |e: &std::io::Error| e.kind() == ErrorKind::NotFound;
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if gone(&e) => continue,
            Err(e) => panic!("after {step}: {} cannot be listed: {e}", dir.display()),
        };
        for entry in entries {
            let entry = entry.unwrap_or_else(|e| panic!("after {step}: an entry of {} cannot be read: {e}", dir.display()));
            let path = entry.path();
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(e) if gone(&e) => continue,
                Err(e) => panic!("after {step}: {} cannot be read: {e}", path.display()),
            };
            if kind.is_dir() {
                stack.push(path);
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) if gone(&e) => continue,
                Err(e) => panic!("after {step}: {} cannot be read: {e}", path.display()),
            };
            files += 1;
            for bearer in bearers {
                let token = bearer.strip_prefix("Bearer ").expect("a bearer");
                assert!(!bytes.windows(token.len()).any(|w| w == token.as_bytes()), "after {step}: {} holds a bearer", path.display());
            }
        }
    }
    assert!(files > 0 && !bearers.is_empty(), "after {step}: nothing was searched");
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("chirality-off-disk-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("deep")).unwrap();
        std::fs::write(root.join("deep/settings.json"), "{}").unwrap();
        root
    }

    const BEARER: &str = "Bearer 0123456789abcdef0123456789abcdef";

    #[test]
    fn a_bearer_in_any_file_is_found() {
        let root = scratch("found");
        let bearer = BEARER.to_string();
        std::os::unix::fs::symlink(root.join("deep/settings.json"), root.join("link")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(root.join("deep/s.sock")).unwrap();
        assert_off_disk(&root, std::slice::from_ref(&bearer), "start");
        std::fs::write(root.join("deep/kept.json"), format!("{{\"h\": \"{bearer}\"}}")).unwrap();
        let found = std::panic::catch_unwind(|| assert_off_disk(&root, std::slice::from_ref(&bearer), "start"));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(found.is_err());
    }

    #[test]
    fn a_file_or_folder_that_cannot_be_read_fails_the_search() {
        let bearer = BEARER.to_string();
        let root = scratch("unreadable");
        let locked = root.join("deep/locked.json");
        std::fs::write(&locked, "{}").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let failed = std::panic::catch_unwind(|| assert_off_disk(&root, std::slice::from_ref(&bearer), "close"));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(failed.is_err(), "an unreadable file is never passed over");
        std::fs::remove_file(&locked).unwrap();
        std::fs::set_permissions(root.join("deep"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let failed = std::panic::catch_unwind(|| assert_off_disk(&root, std::slice::from_ref(&bearer), "close"));
        std::fs::set_permissions(root.join("deep"), std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(failed.is_err(), "nor an unreadable folder");
        let empty = std::panic::catch_unwind(|| assert_off_disk(&std::env::temp_dir().join("chirality-off-disk-none"), std::slice::from_ref(&bearer), "close"));
        assert!(empty.is_err(), "a folder that is not there holds nothing to search");
    }
}
