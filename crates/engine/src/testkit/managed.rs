//! Managed installs against a loopback release server (`docs/harnesses.md`,
//! Install and update): install, update, cancel, checksum and archive
//! refusals, the update check, and rollback.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use super::releases::{Item, Reply, Scratch, Server, archive, names, tool};
use crate::*;

/// An engine on `dir`'s managed folder, reading its channels from `server`.
pub(super) async fn engine(dir: &Scratch, server: &Server) -> Engine {
    let engine = Engine::new(dir.config()).unwrap();
    engine.inner().installs.use_channels(server.channels());
    engine.checked().await;
    engine
}

/// The harness's state once `done` holds, within a while.
pub(super) async fn until(engine: &Engine, harness: Harness, done: impl Fn(&HarnessState) -> bool) -> HarnessState {
    let mut events = engine.subscribe();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let state = engine.snapshot().harnesses[harness as usize].clone();
        if done(&state) {
            return state;
        }
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!left.is_zero(), "still {state:?}");
        let _ = tokio::time::timeout(left.min(Duration::from_millis(200)), events.recv()).await;
    }
}

pub(super) fn settled(state: &HarnessState) -> bool {
    state.operation.is_none() && matches!(state.install, InstallState::Ready { .. })
}

pub(super) fn failed(state: &HarnessState) -> Option<&str> {
    match &state.operation {
        Some(HarnessOperation::Failed { message }) => Some(message),
        _ => None,
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

pub(super) fn no_staging(folder: &Path) {
    assert!(names(folder).iter().all(|n| !n.starts_with(".staging-")), "{:?}", names(folder));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_is_installed_from_its_channel_verified_and_read_only() {
    let (dir, server) = (Scratch::new("install"), Server::start().await);
    let binary = tool("2.1.338 (Claude Code)", "");
    server.claude("2.1.338", &binary, None);
    let engine = engine(&dir, &server).await;
    let mut events = engine.subscribe();
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    let state = until(&engine, Harness::ClaudeCode, settled).await;
    let folder = dir.managed().join("claude-code");
    let InstallState::Ready { version, path, rollback_version, .. } = &state.install else { unreachable!() };
    assert_eq!((version.as_str(), path.clone(), rollback_version.clone()), ("2.1.338", folder.join("2.1.338/claude"), None));
    let mut progress = false;
    while let Ok(event) = events.try_recv() {
        if let Event::Harness { state } = event.event {
            progress |= matches!(state.operation, Some(HarnessOperation::Installing { total: Some(total), .. }) if total == binary.len() as u64);
        }
    }
    assert!(progress, "the download's progress is shown");
    assert_eq!(names(&folder), [".lock", "2.1.338", "active.json"]);
    assert_eq!(names(&folder.join("2.1.338")), [".in-use", "claude"]);
    assert_eq!((mode(&folder.join("2.1.338")), mode(&folder.join("2.1.338/claude")), mode(&folder.join("2.1.338/.in-use"))), (0o555, 0o555, 0o444));
    let active: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("active.json")).unwrap()).unwrap();
    assert_eq!(active["active"]["sha256"], crate::harness::managed::sha(&folder.join("2.1.338/claude")));
    assert_eq!(active["previous"], serde_json::Value::Null);
    let again = engine.install_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(again.to_string().contains("already installed"), "{again}");
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_is_found_installed_and_rolled_back() {
    let (dir, server) = (Scratch::new("update"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, settled).await;
    engine.check_harness_updates().await.unwrap();
    let up_to_date = engine.update_harness(Harness::ClaudeCode).await.unwrap_err();
    assert!(up_to_date.to_string().contains("up to date"), "{up_to_date}");

    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    engine.check_harness_updates().await.unwrap();
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert!(matches!(&state.install, InstallState::Ready { version, update_available: Some(next), .. } if version == "2.1.338" && next == "2.1.340"), "{state:?}");

    let mut events = engine.subscribe();
    engine.update_harness(Harness::ClaudeCode).await.unwrap();
    let state = until(&engine, Harness::ClaudeCode, |s| settled(s) && matches!(&s.install, InstallState::Ready { version, .. } if version == "2.1.340")).await;
    assert!(matches!(&state.install, InstallState::Ready { update_available: None, rollback_version: Some(previous), .. } if previous == "2.1.338"), "{state:?}");
    let mut updating = false;
    while let Ok(event) = events.try_recv() {
        if let Event::Harness { state } = event.event {
            updating |= matches!(&state.operation, Some(HarnessOperation::Updating { to_version, .. }) if to_version == "2.1.340");
        }
    }
    assert!(updating, "the update names the version it installs");

    engine.rollback_harness(Harness::ClaudeCode).await.unwrap();
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert!(matches!(&state.install, InstallState::Ready { version, rollback_version: Some(previous), update_available: Some(next), .. } if version == "2.1.338" && previous == "2.1.340" && next == "2.1.340"), "{state:?}");
    assert_eq!(engine.apply_harness_update(Harness::ClaudeCode).await, Ok(()), "a native harness's next session runs the active version");
    engine.shutdown().await;
}

/// A channel that cannot be read changes nothing, and never makes a
/// `Ready` harness anything else; update checks can be turned off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreachable_channel_changes_nothing() {
    let (dir, server) = (Scratch::new("offline"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    let before = until(&engine, Harness::ClaudeCode, settled).await;
    for reply in [Reply::Status(503), Reply::Status(403), Reply::Body(b"not a version".to_vec())] {
        server.set("/claude/stable", reply);
        engine.check_harness_updates().await.unwrap();
        assert_eq!(engine.snapshot().harnesses[Harness::ClaudeCode as usize], before);
    }
    engine.shutdown().await;

    let mut config = dir.config();
    config.harnesses.check_updates = false;
    let engine = Engine::new(config).unwrap();
    assert!(matches!(engine.check_harness_updates().await, Err(EngineError::Invalid { .. })));
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_install_leaves_nothing_behind() {
    let (dir, server) = (Scratch::new("cancel"), Server::start().await);
    let binary = tool("2.1.338 (Claude Code)", &"# padding\n".repeat(8000));
    server.claude("2.1.338", &binary, None);
    server.set(&format!("/claude/2.1.338/{}/claude", crate::harness::install::target(Harness::ClaudeCode).unwrap()), Reply::Slow(binary));
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    until(&engine, Harness::ClaudeCode, |s| matches!(s.operation, Some(HarnessOperation::Installing { bytes, .. }) if bytes > 0)).await;
    engine.cancel_harness_install(Harness::ClaudeCode).await.unwrap();
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert_eq!((state.operation, state.install), (None, InstallState::NotInstalled));
    no_staging(&dir.managed().join("claude-code"));
    assert!(!dir.managed().join("claude-code/active.json").exists());
    engine.shutdown().await;
}

/// A cancel while the staged release's version is being probed stops that
/// probe (its process is ended and reaped) and leaves nothing behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_while_the_staged_version_is_probed_ends_the_probe() {
    use super::processes::{pid_in, running};
    let (dir, server) = (Scratch::new("cancel-probe"), Server::start().await);
    let marker = dir.managed().join("probing");
    std::fs::create_dir_all(dir.managed()).unwrap();
    server.claude("2.1.338", &super::releases::stalling_tool(&marker), None);
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    let probe = pid_in(&marker).await;
    assert!(running(&probe), "the staged executable is answering its version probe");
    tokio::time::timeout(Duration::from_secs(5), engine.cancel_harness_install(Harness::ClaudeCode)).await.expect("the cancel does not wait for the probe").unwrap();
    assert!(!running(&probe), "the probe was ended");
    let state = engine.snapshot().harnesses[Harness::ClaudeCode as usize].clone();
    assert_eq!((state.operation, state.install), (None, InstallState::NotInstalled));
    no_staging(&dir.managed().join("claude-code"));
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_that_does_not_match_its_checksum_changes_nothing() {
    let (dir, server) = (Scratch::new("checksum"), Server::start().await);
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::ClaudeCode).await.unwrap();
    let before = until(&engine, Harness::ClaudeCode, settled).await;
    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), Some(&"0".repeat(64)));
    engine.update_harness(Harness::ClaudeCode).await.unwrap();
    let state = until(&engine, Harness::ClaudeCode, |s| failed(s).is_some()).await;
    assert!(failed(&state).unwrap().contains("does not match its published checksum"), "{state:?}");
    assert_eq!(state.install, before.install, "the working version is as it was");
    let folder = dir.managed().join("claude-code");
    no_staging(&folder);
    assert_eq!(names(&folder), [".lock", "2.1.338", "active.json"]);
    // The next successful check clears the failure.
    server.claude("2.1.338", &tool("2.1.338 (Claude Code)", ""), None);
    engine.check_harness_updates().await.unwrap();
    assert_eq!(engine.snapshot().harnesses[Harness::ClaudeCode as usize].operation, None);
    engine.shutdown().await;
}

/// Codex's package is unpacked and every file under `codex-path` listed in
/// `.verified.json`; an archive with an entry that leads outside, or one
/// that is not a file or folder, fails and leaves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_is_unpacked_safely_with_its_file_list() {
    let (dir, server) = (Scratch::new("codex"), Server::start().await);
    let codex = tool("codex-cli 0.174.0", "");
    let engine = engine(&dir, &server).await;
    let folder = dir.managed().join("codex");
    let bad: [Vec<Item>; 5] = [
        vec![Item::File("bin/codex", &codex, 0o755), Item::File("../escaped", b"x", 0o644)],
        vec![Item::File("bin/codex", &codex, 0o755), Item::File("/tmp/absolute-escape", b"x", 0o644)],
        vec![Item::File("bin/codex", &codex, 0o755), Item::Symlink("codex-path/out", "../../../escaped")],
        vec![Item::File("bin/codex", &codex, 0o755), Item::Fifo("codex-path/pipe")],
        vec![Item::File("bin/other", &codex, 0o755)],
    ];
    for items in &bad {
        server.codex("0.174.0", &archive(items));
        engine.install_harness(Harness::Codex).await.unwrap();
        let state = until(&engine, Harness::Codex, |s| failed(s).is_some()).await;
        assert_eq!(state.install, InstallState::NotInstalled, "{state:?}");
        no_staging(&folder);
        assert!(!dir.managed().join("escaped").exists() && !dir.0.join("escaped").exists());
        assert!(!Path::new("/tmp/absolute-escape").exists());
    }
    let good = archive(&[Item::Dir("bin"), Item::File("bin/codex", &codex, 0o755), Item::File("codex-path/rg", b"rg", 0o755), Item::Symlink("codex-path/rg-link", "rg")]);
    server.codex("0.174.0", &good);
    engine.install_harness(Harness::Codex).await.unwrap();
    let state = until(&engine, Harness::Codex, settled).await;
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.174.0"), "{state:?}");
    let list: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("0.174.0/.verified.json")).unwrap()).unwrap();
    let paths: Vec<&str> = list["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["bin/codex", "codex-path/rg", "codex-path/rg-link"]);
    assert!(std::fs::symlink_metadata(folder.join("0.174.0/codex-path/rg-link")).unwrap().is_file(), "a link is written as a file");
    assert_eq!(codex_state(&engine), HarnessRuntime::Idle, "no project: Codex is not started");
    engine.shutdown().await;
}

fn codex_state(engine: &Engine) -> HarnessRuntime {
    engine.snapshot().harnesses[Harness::Codex as usize].runtime.clone()
}

/// Antigravity's archive gives `antigravity`, installed as `agy`. Its folder
/// is read-only, so an update `agy` attempts in place cannot change it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn antigravity_is_installed_as_agy_in_a_folder_it_cannot_change() {
    let (dir, server) = (Scratch::new("agy"), Server::start().await);
    server.antigravity("1.5.23", &archive(&[Item::File("antigravity", &tool("1.5.23", ""), 0o755)]));
    let engine = engine(&dir, &server).await;
    engine.install_harness(Harness::Antigravity).await.unwrap();
    let state = until(&engine, Harness::Antigravity, settled).await;
    let version = dir.managed().join("antigravity/1.5.23");
    assert!(matches!(&state.install, InstallState::Ready { path, .. } if *path == version.join("agy")), "{state:?}");
    assert_eq!(names(&version), [".in-use", "agy"]);
    if !is_root() {
        let before = std::fs::read(version.join("agy")).unwrap();
        assert!(std::fs::OpenOptions::new().write(true).open(version.join("agy")).is_err(), "the executable cannot be written");
        assert!(std::fs::write(version.join(".agy-update"), b"new").is_err(), "nothing can be put beside it");
        let replacement = dir.0.join("agy-new");
        std::fs::write(&replacement, b"new").unwrap();
        assert!(std::fs::rename(&replacement, version.join("agy")).is_err(), "it cannot be replaced");
        assert!(std::fs::remove_file(version.join("agy")).is_err(), "it cannot be removed");
        assert_eq!(std::fs::read(version.join("agy")).unwrap(), before);
    }
    engine.shutdown().await;
}

/// Running as root, where permissions are not enforced.
fn is_root() -> bool {
    std::process::Command::new("id").arg("-u").output().is_ok_and(|o| o.stdout.starts_with(b"0\n"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_uses_latest_only_when_stable_is_below_the_minimum() {
    let (dir, server) = (Scratch::new("claude-channels"), Server::start().await);
    let h = Harness::ClaudeCode;
    let platform = crate::harness::install::target(h).unwrap();
    server.claude("2.1.346", &tool("2.1.346 (Claude Code)", ""), None);
    server.claude("2.1.332", &tool("2.1.332 (Claude Code)", ""), None);
    server.set("/claude/latest", Reply::Body(b"2.1.346\n".to_vec()));
    let engine = engine(&dir, &server).await;

    engine.install_harness(h).await.unwrap();
    let state = until(&engine, h, settled).await;
    assert!(matches!(state.install, InstallState::Ready { ref version, .. } if version == "2.1.346"));
    let requests = server.requests.lock().unwrap().clone();
    assert_eq!(requests, ["/claude/stable", "/claude/latest", "/claude/2.1.346/manifest.json", &format!("/claude/2.1.346/{platform}/claude")]);

    // The first release that the engine accepts on stable takes precedence again.
    server.requests.lock().unwrap().clear();
    server.claude("2.1.337", &tool("2.1.337 (Claude Code)", ""), None);
    server.set("/claude/latest", Reply::Body(b"2.1.347".to_vec()));
    engine.check_harness_updates().await.unwrap();
    assert_eq!(engine.snapshot().harnesses[h as usize].install, state.install);
    assert_eq!(*server.requests.lock().unwrap(), ["/claude/stable", "/claude/2.1.337/manifest.json"]);
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_checks_and_verifies_the_same_fallback_before_updating() {
    let (dir, server) = (Scratch::new("claude-fallback-update"), Server::start().await);
    let h = Harness::ClaudeCode;
    server.claude("2.1.337", &tool("2.1.337 (Claude Code)", ""), None);
    let engine = engine(&dir, &server).await;
    engine.install_harness(h).await.unwrap();
    until(&engine, h, settled).await;
    let active = dir.managed().join("claude-code/active.json");
    let before = std::fs::read(&active).unwrap();
    let offer = |printed: &str, checksum: Option<&str>| {
        server.claude("2.1.346", &tool(printed, ""), checksum);
        server.set("/claude/stable", Reply::Body(b"2.1.332".to_vec()));
    };

    offer("2.1.346 (Claude Code)", Some(&"0".repeat(64)));
    server.requests.lock().unwrap().clear();
    engine.check_harness_updates().await.unwrap();
    assert_eq!(*server.requests.lock().unwrap(), ["/claude/stable", "/claude/latest", "/claude/2.1.346/manifest.json"]);
    assert!(matches!(&engine.snapshot().harnesses[h as usize].install, InstallState::Ready { update_available: Some(v), .. } if v == "2.1.346"));
    engine.update_harness(h).await.unwrap();
    until(&engine, h, |s| failed(s).is_some_and(|m| m.contains("checksum"))).await;
    assert_eq!(std::fs::read(&active).unwrap(), before);

    offer("2.1.332 (Claude Code)", None);
    engine.update_harness(h).await.unwrap();
    until(&engine, h, |s| failed(s).is_some_and(|m| m.contains("reported version 2.1.332"))).await;
    assert_eq!(std::fs::read(&active).unwrap(), before);

    offer("2.1.346 (Claude Code)", None);
    engine.update_harness(h).await.unwrap();
    until(&engine, h, |s| settled(s) && matches!(&s.install, InstallState::Ready { version, rollback_version: Some(old), .. } if version == "2.1.346" && old == "2.1.337")).await;
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_does_not_switch_channels_on_errors_or_download_an_invalid_fallback() {
    let (dir, server) = (Scratch::new("claude-channel-errors"), Server::start().await);
    let h = Harness::ClaudeCode;
    let engine = engine(&dir, &server).await;
    server.claude("2.1.346", &tool("2.1.346 (Claude Code)", ""), None);
    for bad in [Reply::Status(503), Reply::Body(b"not a version".to_vec())] {
        server.set("/claude/stable", bad.clone());
        assert!(engine.install_harness(h).await.is_err());
        assert_eq!(std::mem::take(&mut *server.requests.lock().unwrap()), ["/claude/stable"]);

        server.set("/claude/stable", Reply::Body(b"2.1.332".to_vec()));
        server.set("/claude/latest", bad);
        assert!(engine.install_harness(h).await.is_err());
        assert_eq!(std::mem::take(&mut *server.requests.lock().unwrap()), ["/claude/stable", "/claude/latest"]);
    }
    server.set("/claude/latest", Reply::Body(b"2.1.346".to_vec()));
    server.set("/claude/2.1.346/manifest.json", Reply::Body(br#"{"version":"2.1.332","platforms":{}}"#.to_vec()));
    let error = engine.install_harness(h).await.unwrap_err();
    assert!(error.to_string().contains("manifest names another version"), "{error}");
    assert_eq!(std::mem::take(&mut *server.requests.lock().unwrap()), ["/claude/stable", "/claude/latest", "/claude/2.1.346/manifest.json"]);

    server.set("/claude/stable", Reply::Body(b"2.1.337".to_vec()));
    server.set("/claude/2.1.337/manifest.json", Reply::Status(503));
    assert!(engine.install_harness(h).await.is_err());
    assert_eq!(*server.requests.lock().unwrap(), ["/claude/stable", "/claude/2.1.337/manifest.json"]);
    assert!(!dir.managed().join("claude-code/active.json").exists());
    engine.shutdown().await;
}
