use std::path::Path;
use tokio::process::Command;

pub async fn run(binary: &Path, scratch: &Path, base_url: &str, case: &str, signed_in: bool) {
    let test = std::env::current_exe().unwrap();
    let binary = binary.canonicalize().unwrap();
    let mut command;
    #[cfg(target_os = "macos")]
    {
        // A normal (non-bare) CLI exercises questions. Block access to the person's keychain and
        // home even when macOS resolves them independently of HOME. Only loopback is reachable.
        command = Command::new("/usr/bin/sandbox-exec");
        command
            .arg("-D")
            .arg(format!("PERSON_HOME={}", std::env::var("HOME").unwrap()))
            .arg("-D")
            .arg(format!("HARNESS={}", binary.display()))
            .arg("-D")
            .arg(format!("TEST_EXE={}", test.display()))
            .arg("-D")
            .arg(format!("SCRATCH={}", scratch.display()))
            .arg("-p")
            .arg(
                r##"(version 1)
(allow default)
(deny file-read* file-write* (subpath (param "PERSON_HOME")))
(allow file-read-metadata (path-ancestors (param "SCRATCH")))
(allow file-read* file-write* (subpath (param "SCRATCH")))
(allow file-read* (literal (param "HARNESS")) (literal (param "TEST_EXE")))
(deny process-exec (literal "/usr/bin/security"))
(deny mach-lookup (global-name-regex #"(?i:securityd|keychain|SecurityAgent)"))
(deny file-read* (subpath "/Library/Keychains") (subpath "/System/Library/Keychains"))
(deny network*)
(allow network* (local unix-socket))
(allow network-outbound (remote ip "localhost:*"))
(allow network-inbound (local ip "localhost:*"))
"##,
            )
            .arg(test);
    }
    #[cfg(not(target_os = "macos"))]
    {
        command = Command::new(test);
    }
    command
        .current_dir(scratch)
        .env_clear()
        .env("HOME", scratch.join("userhome"))
        .env("TMPDIR", scratch.join("tmp"))
        .env("CODEX_HOME", scratch.join("home"))
        .env("CLAUDE_CONFIG_DIR", scratch.join("profile"))
        .env("XDG_CONFIG_HOME", scratch.join("config"))
        .env("XDG_CACHE_HOME", scratch.join("cache"))
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("ANTHROPIC_BASE_URL", base_url)
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CHIRALITY_TEST_CLAUDE", binary)
        .env("CHIRALITY_CLAUDE_TEST_CHILD", scratch)
        .args(["--ignored", "--exact", case, "--nocapture"])
        .kill_on_drop(true);
    if signed_in {
        command.env("ANTHROPIC_API_KEY", "loopback-only");
    }
    let status = tokio::time::timeout(std::time::Duration::from_secs(90), command.status())
        .await
        .expect("Claude Code test timed out")
        .unwrap();
    assert!(status.success(), "Claude Code engine acceptance subprocess failed");
}
