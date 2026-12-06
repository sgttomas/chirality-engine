//! What changes the active version, each under `.lock`: a prepared release
//! moved into `<version>/` and made active (step 5 of Install and update),
//! and a rollback to `previous` (`docs/harnesses.md`, The shared folder).

use std::fs::File;
use std::path::Path;

use tokio::sync::watch;

use super::extract::Unpack;
use super::folder::{self, ActiveFile, Entry, Unlocked, relative};
use super::stage::{Prepared, Staging};
use super::versions::{below_minimum, too_old};
use crate::api::Harness;
use chirality_engine_anchor::{Anchor, parse_sha256};

fn unlocked(name: &str, e: Unlocked) -> String {
    match e {
        Unlocked::Stopped => "The engine shut down.".into(),
        _ => format!("The {name} folder cannot be used."),
    }
}

/// Moves the prepared release into `<version>/` and makes it active, keeping
/// `previous` distinct from `active`; then prunes. `.lock` is waited for until
/// `halted` (shutdown or Cancel), which is looked at once more under it: a
/// halt before anything changes leaves everything as it was. The staging
/// folder is gone afterwards, whatever happens.
pub(crate) fn promote(harness: Harness, folder: &Path, staging: Staging, prepared: &Prepared, halted: &dyn Fn() -> bool) -> Result<(), Unpack> {
    let name = harness.name();
    let lock = folder::lock_unless(folder, true, halted);
    let _lock = match lock {
        Ok(lock) if !halted() => lock,
        Ok(_) | Err(Unlocked::Stopped) => {
            staging.discard();
            return Err(Unpack::Halted);
        }
        Err(e) => {
            staging.discard();
            return Err(Unpack::Failed(unlocked(name, e)));
        }
    };
    folder::clean_staging(folder, Some(&staging.dir));
    // An `active.json` that cannot be read names nothing usable, and is replaced.
    let current = folder::read_active(folder).unwrap_or(None);
    let entry = &prepared.entry;
    let target = folder.join(&entry.version);
    let reused = match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Ok(_) if same_release(harness, &target, prepared) => true,
        Ok(_) if folder::remove_version(&target) => false,
        Ok(_) => {
            staging.discard();
            return Err(Unpack::Failed(format!("{name} {} is in use by another application.", entry.version)));
        }
        Err(_) => {
            staging.discard();
            return Err(Unpack::Failed(format!("The {name} folder cannot be used.")));
        }
    };
    if !reused && std::fs::rename(staging.release(), &target).is_err() {
        staging.discard();
        return Err(Unpack::Failed(format!("{name} {} could not be installed.", entry.version)));
    }
    staging.discard();
    // Read-only whether moved now or by an application that crashed before sealing it.
    seal_root(&target);
    let next = match current {
        // Already active: `previous` is kept, never replaced by `active`.
        Some(current) if current.active.version == entry.version => (!reused || current.active != *entry).then(|| ActiveFile { active: entry.clone(), previous: current.previous }),
        Some(current) => Some(ActiveFile { active: entry.clone(), previous: Some(current.active) }),
        None => Some(ActiveFile { active: entry.clone(), previous: None }),
    };
    let kept = match next {
        Some(next) => {
            folder::write_active(folder, &next).map_err(|_| Unpack::Failed(format!("{name} {} could not be made active.", entry.version)))?;
            next
        }
        None => ActiveFile { active: entry.clone(), previous: folder::read_active(folder).ok().flatten().and_then(|f| f.previous) },
    };
    let previous = kept.previous.as_ref().map(|p| p.version.as_str()).unwrap_or_default();
    folder::prune(folder, &[kept.active.version.as_str(), previous]);
    Ok(())
}

/// The release folder itself, read-only once it is a version.
fn seal_root(target: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o555));
    }
    #[cfg(not(unix))]
    let _ = target;
}

/// An existing `<version>/` is the prepared release: a real folder, never a
/// link to one, whose `.in-use` and executable are regular files reached
/// through no link; its executable can be run by this process and has the
/// derived digest; and for Codex its own file list matches the staged one
/// and every file it lists has the digest listed there. Anything else is
/// replaced from staging, or, when in use, left alone and not made active.
fn same_release(harness: Harness, target: &Path, prepared: &Prepared) -> bool {
    let Some(executable) = relative(&prepared.entry.executable) else { return false };
    let mut dir = target.to_path_buf();
    for part in executable.parent().into_iter().flat_map(Path::components) {
        dir.push(part);
        if !folder::real_dir(&dir) {
            return false;
        }
    }
    let executable = target.join(executable);
    let regular = |path: &Path| folder::open_regular(path, false).is_ok();
    if !folder::real_dir(target) || !regular(&target.join(".in-use")) || !regular(&executable) || !folder::runnable(&executable) || Anchor::open(&executable, Some(&prepared.digest)).is_err() {
        return false;
    }
    if harness != Harness::Codex {
        return true;
    }
    let (Ok(mut theirs), Some(ours)) = (folder::read_verified(target), &prepared.verified) else { return false };
    theirs.files.sort();
    theirs == *ours && folder::verify_files(target, &prepared.entry, &prepared.digest).is_ok()
}

/// `previous`, checked and leased under `.lock`, ready for its probe.
pub(crate) struct Rollback {
    lock: File,
    file: ActiveFile,
    pub previous: Entry,
    pub anchor: Anchor,
    pub lease: File,
}

/// Why a rollback cannot be made, and whether `previous` is unusable (and so is no longer kept).
pub(crate) struct Refused {
    pub message: String,
    pub forget: Option<Box<(File, ActiveFile)>>,
}

/// Re-reads `active.json` under `.lock` and checks `previous`: it is not
/// below the harness's minimum, its executable exists, is a regular file with
/// the recorded digest, and for Codex every file its `.verified.json` lists
/// matches. `.lock` stays held.
pub(crate) fn check_previous(harness: Harness, folder: &Path, stop: &watch::Receiver<bool>) -> Result<Rollback, Box<Refused>> {
    let name = harness.name();
    let refused = |message: String| Box::new(Refused { message, forget: None });
    let lock = folder::lock(folder, false, stop).map_err(|e| refused(unlocked(name, e)))?;
    let file = match folder::read_active(folder) {
        Ok(Some(file)) => file,
        _ => return Err(refused(format!("{name} has no version to roll back to."))),
    };
    let Some(previous) = file.previous.clone() else { return Err(refused(format!("{name} has no version to roll back to."))) };
    // Kept as it is: another application may accept it.
    if let Some(minimum) = below_minimum(harness, &previous.version) {
        return Err(refused(too_old(harness, &previous.version, minimum)));
    }
    let damaged = format!("{name} {} can no longer be used.", previous.version);
    let checked = (|| {
        let dir = folder.join(&previous.version);
        let executable = dir.join(relative(&previous.executable)?);
        let digest = parse_sha256(&previous.sha256)?;
        let anchor = Anchor::open(&executable, Some(&digest)).ok()?;
        if harness == Harness::Codex {
            folder::verify_files(&dir, &previous, &digest).ok()?;
        }
        Some((anchor, folder::lease(&dir)?))
    })();
    match checked {
        Some((anchor, lease)) => Ok(Rollback { lock, file, previous, anchor, lease }),
        None => Err(Box::new(Refused { message: damaged, forget: Some(Box::new((lock, file))) })),
    }
}

impl Rollback {
    /// Swaps `active` and `previous`, still under the `.lock` taken by the check.
    pub fn commit(self, folder: &Path) -> std::io::Result<()> {
        let swapped = ActiveFile { active: self.previous, previous: Some(self.file.active) };
        let written = folder::write_active(folder, &swapped);
        drop(self.lock);
        written
    }

    /// `previous` failed its probe: it is no longer kept.
    pub fn refused(self, message: String) -> Refused {
        drop(self.lease);
        Refused { message, forget: Some(Box::new((self.lock, self.file))) }
    }
}

/// Clears an unusable `previous`, leaving `active` as it was, under the `.lock` still held.
pub(crate) fn forget_previous(folder: &Path, lock: File, file: ActiveFile) {
    let _ = folder::write_active(folder, &ActiveFile { active: file.active, previous: None });
    drop(lock);
}
