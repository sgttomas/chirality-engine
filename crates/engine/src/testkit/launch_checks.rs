//! Each harness checked on its own as the engine starts, checked again at each
//! launch on the anchor that is launched, and its runtime following its process.
#![cfg(unix)]

use std::time::{Duration, Instant};

use super::fake::FakeCodex;
use super::harness::{codex_state, harnesses};
use super::lazy_codex::{Root, script};
use crate::*;

fn install(engine: &Engine, harness: Harness) -> InstallState {
    engine.snapshot().harnesses[harness as usize].install.clone()
}

/// Waits for `harness`'s state to satisfy `done`, by its events.
async fn until(engine: &Engine, harness: Harness, done: impl Fn(&HarnessState) -> bool) {
    let mut events = engine.subscribe();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !done(&engine.snapshot().harnesses[harness as usize]) {
            let _ = events.recv().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{harness:?} is {:?}", engine.snapshot().harnesses[harness as usize]));
}

#[test]
fn an_engine_made_outside_a_tokio_runtime_is_refused() {
    let root = Root::new("no-runtime");
    root.with_project();
    let error = Engine::new(root.config(harnesses(&root.0, None, None, None))).err().expect("refused");
    assert!(matches!(&error, EngineError::Invalid { message } if message.contains("Tokio runtime")), "{error:?}");
}

/// A probe that takes a second delays neither the engine, its first snapshot,
/// nor a call for another harness; its result arrives as an event.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_probe_holds_up_neither_the_engine_nor_another_harness() {
    let root = Root::new("slow-probe");
    root.with_project();
    let agy = root.0.join("agy");
    script(&agy, "test \"$1\" = --version && { sleep 1; echo 1.5.22; exit 0; }\nexit 1");
    let started = Instant::now();
    let engine = Engine::new(root.config(harnesses(&root.0, None, Some(agy.clone()), None))).unwrap();
    let mut events = engine.subscribe();
    let snapshot = engine.snapshot();
    assert!(started.elapsed() < Duration::from_millis(200), "made in {:?}", started.elapsed());
    assert_eq!(snapshot.harnesses[Harness::Antigravity as usize].install, InstallState::Checking);
    assert_eq!(snapshot.projects.len(), 1);
    let error = engine.sign_in(Harness::Codex).await.unwrap_err();
    assert_eq!(error, EngineError::Unavailable { harness: Harness::Codex, message: "Codex is not installed".into() });
    assert!(started.elapsed() < Duration::from_millis(200), "Codex answered in {:?}", started.elapsed());
    engine.checked().await;
    assert!(started.elapsed() >= Duration::from_millis(900), "the probe took its second");
    let ready = InstallState::Ready { version: "1.5.22".into(), path: agy, update_available: None, rollback_version: None };
    assert_eq!(install(&engine, Harness::Antigravity), ready);
    let published = std::iter::from_fn(|| events.try_recv().ok()).any(|n| matches!(n.event, Event::Harness { state } if state.harness == Harness::Antigravity && state.install == ready));
    assert!(published, "the result is an event");
    engine.shutdown().await;
}

/// The file at a `path_override` replaced after the engine checked it: the
/// launch checks the new file's version on the anchor it would launch, refuses
/// it, and the snapshot says why.
#[tokio::test]
async fn a_path_override_replaced_after_startup_is_checked_again_before_it_runs() {
    let root = Root::new("replaced");
    let (codex, started) = (root.0.join("codex"), root.0.join("started"));
    let body = |version: &str| format!("test \"$1\" = --version && {{ echo 'codex-cli {version}'; exit 0; }}\ntouch '{}'", started.display());
    script(&codex, &body("0.174.0"));
    let engine = Engine::new(root.config(harnesses(&root.0, Some(codex.clone()), None, None))).unwrap();
    engine.checked().await;
    assert!(matches!(install(&engine, Harness::Codex), InstallState::Ready { version, .. } if version == "0.174.0"));
    let older = root.0.join("older");
    script(&older, &body("0.173.0"));
    std::fs::rename(&older, &codex).unwrap();
    let error = engine.sign_in(Harness::Codex).await.unwrap_err();
    assert_eq!(error, EngineError::Unavailable { harness: Harness::Codex, message: "Codex 0.173.0 is older than 0.174.0".into() });
    let incompatible = InstallState::Incompatible { version: "0.173.0".into(), minimum: "0.174.0".into(), path: codex, update_available: None, rollback_version: None };
    assert_eq!(install(&engine, Harness::Codex), incompatible);
    assert!(!started.exists(), "the replacement never ran");
    engine.shutdown().await;
}

/// The active managed Codex changed after the engine checked it: the launch
/// is refused on its digest, nothing runs, and the snapshot is `Failed`.
#[tokio::test]
async fn a_managed_codex_changed_after_startup_is_refused_at_launch() {
    use std::io::Write;
    let root = Root::new("tampered");
    let managed = root.0.join("managed-harnesses");
    let exe = crate::harness::managed::install(&managed, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
    let engine = Engine::new(root.config(harnesses(&root.0, None, None, None))).unwrap();
    engine.checked().await;
    assert!(matches!(install(&engine, Harness::Codex), InstallState::Ready { .. }));
    std::fs::OpenOptions::new().append(true).open(&exe).unwrap().write_all(b"\n").unwrap();
    let error = engine.sign_in(Harness::Codex).await.unwrap_err();
    assert!(matches!(&error, EngineError::Unavailable { harness: Harness::Codex, message } if message.contains("does not match")), "{error:?}");
    let InstallState::Failed { message } = install(&engine, Harness::Codex) else { panic!("not failed") };
    assert!(message.contains("does not match"), "{message}");
    assert!(!crate::harness::managed::started(&managed, Harness::Codex, "0.174.0").exists(), "nothing ran");
    engine.shutdown().await;
}

/// With another harness ready, adding a project returns while Codex has not
/// answered its listing: discovery in one harness never holds up another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adding_a_project_never_waits_on_codex_while_another_harness_is_ready() {
    let root = Root::new("stalled-list");
    root.with_project();
    let claude = root.0.join("claude");
    script(&claude, "echo '2.1.338 (Claude Code)'");
    let (connector, mut wires) = FakeCodex::new();
    let engine = Engine::made_with(root.config(harnesses(&root.0, None, None, Some(claude))), connector, None).unwrap();
    engine.checked().await;
    let mut wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.expect("Codex starts").unwrap();
    wire.answer("thread/list", serde_json::json!({ "data": [], "nextCursor": null })).await;
    until(&engine, Harness::Codex, |s| s.runtime == HarnessRuntime::Running).await;
    std::fs::create_dir_all(root.0.join("second")).unwrap();
    let added = tokio::time::timeout(Duration::from_secs(2), engine.add_project(root.0.join("second"))).await.expect("returned before Codex answered").unwrap();
    assert_eq!(wire.next().await["method"], "thread/list", "Codex was asked, and has not answered");
    assert!(engine.snapshot().projects.contains(&added));
    engine.shutdown().await;
}

/// A native process that ends on its own after its handshake (listing the
/// engine's tools as a supplier does): its runtime returns to `Idle` with no
/// call to notice it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_native_process_that_ends_on_its_own_leaves_its_harness_idle() {
    let root = Root::new("native-exit");
    let project = root.with_project();
    let (agy, go) = (root.0.join("agy"), root.0.join("go"));
    script(
        &agy,
        &format!(
            r#"test "$1" = --version && {{ echo 1.5.22; exit 0; }}
IFS= read -r init
printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1}}}}'
IFS= read -r new
printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"s-1"}}}}'
url=$(printf '%s' "$new" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p')
auth=$(printf '%s' "$new" | sed -n 's/.*"value":"\([^"]*\)".*/\1/p')
/usr/bin/curl -s -o /dev/null -X POST -H "Authorization: $auth" -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' -d '{{"jsonrpc":"2.0","id":0,"method":"tools/list"}}' "$url"
while test ! -f '{}'; do sleep 0.01; done"#,
            go.display()
        ),
    );
    let engine = Engine::new(root.config(harnesses(&root.0, None, Some(agy), None))).unwrap();
    engine.harness_options(&project.id, Harness::Antigravity, None, None).await.unwrap();
    assert_eq!(engine.snapshot().harnesses[Harness::Antigravity as usize].runtime, HarnessRuntime::Running);
    std::fs::write(&go, "").unwrap();
    until(&engine, Harness::Antigravity, |s| s.runtime == HarnessRuntime::Idle).await;
    engine.shutdown().await;
    assert_eq!(codex_state(&engine.snapshot()).running_version, None);
}

/// A native harness that cannot be used says why, not only that it is missing.
#[tokio::test]
async fn a_native_harness_that_cannot_be_used_says_why() {
    let root = Root::new("native-why");
    let project = root.with_project();
    let engine = Engine::new(root.config(harnesses(&root.0, None, Some(root.0.join("no-agy")), None))).unwrap();
    let error = engine.harness_options(&project.id, Harness::Antigravity, None, None).await.unwrap_err();
    assert!(matches!(&error, EngineError::Invalid { message } if message.ends_with("no-agy cannot be used: the file cannot be read.")), "{error:?}");
    let error = engine.harness_options(&project.id, Harness::ClaudeCode, None, None).await.unwrap_err();
    assert_eq!(error, EngineError::Invalid { message: "Claude Code is not installed.".into() });
    engine.shutdown().await;
}

/// A native harness refused at startup is used once its executable is put
/// right, without restarting the engine.
#[tokio::test]
async fn a_native_harness_put_right_after_startup_is_used() {
    let root = Root::new("native-fixed");
    let project = root.with_project();
    let agy = root.0.join("agy");
    let engine = Engine::new(root.config(harnesses(&root.0, None, Some(agy.clone()), None))).unwrap();
    assert!(matches!(install(&engine, Harness::Antigravity), InstallState::Failed { .. }));
    script(&agy, "test \"$1\" = --version && { echo 1.5.22; exit 0; }\nexit 1");
    let error = engine.harness_options(&project.id, Harness::Antigravity, None, None).await.unwrap_err();
    assert!(!error.to_string().contains("cannot be used"), "checked again: {error}");
    assert!(matches!(install(&engine, Harness::Antigravity), InstallState::Ready { .. }));
    engine.shutdown().await;
}
