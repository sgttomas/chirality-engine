//! Assignment between threads on every ordered pair of harnesses (`IF-06`):
//! a thread on the first harness assigns a thread on the second, hears its
//! report, finds it among `threads` and reads it, messages it and hears
//! again, then closes the assignment, after which a message's turn reports
//! nothing. Each pair is one engine over both suppliers, its recording one
//! file (`fixtures/conformance/pairs/<from>-<to>.ndjson`) holding every
//! supplier's frames, scrubbed together so an id stands for one thread in all.
//!
//! - `assignment_pairs`: every pair over its recording, at the frame seam.
//! - `live_assignment_pairs`: every pair whose two harnesses are named by
//!   `CHIRALITY_TEST_CODEX`, `CHIRALITY_TEST_CLAUDE` or `CHIRALITY_TEST_AGY`,
//!   live against loopback stub models; `CHIRALITY_CONFORMANCE_RECORD=1`
//!   keeps the recordings. `CHIRALITY_PAIR_ONLY=<from>-<to>` runs one.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::child::{self, key};
use super::{live_binary, tested, verdict};
use crate::api::Harness;

#[path = "pair_run.rs"]
mod pair_run;

/// The test the isolated child runs for a pair.
const CASE: &str = "testkit::conformance::pairs::isolated_pair";

/// Every ordered pair of harnesses, each with itself too.
pub fn all() -> Vec<(Harness, Harness)> {
    Harness::ALL.into_iter().flat_map(|from| Harness::ALL.into_iter().map(move |to| (from, to))).collect()
}

fn name(pair: (Harness, Harness)) -> String {
    format!("{}-{}", key(pair.0), key(pair.1))
}

fn recorded(pair: (Harness, Harness)) -> PathBuf {
    super::scenario::folder().join("pairs").join(format!("{}.ndjson", name(pair)))
}

fn only(pair: (Harness, Harness)) -> bool {
    std::env::var("CHIRALITY_PAIR_ONLY").ok().is_none_or(|only| only == name(pair))
}

/// What each thread's stub model does, by the key its message carries: the
/// assigner's calls of the engine's tools, and the assigned thread's replies.
pub fn scenario(to: Harness) -> serde_json::Value {
    let call = |tool: &str, arguments: serde_json::Value| json!({"tool": tool, "arguments": arguments});
    json!({
        "model": {
            "assign": {"calls": [call("assign", json!({"title": "Piles", "brief": "STUB[brief] Check the piles.", "harness": to}))], "say": "Assigned."},
            "brief": {"say": "The piles are fine. STUB[heard]"},
            "start": {"say": "Ready. STUB[idle]"},
            "heard": {"say": "Heard the report."},
            "find": {"calls": [call("threads", json!({})), call("read", json!({"thread": "$assigned"}))], "say": "Found and read it."},
            "ask": {"calls": [call("message", json!({"thread": "$assigned", "text": "STUB[deck] And the deck?"}))], "say": "Asked."},
            "deck": {"say": "The deck is fine. STUB[again]"},
            "again": {"say": "Heard again."},
            "close": {"calls": [call("close", json!({"thread": "$assigned"})), call("message", json!({"thread": "$assigned", "text": "STUB[after] One more look."}))], "say": "Closed it and asked once more."},
            "after": {"say": "Looked again. STUB[never]"},
            "never": {"say": "A report came after the close."}
        },
        "steps": ["read"]
    })
}

/// Writes the pair's scenario where the run can read it.
fn scenario_file(pair: (Harness, Harness)) -> PathBuf {
    let dir = crate::testkit::harness::scratch().join("pairs");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{}-{}.json", name(pair), std::process::id()));
    std::fs::write(&path, scenario(pair.1).to_string()).unwrap();
    path
}

fn harnesses(pair: (Harness, Harness)) -> Vec<Harness> {
    if pair.0 == pair.1 { vec![pair.0] } else { vec![pair.0, pair.1] }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn assignment_pairs() {
    let mut runs = tokio::task::JoinSet::new();
    let limit = std::sync::Arc::new(tokio::sync::Semaphore::new(3));
    for pair in all().into_iter().filter(|p| only(*p)) {
        let limit = limit.clone();
        runs.spawn(async move {
            let _held = limit.acquire().await.unwrap();
            let path = scenario_file(pair);
            let order = [key(pair.0), key(pair.1)].join(",");
            let outcome = child::run_on(&harnesses(pair), &order, &path, &[], Some(&recorded(pair)), CASE).await;
            let _ = std::fs::remove_file(path);
            verdict(pair.0, &name(pair), &outcome)
        });
    }
    let report: Vec<(bool, String)> = runs.join_all().await;
    let failed: Vec<&String> = report.iter().filter(|(held, _)| !held).map(|(_, line)| line).collect();
    assert!(!report.is_empty(), "no pair ran");
    assert!(failed.is_empty(), "{} of {} pairs failed:\n{}", failed.len(), report.len(), failed.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_assignment_pairs() {
    let mut report = Vec::new();
    for pair in all().into_iter().filter(|p| only(*p)) {
        let Some(binaries) = harnesses(pair).into_iter().map(|h| live_binary(h).map(|b| (h, b))).collect::<Option<Vec<(Harness, PathBuf)>>>() else { continue };
        let live: Vec<(Harness, &Path)> = binaries.iter().map(|(h, b)| (*h, b.as_path())).collect();
        let path = scenario_file(pair);
        let order = [key(pair.0), key(pair.1)].join(",");
        let outcome = child::run_on(&harnesses(pair), &order, &path, &live, None, CASE).await;
        let _ = std::fs::remove_file(path);
        let (mut held, mut line) = verdict(pair.0, &name(pair), &outcome);
        if held && let Some(text) = &outcome.recording {
            let versions: Vec<String> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["type"] == "transcript_start").filter_map(|v| v["version"].as_str().map(String::from)).collect();
            let expected: Vec<&str> = harnesses(pair).iter().map(|h| tested(*h)).collect();
            if !versions.iter().all(|v| expected.contains(&v.as_str())) {
                (held, line) = (false, format!("FAILED {}: ran {versions:?}, not the Tested Versions {expected:?}", name(pair)));
            } else if std::env::var_os("CHIRALITY_CONFORMANCE_RECORD").is_some() {
                std::fs::create_dir_all(recorded(pair).parent().unwrap()).unwrap();
                std::fs::write(recorded(pair), text).unwrap();
            }
        }
        eprintln!("{}", line.lines().next().unwrap_or_default());
        report.push((held, line));
    }
    if report.is_empty() {
        eprintln!("skipped: no pair's harnesses are named at their Tested Versions");
        return;
    }
    let failed: Vec<&String> = report.iter().filter(|(held, _)| !held).map(|(_, line)| line).collect();
    assert!(failed.is_empty(), "{} of {} live pairs failed:\n{}", failed.len(), report.len(), failed.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "runs only in the isolated environment a pair's run makes"]
async fn isolated_pair() {
    let Some(root) = std::env::var_os("CHIRALITY_CONFORMANCE_CHILD").map(PathBuf::from) else { return };
    std::fs::write(root.join("out/pid"), std::process::id().to_string()).unwrap();
    super::observe::read_controls(&root);
    let order: Vec<Harness> = std::env::var("CHIRALITY_CONFORMANCE_NAME").unwrap().split(',').map(|k| *Harness::ALL.iter().find(|h| key(**h) == k).unwrap()).collect();
    pair_run::run(&root, (order[0], order[1])).await;
}
