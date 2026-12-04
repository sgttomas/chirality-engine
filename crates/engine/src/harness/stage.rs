//! A release being prepared beside the active version: its private staging
//! folder, locked by its `.owner`, and the release made from the verified
//! download (`docs/harnesses.md`, Install and update, steps 2 and 4).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::Digest as _;

use super::channel::{Package, Release};
use super::extract::unpack;
use super::folder::{Entry, Verified, VerifiedFile, files_in, remove, seal};
use crate::api::Harness;
use crate::embedded::probe::hex;

/// `<harness>/.staging-<random>/`, private to the user, with its `.owner` locked.
pub(crate) struct Staging {
    pub dir: PathBuf,
    owner: Option<File>,
}

impl Staging {
    /// A new staging folder in `folder` (made if missing).
    pub fn create(folder: &Path) -> Result<Staging, String> {
        let failed = |_| "The download could not be prepared.".to_string();
        std::fs::create_dir_all(folder).map_err(failed)?;
        let dir = folder.join(format!(".staging-{}", uuid::Uuid::new_v4().simple()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir).map_err(failed)?;
        let owner = File::create(dir.join(".owner")).map_err(failed)?;
        owner.try_lock().map_err(|_| "The download could not be prepared.".to_string())?;
        Ok(Staging { dir, owner: Some(owner) })
    }

    /// Where the download is written.
    pub fn download(&self) -> PathBuf {
        self.dir.join(".download")
    }

    /// Lets go of `.owner` before the folder becomes a version (under `.lock`, so no one else cleans it).
    pub fn release_owner(&mut self) {
        let _ = std::fs::remove_file(self.dir.join(".owner"));
        self.owner.take();
    }

    /// Removes the folder.
    pub fn discard(mut self) {
        let _ = remove(&self.dir);
        self.owner.take();
    }
}

/// What a prepared release is: its `active.json` entry, with the derived
/// executable digest, and Codex's file list.
pub(crate) struct Prepared {
    pub entry: Entry,
    pub digest: [u8; 32],
    pub verified: Option<Verified>,
}

/// Makes the release from the verified download in `staging`: unpacked or
/// copied, the executable's own SHA-256 derived, Codex's `.verified.json`
/// written, the empty `.in-use` made, and everything read-only but the staging
/// folder itself and its `.owner`.
pub(crate) fn prepare(harness: Harness, staging: &Staging, release: &Release) -> Result<Prepared, String> {
    let dir = &staging.dir;
    let failed = |_| "The download could not be unpacked.".to_string();
    let download = staging.download();
    match &release.package {
        Package::CodexArchive => unpack(&download, dir)?,
        Package::AgyArchive => {
            let unpacked = dir.join(".unpacked");
            std::fs::create_dir(&unpacked).map_err(failed)?;
            unpack(&download, &unpacked)?;
            let binary = unpacked.join("antigravity");
            if !std::fs::symlink_metadata(&binary).is_ok_and(|m| m.is_file()) {
                return Err("The download does not hold the Antigravity executable.".into());
            }
            std::fs::rename(&binary, dir.join("agy")).map_err(failed)?;
            remove(&unpacked).map_err(failed)?;
        }
        Package::Executable(name) => std::fs::rename(&download, dir.join(name)).map_err(failed)?,
    }
    let _ = std::fs::remove_file(&download);
    let executable = release.executable();
    let exe = dir.join(&executable);
    if !std::fs::symlink_metadata(&exe).is_ok_and(|m| m.is_file()) {
        return Err(format!("The download does not hold the {} executable.", harness.name()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).map_err(failed)?;
    }
    let digest = sha256(&exe).map_err(failed)?;
    let verified = if harness == Harness::Codex {
        let mut files = vec![VerifiedFile { path: executable.clone(), sha256: hex(&digest) }];
        let tools = dir.join("codex-path");
        if tools.is_dir() {
            let mut found = Vec::new();
            files_in(&tools, &mut found).map_err(failed)?;
            for path in found {
                if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                    return Err(super::extract::refused());
                }
                let relative = path.strip_prefix(dir).map_err(|_| super::extract::refused())?;
                let relative = relative.to_str().ok_or_else(super::extract::refused)?.replace('\\', "/");
                files.push(VerifiedFile { path: relative, sha256: hex(&sha256(&path).map_err(failed)?) });
            }
        }
        files.sort();
        let list = Verified { files };
        std::fs::write(dir.join(".verified.json"), serde_json::to_vec_pretty(&list).map_err(|_| "The download could not be unpacked.".to_string())?).map_err(failed)?;
        Some(list)
    } else {
        None
    };
    File::create(dir.join(".in-use")).map_err(failed)?;
    for entry in std::fs::read_dir(dir).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        if path.file_name().is_some_and(|n| n != ".owner") {
            seal(&path).map_err(failed)?;
        }
    }
    let entry = Entry { version: release.version.clone(), executable, sha256: hex(&digest) };
    Ok(Prepared { entry, digest, verified })
}

/// A file's SHA-256.
pub(crate) fn sha256(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize().into())
}
