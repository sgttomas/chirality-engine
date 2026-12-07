//! Launches as the assembly composes them over the managed installs: a
//! managed one keeps its version's lease until its child has been reaped, so
//! no prune removes that version under it; a `path_override` one takes none.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chirality_engine_adapters::frames::Supplier;
use chirality_engine_anchor::{Pipe, SpawnSpec};
use chirality_engine_install::testkit::Scratch;
use chirality_engine_install::testkit::managed::{config, install, runs, script, sha, started};
use chirality_engine_install::folder::{ActiveFile, Entry};

use super::*;
use crate::Reach;

/// Prunes `harness` until `version` is gone, or two seconds have passed: a
/// process another test is starting can hold a copy of a lease for the
/// instant between its fork and exec.
async fn pruned(installs: &Arc<Installs>, harness: Harness, version: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        installs.prune(harness).await;
        if !version.exists() || Instant::now() >= deadline {
            return !version.exists();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A managed Claude Code `2.1.337` whose executable, past its version probe,
/// closes every descriptor it was given but its input (so only the launch's
/// own lease holds its version), marks `let-go`, closes its output, and
/// waits until it is stopped. Its version folder.
fn leaseless(dir: &Path) -> PathBuf {
    let exe = install(dir, Harness::ClaudeCode, "2.1.337", "unused", None);
    let hold = dir.join("hold");
    assert!(std::process::Command::new("mkfifo").arg(&hold).status().unwrap().success());
    let source = dir.join("leaseless.c");
    std::fs::write(
        &source,
        format!(
            "#include <fcntl.h>\n#include <stdio.h>\n#include <string.h>\n#include <unistd.h>\nint main(int argc, char **argv) {{\n  if (argc > 1 && strcmp(argv[1], \"--version\") == 0) {{ puts(\"2.1.337 (Claude Code)\"); return 0; }}\n  for (int fd = 3; fd < 1024; fd++) close(fd);\n  close(open(\"{}\", O_CREAT | O_WRONLY, 0600));\n  close(1);\n  open(\"{}\", O_RDONLY);\n  return 0;\n}}\n",
            dir.join("let-go").display(),
            hold.display()
        ),
    )
    .unwrap();
    std::fs::remove_file(&exe).unwrap();
    assert!(std::process::Command::new("cc").arg("-o").arg(&exe).arg(&source).status().unwrap().success());
    let entry = Entry { version: "2.1.337".into(), executable: "bin/tool".into(), sha256: sha(&exe) };
    std::fs::write(dir.join("claude-code/active.json"), serde_json::to_vec(&ActiveFile { active: entry, previous: None }).unwrap()).unwrap();
    dir.join("claude-code/2.1.337")
}

/// Waits until the [`leaseless`] child has let go of what it was given.
async fn let_go(dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dir.join("let-go").exists() {
        assert!(Instant::now() < deadline, "the child never let go");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_managed_launch_is_leased_until_its_child_is_reaped_and_only_then_pruned() {
    let dir = Scratch::new();
    let running = leaseless(&dir.0);
    let installs = Installs::alone(&config(&dir.0));
    let launch = Managed::over(&installs).launch(Harness::ClaudeCode).await.unwrap();
    assert!(launch.managed(), "a managed launch carries its lease");
    let spec = SpawnSpec { stdin: Pipe::Null, stdout: Pipe::Piped, stderr: Pipe::Null, lease: launch.lease.as_ref(), ..SpawnSpec::default() };
    let mut child = launch.anchor.spawn(&spec).unwrap();
    let (mut output, stop) = (child.stdout.take().unwrap(), child.stop_handle());
    let supplier = Supplier::new(child.stop_handle(), launch.lease);
    // A newer version is promoted: the running one is neither active nor kept for rollback.
    install(&dir.0, Harness::ClaudeCode, "2.1.400", "2.1.400 (Claude Code)", Some("2.1.350"));
    let_go(&dir.0).await;

    installs.prune(Harness::ClaudeCode).await;
    assert!(running.is_dir(), "the running child's version is kept");

    tokio::io::copy(&mut output, &mut tokio::io::sink()).await.unwrap();
    installs.prune(Harness::ClaudeCode).await;
    assert!(running.is_dir() && stop.exit().is_none(), "kept past the child's end of output, while it has not been reaped");
    assert!(tokio::time::timeout(Duration::from_millis(50), supplier.reaped()).await.is_err(), "not told reaped while it runs");

    supplier.stop();
    assert!(pruned(&installs, Harness::ClaudeCode, &running).await, "pruned once stopped");
    assert!(stop.exit().is_some(), "and only once its supervisor had reaped it");
    supplier.reaped().await;
    assert!(dir.0.join("claude-code/2.1.400").is_dir());
}

#[test]
fn a_managed_launch_keeps_its_lease_after_the_runtime_that_launched_it_ends() {
    let dir = Scratch::new();
    let running = leaseless(&dir.0);
    let runtime = || tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let first = runtime();
    let (installs, supplier, stop) = first.block_on(async {
        let installs = Installs::alone(&config(&dir.0));
        let launch = Managed::over(&installs).launch(Harness::ClaudeCode).await.unwrap();
        let spec = SpawnSpec { stdin: Pipe::Null, stdout: Pipe::Null, stderr: Pipe::Null, lease: launch.lease.as_ref(), ..SpawnSpec::default() };
        let child = launch.anchor.spawn(&spec).unwrap();
        let_go(&dir.0).await;
        (installs, Supplier::new(child.stop_handle(), launch.lease), child.stop_handle())
    });
    drop(first);
    install(&dir.0, Harness::ClaudeCode, "2.1.400", "2.1.400 (Claude Code)", Some("2.1.350"));
    runtime().block_on(async {
        installs.prune(Harness::ClaudeCode).await;
        assert!(running.is_dir() && stop.exit().is_none(), "kept while the child runs, the runtime that launched it gone");
        supplier.stop();
        supplier.reaped().await;
        assert!(stop.exit().is_some(), "told reaped only once its supervisor has reaped it");
        assert!(pruned(&installs, Harness::ClaudeCode, &running).await, "pruned once reaped");
    });
}

#[tokio::test]
async fn a_path_override_launch_takes_no_lease() {
    let dir = Scratch::new();
    install(&dir.0, Harness::ClaudeCode, "2.1.337", "2.1.337 (Claude Code)", None);
    let exe = dir.0.join("own/claude");
    script(&exe, "echo '2.1.339 (Claude Code)'");
    let mut harnesses = config(&dir.0);
    harnesses.each.entry(Harness::ClaudeCode).or_default().path_override = Some(exe.clone());
    let launch = Managed::over(&Installs::alone(&harnesses)).launch(Harness::ClaudeCode).await.unwrap();
    assert!(!launch.managed() && launch.lease.is_none() && launch.entry.is_none(), "an override is not leased");
    assert_eq!(launch.path, exe);
    let in_use = File::open(dir.0.join("claude-code/2.1.337/.in-use")).unwrap();
    in_use.try_lock().expect("no managed version is leased by it");
}

#[tokio::test]
async fn a_launch_refused_says_why() {
    let dir = Scratch::new();
    let installs = Installs::alone(&config(&dir.0));
    assert_eq!(Managed::over(&installs).launch(Harness::ClaudeCode).await.err(), Some("Claude Code is not installed".into()));
}

/// On every harness, a release below the minimum that another application
/// made active is `Incompatible` with both versions and never run, not even
/// to probe its version, at the engine's start, at a check and at a launch
/// after it; the minimum itself runs.
#[tokio::test]
async fn a_managed_launch_below_the_minimum_is_refused_and_the_minimum_runs_on_every_harness() {
    let below = [(Harness::Codex, "0.174.0", "0.173.0", "codex-cli 0.173.0", "codex-cli 0.174.0"), (Harness::Antigravity, "1.5.22", "1.5.21", "1.5.21", "1.5.22"), (Harness::ClaudeCode, "2.1.337", "2.1.336", "2.1.336 (Claude Code)", "2.1.337 (Claude Code)")];
    let dir = Scratch::new();
    let exes: Vec<PathBuf> = below.iter().map(|(harness, _, version, prints, _)| install(&dir.0, *harness, version, prints, None)).collect();
    let project = crate::projects::project_for(&dir.0).unwrap();
    std::fs::create_dir_all(dir.0.join("state")).unwrap();
    crate::projects::save(&dir.0.join("state"), std::slice::from_ref(&project)).unwrap();
    let engine = crate::Engine::new(EngineConfig {
        harnesses: crate::testkit::harness::codex_home(config(&dir.0), dir.0.join("home")), state_dir: dir.0.join("state"),
        workflow_roots: vec![], tools: None,
        external: Vec::new(),
    }).unwrap();
    engine.checked().await;
    let installs = &engine.inner().installs;
    for ((harness, minimum, version, _, prints), exe) in below.into_iter().zip(exes) {
        let refusal = format!("{} {version} is older than {minimum}", harness.name());
        let incompatible = InstallState::Incompatible { version: version.into(), minimum: minimum.into(), path: exe.clone(), update_available: None, rollback_version: None };
        assert_eq!(installs.store().harness(harness).install, incompatible);
        assert_eq!(installs.inspect(harness).await, incompatible);
        let error = match harness {
            Harness::Codex => engine.sign_out(Harness::Codex).await.unwrap_err(),
            _ => engine.harness_options(&project.id, harness, None, None).await.unwrap_err(),
        };
        assert!(error.to_string().contains(&refusal), "{harness:?}: {error}");
        assert_eq!(Managed::over(installs).launch(harness).await.err(), Some(refusal.clone()));

        let older = std::fs::read(dir.0.join(format!("{}/active.json", folder_name(harness)))).unwrap();
        install(&dir.0, harness, minimum, prints, None);
        let launch = Managed::over(installs).launch(harness).await.unwrap();
        let spec = chirality_engine_anchor::SpawnSpec { lease: launch.lease.as_ref(), ..Default::default() };
        assert!(launch.anchor.spawn(&spec).unwrap().stop_handle().exited().await.success());
        drop(launch);
        assert!(started(&dir.0, harness, minimum).exists(), "{harness:?}: the minimum runs");

        std::fs::write(dir.0.join(format!("{}/active.json", folder_name(harness))), older).unwrap();
        assert_eq!(Managed::over(installs).launch(harness).await.err(), Some(refusal));
        assert_eq!(installs.store().harness(harness).install, incompatible, "{harness:?}");
        assert!(!runs(&dir.0, harness, version).exists(), "{harness:?}: never run, not even probed");
        assert!(runs(&dir.0, harness, minimum).exists(), "{harness:?}: the minimum is probed and run");
    }
    engine.shutdown().await;
}

fn folder_name(harness: Harness) -> &'static str {
    match harness {
        Harness::Codex => "codex",
        Harness::Antigravity => "antigravity",
        Harness::ClaudeCode => "claude-code",
    }
}

/// Another process holding `.lock` cannot stall shutdown or the
/// runtime's end: the wait for it looks at the stop signal, and the
/// blocking resolver is joined.
#[test]
fn shutdown_and_the_runtime_end_promptly_while_another_holds_the_lock() {
    let dir = Scratch::new();
    install(&dir.0, Harness::ClaudeCode, "2.1.338", "2.1.338 (Claude Code)", None);
    let held = File::open(dir.0.join("claude-code/.lock")).or_else(|_| File::create(dir.0.join("claude-code/.lock"))).unwrap();
    held.lock().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let started = std::time::Instant::now();
    runtime.block_on(async {
        let root = dir.0.join("engine");
        std::fs::create_dir_all(root.join("state")).unwrap();
        let config = EngineConfig { harnesses: crate::testkit::harness::codex_home(config(&dir.0), root.join("home")), state_dir: root.join("state"), workflow_roots: Vec::new(), tools: None, external: Vec::new() };
        let engine = crate::Engine::new(config).unwrap();
        assert_eq!(engine.snapshot().harnesses[Harness::ClaudeCode as usize].install, InstallState::Checking);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        engine.shutdown().await;
    });
    drop(runtime);
    assert!(started.elapsed() < std::time::Duration::from_secs(3), "took {:?}", started.elapsed());
}
