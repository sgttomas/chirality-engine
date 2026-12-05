use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

pub async fn run(binary: &Path, scratch: &Path, base_url: &str, case: &str, signed_in: bool) {
    let binary = binary.canonicalize().unwrap();
    let folder = |name: &str| OsString::from(scratch.join(name));
    let mut env: Vec<(&str, OsString)> = vec![
        ("HOME", folder("userhome")),
        ("TMPDIR", folder("tmp")),
        ("CODEX_HOME", folder("home")),
        ("CLAUDE_CONFIG_DIR", folder("profile")),
        ("XDG_CONFIG_HOME", folder("config")),
        ("XDG_CACHE_HOME", folder("cache")),
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".into()),
        ("HTTP_PROXY", "http://127.0.0.1:1".into()),
        ("HTTPS_PROXY", "http://127.0.0.1:1".into()),
        ("NO_PROXY", "127.0.0.1,localhost".into()),
        ("ANTHROPIC_BASE_URL", base_url.into()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
        ("DISABLE_AUTOUPDATER", "1".into()),
        ("CHIRALITY_TEST_CLAUDE", binary.clone().into()),
        ("CHIRALITY_CLAUDE_TEST_CHILD", scratch.into()),
    ];
    if signed_in {
        env.push(("ANTHROPIC_API_KEY", "loopback-only".into()));
    }
    let passed = super::harness::run_isolated(&binary, scratch, case, &env, Duration::from_secs(90)).await;
    assert!(passed, "Claude Code engine acceptance subprocess failed");
}
