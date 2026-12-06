//! Promotion and rollback between applications sharing one folder
//! (`docs/harnesses.md`, The shared folder): two promotions of the same
//! version, a crash between moving a release and writing `active.json`, a
//! lease a crashed parent's child still holds, and a damaged `previous`.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::managed::{engine, settled, until};
use super::releases::{Scratch, Server, names, tool};
use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec};
use crate::harness::install::Installs;
use crate::*;

/// One application's view of the shared folder.
fn application(dir: &Scratch, server: &Server) -> Arc<Installs> {
    let installs = Installs::alone(&dir.config().harnesses);
    installs.use_channels(server.channels());
    installs
}

async fn done(installs: &Arc<Installs>, harness: Harness) -> HarnessState {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let state = installs.store().harness(harness);
        if state.operation.is_none() || matches!(state.operation, Some(HarnessOperation::Failed { .. })) {
            return state;
        }
        assert!(tokio::time::Instant::now() < deadline, "still {state:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn active(folder: &Path) -> (String, Option<String>) {
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("active.json")).unwrap()).unwrap();
    (file["active"]["version"].as_str().unwrap().into(), file["previous"]["version"].as_str().map(str::to_string))
}

fn inode(path: &Path) -> u64 {
    std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(path).unwrap())
}

/// Two applications both promote v2 from v1: `active = v2`, `previous = v1`
/// whichever commits second, v1 is kept, and a rollback restores v1.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_promotions_of_one_version_keep_the_previous_and_roll_back_to_it() {
    let (dir, server) = (Scratch::new("twice"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let (first, second) = (application(&dir, &server), application(&dir, &server));
    first.install(Harness::ClaudeCode, false).await.unwrap();
    assert!(done(&first, Harness::ClaudeCode).await.operation.is_none());
    second.refresh(Harness::ClaudeCode).await;
    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    let (a, b) = tokio::join!(first.install(Harness::ClaudeCode, true), second.install(Harness::ClaudeCode, true));
    a.unwrap();
    b.unwrap();
    let (a, b) = tokio::join!(done(&first, Harness::ClaudeCode), done(&second, Harness::ClaudeCode));
    assert_eq!((a.operation, b.operation), (None, None));
    let folder = dir.managed().join("claude-code");
    assert_eq!(active(&folder), ("2.1.340".into(), Some("2.1.338".into())));
    assert_eq!(names(&folder), [".lock", "2.1.338", "2.1.340", "active.json"], "v1 is kept, no staging is left");
    first.rollback(Harness::ClaudeCode).await.unwrap();
    assert_eq!(active(&folder), ("2.1.338".into(), Some("2.1.340".into())));
    assert!(matches!(first.store().harness(Harness::ClaudeCode).install, InstallState::Ready { version, .. } if version == "2.1.338"));
}

/// A crash after a release was moved into `<version>/` and before
/// `active.json` was written: the version before stays usable, and the
/// next update to it reuses the folder when it matches, replaces it when it
/// does not and nothing runs it, and fails without touching it when it is in use.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_moved_before_a_crash_is_reused_or_replaced() {
    let (dir, server) = (Scratch::new("crash"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let installs = application(&dir, &server);
    installs.install(Harness::ClaudeCode, false).await.unwrap();
    done(&installs, Harness::ClaudeCode).await;
    let folder = dir.managed().join("claude-code");
    // The release a crashed application moved in, prepared in a folder of its own.
    let elsewhere = Scratch::new("crash-elsewhere");
    let other = application(&elsewhere, &server);
    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    other.install(Harness::ClaudeCode, false).await.unwrap();
    assert!(done(&other, Harness::ClaudeCode).await.operation.is_none());
    let copy = |from: &Path, to: &Path| assert!(std::process::Command::new("cp").arg("-Rp").arg(from).arg(to).status().unwrap().success());
    copy(&elsewhere.managed().join("claude-code/2.1.340"), &folder.join("2.1.340"));
    let moved = inode(&folder.join("2.1.340/claude"));
    assert!(matches!(installs.refresh(Harness::ClaudeCode).await, InstallState::Ready { version, .. } if version == "2.1.338"), "the version before is still usable");

    installs.install(Harness::ClaudeCode, true).await.unwrap();
    assert_eq!(done(&installs, Harness::ClaudeCode).await.operation, None);
    assert_eq!(active(&folder), ("2.1.340".into(), Some("2.1.338".into())));
    assert_eq!(inode(&folder.join("2.1.340/claude")), moved, "the matching folder is reused");

    // A folder that does not match, and that nothing runs, is replaced.
    installs.rollback(Harness::ClaudeCode).await.unwrap();
    crate::harness::folder::unseal(&folder.join("2.1.340")).unwrap();
    std::fs::write(folder.join("2.1.340/claude"), tool("2.1.340 (Claude Code)", "# changed")).unwrap();
    installs.install(Harness::ClaudeCode, true).await.unwrap();
    assert_eq!(done(&installs, Harness::ClaudeCode).await.operation, None);
    assert_eq!(std::fs::read(folder.join("2.1.340/claude")).unwrap(), tool("2.1.340 (Claude Code)", ""));
    assert_eq!(active(&folder).0, "2.1.340");

    // One that does not match and is in use stays as it is, and the update fails.
    installs.rollback(Harness::ClaudeCode).await.unwrap();
    crate::harness::folder::unseal(&folder.join("2.1.340")).unwrap();
    std::fs::write(folder.join("2.1.340/claude"), b"in use").unwrap();
    let lease = crate::harness::folder::lease(&folder.join("2.1.340")).unwrap();
    installs.install(Harness::ClaudeCode, true).await.unwrap();
    let state = done(&installs, Harness::ClaudeCode).await;
    assert!(matches!(&state.operation, Some(HarnessOperation::Failed { message }) if message.contains("in use")), "{state:?}");
    assert_eq!(std::fs::read(folder.join("2.1.340/claude")).unwrap(), b"in use");
    assert_eq!(active(&folder).0, "2.1.338");
    drop(lease);
}

/// A version folder that matches the release but is a link to one, or whose
/// `.in-use` is a link, is not reused: the update fails, `active.json` is as
/// it was, and nothing the link points to is changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_linked_release_or_lease_is_never_reused() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, server) = (Scratch::new("linked"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let installs = application(&dir, &server);
    installs.install(Harness::ClaudeCode, false).await.unwrap();
    done(&installs, Harness::ClaudeCode).await;
    let folder = dir.managed().join("claude-code");
    let elsewhere = Scratch::new("linked-elsewhere");
    let other = application(&elsewhere, &server);
    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    other.install(Harness::ClaudeCode, false).await.unwrap();
    assert!(done(&other, Harness::ClaudeCode).await.operation.is_none());
    let release = elsewhere.managed().join("claude-code/2.1.340");
    crate::harness::folder::unseal(&release).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let open = mode(&release);
    let refused = async |installs: &Arc<Installs>| {
        installs.install(Harness::ClaudeCode, true).await.unwrap();
        let state = done(installs, Harness::ClaudeCode).await;
        assert!(matches!(state.operation, Some(HarnessOperation::Failed { .. })), "{state:?}");
        assert_eq!(active(&folder), ("2.1.338".into(), None));
    };

    std::os::unix::fs::symlink(&release, folder.join("2.1.340")).unwrap();
    refused(&installs).await;
    assert_eq!(mode(&release), open, "the linked folder is not sealed");
    std::fs::remove_file(folder.join("2.1.340")).unwrap();

    assert!(std::process::Command::new("cp").arg("-Rp").arg(&release).arg(folder.join("2.1.340")).status().unwrap().success());
    std::fs::remove_file(folder.join("2.1.340/.in-use")).unwrap();
    std::os::unix::fs::symlink(release.join(".in-use"), folder.join("2.1.340/.in-use")).unwrap();
    refused(&installs).await;
}

/// A copy of the release being installed is already there, its executable
/// no longer executable (mode 0444). The update does not reuse it: the copy
/// is replaced from the verified staging folder and the update is `Ready`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_whose_executable_cannot_run_is_replaced_not_reused() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, server) = (Scratch::new("unrunnable"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let installs = application(&dir, &server);
    installs.install(Harness::ClaudeCode, false).await.unwrap();
    done(&installs, Harness::ClaudeCode).await;
    let folder = dir.managed().join("claude-code");
    let elsewhere = Scratch::new("unrunnable-elsewhere");
    let other = application(&elsewhere, &server);
    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    other.install(Harness::ClaudeCode, false).await.unwrap();
    assert!(done(&other, Harness::ClaudeCode).await.operation.is_none());
    let copy = folder.join("2.1.340");
    assert!(std::process::Command::new("cp").arg("-Rp").arg(elsewhere.managed().join("claude-code/2.1.340")).arg(&copy).status().unwrap().success());
    let executables: Vec<_> = std::fs::read_dir(&copy).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file() && std::fs::metadata(p).unwrap().permissions().mode() & 0o111 != 0).collect();
    assert_eq!(executables.len(), 1, "{executables:?}");
    std::fs::set_permissions(&executables[0], std::fs::Permissions::from_mode(0o444)).unwrap();

    installs.install(Harness::ClaudeCode, true).await.unwrap();
    let state = done(&installs, Harness::ClaudeCode).await;
    assert!(state.operation.is_none() && matches!(&state.install, InstallState::Ready { version, .. } if version == "2.1.340"), "{state:?}");
    assert_eq!(active(&folder), ("2.1.340".into(), Some("2.1.338".into())));
    assert_ne!(std::fs::metadata(&executables[0]).unwrap().permissions().mode() & 0o111, 0, "replaced from staging");
}

/// A parent that crashes leaves its child holding the inherited `.in-use`:
/// pruning skips that version until the child has exited.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lease_a_crashed_parents_child_holds_defers_pruning() {
    let (dir, server) = (Scratch::new("lease"), Server::start().await);
    let installs = application(&dir, &server);
    for version in ["2.1.337", "2.1.338"] {
        server.claude(version, &tool(&format!("{version} (Claude Code)"), ""), None);
        installs.install(Harness::ClaudeCode, version != "2.1.337").await.unwrap();
        assert_eq!(done(&installs, Harness::ClaudeCode).await.operation, None);
    }
    let folder = dir.managed().join("claude-code");
    // A child launched with 2.1.337's lease, whose parent then crashes (its own copy closed).
    let parent_lease = crate::harness::folder::lease(&folder.join("2.1.337")).unwrap();
    let sleeper = Anchor::open(Path::new("/bin/sleep"), None).unwrap();
    let args = [OsStr::new("30")];
    let spec = SpawnSpec { args: &args, stdin: Pipe::Null, stdout: Pipe::Null, stderr: Pipe::Null, lease: Some(&parent_lease), ..SpawnSpec::default() };
    let child = sleeper.spawn(&spec).unwrap();
    drop(parent_lease);
    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    installs.install(Harness::ClaudeCode, true).await.unwrap();
    assert_eq!(done(&installs, Harness::ClaudeCode).await.operation, None);
    assert_eq!(active(&folder), ("2.1.340".into(), Some("2.1.338".into())));
    assert!(folder.join("2.1.337").exists(), "the child still runs it: not pruned");
    let supplier = child.stop_handle();
    supplier.stop();
    supplier.exited().await;
    installs.prune(Harness::ClaudeCode).await;
    assert_eq!(names(&folder), [".lock", "2.1.338", "2.1.340", "active.json"], "pruned once the child has exited");
}

/// A `previous` that no longer matches its digest is not rolled back to:
/// `active` stays, `previous` is no longer kept, and the failure is shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_previous_is_not_rolled_back_to() {
    let (dir, server) = (Scratch::new("damaged"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, settled).await;
    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    engine.update_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, |s| settled(s) && matches!(&s.install, InstallState::Ready { version, .. } if version == "2.1.340")).await;
    let folder = dir.managed().join("claude-code");
    crate::harness::folder::unseal(&folder.join("2.1.338")).unwrap();
    std::fs::write(folder.join("2.1.338/claude"), tool("2.1.338 (Claude Code)", "# tampered")).unwrap();
    let error = engine.rollback_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(error.to_string().contains("can no longer be used"), "{error}");
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert!(matches!(&state.install, InstallState::Ready { version, rollback_version: None, .. } if version == "2.1.340"), "{state:?}");
    assert!(matches!(state.operation, Some(HarnessOperation::Failed { .. })));
    assert_eq!(active(&folder), ("2.1.340".into(), None));
    let none = engine.rollback_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(none.to_string().contains("no version to roll back to"), "{none}");
    engine.shutdown().await;
}

/// Install, update, cancel and roll back are refused for a harness that is not managed.
#[tokio::test]
async fn a_harness_that_is_not_managed_is_refused() {
    let dir = Scratch::new("unmanaged");
    let mut config = dir.config();
    config.harnesses.allow_managed_installs = false;
    let engine = Engine::new(config).unwrap();
    for harness in Harness::ALL {
        assert!(!engine.snapshot().harnesses[harness as usize].managed);
        assert!(matches!(engine.install_harness(harness).await, Err(EngineError::Invalid { .. })));
        assert!(matches!(engine.update_harness(harness).await, Err(EngineError::Invalid { .. })));
        assert!(matches!(engine.cancel_harness_install(harness).await, Err(EngineError::Invalid { .. })));
        assert!(matches!(engine.rollback_harness(harness).await, Err(EngineError::Invalid { .. })));
    }
    engine.shutdown().await;
}
