//! Every harness's version record (`docs/harnesses.md`, Reference versions):
//! the snapshot reports it from the start, and a release below the minimum
//! is refused on install, update and roll back alike, on each harness,
//! leaving the active version as it was.

use std::path::{Path, PathBuf};

use super::managed::{engine, failed, until};
use super::releases::{Item, Scratch, Server, archive, names, tool};
use crate::harness::folder::{ActiveFile, Entry};
use crate::harness::managed::{install, sha};
use crate::*;

/// Each harness's Minimum Version, and two releases below it, oldest first.
const BELOW: [(Harness, &str, &str, &str); 3] = [(Harness::Codex, "0.174.0", "0.173.0", "0.173.1"), (Harness::Antigravity, "1.5.22", "1.5.20", "1.5.21"), (Harness::ClaudeCode, "2.1.337", "2.1.335", "2.1.336")];

/// What `harness` `version` prints for `--version`.
pub(super) fn prints(harness: Harness, version: &str) -> String {
    match harness {
        Harness::Codex => format!("codex-cli {version}"),
        Harness::Antigravity => version.to_string(),
        Harness::ClaudeCode => format!("{version} (Claude Code)"),
    }
}

/// `harness` `version` as its channel's newest release, whose executable prints `printed`.
fn offer(server: &Server, harness: Harness, version: &str, printed: &str) {
    offer_binary(server, harness, version, &tool(&prints(harness, printed), ""));
}

pub(super) fn offer_binary(server: &Server, harness: Harness, version: &str, binary: &[u8]) {
    match harness {
        Harness::Codex => server.codex(version, &archive(&[Item::Dir("bin"), Item::File("bin/codex", binary, 0o755), Item::File("codex-path/rg", b"rg", 0o755)])),
        Harness::Antigravity => server.antigravity(version, &archive(&[Item::File("antigravity", binary, 0o755)])),
        Harness::ClaudeCode => server.claude(version, binary, None),
    }
}

pub(super) fn folder_name(harness: Harness) -> &'static str {
    match harness {
        Harness::Codex => "codex",
        Harness::Antigravity => "antigravity",
        Harness::ClaudeCode => "claude-code",
    }
}

fn folder(dir: &Scratch, harness: Harness) -> PathBuf {
    dir.managed().join(folder_name(harness))
}

/// `active.json` naming `active` and `previous`, as another application leaves it.
fn make_active(folder: &Path, active: &str, previous: Option<&str>) -> Vec<u8> {
    let entry = |version: &str| Entry { version: version.into(), executable: "bin/tool".into(), sha256: sha(&folder.join(version).join("bin/tool")) };
    let bytes = serde_json::to_vec(&ActiveFile { active: entry(active), previous: previous.map(entry) }).unwrap();
    std::fs::write(folder.join("active.json"), &bytes).unwrap();
    bytes
}

fn refused(harness: Harness, version: &str, minimum: &str) -> EngineError {
    EngineError::Invalid { message: format!("{} {version} is older than {minimum}.", harness.name()) }
}

/// The snapshot carries each harness's Minimum and Tested Version as soon as
/// the engine is made, before any check ends, at the versions the Interface
/// Register names (`IF-09`, `IF-11`, `IF-12`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_snapshot_reports_every_harnesss_minimum_and_tested_version_from_the_start() {
    let dir = Scratch::new("versions");
    let engine = Engine::new(dir.config()).unwrap();
    let reported = |snapshot: &Snapshot| snapshot.harnesses.iter().map(|s| (s.harness, s.minimum_version.clone(), s.tested_version.clone())).collect::<Vec<_>>();
    let expected = [(Harness::Codex, "0.174.0"), (Harness::Antigravity, "1.5.22"), (Harness::ClaudeCode, "2.1.337")].map(|(h, v)| (h, v.to_string(), v.to_string())).to_vec();
    assert_eq!(reported(&engine.snapshot()), expected);
    engine.checked().await;
    assert_eq!(reported(&engine.snapshot()), expected, "kept by every check");
    engine.shutdown().await;
}

/// A channel offering a release below the minimum is refused before
/// anything is downloaded, on every harness, and nothing is installed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_install_below_the_minimum_is_refused_on_every_harness() {
    let (dir, server) = (Scratch::new("below-install"), Server::start().await);
    let engine = engine(&dir, &server).await;
    for (harness, minimum, _, offered) in BELOW {
        offer(&server, harness, offered, offered);
        assert_eq!(engine.install_harness(harness).await, Err(refused(harness, offered, minimum)), "{harness:?}");
        let state = engine.snapshot().harnesses[harness as usize].clone();
        assert_eq!((failed(&state), &state.install), (Some(refused(harness, offered, minimum).to_string().as_str()), &InstallState::NotInstalled));
        assert!(!names(&folder(&dir, harness)).contains(&"active.json".to_string()), "{harness:?}");
    }
    let requests = server.requests.lock().unwrap().clone();
    assert!(requests.iter().all(|r| !r.contains(".tar.gz") && !r.ends_with("/claude")), "nothing downloaded: {requests:?}");
    engine.shutdown().await;
}

/// An update to a release below the minimum is refused on every harness,
/// whether the channel names it or only its executable reports it; the
/// version another application made active stays active.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_below_the_minimum_is_refused_on_every_harness() {
    let (dir, server) = (Scratch::new("below-update"), Server::start().await);
    let mut active = Vec::new();
    for (harness, _, installed, _) in BELOW {
        install(&dir.managed(), harness, installed, &prints(harness, installed), None);
        active.push(std::fs::read(folder(&dir, harness).join("active.json")).unwrap());
    }
    let engine = engine(&dir, &server).await;
    for ((harness, minimum, installed, offered), before) in BELOW.into_iter().zip(active) {
        let incompatible = engine.snapshot().harnesses[harness as usize].install.clone();
        assert!(matches!(&incompatible, InstallState::Incompatible { version, minimum: m, .. } if version == installed && m == minimum), "{incompatible:?}");
        offer(&server, harness, installed, installed);
        assert_eq!(engine.update_harness(harness).await, Err(refused(harness, installed, minimum)), "{harness:?}: never up to date below the minimum");
        offer(&server, harness, offered, offered);
        assert_eq!(engine.update_harness(harness).await, Err(refused(harness, offered, minimum)), "{harness:?}");
        offer(&server, harness, minimum, offered);
        engine.update_harness(harness).await.unwrap();
        let state = until(&engine, harness, |s| failed(s).is_some_and(|m| m.contains("reported"))).await;
        assert_eq!(failed(&state), Some(format!("{} reported version {offered}, not {minimum}.", harness.name()).as_str()));
        assert_eq!(std::fs::read(folder(&dir, harness).join("active.json")).unwrap(), before, "{harness:?}");
        assert_eq!(state.install, incompatible, "{harness:?}");
    }
    engine.shutdown().await;
}

/// A roll back to a `previous` below the minimum is refused on every
/// harness before it is probed: `active.json` is left byte for byte, with
/// `previous` kept for another application that may accept it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_below_the_minimum_is_refused_on_every_harness() {
    let (dir, server) = (Scratch::new("below-rollback"), Server::start().await);
    let mut active = Vec::new();
    for (harness, minimum, below, _) in BELOW {
        install(&dir.managed(), harness, below, &prints(harness, below), None);
        install(&dir.managed(), harness, minimum, &prints(harness, minimum), None);
        active.push(make_active(&folder(&dir, harness), minimum, Some(below)));
    }
    let engine = engine(&dir, &server).await;
    for ((harness, minimum, below, _), before) in BELOW.into_iter().zip(active) {
        let ready = engine.snapshot().harnesses[harness as usize].install.clone();
        assert!(matches!(&ready, InstallState::Ready { version, rollback_version: Some(previous), .. } if version == minimum && previous == below), "{ready:?}");
        assert_eq!(engine.rollback_harness(harness).await, Err(refused(harness, below, minimum)), "{harness:?}");
        let state = engine.snapshot().harnesses[harness as usize].clone();
        assert_eq!((failed(&state), &state.install), (Some(refused(harness, below, minimum).to_string().as_str()), &ready));
        assert_eq!(std::fs::read(folder(&dir, harness).join("active.json")).unwrap(), before, "{harness:?}");
    }
    engine.shutdown().await;
}
