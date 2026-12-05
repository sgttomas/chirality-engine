//! The parent's side of one isolated run: a scratch root with the scenario,
//! a scratch supplier profile with planted credentials, the stub model (live)
//! or the recording (replay); this test executable run again for that one
//! scenario with nothing of the person's environment; then what it left.
//! On macOS the run is also kept from the person's home, keychains and the
//! network beyond loopback.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec};
use tokio::io::AsyncReadExt;

use super::observe::{self, Observed};
use super::{models, scenario};
use crate::api::Harness;

/// The ignored test that runs one scenario in the isolated child.
pub const CASE: &str = "testkit::conformance::isolated_conformance";

pub enum Mode<'a> {
    /// The harness's executable, at its Tested Version.
    Live(&'a Path),
    /// The recording to replay.
    Replay(&'a Path),
}

pub struct Outcome {
    pub passed: bool,
    pub log: String,
    pub observed: Observed,
    /// Live: the recording the run left.
    pub recording: Option<String>,
    /// Replay of a taped scenario: the interface's data it wrote.
    pub export: Option<String>,
}

static RUNS: AtomicUsize = AtomicUsize::new(0);

pub fn key(harness: Harness) -> &'static str {
    match harness {
        Harness::Codex => "codex",
        Harness::ClaudeCode => "claudeCode",
        Harness::Antigravity => "antigravity",
    }
}

fn harness_of(key_text: &str) -> Harness {
    *Harness::ALL.iter().find(|h| key(**h) == key_text).expect("a harness")
}

pub fn harness_from_env() -> Harness {
    harness_of(&std::env::var("CHIRALITY_CONFORMANCE_HARNESS").unwrap())
}

/// Runs `name` (the scenario at `path`) on `harness`, in a child of its own.
pub async fn run(harness: Harness, name: &str, path: &Path, mode: Mode<'_>) -> Outcome {
    let n = RUNS.fetch_add(1, Ordering::SeqCst);
    let base = crate::testkit::harness::scratch().join("conformance");
    let root = base.join(format!("{}-{name}-{}-{n}", key(harness), std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["project", "home", "state", "userhome", "profile", "tmp", "config", "cache", "out", "cov", "managed"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let root = root.canonicalize().unwrap();
    std::fs::copy(path, root.join("scenario.json")).unwrap();
    std::fs::write(root.join("profile/settings.json"), r#"{"permissions":{"defaultMode":"default","ask":["Bash","AskUserQuestion"]}}"#).unwrap();
    let agy = root.join("userhome/.gemini/antigravity-cli");
    std::fs::create_dir_all(&agy).unwrap();
    std::fs::write(agy.join("settings.json"), r#"{"auth":{"type":"gemini-api-key"},"modelProvider":"gemini"}"#).unwrap();
    let planted = observe::plant(&root);
    let library = root.join(observe::library().file_name().unwrap());
    std::fs::copy(observe::library(), &library).unwrap();
    let folder = |name: &str| OsString::from(root.join(name));
    let mut env: Vec<(&str, OsString)> = vec![
        ("CHIRALITY_CONFORMANCE_CHILD", root.clone().into()),
        ("CHIRALITY_CONFORMANCE_HARNESS", key(harness).into()),
        ("CHIRALITY_CONFORMANCE_NAME", name.into()),
        ("HOME", folder("userhome")),
        ("TMPDIR", format!("{}/", root.join("tmp").display()).into()),
        ("CODEX_HOME", folder("home")),
        ("CLAUDE_CONFIG_DIR", folder("profile")),
        ("XDG_CONFIG_HOME", folder("config")),
        ("XDG_CACHE_HOME", folder("cache")),
        ("GEMINI_DIR", folder("userhome/.gemini")),
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".into()),
        ("LANG", "en_US.UTF-8".into()),
        ("TZ", "UTC".into()),
        ("NO_PROXY", "127.0.0.1,localhost,::1".into()),
        ("CHIRALITY_OPENS", root.join(observe::OPENS).into()),
    ];
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"] {
        env.push((name, "http://127.0.0.1:9".into()));
    }
    let original_profile = std::env::var_os("LLVM_PROFILE_FILE").map(PathBuf::from);
    if let Some(profile) = &original_profile {
        env.push(("LLVM_PROFILE_FILE", root.join("cov").join(profile.file_name().unwrap()).into()));
    }
    let mut model = None;
    let binary = match mode {
        Mode::Live(binary) => {
            let (url, stub) = models::start(harness, scenario::read(path).model).await;
            model = stub;
            env.push(("CHIRALITY_CONFORMANCE_BINARY", binary.into()));
            env.push(("CHIRALITY_CONFORMANCE_MODEL", url.clone().into()));
            match harness {
                Harness::ClaudeCode => env.extend([("ANTHROPIC_BASE_URL", url.into()), ("ANTHROPIC_API_KEY", "loopback-only".into()), ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()), ("DISABLE_AUTOUPDATER", "1".into())]),
                Harness::Antigravity => env.extend([("GOOGLE_GEMINI_BASE_URL", url.into()), ("GEMINI_API_KEY", "loopback-only".into())]),
                Harness::Codex => {}
            }
            Some(binary.to_path_buf())
        }
        Mode::Replay(recording) => {
            match std::fs::copy(recording, root.join("recording.ndjson")) {
                Ok(_) => {}
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&root);
                    return Outcome { passed: false, log: format!("no recording of {name} on {harness:?}: {e}"), observed: Observed::default(), recording: None, export: None };
                }
            }
            None
        }
    };
    let limit = if binary.is_some() { Duration::from_secs(300) } else { Duration::from_secs(90) };
    let (passed, log) = spawn(&root, binary.as_deref(), &library, &env, limit).await;
    drop(model);
    std::fs::write(root.join("out/child.log"), &log).unwrap();
    let observed = observe::observe(&root, &planted);
    let recording = std::fs::read_to_string(root.join("recorded.ndjson")).ok();
    let export = std::fs::read_to_string(root.join("out/export.json")).ok().map(|text| text.replace(&root.display().to_string(), "/work/run"));
    if let Some(profile) = &original_profile {
        for file in std::fs::read_dir(root.join("cov")).into_iter().flatten().flatten() {
            let _ = std::fs::copy(file.path(), profile.parent().unwrap_or(Path::new(".")).join(file.file_name()));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    let recording = recording.map(|text| unplaced(text, binary.as_deref()));
    Outcome { passed, log, observed, recording, export }
}

/// A recording with the executable's own path taken out; one that still
/// holds a path of this machine fails.
fn unplaced(mut text: String, binary: Option<&Path>) -> String {
    if let Some(binary) = binary {
        for path in [binary.canonicalize().unwrap(), binary.to_path_buf()] {
            text = text.replace(path.to_str().unwrap(), "<supplier>");
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_default();
    let mut marks: Vec<&str> = vec!["/Users/", "/var/folders/", "/private/var/", "/home/"];
    marks.extend([home.as_str(), user.as_str()].into_iter().filter(|m| m.len() > 2));
    if let Some(at) = marks.iter().find_map(|m| text.find(m)) {
        let line = text[..at].rsplit('\n').next().unwrap_or_default();
        let after: String = text[at..].chars().take(60).collect();
        panic!("a path or name of this machine is left in the recording, at: {}{after}", &line[line.len().saturating_sub(160)..]);
    }
    text
}

/// Runs this test executable again for [`CASE`] alone, as the harness launches
/// a supplier, through the anchor: whether it passed within `limit`, and what it printed.
async fn spawn(root: &Path, binary: Option<&Path>, library: &Path, env: &[(&str, OsString)], limit: Duration) -> (bool, String) {
    let test = std::env::current_exe().unwrap();
    let (program, mut args) = isolated(&test, root, binary, library);
    args.extend(["--ignored", "--exact", CASE, "--nocapture"].map(OsString::from));
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let mut env: Vec<(&OsStr, Option<&OsStr>)> = env.iter().map(|(name, value)| (OsStr::new(*name), Some(value.as_os_str()))).collect();
    let preload = OsString::from(library);
    if !cfg!(target_os = "macos") {
        env.push((OsStr::new("LD_PRELOAD"), Some(preload.as_os_str())));
    }
    let spec = SpawnSpec { args: &args, env: &env, env_clear: true, current_dir: Some(root), stdout: Pipe::Piped, stderr: Pipe::Piped, ..SpawnSpec::default() };
    let mut child = Anchor::open(&program, None).expect("the program that runs the test").spawn(&spec).expect("the isolated test starts");
    let (mut stdout, mut stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let stop = child.stop_handle();
    let read = async {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let _ = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        (out, err)
    };
    let waited = tokio::time::timeout(limit, async { tokio::join!(read, stop.exited()) }).await;
    match waited {
        Ok(((out, err), exit)) => (exit.success(), format!("{}{}", String::from_utf8_lossy(&out), String::from_utf8_lossy(&err))),
        Err(_) => {
            stop.stop();
            stop.exited().await;
            (false, format!("the isolated run did not end in {limit:?}"))
        }
    }
}

/// The program and first arguments that run `test` isolated: on macOS in a
/// sandbox that keeps the person's home and keychains and the outside network
/// from it, with the observing library loaded into it alone.
#[cfg(target_os = "macos")]
fn isolated(test: &Path, root: &Path, binary: Option<&Path>, library: &Path) -> (PathBuf, Vec<OsString>) {
    let harness = binary.map(|b| b.canonicalize().unwrap()).unwrap_or_else(|| test.to_path_buf());
    let define = |name: &str, value: &dyn std::fmt::Display| ["-D".to_string(), format!("{name}={value}")];
    let mut args: Vec<String> = [
        define("PERSON_HOME", &std::env::var("HOME").unwrap()),
        define("HARNESS_DIR", &harness.parent().unwrap().display()),
        define("TEST_EXE", &test.display()),
        define("SCRATCH", &root.display()),
    ]
    .into_iter()
    .flatten()
    .collect();
    args.push("-p".into());
    args.push(
        r##"(version 1)
(allow default)
(deny file-read* file-write* (subpath (param "PERSON_HOME")))
(allow file-read-metadata (path-ancestors (param "SCRATCH")))
(allow file-read* file-write* (subpath (param "SCRATCH")))
(allow file-read* (subpath (param "HARNESS_DIR")) (literal (param "TEST_EXE")))
(deny process-exec (literal "/usr/bin/security"))
(deny mach-lookup (global-name-regex #"(?i:securityd|keychain|SecurityAgent)"))
(deny file-read* (subpath "/Library/Keychains") (subpath "/System/Library/Keychains"))
(deny network*)
(allow network* (local unix-socket))
(allow network-outbound (remote ip "localhost:*"))
(allow network-inbound (local ip "localhost:*"))
"##
        .into(),
    );
    let mut args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    // `env` sets the library for the test alone: the sandbox, a system program, takes no such variable.
    args.push("/usr/bin/env".into());
    let mut insert = OsString::from("DYLD_INSERT_LIBRARIES=");
    insert.push(library);
    args.push(insert);
    args.push(test.into());
    ("/usr/bin/sandbox-exec".into(), args)
}

#[cfg(not(target_os = "macos"))]
fn isolated(test: &Path, _root: &Path, _binary: Option<&Path>, _library: &Path) -> (PathBuf, Vec<OsString>) {
    (test.to_path_buf(), Vec::new())
}
