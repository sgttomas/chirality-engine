//! The tool plane's bearer reaches a supplier only through its request or its
//! input, never a file: a run's whole scratch folder (the supplier's profile or
//! home, the project, the temporary folder, the engine's state) is searched for
//! each bearer the run issued, after the supplier has closed.

use std::path::Path;

/// Fails if any file under `root` holds the token of any of `bearers`.
pub fn assert_off_disk(root: &Path, bearers: &[String]) {
    let mut stack = vec![root.to_path_buf()];
    let mut files = 0;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() && !path.is_symlink() {
                stack.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                files += 1;
                for bearer in bearers {
                    let token = bearer.strip_prefix("Bearer ").expect("a bearer");
                    assert!(!bytes.windows(token.len()).any(|w| w == token.as_bytes()), "{} holds a bearer", path.display());
                }
            }
        }
    }
    assert!(files > 0 && !bearers.is_empty(), "nothing was searched");
}

#[test]
fn a_bearer_in_any_file_is_found() {
    let root = std::env::temp_dir().join(format!("chirality-off-disk-{}", std::process::id()));
    std::fs::create_dir_all(root.join("deep")).unwrap();
    std::fs::write(root.join("deep/settings.json"), "{}").unwrap();
    let bearer = "Bearer 0123456789abcdef0123456789abcdef".to_string();
    assert_off_disk(&root, std::slice::from_ref(&bearer));
    std::fs::write(root.join("deep/kept.json"), format!("{{\"h\": \"{bearer}\"}}")).unwrap();
    let found = std::panic::catch_unwind(|| assert_off_disk(&root, std::slice::from_ref(&bearer)));
    std::fs::remove_dir_all(&root).unwrap();
    assert!(found.is_err());
}
