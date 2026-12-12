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

/// The variables naming `harness`'s executable and its stub model in a run of several.
pub fn live_vars(harness: Harness) -> (&'static str, &'static str) {
    match harness {
        Harness::Codex => ("CHIRALITY_CONFORMANCE_BINARY_codex", "CHIRALITY_CONFORMANCE_MODEL_codex"),
        Harness::ClaudeCode => ("CHIRALITY_CONFORMANCE_BINARY_claudeCode", "CHIRALITY_CONFORMANCE_MODEL_claudeCode"),
        Harness::Antigravity => ("CHIRALITY_CONFORMANCE_BINARY_antigravity", "CHIRALITY_CONFORMANCE_MODEL_antigravity"),
    }
}

pub fn harness_from_env() -> Harness {
    harnesses_from_env()[0]
}

/// Every harness a run has, in the order the parent named them.
pub fn harnesses_from_env() -> Vec<Harness> {
    std::env::var("CHIRALITY_CONFORMANCE_HARNESS").unwrap().split(',').map(harness_of).collect()
}

/// Runs `name` (the scenario at `path`) on `harness`, in a child of its own.
pub async fn run(harness: Harness, name: &str, path: &Path, mode: Mode<'_>) -> Outcome {
    let (live, recording) = match mode {
        Mode::Live(binary) => (vec![(harness, binary)], None),
        Mode::Replay(recording) => (Vec::new(), Some(recording)),
    };
    run_on(&[harness], name, path, &live, recording, CASE).await
}

/// Runs `name` (the scenario at `path`) in `case`, on each of `harnesses`, in
/// a child of its own: each live as `live` names its executable, else from
/// `recording`.
pub async fn run_on(harnesses: &[Harness], name: &str, path: &Path, live: &[(Harness, &Path)], recording: Option<&Path>, case: &str) -> Outcome {
    run_prepared(harnesses, name, path, live, recording, case, |_| "/usr/bin:/bin:/usr/sbin:/sbin".into()).await
}

/// The parent prepares the test inputs and supplies the child's executable search path.
pub(super) async fn run_prepared(
    harnesses: &[Harness],
    name: &str,
    path: &Path,
    live: &[(Harness, &Path)],
    recording: Option<&Path>,
    case: &str,
    prepare: impl FnOnce(&Path) -> OsString,
) -> Outcome {
    let n = RUNS.fetch_add(1, Ordering::SeqCst);
    let base = crate::testkit::harness::scratch().join("conformance");
    let keys: Vec<&str> = harnesses.iter().map(|h| key(*h)).collect();
    let root = base.join(format!("{}-{name}-{}-{n}", keys.join("-"), std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["project", "home", "state", "userhome", "profile", "tmp", "config", "cache", "out", "cov", "managed"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let root = root.canonicalize().unwrap();
    let search_path = prepare(&root);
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
        ("CHIRALITY_CONFORMANCE_HARNESS", keys.join(",").into()),
        ("CHIRALITY_CONFORMANCE_NAME", name.into()),
        ("HOME", folder("userhome")),
        ("TMPDIR", format!("{}/", root.join("tmp").display()).into()),
        ("CODEX_HOME", folder("home")),
        ("CLAUDE_CONFIG_DIR", folder("profile")),
        ("XDG_CONFIG_HOME", folder("config")),
        ("XDG_CACHE_HOME", folder("cache")),
        ("GEMINI_DIR", folder("userhome/.gemini")),
        ("PATH", search_path),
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
    let mut models = Vec::new();
    for (harness, binary) in live {
        let (url, stub) = models::start(*harness, scenario::read(path).model).await;
        models.push(stub);
        let (binary_var, model_var) = live_vars(*harness);
        env.extend([(binary_var, OsString::from(binary)), (model_var, url.clone().into())]);
        if live.len() == 1 {
            env.extend([("CHIRALITY_CONFORMANCE_BINARY", OsString::from(binary)), ("CHIRALITY_CONFORMANCE_MODEL", url.clone().into())]);
        }
        match harness {
            Harness::ClaudeCode => env.extend([("ANTHROPIC_BASE_URL", url.into()), ("ANTHROPIC_API_KEY", "loopback-only".into()), ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()), ("DISABLE_AUTOUPDATER", "1".into())]),
            Harness::Antigravity => env.extend([("GOOGLE_GEMINI_BASE_URL", url.into()), ("GEMINI_API_KEY", "loopback-only".into())]),
            Harness::Codex => {}
        }
    }
    if let Some(recording) = recording
        && let Err(e) = std::fs::copy(recording, root.join("recording.ndjson"))
    {
        let _ = std::fs::remove_dir_all(&root);
        return Outcome { passed: false, log: format!("no recording of {name} on {harnesses:?}: {e}"), observed: Observed::default(), recording: None, export: None };
    }
    let binaries: Vec<&Path> = live.iter().map(|(_, binary)| *binary).collect();
    let limit = if binaries.is_empty() { Duration::from_secs(90) } else { Duration::from_secs(300) };
    let (passed, log) = spawn(&root, &binaries, &library, &env, limit, case).await;
    drop(models);
    std::fs::write(root.join("out/child.log"), &log).unwrap();
    let observed = observe::observe(&root, &planted);
    let recorded = std::fs::read_to_string(root.join("recorded.ndjson")).ok();
    let export = std::fs::read_to_string(root.join("out/export.json")).ok().map(|text| text.replace(&root.display().to_string(), "/work/run"));
    if let Some(profile) = &original_profile {
        for file in std::fs::read_dir(root.join("cov")).into_iter().flatten().flatten() {
            let _ = std::fs::copy(file.path(), profile.parent().unwrap_or(Path::new(".")).join(file.file_name()));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    let recording = recorded.map(|text| unplaced(text, &binaries));
    Outcome { passed, log, observed, recording, export }
}

/// A recording with the executables' own paths taken out; one that still
/// holds a path of this machine fails.
fn unplaced(mut text: String, binaries: &[&Path]) -> String {
    for binary in binaries {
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
async fn spawn(root: &Path, binaries: &[&Path], library: &Path, env: &[(&str, OsString)], limit: Duration, case: &str) -> (bool, String) {
    let test = std::env::current_exe().unwrap();
    let (program, mut args) = isolated(&test, root, binaries, library);
    args.extend(["--ignored", "--exact", case, "--nocapture"].map(OsString::from));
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
    let read = tokio::spawn(async move {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let _ = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        format!("{}{}", String::from_utf8_lossy(&out), String::from_utf8_lossy(&err))
    });
    let ended = tokio::time::timeout(limit, stop.exited()).await;
    if ended.is_err() {
        stop.stop();
        stop.exited().await;
    }
    let printed = read.await.unwrap_or_default();
    match ended {
        Ok(exit) => (exit.success(), printed),
        Err(_) => (false, format!("{printed}\nthe isolated run did not end in {limit:?}")),
    }
}

/// The program and first arguments that run `test` isolated: on macOS in a
/// sandbox that keeps the person's home and keychains and the outside network
/// from it, with the observing library loaded into it alone.
#[cfg(target_os = "macos")]
fn isolated(test: &Path, root: &Path, binaries: &[&Path], library: &Path) -> (PathBuf, Vec<OsString>) {
    let dir = |at: usize| binaries.get(at).or(binaries.first()).map(|b| b.canonicalize().unwrap()).unwrap_or_else(|| test.to_path_buf()).parent().unwrap().to_path_buf();
    let define = |name: &str, value: &dyn std::fmt::Display| ["-D".to_string(), format!("{name}={value}")];
    let mut args: Vec<String> = [
        define("PERSON_HOME", &std::env::var("HOME").unwrap()),
        define("HARNESS_DIR", &dir(0).display()),
        define("OTHER_HARNESS_DIR", &dir(1).display()),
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
(allow file-read* (subpath (param "HARNESS_DIR")) (subpath (param "OTHER_HARNESS_DIR")) (literal (param "TEST_EXE")))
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
fn isolated(test: &Path, _root: &Path, _binaries: &[&Path], _library: &Path) -> (PathBuf, Vec<OsString>) {
    (test.to_path_buf(), Vec::new())
}
