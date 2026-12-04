//! What the engine knows of Codex's active version is tied to the exact
//! `active.json` entry it checked (`docs/harnesses.md`, Updating Codex),
//! against the scripted Codex: a changed entry is checked before Codex is
//! stopped for it, a failed entry is probed once, and a `path_override`
//! that keeps dying stays stopped.

use std::path::Path;
use std::time::Duration;

use super::fake::{start_engine, start_engine_on};
use super::harness::codex_state;
use crate::harness::install::tests::managed::{install, script, sha, verified};
use crate::harness::install::tests::{ActiveFile, Entry};
use crate::*;

fn make_active(managed: &Path, active: Entry) {
    let file = ActiveFile { active, previous: None };
    std::fs::write(managed.join("codex/active.json"), serde_json::to_vec(&file).unwrap()).unwrap();
}

/// 0.173.0, whose executable says it is 0.172.0, is found unusable. Another
/// application then makes a different entry active, named 0.172.0, whose
/// folder it never wrote. That entry is checked before anything is stopped:
/// it fails, nothing is asked of the running Codex, and 0.171.0 keeps running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_entry_is_checked_before_codex_is_stopped_for_it() {
    let (engine, _wires, mut wire, _connector, project) = start_engine("entry-changed", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    let exe = install(&managed, Harness::Codex, "0.173.0", "codex-cli 0.172.0", None);
    let inner = engine.inner().clone();
    inner.notice_codex().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Ready { version, .. } if version == "0.172.0"), "{state:?}");

    make_active(&managed, Entry { version: "0.172.0".into(), executable: "bin/tool".into(), sha256: sha(&exe) });
    inner.notice_codex().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Failed { .. }), "the changed entry is checked: {state:?}");
    assert!(!state.pending_restart);
    // Apply finds nothing to move to, and asks nothing of Codex.
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    wire.quiet().await;
    assert!(!wire.is_ended(), "the running Codex is not stopped");
    assert_eq!(codex_state(&engine.snapshot()).running_version.as_deref(), Some("0.171.0"));
    engine.shutdown().await;
}

/// The active entry's executable fails its version probe: notices, an
/// apply and a connection of that same entry probe it once in all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_entry_is_probed_once_until_it_changes() {
    let (engine, _wires, _wire, _connector, project) = start_engine("entry-failed", None).await;
    let root = project.parent().unwrap();
    let managed = root.join("managed-harnesses");
    let (probes, source, version) = (root.join("probes"), managed.join(".tools/codex/0.173.0/tool"), managed.join("codex/0.173.0"));
    script(&source, &format!("test \"$1\" = --version && {{ echo probed >> '{}'; exit 1; }}", probes.display()));
    std::fs::create_dir_all(version.join("bin")).unwrap();
    std::fs::copy(&source, version.join("bin/tool")).unwrap();
    std::fs::copy(&source, version.join("bin/other")).unwrap();
    std::fs::write(version.join(".in-use"), b"").unwrap();
    verified(&version, &["bin/other", "bin/tool"]);
    make_active(&managed, Entry { version: "0.173.0".into(), executable: "bin/tool".into(), sha256: sha(&version.join("bin/tool")) });
    let count = || std::fs::read_to_string(&probes).unwrap_or_default().lines().count();

    let inner = engine.inner().clone();
    inner.notice_codex().await;
    assert!(matches!(codex_state(&engine.snapshot()).install, InstallState::Failed { .. }));
    assert_eq!(count(), 1);
    inner.notice_codex().await;
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    assert_eq!(count(), 1, "the same failed entry is not probed again");

    // Another entry, differing only in the executable it names, is checked; and so is the first once named again.
    let entry = |executable: &str| Entry { version: "0.173.0".into(), executable: executable.into(), sha256: sha(&version.join("bin/tool")) };
    make_active(&managed, entry("bin/other"));
    inner.notice_codex().await;
    assert_eq!(count(), 2);
    make_active(&managed, entry("bin/tool"));
    inner.notice_codex().await;
    assert_eq!(count(), 3);
    engine.shutdown().await;
}

/// Codex at a `path_override` dies four times within a minute and is no
/// longer restarted. A connection asked for then fails, and starts no fifth.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_override_that_keeps_dying_stays_stopped() {
    let body = "test \"$1\" = --version && { echo 'codex-cli 0.171.0'; exit 0; }";
    let (engine, mut wires, mut wire, _connector, _project) = start_engine_on("override-deaths", None, |root| Some(crate::testkit::script_exe::script_exe(&root.join("override/codex"), body))).await;
    let inner = engine.inner().clone();
    assert!(!inner.installs.managed(Harness::Codex));
    for _ in 0..3 {
        wire.kill();
        wire = tokio::time::timeout(Duration::from_secs(10), wires.recv()).await.expect("replaced").unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while inner.live_session().is_none() {
            assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    wire.kill();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !matches!(&codex_state(&engine.snapshot()).runtime, HarnessRuntime::Failed { message } if message.contains("keeps stopping")) {
        assert!(tokio::time::Instant::now() < deadline, "{:?}", codex_state(&engine.snapshot()));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let connected = tokio::time::timeout(Duration::from_secs(10), inner.connect()).await.expect("answers");
    assert!(matches!(&connected, Err(EngineError::CodexUnavailable { message }) if message.contains("keeps stopping")), "{connected:?}");
    assert!(tokio::time::timeout(Duration::from_millis(300), wires.recv()).await.is_err(), "no fifth Codex is started");
    engine.shutdown().await;
}

/// After 0.173.0's executable was probed, `active.json` names a byte-identical
/// copy listed in its folder that cannot be run. The probe of those bytes
/// says nothing of that copy: it is not ready, and nothing is asked of Codex.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_probed_copy_that_cannot_be_run_is_not_ready() {
    use std::os::unix::fs::PermissionsExt;
    let (engine, _wires, mut wire, _connector, project) = start_engine("entry-unrunnable", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    let exe = install(&managed, Harness::Codex, "0.173.0", "codex-cli 0.173.0", None);
    let version = managed.join("codex/0.173.0");
    std::fs::copy(&exe, version.join("bin/other")).unwrap();
    std::fs::set_permissions(version.join("bin/other"), std::fs::Permissions::from_mode(0o444)).unwrap();
    verified(&version, &["bin/other", "bin/tool"]);
    let inner = engine.inner().clone();
    assert!(matches!(inner.installs.inspect(Harness::Codex).await, InstallState::Ready { version, .. } if version == "0.173.0"));

    make_active(&managed, Entry { version: "0.173.0".into(), executable: "bin/other".into(), sha256: sha(&exe) });
    inner.notice_codex().await;
    let state = codex_state(&engine.snapshot()).clone();
    assert!(matches!(&state.install, InstallState::Failed { message } if message.contains("cannot be run")), "{state:?}");
    assert!(!state.pending_restart);
    engine.apply_harness_update(Harness::Codex).await.unwrap();
    wire.quiet().await;
    assert!(!wire.is_ended(), "the running Codex is not stopped");
    engine.shutdown().await;
}

/// Codex's handshake fails on its replacement and on a retry. Another
/// application then makes another executable of the same version active,
/// which an update check reads: the failed start no longer holds, and the
/// next connection starts Codex.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_check_finding_another_entry_at_the_same_version_lets_codex_start() {
    use super::codex_lifecycle::{fail, started};
    let (engine, mut wires, wire, connector, project) = start_engine("entry-same-version", None).await;
    let managed = project.parent().unwrap().join("managed-harnesses");
    let exe = install(&managed, Harness::Codex, "0.171.0", "codex-cli 0.171.0", None);
    let version = managed.join("codex/0.171.0");
    std::fs::copy(&exe, version.join("bin/other")).unwrap();
    verified(&version, &["bin/other", "bin/tool"]);
    let inner = engine.inner().clone();
    inner.notice_codex().await;

    connector.hold("initialize");
    wire.kill();
    let (replacement, initialize) = started(&mut wires).await;
    fail(&replacement, &initialize);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while inner.connected.ended().is_some() || inner.live_session().is_some() {
        assert!(tokio::time::Instant::now() < deadline, "the failed replacement is forgotten");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let retry = tokio::spawn({
        let inner = inner.clone();
        async move { inner.connect().await }
    });
    let (retrying, initialize) = started(&mut wires).await;
    fail(&retrying, &initialize);
    assert!(retry.await.unwrap().is_err());

    make_active(&managed, Entry { version: "0.171.0".into(), executable: "bin/other".into(), sha256: sha(&exe) });
    let server = super::releases::Server::start().await;
    inner.installs.use_channels(server.channels());
    engine.check_harness_updates().await.unwrap();
    let connecting = tokio::spawn({
        let inner = inner.clone();
        async move { inner.connect().await }
    });
    let (next, initialize) = started(&mut wires).await;
    next.send(serde_json::json!({ "id": initialize["id"], "result": { "userAgent": "chirality/0.171.0 (fake)" } }));
    tokio::time::timeout(Duration::from_secs(10), connecting).await.expect("connected").unwrap().unwrap();
    assert!(inner.live_session().is_some());
    engine.shutdown().await;
}
