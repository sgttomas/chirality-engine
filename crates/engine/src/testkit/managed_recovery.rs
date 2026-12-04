//! What managed installs recover from, against a loopback release server
//! (`docs/harnesses.md`, Install and update, The shared folder): a damaged
//! Codex sidecar, Cancel while a promotion waits for `.lock`, a first install
//! that crashed, and shutdown while a rollback probes `previous`.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use super::managed::{engine, failed, no_staging, settled, until};
use super::releases::{Item, Reply, Scratch, Server, archive, names, tool};
use crate::harness::folder::unseal;
use crate::harness::install::Installs;
use crate::harness::install::tests::managed::{install as put, script, sha};
use crate::harness::install::tests::{ActiveFile, Entry};
use crate::*;

fn listed(version: &Path) -> Vec<String> {
    let list: serde_json::Value = serde_json::from_slice(&std::fs::read(version.join(".verified.json")).unwrap()).unwrap();
    list["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_string()).collect()
}

fn previous(folder: &Path) -> Option<String> {
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("active.json")).unwrap()).unwrap();
    file["previous"]["version"].as_str().map(str::to_string)
}

/// Codex's `.verified.json` lists every file of its package, sidecars and
/// resources included: one changed, missing or added is refused at launch,
/// is not reused by the next install of that version, and is not rolled back to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_file_of_a_codex_release_is_verified() {
    let (dir, server) = (Scratch::new("sidecars"), Server::start().await);
    let package = |version: &str| {
        let codex = tool(&format!("codex-cli {version}"), "");
        archive(&[Item::File("bin/codex", &codex, 0o755), Item::File("bin/codex-exec-server", b"exec-server", 0o755), Item::File("codex-resources/helper.dylib", b"helper", 0o644)])
    };
    let engine = engine(&dir, &server).await;
    let installs = engine.inner().installs.clone();
    let folder = dir.managed().join("codex");
    server.codex("0.171.0", &package("0.171.0"));
    engine.install_harness(Harness::Codex).await.unwrap();
    until(&engine, Harness::Codex, settled).await;
    let version = folder.join("0.171.0");
    assert_eq!(listed(&version), ["bin/codex", "bin/codex-exec-server", "codex-resources/helper.dylib"]);

    unseal(&version).unwrap();
    std::fs::write(version.join("bin/codex-exec-server"), b"changed").unwrap();
    let state = installs.refresh(Harness::Codex).await;
    assert!(matches!(&state, InstallState::Failed { message } if message.contains("codex-exec-server")), "{state:?}");

    // Installed again: the damaged folder is replaced, not reused.
    engine.install_harness(Harness::Codex).await.unwrap();
    until(&engine, Harness::Codex, settled).await;
    assert_eq!(std::fs::read(version.join("bin/codex-exec-server")).unwrap(), b"exec-server");

    unseal(&version).unwrap();
    std::fs::write(version.join("codex-resources/extra"), b"extra").unwrap();
    let state = installs.refresh(Harness::Codex).await;
    assert!(matches!(&state, InstallState::Failed { message } if message.contains("codex-resources/extra is not in its file list")), "{state:?}");
    std::fs::remove_file(version.join("codex-resources/extra")).unwrap();
    assert!(matches!(installs.refresh(Harness::Codex).await, InstallState::Ready { .. }));

    server.codex("0.172.0", &package("0.172.0"));
    engine.update_harness(Harness::Codex).await.unwrap();
    until(&engine, Harness::Codex, |s| settled(s) && matches!(&s.install, InstallState::Ready { version, .. } if version == "0.172.0")).await;
    assert_eq!(previous(&folder).as_deref(), Some("0.171.0"));
    std::fs::remove_file(version.join("codex-resources/helper.dylib")).unwrap();
    let error = engine.rollback_harness(Harness::Codex).await.unwrap_err();
    assert!(error.to_string().contains("can no longer be used"), "{error}");
    assert_eq!(previous(&folder), None);
    engine.shutdown().await;
}

/// Cancel while the promotion waits for another application's `.lock`: the
/// cancel returns once the install has stopped, and nothing was promoted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_while_the_promotion_waits_for_the_lock_promotes_nothing() {
    let (dir, server) = (Scratch::new("cancel-lock"), Server::start().await);
    let binary = tool("2.1.332 (Claude Code)", "");
    server.claude("2.1.332", &binary, None);
    server.set(&format!("/claude/2.1.332/{}/claude", crate::harness::install::target(Harness::ClaudeCode).unwrap()), Reply::Slow(binary.clone()));
    let engine = engine(&dir, &server).await;
    let folder = dir.managed().join("claude-code");
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, |s| matches!(s.operation, Some(HarnessOperation::Installing { bytes, .. }) if bytes > 0)).await;
    let held = File::open(folder.join(".lock")).unwrap();
    held.lock().unwrap();
    let total = binary.len() as u64;
    until(&engine, Harness::ClaudeCode, |s| matches!(s.operation, Some(HarnessOperation::Installing { bytes, .. }) if bytes == total)).await;
    // Checked and probed, it now waits for `.lock`.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let cancelling = tokio::spawn({
        let engine = engine.clone();
        async move { engine.cancel_harness_install(Harness::ClaudeCode).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(held);
    tokio::time::timeout(Duration::from_secs(10), cancelling).await.expect("the cancel returns").unwrap().unwrap();
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert_eq!((state.operation, state.install), (None, InstallState::NotInstalled));
    assert!(!folder.join("active.json").exists() && !folder.join("2.1.332").exists(), "{:?}", names(&folder));
    no_staging(&folder);
    engine.shutdown().await;
}

/// A first install that crashed leaves a harness folder without
/// `active.json`: the engine's start removes its staging and the version it
/// moved in, and leaves alone what is not a version or still owned.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crashed_first_install_is_cleaned_as_the_engine_starts() {
    let dir = Scratch::new("recover");
    let folder = dir.managed().join("claude-code");
    for path in [".staging-crashed/release", "2.1.332", "backup", ".staging-owned"] {
        std::fs::create_dir_all(folder.join(path)).unwrap();
    }
    std::fs::write(folder.join("2.1.332/claude"), b"claude").unwrap();
    std::fs::write(folder.join("backup/notes"), b"mine").unwrap();
    let owner = File::create(folder.join(".staging-owned/.owner")).unwrap();
    owner.try_lock().unwrap();
    let engine = Engine::new(dir.config()).unwrap();
    assert_eq!(engine.snapshot().harnesses[Harness::ClaudeCode as usize].install, InstallState::NotInstalled);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while folder.join(".staging-crashed").exists() || folder.join("2.1.332").exists() {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", names(&folder));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(names(&folder), [".lock", ".staging-owned", "backup"]);
    assert_eq!(std::fs::read(folder.join("backup/notes")).unwrap(), b"mine");
    engine.shutdown().await;
}

/// Shutdown while a rollback probes `previous` says nothing against it:
/// `active.json` keeps it, for the next rollback.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_during_a_rollback_probe_keeps_previous() {
    let dir = Scratch::new("rollback-stop");
    let managed = dir.managed();
    let folder = managed.join("claude-code");
    let active = put(&managed, Harness::ClaudeCode, "2.1.332", "2.1.332 (Claude Code)", None);
    // `previous` answers its probe only after a long while.
    let slow = managed.join(".slow/claude");
    script(&slow, "sleep 30");
    std::fs::create_dir_all(folder.join("2.1.300/bin")).unwrap();
    std::fs::copy(&slow, folder.join("2.1.300/bin/tool")).unwrap();
    std::fs::write(folder.join("2.1.300/.in-use"), b"").unwrap();
    let entry = |version: &str, exe: &Path| Entry { version: version.into(), executable: "bin/tool".into(), sha256: sha(exe) };
    let file = ActiveFile { active: entry("2.1.332", &active), previous: Some(entry("2.1.300", &folder.join("2.1.300/bin/tool"))) };
    std::fs::write(folder.join("active.json"), serde_json::to_vec(&file).unwrap()).unwrap();
    let installs = Installs::alone(&dir.config().harnesses);
    let rolling = tokio::spawn({
        let installs = installs.clone();
        async move { installs.rollback(Harness::ClaudeCode).await }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!rolling.is_finished(), "probing");
    installs.shut();
    let result = tokio::time::timeout(Duration::from_secs(5), rolling).await.expect("ends with the shutdown").unwrap();
    assert!(result.is_err());
    assert_eq!(previous(&folder).as_deref(), Some("2.1.300"));
    assert!(failed(&installs.store().harness(Harness::ClaudeCode)).is_none(), "no failure is shown");
}
