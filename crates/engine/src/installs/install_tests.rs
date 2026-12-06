use super::*;
use crate::Reach;
#[cfg(unix)]
pub(crate) use super::super::folder::{ActiveFile, Entry, Verified, VerifiedFile};
#[cfg(unix)]
use chirality_engine_anchor::hex;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

static N: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Scratch {
        let dir = std::env::temp_dir().join(format!("chirality-install-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir.canonicalize().unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn versions_are_read_from_what_each_harness_prints() {
    assert_eq!(parse_version("codex-cli 0.171.0").as_deref(), Some("0.171.0"));
    assert_eq!(parse_version("2.1.332 (Claude Code)").as_deref(), Some("2.1.332"));
    assert_eq!(parse_version("agy v1.5.23\n").as_deref(), Some("1.5.23"));
    assert_eq!(parse_version("x86_64 build 12 then 3.4.5.").as_deref(), Some("3.4.5"));
    assert_eq!(parse_version("no version here 1.2"), None);
    assert!(older("0.173.9", CODEX_MINIMUM));
    assert!(!older("0.174.0", CODEX_MINIMUM));
    assert!(!older("1.0.0", CODEX_MINIMUM));
    assert!(older("garbage", CODEX_MINIMUM), "a version that cannot be compared is not enough");
}

/// Only a path whose name ends in `.exe`, in any case, is one the Windows
/// launch runs: a byte-identical copy under another name is not runnable there.
#[test]
fn only_an_exe_is_launched_on_windows() {
    use super::super::folder::names_an_exe;
    for good in ["C:\\codex\\bin\\codex.exe", "codex.EXE", "x.Exe"] {
        assert!(names_an_exe(Path::new(good)), "{good}");
    }
    for bad in ["bin/codex.backup", "bin/codex", "codex.exe.bak", "codex.cmd", ".exe", "codex.ex"] {
        assert!(!names_an_exe(Path::new(bad)), "{bad}");
    }
}

/// A version is three plain ASCII-decimal numbers: no sign, no leading zero,
/// nothing empty. A folder named otherwise is never pruned.
#[test]
fn only_plain_decimal_versions_are_versions_and_pruned() {
    for bad in ["1.+2.3", "+1.0.0", "-1.0.0", "1.02.3", "01.2.3", "1..3", "1.2", "1.2.3.4", "1.2.3 ", "\u{0661}.2.3"] {
        assert_eq!(numbers(bad), None, "{bad}");
    }
    assert_eq!(numbers("0.171.0"), Some((0, 171, 0)));
    assert_eq!(numbers("10.0.20"), Some((10, 0, 20)));
    let dir = Scratch::new();
    for name in ["1.+2.3", "+1.0.0", "1.02.3", "0.170.0"] {
        std::fs::create_dir(dir.0.join(name)).unwrap();
    }
    super::super::folder::prune(&dir.0, &[]);
    for kept in ["1.+2.3", "+1.0.0", "1.02.3"] {
        assert!(dir.0.join(kept).is_dir(), "{kept} is not a version and is left alone");
    }
    assert!(!dir.0.join("0.170.0").exists(), "an unleased version is pruned");
}

/// A version folder and its control files must be real: a linked folder, a
/// linked `.verified.json` or `.in-use`, or a FIFO `.in-use` is refused at
/// once, never followed and never waited on.
#[cfg(unix)]
#[test]
fn a_release_is_a_real_folder_with_regular_control_files() {
    use super::super::folder::{lease, read_verified, release_files, remove_version};
    let dir = Scratch::new();
    let release = |name: &str| {
        let version = dir.0.join(name);
        std::fs::create_dir_all(version.join("bin")).unwrap();
        std::fs::write(version.join("bin/codex"), name).unwrap();
        version
    };
    let real = release("0.171.0");
    std::fs::write(real.join(".in-use"), b"").unwrap();
    managed::verified(&real, &["bin/codex"]);
    assert!(read_verified(&real).is_ok() && lease(&real).is_some());
    assert_eq!(release_files(&real).unwrap().len(), 1);

    let linked = dir.0.join("0.172.0");
    std::os::unix::fs::symlink(&real, &linked).unwrap();
    assert!(read_verified(&linked).is_err() && lease(&linked).is_none() && release_files(&linked).is_err(), "a linked version folder");

    let list = release("0.173.0");
    std::fs::write(list.join(".in-use"), b"").unwrap();
    std::os::unix::fs::symlink(real.join(".verified.json"), list.join(".verified.json")).unwrap();
    assert!(read_verified(&list).is_err(), "a linked .verified.json");
    assert!(release_files(&list).unwrap_err().contains(".verified.json"));

    let leased = release("0.174.0");
    std::os::unix::fs::symlink(real.join(".in-use"), leased.join(".in-use")).unwrap();
    assert!(lease(&leased).is_none(), "a linked .in-use");
    assert!(release_files(&leased).unwrap_err().contains(".in-use"));

    let fifo = release("0.175.0");
    assert!(std::process::Command::new("mkfifo").arg(fifo.join(".in-use")).status().unwrap().success());
    let started = std::time::Instant::now();
    assert!(lease(&fifo).is_none(), "a FIFO .in-use");
    assert!(release_files(&fifo).unwrap_err().contains(".in-use"));
    assert!(!remove_version(&fifo), "not pruned through it");
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "nothing waited on the FIFO");
}

/// Staging cleanup, under `.lock`, never waits on an `.owner` that is a FIFO
/// or follows one that is a link: those folders are left alone, and an
/// abandoned one beside them is still removed.
#[cfg(unix)]
#[test]
fn staging_cleanup_never_waits_on_a_fifo_or_link_owner() {
    use super::super::folder::clean_staging;
    let dir = Scratch::new();
    let staging = |name: &str| {
        let path = dir.0.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let fifo = staging(".staging-fifo");
    assert!(std::process::Command::new("mkfifo").arg(fifo.join(".owner")).status().unwrap().success());
    let linked = staging(".staging-link");
    std::fs::write(dir.0.join("elsewhere"), b"").unwrap();
    std::os::unix::fs::symlink(dir.0.join("elsewhere"), linked.join(".owner")).unwrap();
    let abandoned = staging(".staging-abandoned");
    std::fs::write(abandoned.join(".owner"), b"").unwrap();
    let started = std::time::Instant::now();
    clean_staging(&dir.0, None);
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "nothing waited on the FIFO");
    assert!(fifo.exists() && linked.exists(), "left alone");
    assert!(!abandoned.exists(), "an abandoned staging folder is removed");
    assert!(dir.0.join("elsewhere").exists());
}

#[test]
fn this_platform_is_a_supported_target_and_the_shared_folder_is_the_users() {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert_eq!(
        Harness::ALL.map(target),
        [Some("aarch64-apple-darwin"), Some("darwin_arm64"), Some("darwin-arm64")]
    );
    if let Some(dir) = default_dir() {
        assert!(dir.ends_with("Chirality/harnesses"), "{}", dir.display());
    }
    assert_eq!(component("0.171.0"), Some(Path::new("0.171.0")));
    assert_eq!(component("../x"), None);
    assert_eq!(relative("bin/codex"), Some(Path::new("bin/codex")));
    assert_eq!(relative("/bin/codex"), None);
    assert_eq!(relative("bin/../../codex"), None);
}

#[cfg(unix)]
pub(crate) mod managed {
    use super::*;

    pub fn script(path: &Path, body: &str) {
        crate::testkit::script_exe::script_exe(path, body);
    }

    pub fn sha(path: &Path) -> String {
        use sha2::Digest;
        hex(&sha2::Sha256::digest(std::fs::read(path).unwrap()))
    }

    /// Where the executable [`install`] makes for `harness` `version` marks that it ran.
    pub fn started(dir: &Path, harness: Harness, version: &str) -> PathBuf {
        dir.join(".tools").join(folder_name(harness)).join(version).join("started")
    }

    /// A managed version of `harness` in `<dir>/<harness>/<version>/`, active, with `previous` named;
    /// Codex's with its `.verified.json`. The version folder holds only the
    /// executable, `.in-use` and that list: the script it runs, and its
    /// [`started`] mark, are kept outside it.
    pub fn install(dir: &Path, harness: Harness, version: &str, prints: &str, previous: Option<&str>) -> PathBuf {
        let folder = dir.join(folder_name(harness));
        let exe = folder.join(version).join("bin/tool");
        let source = dir.join(".tools").join(folder_name(harness)).join(version).join("tool");
        script(&source, &format!("test \"$1\" = --version && {{ echo '{prints}'; exit 0; }}\ntouch '{}'", started(dir, harness, version).display()));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::copy(&source, &exe).unwrap();
        std::fs::write(folder.join(version).join(".in-use"), b"").unwrap();
        let entry = |v: &str| Entry { version: v.into(), executable: "bin/tool".into(), sha256: sha(&exe) };
        let file = ActiveFile { active: entry(version), previous: previous.map(entry) };
        std::fs::write(folder.join("active.json"), serde_json::to_vec(&file).unwrap()).unwrap();
        if harness == Harness::Codex {
            verified(&folder.join(version), &["bin/tool"]);
        }
        exe
    }

    /// Writes `.verified.json` listing `files` with their digests now.
    pub fn verified(version: &Path, files: &[&str]) {
        let files = files.iter().map(|f| VerifiedFile { path: (*f).into(), sha256: sha(&version.join(f)) }).collect();
        std::fs::write(version.join(".verified.json"), serde_json::to_vec(&Verified { files }).unwrap()).unwrap();
    }

    pub fn config(dir: &Path) -> HarnessesConfig {
        HarnessesConfig { managed_dir: Some(dir.to_path_buf()), ..HarnessesConfig::default() }
    }

    #[tokio::test]
    async fn the_active_version_is_verified_probed_and_offered_with_its_rollback() {
        let dir = Scratch::new();
        let exe = install(&dir.0, Harness::ClaudeCode, "2.1.332", "2.1.332 (Claude Code)", Some("2.1.300"));
        let installs = Installs::alone(&config(&dir.0));
        assert!(installs.managed(Harness::ClaudeCode));
        let ready = InstallState::Ready { version: "2.1.332".into(), path: exe, update_available: None, rollback_version: Some("2.1.300".into()) };
        assert_eq!(installs.quick(Harness::ClaudeCode), None, "it has to be checked");
        assert_eq!(installs.inspect(Harness::ClaudeCode).await, ready);
        assert_eq!(installs.quick(Harness::Antigravity), Some(InstallState::NotInstalled), "no active.json, known at once");
        assert_eq!(installs.inspect(Harness::Antigravity).await, InstallState::NotInstalled);
    }

    #[tokio::test]
    async fn an_active_executable_that_no_longer_matches_its_digest_is_failed_and_never_runs() {
        let dir = Scratch::new();
        let marker = dir.0.join("ran");
        let exe = install(&dir.0, Harness::Antigravity, "1.5.23", "1.5.23", None);
        std::fs::write(&exe, format!("#!/bin/sh\ntouch '{}'\necho 1.5.23\n", marker.display())).unwrap();
        let installs = Installs::alone(&config(&dir.0));
        let InstallState::Failed { message } = installs.inspect(Harness::Antigravity).await else { panic!("not failed") };
        assert!(message.contains("does not match"), "{message}");
        assert!(!marker.exists(), "nothing ran");
    }

    #[tokio::test]
    async fn managed_codex_launch_refuses_the_previous_release_and_runs_the_minimum() {
        let dir = Scratch::new();
        let exe = install(&dir.0, Harness::Codex, "0.173.0", "codex-cli 0.173.0", None);
        let engine = crate::Engine::new(EngineConfig {
            harnesses: config(&dir.0), codex_home: Some(dir.0.join("home")), state_dir: dir.0.join("state"),
            workflow_roots: vec![], codex_settings: vec![], tools: None,
        }).unwrap();
        engine.checked().await;
        assert_eq!(engine.sign_out().await, Err(EngineError::CodexUnavailable { message: "Codex 0.173.0 is older than 0.174.0".into() }));
        let state = InstallState::Incompatible { version: "0.173.0".into(), minimum: "0.174.0".into(), path: exe, update_available: None, rollback_version: None };
        let installs = &engine.inner().installs;
        assert_eq!(installs.store().harness(Harness::Codex).install, state);
        assert!(!started(&dir.0, Harness::Codex, "0.173.0").exists());

        install(&dir.0, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
        let exe = installs.launch(Harness::Codex).await.unwrap();
        let spec = chirality_engine_anchor::SpawnSpec { lease: exe.lease.as_ref(), ..Default::default() };
        assert!(exe.anchor.spawn(&spec).unwrap().stop_handle().exited().await.success());
        assert!(started(&dir.0, Harness::Codex, "0.174.0").exists());
        engine.shutdown().await;
    }

    /// Codex's `.verified.json` is required and covers its executable and every helper put on its `PATH`.
    #[tokio::test]
    async fn codex_is_ready_only_with_a_verified_list_covering_every_file() {
        let dir = Scratch::new();
        install(&dir.0, Harness::Codex, "0.174.0", "codex-cli 0.174.0", None);
        let version = dir.0.join("codex/0.174.0");
        std::fs::create_dir_all(version.join("codex-path")).unwrap();
        std::fs::write(version.join("codex-path/rg"), b"rg").unwrap();
        let failed = |expected: &'static str| {
            let dir = dir.0.clone();
            async move {
                let state = Installs::alone(&config(&dir)).inspect(Harness::Codex).await;
                let InstallState::Failed { message } = &state else { panic!("not failed: {state:?}") };
                assert!(message.contains(expected), "{message}");
            }
        };
        std::fs::remove_file(version.join(".verified.json")).unwrap();
        failed("file list is missing").await;
        std::fs::write(version.join(".verified.json"), br#"{"files":[]}"#).unwrap();
        failed("does not cover its executable").await;
        verified(&version, &["bin/tool"]);
        failed("codex-path/rg is not in its file list").await;
        let list = Verified { files: vec![VerifiedFile { path: "bin/tool".into(), sha256: sha(&version.join("bin/tool")) }, VerifiedFile { path: "codex-path/rg".into(), sha256: hex(&[0u8; 32]) }] };
        std::fs::write(version.join(".verified.json"), serde_json::to_vec(&list).unwrap()).unwrap();
        failed("codex-path/rg").await;
        verified(&version, &["bin/tool", "codex-path/rg"]);
        assert!(matches!(Installs::alone(&config(&dir.0)).inspect(Harness::Codex).await, InstallState::Ready { .. }));
        std::fs::write(version.join("codex-path/rg"), b"changed").unwrap();
        failed("codex-path/rg").await;
        verified(&version, &["bin/tool", "codex-path/rg"]);
        std::fs::write(version.join("codex-path/extra"), b"extra").unwrap();
        failed("codex-path/extra is not in its file list").await;
    }

    #[tokio::test]
    async fn a_path_override_is_probed_and_never_managed() {
        let dir = Scratch::new();
        let exe = dir.0.join("own/claude");
        script(&exe, "echo '2.1.336 (Claude Code)'");
        let mut harnesses = config(&dir.0);
        harnesses.claude_code.path_override = Some(exe.clone());
        harnesses.antigravity.path_override = Some(dir.0.join("missing-agy"));
        let installs = Installs::alone(&harnesses);
        assert!(!installs.managed(Harness::ClaudeCode));
        assert!(installs.managed(Harness::Codex));
        assert_eq!(installs.inspect(Harness::ClaudeCode).await, InstallState::Ready { version: "2.1.336".into(), path: exe, update_available: None, rollback_version: None });
        let InstallState::Failed { message } = installs.inspect(Harness::Antigravity).await else { panic!("not failed") };
        assert!(message.contains("cannot be used"), "{message}");
        assert_eq!(installs.quick(Harness::Antigravity), Some(InstallState::Failed { message }), "known at once, in the same words");
        let silent = dir.0.join("own/silent");
        script(&silent, "exit 0");
        harnesses.codex.path_override = Some(silent);
        let InstallState::Failed { message } = Installs::alone(&harnesses).inspect(Harness::Codex).await else { panic!("not failed") };
        assert!(message.contains("did not report its version"), "{message}");
    }

    #[test]
    fn a_harness_folder_whose_lock_cannot_be_taken_is_failed_not_missing() {
        let dir = Scratch::new();
        install(&dir.0, Harness::ClaudeCode, "2.1.332", "2.1.332", None);
        std::fs::create_dir_all(dir.0.join("claude-code/.lock")).unwrap();
        let InstallState::Failed { message } = Installs::alone(&config(&dir.0)).resolve(Harness::ClaudeCode, &watch::channel(false).1).err().unwrap() else { panic!("not failed") };
        assert!(message.contains("cannot be read"), "{message}");
        let none = HarnessesConfig { managed_dir: Some(dir.0.join("nothing-here")), ..HarnessesConfig::default() };
        assert!(matches!(Installs::alone(&none).resolve(Harness::ClaudeCode, &watch::channel(false).1), Err(InstallState::NotInstalled)));
    }

    /// A managed version's probe runs with its lease: the probe reports its
    /// version only when one of its open descriptors is that `.in-use`.
    #[tokio::test]
    async fn a_managed_version_probe_holds_the_lease() {
        let dir = Scratch::new();
        let exe = install(&dir.0, Harness::ClaudeCode, "2.1.332", "unused", None);
        let in_use = dir.0.join("claude-code/2.1.332/.in-use");
        let source = dir.0.join("leased.c");
        std::fs::write(
            &source,
            format!(
                "#include <stdio.h>\n#include <sys/stat.h>\nint main(void) {{\n  struct stat want, open;\n  if (stat(\"{}\", &want) != 0) return 2;\n  for (int fd = 3; fd < 1024; fd++)\n    if (fstat(fd, &open) == 0 && open.st_dev == want.st_dev && open.st_ino == want.st_ino) {{ puts(\"2.1.332 (Claude Code)\"); return 0; }}\n  return 3;\n}}\n",
                in_use.display()
            ),
        )
        .unwrap();
        std::fs::remove_file(&exe).unwrap();
        assert!(std::process::Command::new("cc").arg("-o").arg(&exe).arg(&source).status().unwrap().success());
        let entry = Entry { version: "2.1.332".into(), executable: "bin/tool".into(), sha256: sha(&exe) };
        std::fs::write(dir.0.join("claude-code/active.json"), serde_json::to_vec(&ActiveFile { active: entry, previous: None }).unwrap()).unwrap();
        let state = Installs::alone(&config(&dir.0)).inspect(Harness::ClaudeCode).await;
        assert!(matches!(&state, InstallState::Ready { version, .. } if version == "2.1.332"), "{state:?}");
    }

    /// An `active.json` that is not a file, or cannot be looked at, is a
    /// damaged installation, not a missing one.
    #[tokio::test]
    async fn an_active_json_not_known_absent_is_checked_and_failed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::new();
        std::fs::create_dir_all(dir.0.join("claude-code/active.json")).unwrap();
        let installs = Installs::alone(&config(&dir.0));
        assert_eq!(installs.quick(Harness::ClaudeCode), None, "a folder at active.json is checked");
        assert!(matches!(installs.inspect(Harness::ClaudeCode).await, InstallState::Failed { .. }));

        install(&dir.0, Harness::Antigravity, "1.5.23", "1.5.23", None);
        struct Restore(PathBuf);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }
        let folder = dir.0.join("antigravity");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore = Restore(folder.clone());
        if std::fs::metadata(folder.join("active.json")).is_ok() {
            return; // Permissions are not enforced here (root).
        }
        assert_eq!(installs.quick(Harness::Antigravity), None, "an unreadable folder is checked");
        let state = installs.inspect(Harness::Antigravity).await;
        assert!(matches!(state, InstallState::Failed { .. }), "{state:?}");
    }

    #[tokio::test]
    async fn a_launch_holds_the_versions_lease_until_it_is_dropped() {
        let dir = Scratch::new();
        install(&dir.0, Harness::ClaudeCode, "2.1.332", "2.1.332", None);
        let installs = Installs::alone(&config(&dir.0));
        let launch = installs.launch(Harness::ClaudeCode).await.unwrap();
        assert!(launch.managed());
        let in_use = File::open(dir.0.join("claude-code/2.1.332/.in-use")).unwrap();
        assert!(in_use.try_lock().is_err(), "leased");
        drop(launch);
        // A process another test is starting can hold a copy for the instant between its fork and exec.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while matches!(in_use.try_lock(), Err(std::fs::TryLockError::WouldBlock)) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        in_use.try_lock().expect("free once the launch is gone");
    }

    /// A FIFO at `active.json` fails at once, as a damaged installation, and
    /// never holds `.lock` waiting for a writer.
    #[tokio::test]
    async fn a_fifo_at_active_json_fails_at_once() {
        let dir = Scratch::new();
        let folder = dir.0.join("claude-code");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(folder.join("active.json")).status().unwrap().success());
        let installs = Installs::alone(&config(&dir.0));
        let started = std::time::Instant::now();
        let state = tokio::time::timeout(std::time::Duration::from_secs(5), installs.inspect(Harness::ClaudeCode)).await.expect("not held by the FIFO");
        assert!(matches!(&state, InstallState::Failed { message } if message.contains("cannot be read")), "{state:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        let lock = File::open(folder.join(".lock")).unwrap();
        // A process another test is starting can hold a copy for the instant between its fork and exec.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while lock.try_lock().is_err() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        lock.try_lock().expect(".lock is free again");
    }

    /// Another process holding `.lock` cannot stall shutdown or the
    /// runtime's end: the wait for it looks at the stop signal, and the
    /// blocking resolver is joined.
    #[test]
    fn shutdown_and_the_runtime_end_promptly_while_another_holds_the_lock() {
        let dir = Scratch::new();
        install(&dir.0, Harness::ClaudeCode, "2.1.332", "2.1.332 (Claude Code)", None);
        let held = File::open(dir.0.join("claude-code/.lock")).or_else(|_| File::create(dir.0.join("claude-code/.lock"))).unwrap();
        held.lock().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let started = std::time::Instant::now();
        runtime.block_on(async {
            let root = dir.0.join("engine");
            std::fs::create_dir_all(root.join("state")).unwrap();
            let config = EngineConfig { harnesses: config(&dir.0), codex_home: Some(root.join("home")), state_dir: root.join("state"), workflow_roots: Vec::new(), codex_settings: Vec::new(), tools: None };
            let engine = crate::Engine::new(config).unwrap();
            assert_eq!(engine.snapshot().harnesses[Harness::ClaudeCode as usize].install, InstallState::Checking);
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            engine.shutdown().await;
        });
        drop(runtime);
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "took {:?}", started.elapsed());
    }
}

/// Settling waits for a first check at most its limit, then ends it.
#[tokio::test(start_paused = true)]
async fn settling_ends_a_first_check_that_does_not_end_in_time() {
    let dir = Scratch::new();
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&dir.0, None, None, None));
    installs.track(tokio::spawn(std::future::pending::<()>()));
    let began = tokio::time::Instant::now();
    installs.settle().await;
    assert!(began.elapsed() >= std::time::Duration::from_secs(5), "{:?}", began.elapsed());
}

