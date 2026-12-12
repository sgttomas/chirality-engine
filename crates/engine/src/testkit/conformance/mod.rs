//! The shared adapter conformance suite: one scenario per file in
//! `fixtures/conformance/scenarios`, each run unchanged on Codex, Claude Code
//! and Antigravity through the engine's public API.
//!
//! - `conformance_replays`: every scenario on every harness, over the frames
//!   recorded from its real runtime (`fixtures/conformance/recorded`), played
//!   at the frame transport seam with no supplier process. A scenario with no
//!   recording on a harness fails there.
//! - `live_conformance`: every scenario against each harness named by
//!   `CHIRALITY_TEST_CODEX`, `CHIRALITY_TEST_CLAUDE` or `CHIRALITY_TEST_AGY`
//!   at its Tested Version, with a scratch profile and a loopback stub model;
//!   `CHIRALITY_CONFORMANCE_RECORD=1` keeps the frames as the recordings, and
//!   with them the frames of each harness's interface flows
//!   (`fixtures/conformance/interface`), from which `interface_data` writes the
//!   interface's replay data.
//!
//! Every run is a child of its own with nothing of the person's environment,
//! and checks that the engine opened no planted credential and wrote no
//! planted value (`observe`). `CHIRALITY_CONFORMANCE_ONLY` names the one
//! scenario to run.

mod child;
mod drive;
mod fork_refusals;
#[cfg(unix)]
mod fork_restart;
pub(crate) mod interface;
pub(super) mod lifecycle;
mod models;
mod observe;
pub(super) mod pairs;
mod restart_routes;
mod run;
mod scenario;
pub(crate) mod supply;

use std::path::{Path, PathBuf};

use crate::api::Harness;
use child::{Mode, Outcome};

/// Each harness's Tested Version.
fn tested(harness: Harness) -> &'static str {
    match harness {
        Harness::Codex => crate::testkit::transcript::VERSION,
        Harness::ClaudeCode => "2.1.337",
        Harness::Antigravity => "1.5.22",
    }
}

/// Where `harness`'s recording of `name` is kept.
pub(crate) fn recorded(harness: Harness, name: &str) -> PathBuf {
    scenario::folder().join("recorded").join(child::key(harness)).join(format!("{name}.ndjson"))
}

fn only() -> Option<String> {
    std::env::var("CHIRALITY_CONFORMANCE_ONLY").ok()
}

fn scenarios() -> Vec<(String, PathBuf)> {
    scenario::all().into_iter().filter(|(name, _)| only().is_none_or(|o| &o == name)).collect()
}

/// One run's line in the suite's report, and whether it held.
fn verdict(harness: Harness, name: &str, outcome: &Outcome) -> (bool, String) {
    let held = outcome.passed && outcome.observed.holds();
    let line = format!("{} {name} on {harness:?}: {}", if held { "passed" } else { "FAILED" }, outcome.observed.summary());
    let detail = if held { String::new() } else { format!("\n{}", tail(&outcome.log)) };
    (held, line + &detail)
}

fn tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conformance_replays() {
    let mut runs = tokio::task::JoinSet::new();
    let limit = std::sync::Arc::new(tokio::sync::Semaphore::new(3));
    for (name, path) in scenarios() {
        for harness in Harness::ALL {
            let (name, path, limit) = (name.clone(), path.clone(), limit.clone());
            runs.spawn(async move {
                let _held = limit.acquire().await.unwrap();
                let outcome = child::run(harness, &name, &path, Mode::Replay(&recorded(harness, &name))).await;
                verdict(harness, &name, &outcome)
            });
        }
    }
    let mut report: Vec<(bool, String)> = runs.join_all().await;
    report.sort_by(|a, b| a.1.cmp(&b.1));
    let failed: Vec<&String> = report.iter().filter(|(held, _)| !held).map(|(_, line)| line).collect();
    for (_, line) in &report {
        eprintln!("{}", line.lines().next().unwrap_or_default());
    }
    assert!(!report.is_empty(), "no scenario ran");
    assert!(failed.is_empty(), "{} of {} replays failed:\n{}", failed.len(), report.len(), failed.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n\n"));
}

/// The executable each harness runs live, by its variable.
fn live_binary(harness: Harness) -> Option<PathBuf> {
    let name = match harness {
        Harness::Codex => "CHIRALITY_TEST_CODEX",
        Harness::ClaudeCode => "CHIRALITY_TEST_CLAUDE",
        Harness::Antigravity => "CHIRALITY_TEST_AGY",
    };
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_file()).map(|p| p.canonicalize().unwrap())
}

/// Live, with the recording kept when asked: whether it held, and its report line.
async fn live_one(harness: Harness, binary: &Path, name: &str, path: &Path, keep_as: PathBuf) -> (bool, String) {
    let outcome = child::run(harness, name, path, Mode::Live(binary)).await;
    let (mut held, mut line) = verdict(harness, name, &outcome);
    if held && let Some(text) = &outcome.recording {
        let version = text.lines().next().and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok()).and_then(|v| v["version"].as_str().map(String::from));
        if version.as_deref() != Some(tested(harness)) {
            held = false;
            line = format!("FAILED {name} on {harness:?}: ran {version:?}, not its Tested Version {}", tested(harness));
        } else if std::env::var_os("CHIRALITY_CONFORMANCE_RECORD").is_some() {
            std::fs::create_dir_all(keep_as.parent().unwrap()).unwrap();
            std::fs::write(&keep_as, text).unwrap();
        }
    }
    (held, line)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_conformance() {
    let mut report = Vec::new();
    for harness in Harness::ALL {
        let Some(binary) = live_binary(harness) else { continue };
        for (name, path) in scenarios() {
            report.push(live_one(harness, &binary, &name, &path, recorded(harness, &name)).await);
            eprintln!("{}", report.last().unwrap().1.lines().next().unwrap_or_default());
        }
        for flow in interface::flows(harness).into_iter().filter(|f| only().is_none_or(|o| o == f.name)) {
            report.push(live_one(harness, &binary, &flow.name, &flow.path, recorded(harness, &flow.name)).await);
            eprintln!("{}", report.last().unwrap().1.lines().next().unwrap_or_default());
        }
    }
    if report.is_empty() {
        eprintln!("skipped: CHIRALITY_TEST_CODEX, CHIRALITY_TEST_CLAUDE or CHIRALITY_TEST_AGY names a harness at its Tested Version");
        return;
    }
    let failed: Vec<&String> = report.iter().filter(|(held, _)| !held).map(|(_, line)| line).collect();
    assert!(failed.is_empty(), "{} of {} live runs failed:\n{}", failed.len(), report.len(), failed.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment a conformance run makes"]
async fn isolated_conformance() {
    let Some(root) = std::env::var_os("CHIRALITY_CONFORMANCE_CHILD").map(PathBuf::from) else { return };
    std::fs::write(root.join("out/pid"), std::process::id().to_string()).unwrap();
    // This process's own reads, which show the observation sees what it opens.
    observe::read_controls(&root);
    let harness = child::harness_from_env();
    let name = std::env::var("CHIRALITY_CONFORMANCE_NAME").unwrap();
    let scenario = scenario::read(&root.join("scenario.json"));
    let live = std::env::var_os("CHIRALITY_CONFORMANCE_BINARY").map(|binary| run::Live { binary: binary.into(), model: std::env::var("CHIRALITY_CONFORMANCE_MODEL").unwrap() });
    run::run(harness, &root, live, &name, &scenario).await;
}
