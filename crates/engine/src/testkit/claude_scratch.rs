use std::path::Path;

pub async fn run(binary: &Path, scratch: &Path, base_url: &str, case: &str, signed_in: bool) {
    let binary = binary.canonicalize().unwrap();
    let mut command = super::harness::isolated_command(&binary, scratch);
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
