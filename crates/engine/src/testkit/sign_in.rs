//! The managed launch and account transitions on both sides of first use.
//! No login request goes to a provider. These test releases have no network code.

use std::path::Path;
use std::time::Duration;

use super::managed::{engine, settled, until};
use super::minimum_versions::{offer_binary, prints};
use super::processes::{pid_in, running};
use super::releases::{Scratch, Server};
use crate::*;

const NATIVE: [Harness; 2] = [Harness::ClaudeCode, Harness::Antigravity];

/// The synthetic release checks its arguments, and on ACP the handshake and
/// browser method. Its only outputs are protocol responses and a test marker.
pub(super) fn executable(root: &Path, h: Harness, version: &str, behavior: &str) -> Vec<u8> {
    let file = root.join("login-test");
    let source = format!(r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/stat.h>
static int holds_release(void) {{
    struct stat expected, held;
    if (stat(".in-use", &expected)) return 0;
    for (int fd = 3; fd < sysconf(_SC_OPEN_MAX); ++fd) {{
        if (!fstat(fd, &held) && held.st_dev == expected.st_dev && held.st_ino == expected.st_ino) return 1;
    }}
    return 0;
}}
int main(int argc, char **argv) {{
    if (argc == 2 && !strcmp(argv[1], "--version")) {{ puts("{}"); return 0; }}
    const char *behavior = "{behavior}";
    struct stat in;
    if (fstat(0, &in) || !S_ISFIFO(in.st_mode) || !holds_release()) return 10;
    int acp = {};
    if (acp) {{
        if (argc != 2 || strcmp(argv[1], "acp")) return 11;
        char line[4096];
        if (!fgets(line, sizeof line, stdin) || !strstr(line, "\"method\":\"initialize\"")) return 12;
        const char *method = !strcmp(behavior, "missing") ? "terminal-login" : "oauth-personal";
        const char *kind = !strcmp(behavior, "terminal") ? ",\"type\":\"terminal\"" : "";
        printf("{{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{{\"protocolVersion\":1,\"authMethods\":[{{\"id\":\"%s\"%s}}]}}}}\n", method, kind);
        fflush(stdout);
        if (!fgets(line, sizeof line, stdin)) return 13;
        if (!strstr(line, "\"method\":\"authenticate\"") || !strstr(line, "\"methodId\":\"oauth-personal\"") || strstr(line, "_meta")) return 14;
    }} else {{
        if (argc != 3 || strcmp(argv[1], "auth") || strcmp(argv[2], "login")) return 15;
        if (!getenv("DISABLE_AUTOUPDATER") || strcmp(getenv("DISABLE_AUTOUPDATER"), "1")) return 16;
    }}
    if (!strcmp(behavior, "hold")) {{
        FILE *mark = fopen({:?}, "w");
        if (!mark) return 17;
        fprintf(mark, "%d", getpid());
        fclose(mark);
        sleep(600);
        return 18;
    }}
    if (!strcmp(behavior, "bad")) {{
        puts("{{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":false}}");
        return 0;
    }}
    if (!strcmp(behavior, "error")) {{
        fprintf(stderr, "private test diagnostic");
        puts("{{\"jsonrpc\":\"2.0\",\"id\":2,\"error\":{{\"code\":-32000,\"message\":\"private test diagnostic\"}}}}");
        return 1;
    }}
    if (acp) puts("{{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{{}}}}");
    return 0;
}}
"#, prints(h, version), u8::from(h == Harness::Antigravity), root.join("login.pid"));
    let c = file.with_extension("c");
    std::fs::write(&c, source).unwrap();
    assert!(std::process::Command::new("cc").arg("-o").arg(&file).arg(c).status().unwrap().success());
    std::fs::read(file).unwrap()
}

async fn installed(h: Harness, behavior: &str) -> (Scratch, Engine) {
    install(&[h], behavior).await
}

pub(super) async fn install(harnesses: &[Harness], behavior: &str) -> (Scratch, Engine) {
    let dir = Scratch::new("sign-in");
    let server = Server::start().await;
    let engine = engine(&dir, &server).await;
    for &h in harnesses {
        let version = chirality_engine_install::versions(h).tested;
        offer_binary(&server, h, version, &executable(&dir.0, h, version, behavior));
        engine.install_harness(h).await.unwrap();
        until(&engine, h, settled).await;
    }
    (dir, engine)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn managed_sign_in_before_a_project_and_again_in_the_workspace() {
    for h in NATIVE {
        let (dir, engine) = installed(h, "success").await;
        assert!(engine.snapshot().projects.is_empty());
        for fresh in [true, false] {
            if !fresh {
                engine.add_project(dir.0.join("project")).await.unwrap();
            }
            let mut events = engine.subscribe();
            engine.sign_in(h).await.unwrap();
            let snapshot = engine.snapshot();
            assert!(matches!(snapshot.harnesses[h as usize].account, Account::SignedIn { email: None, plan: None }));
            assert!(snapshot.threads.is_empty());
            let mut accounts = Vec::new();
            while let Ok(n) = events.try_recv() {
                if let Event::Harness { state } = n.event {
                    assert_eq!(state.harness, h);
                    accounts.push(state.account);
                }
            }
            assert_eq!(accounts, [Account::BrowserSignIn, Account::SignedIn { email: None, plan: None }]);
        }
        engine.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_logins_are_retryable_without_forwarding_diagnostics_or_treating_a_missing_method_as_success() {
    for (h, behavior) in [
        (Harness::ClaudeCode, "error"), (Harness::Antigravity, "error"),
        (Harness::Antigravity, "terminal"), (Harness::Antigravity, "missing"), (Harness::Antigravity, "bad"),
    ] {
        let (_dir, engine) = installed(h, behavior).await;
        for _ in 0..2 {
            let result = tokio::time::timeout(Duration::from_secs(10), engine.sign_in(h)).await.unwrap();
            assert_eq!(result, Err(EngineError::Invalid { message: format!("{} sign-in failed. Try again.", h.name()) }));
            assert_eq!(engine.snapshot().harnesses[h as usize].account, Account::Unknown);
        }
        engine.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_and_shutdown_reap_the_login_even_when_its_caller_has_gone() {
    for h in NATIVE {
        let (dir, engine) = installed(h, "hold").await;
        let marker = dir.0.join("login.pid");
        for shutdown in [false, true] {
            let caller = engine.clone();
            let task = tokio::spawn(async move { caller.sign_in(h).await });
            let pid = pid_in(&marker).await;
            std::fs::remove_file(&marker).unwrap();
            assert!(running(&pid));
            until(&engine, h, |s| s.account == Account::BrowserSignIn).await;
            assert!(engine.sign_in(h).await.unwrap_err().to_string().contains("already in progress"));
            let other = if h == Harness::ClaudeCode { Harness::Antigravity } else { Harness::ClaudeCode };
            engine.cancel_sign_in(other).await.unwrap();
            assert!(running(&pid));
            if shutdown {
                task.abort();
                tokio::time::timeout(Duration::from_secs(10), engine.shutdown()).await.unwrap();
                assert!(engine.sign_in(h).await.is_err());
            } else {
                tokio::time::timeout(Duration::from_secs(10), engine.cancel_sign_in(h)).await.unwrap().unwrap();
                assert!(!running(&pid), "Cancel returned before the login process ended");
                tokio::time::timeout(Duration::from_secs(10), task).await.unwrap().unwrap().unwrap();
                assert_eq!(engine.snapshot().harnesses[h as usize].account, Account::Unknown);
            }
            assert!(!running(&pid));
        }
    }
}

#[tokio::test]
async fn unfinished_browser_logins_time_out_and_release_the_supplier() {
    for h in NATIVE {
        let (dir, engine) = installed(h, "hold").await;
        let caller = engine.clone();
        let task = tokio::spawn(async move { caller.sign_in(h).await });
        let pid = pid_in(&dir.0.join("login.pid")).await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(290)).await;
        tokio::task::yield_now().await;
        assert!(!task.is_finished() && running(&pid));
        tokio::time::advance(Duration::from_secs(11)).await;
        tokio::time::resume();
        let result = tokio::time::timeout(Duration::from_secs(10), task).await.unwrap().unwrap();
        assert_eq!(result, Err(EngineError::Invalid { message: format!("{} sign-in timed out. Try again.", h.name()) }));
        assert!(!running(&pid));
        assert_eq!(engine.snapshot().harnesses[h as usize].account, Account::Unknown);
        engine.shutdown().await;
    }
}

#[tokio::test]
async fn a_missing_or_closed_supplier_cannot_sign_in() {
    let dir = Scratch::new("no-sign-in");
    let engine = engine(&dir, &Server::start().await).await;
    for h in NATIVE {
        assert!(engine.sign_in(h).await.unwrap_err().to_string().contains("not installed"));
        assert_eq!(engine.snapshot().harnesses[h as usize].account, Account::Unknown);
    }
    engine.inner().harnesses.close(None).await;
    for h in NATIVE {
        assert!(engine.sign_in(h).await.unwrap_err().to_string().contains("shut down"));
    }
    engine.shutdown().await;
}

#[test]
fn bare_overrides_use_the_executables_directory_for_sign_in() {
    use super::script_exe::script_exe;
    let dir = Scratch::new("bare-login");
    script_exe(&dir.0.join("claude"), r#"
        if [ "$1" = --version ]; then echo '2.1.337 (Claude Code)'; exit 0; fi
        [ "$*" = 'auth login' ]
    "#);
    script_exe(&dir.0.join("agy"), r#"
        if [ "$1" = --version ]; then echo '1.5.22'; exit 0; fi
        [ "$*" = acp ] || exit 1
        read -r hello || exit 1
        echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"authMethods":[{"id":"oauth-personal"}]}}'
        read -r request || exit 1
        echo '{"jsonrpc":"2.0","id":2,"result":{}}'
    "#);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "testkit::sign_in::isolated_bare_overrides", "--nocapture"])
        .current_dir(&dir.0).env_clear()
        .env("HOME", dir.0.join("home")).env("TMPDIR", &dir.0).env("CODEX_HOME", dir.0.join("home"))
        .env("CHIRALITY_BARE_LOGIN", &dir.0)
        .status().unwrap();
    assert!(status.success());
}

#[tokio::test]
#[ignore = "started from the scratch folder holding the stand-ins"]
async fn isolated_bare_overrides() {
    let Some(dir) = std::env::var_os("CHIRALITY_BARE_LOGIN").map(std::path::PathBuf::from) else { return };
    assert_eq!(std::env::current_dir().unwrap(), dir);
    let scratch = Scratch::new("bare-login-state");
    let mut config = scratch.config();
    config.harnesses = super::harness::harnesses(&dir, None, Some("agy".into()), Some("claude".into()));
    let engine = Engine::new(config).unwrap();
    engine.checked().await;
    let claude = engine.sign_in(Harness::ClaudeCode).await;
    let agy = engine.sign_in(Harness::Antigravity).await;
    engine.shutdown().await;
    assert_eq!((claude, agy), (Ok(()), Ok(())));
}
