//! What the installs' tests, and the engine's, set up a shared folder with:
//! a scratch folder, and managed versions written as the installs write them.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(unix)]
#[path = "../../../engine/src/testkit/script_exe.rs"]
mod script_exe;

static N: AtomicUsize = AtomicUsize::new(0);

pub struct Scratch(pub PathBuf);

impl Scratch {
    #[allow(clippy::new_without_default, reason = "each scratch folder is a new one on disk, never a default value")]
    pub fn new() -> Scratch {
        let dir = std::env::temp_dir().join(format!("chirality-install-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir.canonicalize().unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the tests do to the shared folder's files, as the installs do it.
pub mod folder {
    use std::fs::File;
    use std::path::Path;

    use tokio::sync::watch;

    pub use crate::folder::Unlocked;

    /// The most `.verified.json` may hold.
    pub const MAX_VERIFIED_BYTES: u64 = crate::folder::MAX_VERIFIED_BYTES;

    /// `.lock`, held exclusively while the file lives.
    pub fn lock(folder: &Path, create: bool, stop: &watch::Receiver<bool>) -> Result<File, Unlocked> {
        crate::folder::lock(folder, create, stop)
    }

    /// `<version>/.in-use`, locked shared: the version's lease.
    pub fn lease(version_dir: &Path) -> Option<File> {
        crate::folder::lease(version_dir)
    }

    /// Gives the owner write access again.
    pub fn unseal(root: &Path) -> std::io::Result<()> {
        crate::folder::unseal(root)
    }

    /// Removes a folder whatever its permissions.
    pub fn remove(dir: &Path) -> std::io::Result<()> {
        crate::folder::remove(dir)
    }
}

/// Each harness's release target.
pub mod install {
    use crate::api::Harness;

    /// This platform's release target for a harness; `None` off them.
    pub fn target(harness: Harness) -> Option<&'static str> {
        crate::install::target(harness)
    }
}

#[cfg(unix)]
pub mod managed {
    use std::path::{Path, PathBuf};

    use chirality_engine_anchor::hex;

    use crate::api::*;
    use crate::folder::{ActiveFile, Entry, Verified, VerifiedFile};
    use crate::install::folder_name;

    pub fn script(path: &Path, body: &str) {
        super::script_exe::script_exe(path, body);
    }

    pub fn sha(path: &Path) -> String {
        use sha2::Digest;
        hex(&sha2::Sha256::digest(std::fs::read(path).unwrap()))
    }

    /// Where the executable [`install`] makes for `harness` `version` marks that it ran.
    pub fn started(dir: &Path, harness: Harness, version: &str) -> PathBuf {
        dir.join(".tools").join(folder_name(harness)).join(version).join("started")
    }

    /// Where the executable [`install`] makes for `harness` `version` records
    /// each time it is run, its version probe included.
    pub fn runs(dir: &Path, harness: Harness, version: &str) -> PathBuf {
        dir.join(".tools").join(folder_name(harness)).join(version).join("runs")
    }

    /// A managed version of `harness` in `<dir>/<harness>/<version>/`, active, with `previous` named;
    /// Codex's with its `.verified.json`. The version folder holds only the
    /// executable, `.in-use` and that list: the script it runs, and its
    /// [`runs`] and [`started`] marks, are kept outside it.
    pub fn install(dir: &Path, harness: Harness, version: &str, prints: &str, previous: Option<&str>) -> PathBuf {
        let folder = dir.join(folder_name(harness));
        let exe = folder.join(version).join("bin/tool");
        let source = dir.join(".tools").join(folder_name(harness)).join(version).join("tool");
        let body = format!("echo \"$*\" >> '{}'\ntest \"$1\" = --version && {{ echo '{prints}'; exit 0; }}\ntouch '{}'", runs(dir, harness, version).display(), started(dir, harness, version).display());
        script(&source, &body);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::copy(&source, &exe).unwrap();
        std::fs::write(folder.join(version).join(".in-use"), b"").unwrap();
        let entry = |v: &str| Entry { version: v.into(), executable: "bin/tool".into(), sha256: sha(&exe) };
        let file = ActiveFile { active: entry(version), previous: previous.map(entry) };
        std::fs::write(folder.join("active.json"), serde_json::to_vec(&file).unwrap()).unwrap();
        if harness == Harness::Codex {
            verified(&folder.join(version), &["bin/tool"]);
        }
        exe
    }

    /// Writes `.verified.json` listing `files` with their digests now.
    pub fn verified(version: &Path, files: &[&str]) {
        let files = files.iter().map(|f| VerifiedFile { path: (*f).into(), sha256: sha(&version.join(f)) }).collect();
        std::fs::write(version.join(".verified.json"), serde_json::to_vec(&Verified { files }).unwrap()).unwrap();
    }

    pub fn config(dir: &Path) -> HarnessesConfig {
        HarnessesConfig { managed_dir: Some(dir.to_path_buf()), ..HarnessesConfig::default() }
    }
}
