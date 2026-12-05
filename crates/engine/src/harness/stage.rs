//! A release being prepared beside the active version: its private staging
//! folder, locked by its `.owner`, and the release made from the verified
//! download in its own empty `release/` folder (`docs/harnesses.md`, Install
//! and update, steps 2 and 4).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::Digest as _;

use super::channel::{Package, Release};
use super::extract::{Halting, RELEASE, Unpack, unpack};
use super::folder::{self, Entry, Unlocked, Verified, VerifiedFile, remove, seal};
use crate::api::Harness;
use chirality_engine_anchor::hex;

const UNPACKED: &str = "The download could not be unpacked.";
/// A release whose file list is larger than every reader accepts.
const TOO_MANY: &str = "The download holds more files than a release can list.";

/// `<harness>/.staging-<random>/`, private to the user, with its `.owner` locked.
pub(crate) struct Staging {
    pub dir: PathBuf,
    owner: Option<File>,
}

impl Staging {
    /// A new staging folder in `folder` (made if missing), made and its
    /// `.owner` locked under `.lock`, so no cleaner sees it unowned; `.lock`
    /// is let go before anything is downloaded. Waits for `.lock` until `halted`.
    pub fn create(folder: &Path, halted: &dyn Fn() -> bool) -> Result<Staging, Unpack> {
        let failed = || Unpack::Failed("The download could not be prepared.".into());
        let _lock = folder::lock_unless(folder, true, halted).map_err(|e| if e == Unlocked::Stopped { Unpack::Halted } else { failed() })?;
        let dir = folder.join(format!(".staging-{}", uuid::Uuid::new_v4().simple()));
        #[cfg_attr(not(unix), allow(unused_mut, reason = "only Unix sets the mode through it"))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir).map_err(|_| failed())?;
        let owner = File::create(dir.join(".owner")).and_then(|owner| owner.try_lock().map(|()| owner).map_err(std::io::Error::other));
        match owner {
            Ok(owner) => Ok(Staging { dir, owner: Some(owner) }),
            Err(_) => {
                let _ = remove(&dir);
                Err(failed())
            }
        }
    }

    /// Where the download is written.
    pub fn download(&self) -> PathBuf {
        self.dir.join(".download")
    }

    /// The release itself, which becomes `<version>/`.
    pub fn release(&self) -> PathBuf {
        self.dir.join("release")
    }

    /// Removes the folder. `.owner` is closed first: Windows removes no folder
    /// while a file in it is open.
    pub fn discard(mut self) {
        self.owner.take();
        let _ = remove(&self.dir);
    }
}

/// What a prepared release is: its `active.json` entry, with the derived
/// executable digest, and Codex's file list.
pub(crate) struct Prepared {
    pub entry: Entry,
    pub digest: [u8; 32],
    pub verified: Option<Verified>,
}

/// Makes the release in `staging`'s `release/` from the verified download:
/// unpacked or copied, the executable's own SHA-256 derived, Codex's
/// `.verified.json` written listing every file, the empty `.in-use` made, and
/// all of it read-only but `release/` itself. Stops once `halted` is true.
pub(crate) fn prepare(harness: Harness, staging: &Staging, release: &Release, halted: &dyn Fn() -> bool) -> Result<Prepared, Unpack> {
    let failed = |_| Unpack::Failed(UNPACKED.to_string());
    let (download, dir) = (staging.download(), staging.release());
    std::fs::create_dir(&dir).map_err(failed)?;
    match &release.package {
        Package::CodexArchive => unpack(&download, &dir, RELEASE, halted)?,
        Package::AgyArchive => {
            let unpacked = staging.dir.join(".unpacked");
            std::fs::create_dir(&unpacked).map_err(failed)?;
            unpack(&download, &unpacked, RELEASE, halted)?;
            let binary = unpacked.join("antigravity");
            if !std::fs::symlink_metadata(&binary).is_ok_and(|m| m.is_file()) {
                return Err(Unpack::Failed("The download does not hold the Antigravity executable.".into()));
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
        return Err(Unpack::Failed(format!("The download does not hold the {} executable.", harness.name())));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).map_err(failed)?;
    }
    let hashed = |path: &Path| sha256(path, halted).map_err(|e| if halted() { Unpack::Halted } else { failed(e) });
    let digest = hashed(&exe)?;
    let verified = if harness == Harness::Codex {
        let mut files = Vec::new();
        for (relative, path) in folder::release_files(&dir).map_err(Unpack::Failed)? {
            files.push(VerifiedFile { path: relative, sha256: hex(&hashed(&path)?) });
        }
        files.sort();
        let list = Verified { files };
        let bytes = serde_json::to_vec_pretty(&list).map_err(|_| Unpack::Failed(UNPACKED.into()))?;
        if bytes.len() as u64 > folder::MAX_VERIFIED_BYTES {
            return Err(Unpack::Failed(TOO_MANY.into()));
        }
        std::fs::write(dir.join(".verified.json"), bytes).map_err(failed)?;
        // Read back as every launch reads it: a list it would refuse is refused here, before promotion.
        if folder::read_verified(&dir).ok().as_ref() != Some(&list) {
            return Err(Unpack::Failed(UNPACKED.into()));
        }
        Some(list)
    } else {
        None
    };
    File::create(dir.join(".in-use")).map_err(failed)?;
    for entry in std::fs::read_dir(&dir).map_err(failed)? {
        seal(&entry.map_err(failed)?.path()).map_err(failed)?;
    }
    let entry = Entry { version: release.version.clone(), executable, sha256: hex(&digest) };
    Ok(Prepared { entry, digest, verified })
}

/// A file's SHA-256, given up once `halted` is true.
fn sha256(path: &Path, halted: &dyn Fn() -> bool) -> std::io::Result<[u8; 32]> {
    let mut file = Halting { inner: File::open(path)?, halted };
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
