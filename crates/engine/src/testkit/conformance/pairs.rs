//! Assignment between threads on every ordered pair of harnesses (`IF-06`):
//! a thread on the first harness assigns a thread on the second, hears its
//! report, finds it among `threads` and reads it, messages it and hears
//! again, then closes the assignment, after which a message's turn reports
//! nothing. Where the second harness has no access level known to stay
//! within the first's, the assignment is refused with nothing started, as
//! its own case (`refused-<pair>`). And on each harness alone, a tool of the
//! engine's that asks before each call: the harness asks the person, never
//! the engine. Each
//! case is one engine over its suppliers, its recording one file
//! (`fixtures/conformance/pairs/<case>.ndjson`) holding every supplier's
//! frames, scrubbed together so an id stands for one thread in all.
//!
//! - `assignment_pairs`: every case over its recording, at the frame seam.
//! - `live_assignment_pairs`: every case whose harnesses are named by
//!   `CHIRALITY_TEST_CODEX`, `CHIRALITY_TEST_CLAUDE` or `CHIRALITY_TEST_AGY`,
//!   live against loopback stub models; `CHIRALITY_CONFORMANCE_RECORD=1`
//!   keeps the recordings. `CHIRALITY_PAIR_ONLY=<case>` runs one.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::child::{self, key};
use super::{live_binary, tested, verdict};
use crate::api::Harness;

mod export;
#[path = "pair_run.rs"]
mod pair_run;

pub(crate) use export::assignment_data;

/// The test the isolated child runs for a case.
const CASE: &str = "testkit::conformance::pairs::isolated_pair";

/// One run: a pair's assignment, a pair's refused assignment, or one harness's asked call.
#[derive(Clone, Copy)]
pub enum Case {
    Pair(Harness, Harness),
    Refused(Harness, Harness),
    Asked(Harness),
}

/// The prefix of an asked call's case name.
const ASKED: &str = "asked-";
/// The prefix of a refused assignment's case name.
const REFUSED: &str = "refused-";

/// Whether a thread on `from` is refused an assignment to `to`: Antigravity
/// reports no mode's grants, so only a ceiling of full access holds one of
/// its threads. An ordinary Claude Code launch stays in manual mode.
pub fn refused(from: Harness, to: Harness) -> bool {
    to == Harness::Antigravity && from != Harness::Codex
}

impl Case {
    /// Both the ordinary refusal and the explicit full-access case run for Claude Code to Antigravity.
    pub fn all() -> Vec<Case> {
        let pairs = Harness::ALL.into_iter().flat_map(|from| Harness::ALL.into_iter().map(move |to| if refused(from, to) { Case::Refused(from, to) } else { Case::Pair(from, to) }));
        pairs.chain([Case::Pair(Harness::ClaudeCode, Harness::Antigravity)]).chain(Harness::ALL.map(Case::Asked)).collect()
    }

    /// An explicit selection runs separately from the ordinary launch and its refusal.
    fn selected() -> Vec<Case> {
        match std::env::var("CHIRALITY_PAIR_ONLY") {
            Ok(name) => vec![Case::of(&name)],
            Err(_) => Case::all(),
        }
    }

    fn name(self) -> String {
        match self {
            Case::Pair(from, to) => format!("{}-{}", key(from), key(to)),
            Case::Refused(from, to) => format!("{REFUSED}{}-{}", key(from), key(to)),
            Case::Asked(harness) => format!("{ASKED}{}", key(harness)),
        }
    }

    fn of(name: &str) -> Case {
        Case::all().into_iter().find(|c| c.name() == name).unwrap_or_else(|| panic!("no case is named {name}"))
    }

    /// The harness the run starts its first thread on.
    fn first(self) -> Harness {
        match self {
            Case::Pair(from, _) | Case::Refused(from, _) | Case::Asked(from) => from,
        }
    }

    fn harnesses(self) -> Vec<Harness> {
        match self {
            Case::Pair(from, to) | Case::Refused(from, to) if from != to => vec![from, to],
            Case::Pair(only, _) | Case::Refused(only, _) | Case::Asked(only) => vec![only],
        }
    }

    fn recorded(self) -> PathBuf {
        super::scenario::folder().join("pairs").join(format!("{}.ndjson", self.name()))
    }

    /// What each thread's stub model does, by the key its message carries.
    fn scenario(self) -> serde_json::Value {
        match self {
            Case::Pair(_, to) | Case::Refused(_, to) => scenario(to),
            Case::Asked(_) => json!({"model": {"look": {"calls": [{"tool": "threads", "arguments": {}}], "say": "Looked."}}, "steps": ["read"]}),
        }
    }

    /// Writes the case's scenario where the run can read it.
    fn scenario_file(self) -> PathBuf {
        let dir = crate::testkit::harness::scratch().join("pairs");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{}-{}.json", self.name(), std::process::id()));
        std::fs::write(&path, self.scenario().to_string()).unwrap();
        path
    }
}

#[test]
fn the_explicit_claude_code_case_and_the_ordinary_refusal_have_separate_recordings() {
    let selected = Case::of("claudeCode-antigravity");
    let ordinary = Case::of("refused-claudeCode-antigravity");
    assert!(matches!(selected, Case::Pair(Harness::ClaudeCode, Harness::Antigravity)));
    assert!(matches!(ordinary, Case::Refused(Harness::ClaudeCode, Harness::Antigravity)));
    assert_ne!(selected.recorded(), ordinary.recorded());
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn assignment_pairs() {
    let mut runs = tokio::task::JoinSet::new();
    let limit = std::sync::Arc::new(tokio::sync::Semaphore::new(3));
    for case in Case::selected() {
        let limit = limit.clone();
        runs.spawn(async move {
            let _held = limit.acquire().await.unwrap();
            let path = case.scenario_file();
            let outcome = child::run_on(&case.harnesses(), &case.name(), &path, &[], Some(&case.recorded()), CASE).await;
            let _ = std::fs::remove_file(path);
            verdict(case.first(), &case.name(), &outcome)
        });
    }
    let report: Vec<(bool, String)> = runs.join_all().await;
    let failed: Vec<&String> = report.iter().filter(|(held, _)| !held).map(|(_, line)| line).collect();
    assert!(!report.is_empty(), "no case ran");
    assert!(failed.is_empty(), "{} of {} cases failed:\n{}", failed.len(), report.len(), failed.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_assignment_pairs() {
    let mut report = Vec::new();
    for case in Case::selected() {
        let Some(binaries) = case.harnesses().into_iter().map(|h| live_binary(h).map(|b| (h, b))).collect::<Option<Vec<(Harness, PathBuf)>>>() else { continue };
        let live: Vec<(Harness, &Path)> = binaries.iter().map(|(h, b)| (*h, b.as_path())).collect();
        let path = case.scenario_file();
        let outcome = child::run_on(&case.harnesses(), &case.name(), &path, &live, None, CASE).await;
        let _ = std::fs::remove_file(path);
        let (mut held, mut line) = verdict(case.first(), &case.name(), &outcome);
        if held && let Some(text) = &outcome.recording {
            let versions: Vec<String> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["type"] == "transcript_start").filter_map(|v| v["version"].as_str().map(String::from)).collect();
            let expected: Vec<&str> = case.harnesses().iter().map(|h| tested(*h)).collect();
            if !versions.iter().all(|v| expected.contains(&v.as_str())) {
                (held, line) = (false, format!("FAILED {}: ran {versions:?}, not the Tested Versions {expected:?}", case.name()));
            } else if std::env::var_os("CHIRALITY_CONFORMANCE_RECORD").is_some() {
                std::fs::create_dir_all(case.recorded().parent().unwrap()).unwrap();
                std::fs::write(case.recorded(), text).unwrap();
            }
        }
        eprintln!("{}", line.lines().next().unwrap_or_default());
        report.push((held, line));
    }
    if report.is_empty() {
        eprintln!("skipped: no case's harnesses are named at their Tested Versions");
        return;
    }
    let failed: Vec<&String> = report.iter().filter(|(held, _)| !held).map(|(_, line)| line).collect();
    assert!(failed.is_empty(), "{} of {} live cases failed:\n{}", failed.len(), report.len(), failed.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "runs only in the isolated environment a pair's run makes"]
async fn isolated_pair() {
    let Some(root) = std::env::var_os("CHIRALITY_CONFORMANCE_CHILD").map(PathBuf::from) else { return };
    std::fs::write(root.join("out/pid"), std::process::id().to_string()).unwrap();
    super::observe::read_controls(&root);
    match Case::of(&std::env::var("CHIRALITY_CONFORMANCE_NAME").unwrap()) {
        Case::Pair(from, to) => pair_run::run(&root, (from, to)).await,
        Case::Refused(from, to) => pair_run::refused(&root, (from, to)).await,
        Case::Asked(harness) => pair_run::asked(&root, harness).await,
    }
}
