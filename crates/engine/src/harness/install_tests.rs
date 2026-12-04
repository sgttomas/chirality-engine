use super::*;
use crate::embedded::probe::hex;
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
    assert!(older("0.170.9", CODEX_MINIMUM));
    assert!(!older("0.171.0", CODEX_MINIMUM));
    assert!(!older("1.0.0", CODEX_MINIMUM));
    assert!(older("garbage", CODEX_MINIMUM), "a version that cannot be compared is not enough");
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

#[cfg(target_os = "macos")]
pub(crate) mod managed {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    pub fn script(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn sha(path: &Path) -> String {
        use sha2::Digest;
        hex(&sha2::Sha256::digest(std::fs::read(path).unwrap()))
    }

    /// A managed version of `harness` in `<dir>/<harness>/<version>/`, active, with `previous` named.
    pub fn install(dir: &Path, harness: Harness, version: &str, prints: &str, previous: Option<&str>) -> PathBuf {
        let folder = dir.join(folder_name(harness));
        let exe = folder.join(version).join("bin/tool");
        script(&exe, &format!("echo '{prints}'"));
        std::fs::write(folder.join(version).join(".in-use"), b"").unwrap();
        let entry = |v: &str| Entry { version: v.into(), executable: "bin/tool".into(), sha256: sha(&exe) };
        let file = ActiveFile { active: entry(version), previous: previous.map(entry) };
        std::fs::write(folder.join("active.json"), serde_json::to_vec(&file).unwrap()).unwrap();
        exe
    }

    pub fn config(dir: &Path) -> HarnessesConfig {
        HarnessesConfig { managed_dir: Some(dir.to_path_buf()), ..HarnessesConfig::default() }
    }

    #[tokio::test]
    async fn the_active_version_is_verified_probed_and_offered_with_its_rollback() {
        let dir = Scratch::new();
        let exe = install(&dir.0, Harness::ClaudeCode, "2.1.332", "2.1.332 (Claude Code)", Some("2.1.300"));
        let installs = Installs::new(&config(&dir.0));
        assert!(installs.managed(Harness::ClaudeCode));
        let ready = InstallState::Ready { version: "2.1.332".into(), path: exe, update_available: None, rollback_version: Some("2.1.300".into()) };
        assert_eq!(installs.inspect(Harness::ClaudeCode).await, ready);
        assert_eq!(installs.inspect(Harness::Antigravity).await, InstallState::NotInstalled, "no active.json");
    }

    #[tokio::test]
    async fn an_active_executable_that_no_longer_matches_its_digest_is_failed_and_never_runs() {
        let dir = Scratch::new();
        let marker = dir.0.join("ran");
        let exe = install(&dir.0, Harness::Antigravity, "1.5.23", "1.5.23", None);
        std::fs::write(&exe, format!("#!/bin/sh\ntouch '{}'\necho 1.5.23\n", marker.display())).unwrap();
        let installs = Installs::new(&config(&dir.0));
        let InstallState::Failed { message } = installs.inspect(Harness::Antigravity).await else { panic!("not failed") };
        assert!(message.contains("does not match"), "{message}");
        assert!(!marker.exists(), "nothing ran");
    }

    #[tokio::test]
    async fn codex_below_its_minimum_is_incompatible() {
        let dir = Scratch::new();
        let exe = install(&dir.0, Harness::Codex, "0.170.0", "codex-cli 0.170.0", None);
        let state = Installs::new(&config(&dir.0)).inspect(Harness::Codex).await;
        assert_eq!(state, InstallState::Incompatible { version: "0.170.0".into(), minimum: "0.171.0".into(), path: exe, update_available: None, rollback_version: None });
    }

    #[tokio::test]
    async fn a_codex_file_that_differs_from_its_verified_list_is_failed() {
        let dir = Scratch::new();
        install(&dir.0, Harness::Codex, "0.171.0", "codex-cli 0.171.0", None);
        let version = dir.0.join("codex/0.171.0");
        std::fs::create_dir_all(version.join("codex-path")).unwrap();
        std::fs::write(version.join("codex-path/rg"), b"rg").unwrap();
        let list = Verified { files: vec![VerifiedFile { path: "codex-path/rg".into(), sha256: hex(&[0u8; 32]) }] };
        std::fs::write(version.join(".verified.json"), serde_json::to_vec(&list).unwrap()).unwrap();
        let InstallState::Failed { message } = Installs::new(&config(&dir.0)).inspect(Harness::Codex).await else { panic!("not failed") };
        assert!(message.contains("codex-path/rg"), "{message}");
        let list = Verified { files: vec![VerifiedFile { path: "codex-path/rg".into(), sha256: sha(&version.join("codex-path/rg")) }] };
        std::fs::write(version.join(".verified.json"), serde_json::to_vec(&list).unwrap()).unwrap();
        assert!(matches!(Installs::new(&config(&dir.0)).inspect(Harness::Codex).await, InstallState::Ready { .. }));
    }

    #[tokio::test]
    async fn a_path_override_is_probed_and_never_managed() {
        let dir = Scratch::new();
        let exe = dir.0.join("own/claude");
        script(&exe, "echo '2.1.336 (Claude Code)'");
        let mut harnesses = config(&dir.0);
        harnesses.claude_code.path_override = Some(exe.clone());
        harnesses.antigravity.path_override = Some(dir.0.join("missing-agy"));
        let installs = Installs::new(&harnesses);
        assert!(!installs.managed(Harness::ClaudeCode));
        assert!(installs.managed(Harness::Codex));
        assert_eq!(installs.inspect(Harness::ClaudeCode).await, InstallState::Ready { version: "2.1.336".into(), path: exe, update_available: None, rollback_version: None });
        let InstallState::Failed { message } = installs.inspect(Harness::Antigravity).await else { panic!("not failed") };
        assert!(message.contains("cannot be used"), "{message}");
        let silent = dir.0.join("own/silent");
        script(&silent, "exit 0");
        harnesses.codex.path_override = Some(silent);
        let InstallState::Failed { message } = Installs::new(&harnesses).inspect(Harness::Codex).await else { panic!("not failed") };
        assert!(message.contains("did not report its version"), "{message}");
    }

    #[test]
    fn a_launch_holds_the_versions_lease_until_it_is_dropped() {
        let dir = Scratch::new();
        install(&dir.0, Harness::ClaudeCode, "2.1.332", "2.1.332", None);
        let installs = Installs::new(&config(&dir.0));
        let launch = installs.launch(Harness::ClaudeCode).unwrap();
        assert!(launch.managed());
        let in_use = File::open(dir.0.join("claude-code/2.1.332/.in-use")).unwrap();
        assert!(in_use.try_lock().is_err(), "leased");
        drop(launch);
        in_use.try_lock().expect("free once the launch is gone");
    }
}
