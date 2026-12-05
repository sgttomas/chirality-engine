//! Managed installs at their limits, against a loopback release server
//! (`docs/harnesses.md`, Install and update): a Codex release whose file list
//! is larger than any reader accepts, an install whose last refresh is
//! still under way, and a rollback whose probe is.

use std::path::Path;
use std::time::Duration;

use super::managed::{engine, failed, no_staging, settled, until};
use super::releases::{Item, Reply, Scratch, Server, archive, tool};
use crate::harness::folder::MAX_VERIFIED_BYTES;
use crate::*;

fn active_version(folder: &Path) -> String {
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("active.json")).unwrap()).unwrap();
    file["active"]["version"].as_str().unwrap().to_string()
}

/// A Codex package whose `.verified.json` would be larger than
/// [`MAX_VERIFIED_BYTES`]: long paths, enough of them.
fn too_many_files(codex: &[u8]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let mut add = |path: &str, body: &[u8], mode: u32| {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(mode);
        header.set_size(body.len() as u64);
        builder.append_data(&mut header, path, body).unwrap();
    };
    add("bin/codex", codex, 0o755);
    // Each listed path is about 840 bytes, with its digest about 950 in the list.
    let deep = ["a", "b", "c"].map(|c| c.repeat(200)).join("/");
    let count = (MAX_VERIFIED_BYTES / 900) as usize + 100;
    for n in 0..count {
        add(&format!("{deep}/{}{n:06}", "f".repeat(230)), b"x", 0o644);
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// An update whose file list would be larger than every reader accepts fails
/// while it is staged: nothing is promoted and the active release still works.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_list_larger_than_its_readers_accept_is_never_promoted() {
    let (dir, server) = (Scratch::new("manifest"), Server::start().await);
    let engine = engine(&dir, &server).await;
    let folder = dir.managed().join("codex");
    server.codex("0.174.0", &archive(&[Item::File("bin/codex", &tool("codex-cli 0.174.0", ""), 0o755)]));
    engine.install_harness(Harness::Codex).await.unwrap();
    until(&engine, Harness::Codex, settled).await;

    server.codex("0.174.1", &too_many_files(&tool("codex-cli 0.174.1", "")));
    engine.update_harness(Harness::Codex).await.unwrap();
    let state = until(&engine, Harness::Codex, |s| failed(s).is_some()).await;
    assert!(failed(&state).unwrap().contains("more files than a release can list"), "{state:?}");
    assert_eq!(active_version(&folder), "0.174.0");
    assert!(!folder.join("0.174.1").exists());
    no_staging(&folder);
    let state = engine.inner().installs.refresh(Harness::Codex).await;
    assert!(matches!(&state, InstallState::Ready { version, .. } if version == "0.174.0"), "{state:?}");
    engine.shutdown().await;
}

/// The install's last refresh (its version probe) is held: the install still
/// holds the harness, so a second install and a rollback are refused. Once it
/// ends, the next update shows its own progress and can be cancelled.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_install_holds_the_harness_until_its_refresh_is_published() {
    let (dir, server) = (Scratch::new("refresh-held"), Server::start().await);
    let (gate, waiting, count) = (dir.0.join("gate"), dir.0.join("waiting"), dir.0.join("count"));
    let script = |version: &str| {
        let body = format!(
            "test \"$1\" = --version || exit 0\nn=$(cat '{count}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{count}'\nif [ $n -ge 2 ]; then touch '{waiting}'; while [ -e '{gate}' ]; do sleep 0.05; done; fi\necho '{version} (Claude Code)'",
            count = count.display(),
            waiting = waiting.display(),
            gate = gate.display()
        );
        let path = dir.0.join(format!("tools/{version}"));
        std::fs::read(super::script_exe::script_exe(&path, &body)).unwrap()
    };
    let binary = script("2.1.332");
    server.claude("2.1.332", &binary, None);
    let engine = engine(&dir, &server).await;
    std::fs::write(&gate, b"").unwrap();
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !waiting.exists() {
        assert!(tokio::time::Instant::now() < deadline, "the refresh's probe runs");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert!(matches!(state.operation, Some(HarnessOperation::Installing { .. })), "{state:?}");
    let again = engine.install_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(again.to_string().contains("already being installed"), "{again}");
    let rollback = engine.rollback_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(rollback.to_string().contains("being installed"), "{rollback}");
    std::fs::remove_file(&gate).unwrap();
    until(&engine, Harness::ClaudeCode, settled).await;

    let newer = script("2.1.340");
    server.claude("2.1.340", &newer, None);
    let platform = crate::harness::install::target(Harness::ClaudeCode).unwrap();
    server.set(&format!("/claude/2.1.340/{platform}/claude"), Reply::Slow(newer.clone()));
    engine.update_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, |s| matches!(s.operation, Some(HarnessOperation::Updating { bytes, .. }) if bytes > 0)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert!(matches!(state.operation, Some(HarnessOperation::Updating { .. })), "its progress is still shown: {state:?}");
    engine.cancel_harness_install(Harness::ClaudeCode).await.unwrap();
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert_eq!(state.operation, None);
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "2.1.332"), "{state:?}");
    engine.shutdown().await;
}

/// A rollback's probe of the previous version is held: the rollback holds
/// the harness, so an update is refused. Once it ends, the next update shows
/// its own progress, which nothing clears, and can be cancelled.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_holds_the_harness_until_its_result_is_published() {
    let (dir, server) = (Scratch::new("rollback-held"), Server::start().await);
    let (gate, waiting) = (dir.0.join("gate"), dir.0.join("waiting"));
    let script = |version: &str| {
        let body = format!(
            "test \"$1\" = --version || exit 0\nif [ -e '{gate}' ]; then touch '{waiting}'; while [ -e '{gate}' ]; do sleep 0.05; done; fi\necho '{version} (Claude Code)'",
            waiting = waiting.display(),
            gate = gate.display()
        );
        std::fs::read(super::script_exe::script_exe(&dir.0.join(format!("tools/{version}")), &body)).unwrap()
    };
    server.claude("2.1.332", &script("2.1.332"), None);
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, settled).await;
    let newer = script("2.1.340");
    server.claude("2.1.340", &newer, None);
    engine.update_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, |s| settled(s) && matches!(&s.install, InstallState::Ready { version, .. } if version == "2.1.340")).await;

    std::fs::write(&gate, b"").unwrap();
    let rolling = tokio::spawn({
        let engine = engine.clone();
        async move { engine.rollback_harness(Harness::ClaudeCode).await }
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !waiting.exists() {
        assert!(tokio::time::Instant::now() < deadline, "the rollback's probe runs");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let update = engine.update_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(update.to_string().contains("being rolled back"), "{update}");
    let install = engine.install_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(install.to_string().contains("being rolled back") || install.to_string().contains("already installed"), "{install}");
    engine.cancel_harness_install(Harness::ClaudeCode).await.unwrap();
    assert!(!rolling.is_finished(), "a rollback is not cancelled");
    std::fs::remove_file(&gate).unwrap();
    tokio::time::timeout(Duration::from_secs(20), rolling).await.expect("the rollback ends").unwrap().unwrap();
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "2.1.332"), "{state:?}");

    let platform = crate::harness::install::target(Harness::ClaudeCode).unwrap();
    server.set(&format!("/claude/2.1.340/{platform}/claude"), Reply::Slow(newer.clone()));
    engine.update_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, |s| matches!(s.operation, Some(HarnessOperation::Updating { bytes, .. }) if bytes > 0)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert!(matches!(state.operation, Some(HarnessOperation::Updating { .. })), "its progress is still shown: {state:?}");
    engine.cancel_harness_install(Harness::ClaudeCode).await.unwrap();
    assert_eq!(engine.snapshot().harnesses[Harness::ClaudeCode as usize].operation, None);
    engine.shutdown().await;
}
