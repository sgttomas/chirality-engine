//! The assembled engine on the harness ports: a session harness refuses what
//! its supplier does not offer, and the managed installs change harness state
//! in the core's one order.

use std::sync::Arc;

use crate::assembly::Reach;
use crate::unset;
use crate::transport::{ConnectFuture, Connector};
use crate::*;

/// A Codex that never starts: these engines run no Codex.
struct NoCodex;

impl Connector for NoCodex {
    fn connect(&self, _prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        Box::pin(async { Err("no Codex here".to_string()) })
    }
}

fn config(name: &str) -> (EngineConfig, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("chirality-synthetic-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let config = EngineConfig {
        harnesses: crate::testkit::harness::harnesses(&root, None, None, None),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    };
    (config, root)
}

#[tokio::test]
async fn a_session_harness_refuses_what_its_supplier_does_not_offer() {
    let (config, root) = config("refusals");
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    let thread = ThreadId("claudeCode:absent".into());
    let routed = ThreadSummary { harness: Harness::ClaudeCode, id: thread.clone(), project: ProjectId("p".into()), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 0, settings: None };
    engine.record_route(Harness::ClaudeCode, routed);
    let message = || Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let refused = unavailable().to_string();
    let turn = TurnId("t".into());
    // The core refuses what Claude Code does not declare before its adapter is asked; fork it declares.
    let forked = engine.fork(&thread, &turn).await;
    assert_eq!(forked, Err(EngineError::Invalid { message: "Unknown harness thread.".into() }), "asked of the adapter, which keeps no such thread");
    let undeclared = [
        (HarnessAction::Revert, engine.revert(&thread, &turn).await),
        (HarnessAction::Rename, engine.rename(&thread, "x".into()).await),
        (HarnessAction::Archive, engine.archive(&thread).await),
    ];
    for (action, result) in undeclared {
        assert_eq!(result, Err(EngineError::unsupported(Harness::ClaudeCode, action)));
    }
    let claude = engine.harness_adapter(Harness::ClaudeCode);
    assert_eq!(claude.steer(&thread, message(), unset()).await.unwrap_err().to_string(), refused);
    assert_eq!(claude.sign_out().await.unwrap_err().to_string(), refused);
    for h in [Harness::ClaudeCode, Harness::Antigravity] {
        assert!(engine.harness_adapter(h).capabilities().offers(HarnessAction::SignIn));
        assert_eq!(engine.sign_out(h).await, Err(EngineError::unsupported(h, HarnessAction::SignOut)));
        engine.cancel_sign_in(h).await.unwrap();
    }
    claude.apply_update().await.expect("a new session runs the active version");
    let unknown = claude.prompt(&thread, message(), unset()).await.unwrap_err();
    assert!(matches!(unknown, EngineError::NotFound { .. }), "{unknown:?}");
    // Nothing to mark: the thread is not there, and nothing is told.
    let before = engine.snapshot().seq;
    engine.mark_read(&thread);
    assert_eq!(engine.snapshot().seq, before);
    assert_eq!(Harness::Codex.prefix(), "codex");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_installs_change_harness_state_in_the_cores_one_order() {
    let (config, root) = config("installs-order");
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    engine.checked().await;
    let (gate, before) = (engine.gate().clone(), engine.snapshot().seq);
    gate.hold();
    let checking = std::thread::spawn({
        let (inner, runtime) = (engine.inner().clone(), tokio::runtime::Handle::current());
        move || {
            let _entered = runtime.enter();
            crate::checks::check_harnesses(&inner.installs, &inner.codex);
        }
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while gate.waiting() == 0 {
        assert!(std::time::Instant::now() < deadline, "the check's change reaches the sink");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(engine.snapshot().seq, before, "nothing changes while the core holds its changes");
    gate.release();
    checking.join().unwrap();
    assert!(engine.snapshot().seq > before, "applied once the core takes changes again");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// `start` hands over an engine with Claude Code ready while Codex is not installed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_hands_over_an_engine_while_another_harness_can_run() {
    let (mut config, root) = config("start-claude");
    let claude = crate::testkit::script_exe::script_exe(&root.join("own/claude"), "echo '2.1.339 (Claude Code)'");
    config.harnesses.each.entry(Harness::ClaudeCode).or_default().path_override = Some(claude);
    let started = tokio::time::timeout(std::time::Duration::from_secs(10), crate::start(config)).await.expect("start answers");
    let engine = started.expect("an engine, though Codex is not installed");
    let snapshot = engine.snapshot();
    assert!(matches!(snapshot.harnesses[Harness::ClaudeCode as usize].install, InstallState::Ready { .. }), "{snapshot:?}");
    assert_eq!(snapshot.harnesses[Harness::Codex as usize].install, InstallState::NotInstalled);
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// `start` gives no engine while Codex cannot start, and shuts down the one it made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_refuses_while_codex_cannot_start() {
    let (config, root) = config("start-refused");
    let started = tokio::time::timeout(std::time::Duration::from_secs(10), crate::start(config)).await.expect("start answers");
    assert!(matches!(started, Err(EngineError::Unavailable { harness: Harness::Codex, .. })), "{:?}", started.err());
    let _ = std::fs::remove_dir_all(root);
}

/// After a start that ended, the next connection reads the shared folder's
/// `active.json` again and checks the entry it names before starting Codex.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_after_an_ended_start_checks_the_active_codex_again() {
    let (config, root) = config("ended-start");
    let managed = config.harnesses.managed_dir.clone().expect("a scratch managed folder");
    crate::harness::managed::install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    assert!(engine.connect().await.is_err(), "the first start ends");
    assert!(engine.connect().await.is_err(), "no Codex starts here");
    assert_eq!(engine.inner().installs.found_read(Harness::Codex).and_then(|r| r.entry().map(|e| e.version.clone())).as_deref(), Some("0.174.0"), "the entry `active.json` names is the one checked");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A regular, runnable file too large to read at once: its check is still
/// reading it while the test goes on.
#[cfg(unix)]
fn slow_to_read(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(root).unwrap();
    let path = root.join(name);
    std::fs::File::create(&path).unwrap().set_len(1 << 30).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A first check that ends after its engine is gone is still published, and
/// its harness is checked.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_check_that_outlives_its_engine_is_still_published() {
    let (mut config, root) = config("outlived");
    config.harnesses = crate::testkit::harness::harnesses(&root, None, Some(slow_to_read(&root, "agy")), None);
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    let installs = engine.inner().installs.clone();
    drop(engine);
    tokio::time::timeout(std::time::Duration::from_secs(60), installs.checked(Harness::Antigravity)).await.expect("checked");
    assert_ne!(installs.store().harness(Harness::Antigravity).install, InstallState::Checking, "what the check found is published");
    let _ = std::fs::remove_dir_all(root);
}

/// A first check whose `active.json` changed while it read checks the version
/// `active.json` names now.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_check_overtaken_by_a_promotion_checks_the_version_promoted() {
    use crate::harness::managed::install;
    let (config, root) = config("overtaken");
    let managed = config.harnesses.managed_dir.clone().expect("a scratch managed folder");
    install(&managed, Harness::Antigravity, "1.6.0", "agy 1.6.0'; sleep 2; echo '", None);
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    install(&managed, Harness::Antigravity, "2.0.0", "agy 2.0.0", Some("1.6.0"));
    tokio::time::timeout(std::time::Duration::from_secs(30), engine.checked()).await.expect("checked");
    let install = engine.snapshot().harnesses[Harness::Antigravity as usize].install.clone();
    assert!(matches!(&install, InstallState::Ready { version, .. } if version == "2.0.0"), "{install:?}");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A harness found not installed is remembered as read absent, so a later
/// read that differs is checked; a Codex installation the caller gave is not read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_found_not_installed_is_remembered_as_read_absent() {
    use crate::harness::folder::ActiveRead;
    let (config, root) = config("read-absent");
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    engine.checked().await;
    let installs = &engine.inner().installs;
    assert_eq!(installs.found_read(Harness::Antigravity), Some(ActiveRead::Absent));
    assert_eq!(installs.found_read(Harness::ClaudeCode), Some(ActiveRead::Absent));
    assert_eq!(installs.found_read(Harness::Codex), None, "the caller gave Codex's installation");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A first check overtaken twice, the version between checked by another
/// meanwhile, checks the version `active.json` names last.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_check_overtaken_twice_checks_the_version_named_last() {
    use crate::harness::managed::install;
    let (config, root) = config("overtaken-twice");
    let managed = config.harnesses.managed_dir.clone().expect("a scratch managed folder");
    install(&managed, Harness::Antigravity, "1.6.0", "agy 1.6.0'; sleep 2; echo '", None);
    let engine = Engine::made_with(config, Arc::new(NoCodex), None).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    install(&managed, Harness::Antigravity, "2.0.0", "agy 2.0.0", Some("1.6.0"));
    let between = engine.inner().installs.refresh(Harness::Antigravity).await;
    assert!(matches!(&between, InstallState::Ready { version, .. } if version == "2.0.0"), "{between:?}");
    install(&managed, Harness::Antigravity, "3.0.0", "agy 3.0.0", Some("2.0.0"));
    tokio::time::timeout(std::time::Duration::from_secs(30), engine.checked()).await.expect("checked");
    let install = engine.snapshot().harnesses[Harness::Antigravity as usize].install.clone();
    assert!(matches!(&install, InstallState::Ready { version, .. } if version == "3.0.0"), "{install:?}");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
