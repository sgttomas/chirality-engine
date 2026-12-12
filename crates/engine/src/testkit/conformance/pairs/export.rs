//! Both sides of the recorded assignment, as the application reads them.

use std::path::Path;

use super::super::supply::Recording;
use super::super::{child, interface, tested, verdict};
use super::{CASE, Case};
use crate::testkit::harness::Tape;
use crate::testkit::transcript::Entry;
use crate::{Engine, Harness, HarnessOption, Snapshot, ThreadId, ThreadView};

/// ReplayTransport has one menu for native sessions. Codex gets its models from the snapshot.
pub(super) const PAIR: (Harness, Harness) = (Harness::Codex, Harness::ClaudeCode);

pub(crate) async fn assignment_data() -> String {
    let case = Case::Pair(PAIR.0, PAIR.1);
    let recording = case.recorded();
    let sessions = Recording::read(&recording).sessions;
    let versions: Vec<_> = sessions.iter().map(|s| match &s[0] {
        Entry::TranscriptStart { version, .. } => version.as_str(),
        _ => panic!("a session must begin with its version"),
    }).collect();
    assert_eq!(versions, [tested(PAIR.0), tested(PAIR.1)]);
    let outcome = child::run_on(&case.harnesses(), &case.name(), &recording, &[], Some(&recording), CASE).await;
    let (passed, detail) = verdict(case.first(), &case.name(), &outcome);
    assert!(passed, "{detail}");
    interface::stable_data(&outcome.export.expect("both sides of the assignment"))
}

#[derive(serde::Serialize)]
struct Assignment {
    #[serde(flatten)]
    data: interface::Data,
    options: Vec<HarnessOption>,
}

pub(super) struct Capture {
    before: Snapshot,
    tape: Tape,
}

impl Capture {
    pub(super) fn start(engine: &Engine) -> Self {
        let before = engine.snapshot();
        Self { before, tape: Tape { rx: engine.subscribe(), events: vec![], reads: vec![] } }
    }

    /// Use the last read the pair already made on Codex. Its recording has no further history request.
    pub(super) async fn write(mut self, root: &Path, engine: &Engine, lead: ThreadView, worker: &ThreadId) {
        let worker = engine.read_thread(worker).await.unwrap();
        let options = engine.harness_options(&worker.summary.project, worker.summary.harness, Some(&worker.summary.id), None).await.unwrap();
        let mut after = engine.snapshot();
        self.tape.drain();
        assert_eq!(self.before.seq + self.tape.events.len() as u64, after.seq);
        for view in [lead, worker] {
            assert_eq!(view.seq, after.seq);
            self.tape.reads.push((self.tape.events.len(), view));
        }
        after.threads.sort_by(|a, b| a.id.cmp(&b.id));
        let workflows = engine.workflows(&after.projects[0].id).await.unwrap();
        assert!(workflows.is_empty());
        let data = interface::Data::from_tape(self.before, self.tape, after, workflows);
        std::fs::write(root.join("out/export.json"), serde_json::to_vec(&Assignment { data, options }).unwrap()).unwrap();
    }
}
