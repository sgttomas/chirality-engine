//! Each harness's supplier in a run: launched and taped (live), or a
//! recording played where its process would be (replay), always at the
//! frame transport seam. Codex goes through the engine's connector; Claude
//! Code and Antigravity through the harness router's test hold.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::Harness;
use crate::frames::Frames;
use crate::harness::supplied::Suppliers;
use crate::testkit::frames::{Tape, play, stand_in, taped};
use crate::testkit::transcript::{Entry, Places, Scrubber};

/// What a recording holds besides frames: a file the supplier keeps and the
/// engine reads, as Claude Code's record of a conversation it resumes, as it
/// stood when the engine shut down for the `restart`th time.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kept {
    SupplierFile { restart: usize, path: String, lines: Vec<Value> },
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    Entry(Entry),
    Kept(Kept),
}

/// One run's recording: each supplier process's frames in the order the
/// engine started them, and the files kept.
#[derive(Default)]
pub struct Recording {
    pub sessions: Vec<Vec<Entry>>,
    pub files: Vec<Kept>,
}

impl Recording {
    pub fn read(path: &Path) -> Recording {
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut recording = Recording::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str(line).unwrap_or_else(|e| panic!("{}: {e}: {line}", path.display())) {
                Line::Kept(kept) => recording.files.push(kept),
                Line::Entry(start @ Entry::TranscriptStart { .. }) => recording.sessions.push(vec![start]),
                Line::Entry(entry) => recording.sessions.last_mut().expect("a session starts the recording").push(entry),
            }
        }
        recording
    }

    pub fn text(&self) -> String {
        let lines = self.sessions.iter().flatten().cloned().map(Line::Entry).chain(self.files.iter().cloned().map(Line::Kept));
        lines.map(|line| serde_json::to_string(&line).unwrap() + "\n").collect()
    }

    /// The version the supplier reported, as the first session recorded it.
    pub fn version(&self) -> Option<String> {
        self.sessions.iter().flatten().find_map(|entry| match entry {
            Entry::TranscriptStart { version, .. } => Some(version.clone()),
            _ => None,
        })
    }

    /// Puts each file kept at the `restart`th restart where the supplier kept it, in this run's folders.
    pub fn restore(&self, places: &Places, restart: usize) {
        for Kept::SupplierFile { path, lines, .. } in self.files.iter().filter(|Kept::SupplierFile { restart: at, .. }| *at == restart) {
            let path = places.to_real(path);
            std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
            let text: String = lines.iter().map(|line| places.map_strings(line.clone(), &|p, s| p.to_real(s)).to_string() + "\n").collect();
            std::fs::write(path, text).unwrap();
        }
    }
}

/// A Claude Code or Antigravity supplier, as the harness router's test hold.
pub struct Native {
    places: Places,
    live: bool,
    /// Live: a tape of each launched process's frames, with its harness.
    tapes: Mutex<Vec<(Harness, Arc<Tape>)>>,
    /// Replay: the sessions not yet started.
    sessions: Mutex<VecDeque<Vec<Entry>>>,
    /// Where a replay departed from its recording.
    pub failures: Arc<Mutex<Vec<String>>>,
    /// Replay: where each session started stands in its recording.
    stands: Mutex<Vec<Arc<Mutex<String>>>>,
}

impl Native {
    pub fn live(places: Places) -> Arc<Native> {
        Arc::new(Native { places, live: true, tapes: Mutex::default(), sessions: Mutex::default(), failures: Arc::default(), stands: Mutex::default() })
    }

    pub fn replay(places: Places, recording: &Recording) -> Arc<Native> {
        let sessions = Mutex::new(recording.sessions.iter().cloned().collect());
        Arc::new(Native { places, live: false, tapes: Mutex::default(), sessions, failures: Arc::default(), stands: Mutex::default() })
    }

    pub fn failure(&self) -> Option<String> {
        self.failures.lock().unwrap().first().cloned()
    }

    /// Replay: what departed, where each session started stands, and how many were never started.
    pub fn state(&self) -> String {
        let stands: Vec<String> = self.stands.lock().unwrap().iter().enumerate().map(|(n, s)| format!("session {}: {}", n + 1, s.lock().unwrap())).collect();
        format!("departures {:?}; {stands:?}; {} recorded sessions not started", self.failures.lock().unwrap(), self.sessions.lock().unwrap().len())
    }

    pub(super) fn remaining(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    /// Replay: fails unless every recorded session was started.
    pub fn finish(&self) {
        let left = self.sessions.lock().unwrap().len();
        assert!(left == 0, "the engine never started {left} recorded supplier sessions");
    }

    /// Live: the recording of every session taped, with the `files` the supplier kept.
    pub fn recording(&self, protocol: &str, version: &str, scenario: &str, files: Vec<(usize, String, Vec<Value>)>) -> Recording {
        let mut scrubber = Scrubber::new(self.places.clone());
        let mut recording = self.sessions(&mut scrubber, |_| (protocol.to_owned(), version.to_owned()), scenario);
        recording.files = self.kept(&mut scrubber, files);
        recording
    }

    /// Live: every session taped, each told as its harness's `protocol`
    /// (protocol and version), scrubbed by `scrubber`, which other suppliers
    /// in the same run share.
    pub fn sessions(&self, scrubber: &mut Scrubber, protocol: impl Fn(Harness) -> (String, String), scenario: &str) -> Recording {
        let mut recording = Recording::default();
        for (harness, tape) in self.tapes.lock().unwrap().iter() {
            let (protocol, version) = protocol(*harness);
            let mut session = vec![Entry::TranscriptStart { protocol, version, scenario: scenario.into() }];
            session.extend(tape.scrubbed(scrubber));
            recording.sessions.push(session);
        }
        recording
    }

    fn kept(&self, scrubber: &mut Scrubber, files: Vec<(usize, String, Vec<Value>)>) -> Vec<Kept> {
        let mut kept = Vec::new();
        for (restart, path, lines) in files {
            let lines = lines.into_iter().map(|line| crate::testkit::frames::without_process_ids(None, scrubber.scrub(line))).collect();
            let path = scrubber.scrub(Value::String(path)).as_str().unwrap_or_default().to_string();
            kept.push(Kept::SupplierFile { restart, path, lines });
        }
        kept
    }
}

/// The session id a recorded Claude Code session was started with.
pub(super) fn recorded_session(entries: &[Entry]) -> Option<String> {
    entries.iter().find_map(|entry| match entry {
        Entry::ExpectOutbound { frame, .. } if frame["type"] == "user" => frame["session_id"].as_str().map(String::from),
        _ => None,
    })
}

impl Suppliers for Native {
    fn instead(&self, _harness: Harness) -> Option<Frames> {
        if self.live {
            return None;
        }
        let Some(entries) = self.sessions.lock().unwrap().pop_front() else {
            self.failures.lock().unwrap().push("the engine started a supplier session that was not recorded".into());
            return None;
        };
        let (frames, supplier) = stand_in();
        self.stands.lock().unwrap().push(supplier.stands.clone());
        let (places, failures) = (self.places.clone(), self.failures.clone());
        tokio::spawn(async move {
            if let Err(failure) = play(entries, places, supplier).await {
                failures.lock().unwrap().push(failure);
            }
        });
        Some(frames)
    }

    fn launched(&self, harness: Harness, frames: Frames) -> Frames {
        let tape = Arc::new(Tape::default());
        self.tapes.lock().unwrap().push((harness, tape.clone()));
        taped(frames, tape)
    }

    fn new_session(&self) -> Option<String> {
        self.sessions.lock().unwrap().front().and_then(|entries| recorded_session(entries))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_recording_reads_back_as_written() {
        let start = |n: u8| Entry::TranscriptStart { protocol: "p".into(), version: "1.0".into(), scenario: format!("s{n}") };
        let out = Entry::ExpectOutbound { label: "user".into(), frame: json!({"type": "user", "session_id": "00000000-0000-0000-0000-000000000001"}) };
        let recording = Recording {
            sessions: vec![vec![start(1), out.clone()], vec![start(2)]],
            files: vec![Kept::SupplierFile { restart: 1, path: "<root>/a.jsonl".into(), lines: vec![json!({"cwd": "<project>"})] }],
        };
        let path = std::env::temp_dir().join(format!("chirality-recording-{}.ndjson", std::process::id()));
        std::fs::write(&path, recording.text()).unwrap();
        let back = Recording::read(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!((back.sessions.len(), back.sessions[0].len(), back.files.len()), (2, 2, 1));
        assert_eq!(back.version().as_deref(), Some("1.0"));
        assert_eq!(recorded_session(&back.sessions[0]).as_deref(), Some("00000000-0000-0000-0000-000000000001"));
        let root = std::env::temp_dir().join(format!("chirality-restore-{}", std::process::id()));
        let places = Places::new(vec![("<root>".into(), root.display().to_string()), ("<project>".into(), "/p".into())]);
        back.restore(&places, 0);
        assert!(!root.join("a.jsonl").exists(), "a file kept at another restart");
        back.restore(&places, 1);
        assert_eq!(std::fs::read_to_string(root.join("a.jsonl")).unwrap(), "{\"cwd\":\"/p\"}\n");
        std::fs::remove_dir_all(root).unwrap();
    }
}
