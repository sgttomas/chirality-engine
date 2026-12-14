//! The same fork through the first answer, over the unchanged supplier recordings.
//! Only the driver sees sessions and frames. The host uses the public Engine API.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::broadcast::Receiver;

use super::conformance::{
    recorded,
    supply::{Native, Recording},
};
use super::frames::{Tape, taped};
use super::harness::{harnesses, run_isolated, settings, text};
use super::record::Replay;
use super::transcript::{Entry, Places, Scrubber};
use crate::frames::Frames;
use crate::harness::{recorded_tests::Scratch, supplied::Suppliers};
use crate::{
    Access, Engine, EngineConfig, EngineError, Event, Harness, HarnessAction, InstallState, ItemBody, Numbered, Reach, ThreadId, Turn, TurnId,
    TurnSettings, TurnState,
};

#[derive(Clone, Copy)]
struct Case {
    harness: Harness,
    protocol: &'static str,
    version: &'static str,
    fork: bool,
}

const CASES: [Case; 3] = [
    Case { harness: Harness::Codex, protocol: "codex.app-server", version: "0.174.0", fork: true },
    Case { harness: Harness::ClaudeCode, protocol: "claude-code.stream-json", version: "2.1.337", fork: true },
    Case { harness: Harness::Antigravity, protocol: "antigravity.acp", version: "1.5.22", fork: false },
];

#[tokio::test]
async fn a_host_can_predict_fork_support_and_check_the_cut_on_every_harness() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let expected = BTreeSet::from([Harness::Codex, Harness::ClaudeCode, Harness::Antigravity]);
    assert_eq!(CASES.map(|c| c.harness).into_iter().collect::<BTreeSet<_>>(), expected);
    for case in CASES {
        std::fs::copy(recorded(case.harness, "fork"), root.join(case.protocol)).unwrap();
    }
    for dir in ["home", "profile", "tmp", "user"] {
        std::fs::create_dir(root.join(dir)).unwrap();
    }
    let mut env = vec![
        ("CHIRALITY_FORK_COMPARISON", root.clone().into()),
        ("PATH", "/usr/bin:/bin".into()),
        ("HOME", root.join("user").into()),
        ("CODEX_HOME", root.join("home").into()),
        ("CLAUDE_CONFIG_DIR", root.join("profile").into()),
        ("TMPDIR", root.join("tmp").into()),
    ];
    let profile = std::env::var_os("LLVM_PROFILE_FILE").map(PathBuf::from);
    let coverage = root.join("coverage");
    if let Some(profile) = &profile {
        std::fs::create_dir(&coverage).unwrap();
        env.push(("LLVM_PROFILE_FILE", coverage.join(profile.file_name().unwrap()).into()));
    }
    let child = "testkit::supplier_capability::recorded_forks_in_a_private_profile";
    assert!(run_isolated(&std::env::current_exe().unwrap(), root, child, &env, Duration::from_secs(120)).await);
    assert!(root.join("complete").is_file(), "the isolated comparison ran");
    if let Some(profile) = profile {
        for entry in std::fs::read_dir(coverage).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), profile.with_file_name(entry.file_name())).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "the parent runs this with a scratch profile for the recorded Claude Code histories"]
async fn recorded_forks_in_a_private_profile() {
    let Some(root) = std::env::var_os("CHIRALITY_FORK_COMPARISON").map(PathBuf::from) else { return };
    assert_eq!(root, std::env::current_dir().unwrap());
    let mut examined = BTreeSet::new();
    for case in CASES {
        let recording = Recording::read(&root.join(case.protocol));
        assert!(!recording.sessions.is_empty());
        for session in &recording.sessions {
            assert!(matches!(session.first(), Some(Entry::TranscriptStart { protocol, version, scenario })
                if protocol == case.protocol && version == case.version && scenario == "fork"));
        }
        exercise(case, &recording, false).await;
        assert!(examined.insert(case.harness));
        if case.harness == Harness::Antigravity {
            exercise(case, &recording, true).await;
        }
    }
    assert_eq!(examined.len(), 3);
    std::fs::write(root.join("complete"), []).unwrap();
}

// A replay matches the calls that were recorded. Also count *every* outbound
// frame, including one sent after the recording's final expected call.
struct Watched {
    supplier: Arc<Native>,
    tapes: Mutex<Vec<Arc<Tape>>>,
}

impl Suppliers for Watched {
    fn instead(&self, harness: Harness) -> Option<Frames> {
        let frames = self.supplier.instead(harness).expect("only recorded sessions may start");
        let tape = Arc::new(Tape::default());
        self.tapes.lock().unwrap().push(tape.clone());
        Some(taped(frames, tape))
    }

    fn launched(&self, _: Harness, _: Frames) -> Frames {
        panic!("the comparison never starts a real supplier")
    }

    fn new_session(&self) -> Option<String> {
        self.supplier.new_session()
    }
}

impl Watched {
    fn sent(&self) -> Vec<Vec<String>> {
        let mut scrubber = Scrubber::new(Places::new(vec![]));
        self.tapes
            .lock()
            .unwrap()
            .iter()
            .map(|tape| {
                tape.scrubbed(&mut scrubber)
                    .into_iter()
                    .filter_map(|entry| match entry {
                        Entry::ExpectOutbound { label, .. } => Some(label),
                        _ => None,
                    })
                    .collect()
            })
            .collect()
    }
}

enum Supplier {
    Codex(Arc<Replay>),
    Native(Arc<Watched>),
}

impl Supplier {
    fn recorded(case: Case, recording: &Recording, places: Places) -> Self {
        if case.harness == Harness::Codex {
            let frames = recording.sessions.concat();
            assert_eq!(
                frames.iter().filter(|e| matches!(e, Entry::ExpectOutbound { frame, .. } if frame["method"] == "thread/fork")).count(),
                1
            );
            Self::Codex(Replay::ending(frames, places, true))
        } else {
            Self::Native(Arc::new(Watched { supplier: Native::replay(places, recording), tapes: Mutex::default() }))
        }
    }

    async fn start(&self, case: Case, root: &Path) -> Engine {
        let mut config = harnesses(root, None, None, None);
        config.allow_managed_installs = false;
        config.check_updates = false;
        let config = EngineConfig { harnesses: config, state_dir: root.join("state"), workflow_roots: vec![], tools: None, external: vec![] };
        match self {
            Self::Codex(replay) => Engine::start_with(config, replay.clone(), None).await.unwrap(),
            Self::Native(watched) => {
                let engine = Engine::new(config).unwrap();
                assert!(engine.inner().harnesses.suppliers.set(watched.clone()).is_ok());
                engine.checked().await;
                engine.inner().installs.publish(
                    case.harness,
                    InstallState::Ready {
                        version: case.version.into(),
                        path: root.join("recorded"),
                        update_available: None,
                        rollback_version: None,
                    },
                );
                engine.connect().await.unwrap();
                engine
            }
        }
    }

    fn sent(&self) -> Vec<Vec<String>> {
        match self {
            Self::Native(watched) => watched.sent(),
            Self::Codex(_) => unreachable!(),
        }
    }

    fn finish(&self) {
        match self {
            Self::Codex(replay) => replay.finish(),
            Self::Native(watched) => {
                assert_eq!(watched.supplier.failure(), None);
                watched.supplier.finish();
            }
        }
    }
}

async fn ended(events: &mut Receiver<Numbered>, thread: &ThreadId) -> TurnId {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Event::TurnEnded { thread: target, turn, state } = events.recv().await.unwrap().event {
                assert_eq!(&target, thread);
                assert_eq!(state, TurnState::Completed);
                return turn;
            }
        }
    })
    .await
    .expect("the recorded answer arrived")
}

async fn history(engine: &Engine, id: &ThreadId, expected: &[&str]) -> Vec<Turn> {
    let turns = engine.read_thread(id).await.unwrap().turns;
    let answers: Vec<String> = turns
        .iter()
        .map(|t| {
            t.items
                .iter()
                .filter_map(|item| match &item.body {
                    ItemBody::AgentMessage { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(answers, expected);
    turns
}

// The recording checks inclusion and exclusion with separate public reads.
async fn excludes(engine: &Engine, id: &ThreadId, user: &str, answer: &str) {
    let view = engine.read_thread(id).await.unwrap();
    assert!(!view.turns.is_empty());
    for item in view.turns.iter().flat_map(|t| &t.items) {
        match &item.body {
            ItemBody::UserMessage { text, .. } => assert!(!text.contains(user)),
            ItemBody::AgentMessage { text, .. } => assert!(!text.contains(answer)),
            _ => {}
        }
    }
}

fn declaration(engine: &Engine, case: Case) {
    let snapshot = engine.snapshot();
    let states: Vec<_> = snapshot.harnesses.iter().filter(|s| s.harness == case.harness).collect();
    let [state] = states.as_slice() else { panic!("missing or duplicate {:?}", case.harness) };
    assert_eq!(state.tested_version, case.version);
    assert_eq!(state.capabilities.offers(HarnessAction::Fork), case.fork, "fork declaration for {:?}", case.harness);
}

async fn refusal(engine: &Engine, supplier: &Supplier, source: &ThreadId, cut: &TurnId) {
    let threads = || engine.snapshot().threads.into_iter().map(|t| t.id).collect::<Vec<_>>();
    let before = threads();
    assert_eq!(before, std::slice::from_ref(source));
    let sent = supplier.sent();
    assert!(matches!(
        engine.fork(source, cut).await,
        Err(EngineError::Unsupported { harness: Harness::Antigravity, action: HarnessAction::Fork, .. })
    ));
    assert_eq!(threads(), before);
    assert_eq!(supplier.sent(), sent, "a refused fork emitted a supplier frame");
}

async fn exercise(case: Case, recording: &Recording, between_prompts: bool) {
    let scratch = Scratch::new();
    // Restored Claude histories live under the profile the parent isolated.
    let isolated = std::env::current_dir().unwrap();
    let root = if case.harness == Harness::ClaudeCode { &isolated } else { &scratch.0 };
    let project = root.join("project").display().to_string();
    let key = project.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let places = Places::new(vec![
        ("<project>".into(), project),
        ("<project-key>".into(), key),
        ("<codex-home>".into(), root.join("home").display().to_string()),
        ("<root>".into(), root.display().to_string()),
    ]);
    let supplier = Supplier::recorded(case, recording, places.clone());
    let engine = supplier.start(case, root).await;
    let project = engine.add_project(root.join("project")).await.unwrap();
    let settings =
        if case.harness == Harness::Codex { settings(Access::Ask) } else { TurnSettings { access: Access::Ask, values: Default::default() } };
    let mut events = engine.subscribe();
    let source = engine.start_thread(&project.id, case.harness, text("STUB[one] First."), settings.clone()).await.unwrap();
    let first = ended(&mut events, &source).await;
    if between_prompts {
        declaration(&engine, case);
        refusal(&engine, &supplier, &source, &first).await;
    }
    engine.send(&source, text("STUB[two] Second."), settings.clone()).await.unwrap();
    ended(&mut events, &source).await;
    let original = history(&engine, &source, &["Reply one.", "Reply two."]).await;
    assert_eq!(original[0].id, first);
    declaration(&engine, case);
    if case.harness == Harness::Antigravity {
        if !between_prompts {
            refusal(&engine, &supplier, &source, &first).await;
        }
        history(&engine, &source, &["Reply one.", "Reply two."]).await;
        engine.shutdown().await;
        let sent = supplier.sent();
        assert_eq!(sent, [vec!["initialize", "session/new", "session/prompt", "session/prompt"]]);
        supplier.finish();
        return;
    }

    let fork = engine.fork(&source, &first).await.unwrap();
    assert_ne!(fork, source);
    if case.harness == Harness::ClaudeCode {
        assert_eq!(supplier.sent().len(), 1, "no supplier session for the fork yet");
    }
    let listed = engine.snapshot().threads.into_iter().find(|t| t.id == fork).unwrap();
    assert_eq!(listed.forked_from.as_ref(), Some(&source));
    history(&engine, &fork, &["Reply one."]).await;
    excludes(&engine, &fork, "STUB[two]", "Reply two.").await;
    engine.send(&fork, text("STUB[forked] Go on from the first."), settings).await.unwrap();
    ended(&mut events, &fork).await;
    history(&engine, &fork, &["Reply one.", "Forked reply."]).await;
    if case.harness == Harness::ClaudeCode {
        assert_eq!(history(&engine, &source, &["Reply one.", "Reply two."]).await, original);
        let sent = supplier.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1].iter().filter(|s| *s == "user").count(), 1);
    }
    engine.shutdown().await;
    drop(engine);
    recording.restore(&places, 1);
    let reopened = supplier.start(case, root).await;
    history(&reopened, &fork, &["Reply one.", "Forked reply."]).await;
    excludes(&reopened, &fork, "STUB[two]", "Reply two.").await;
    history(&reopened, &source, &["Reply one.", "Reply two."]).await;
    excludes(&reopened, &source, "STUB[forked]", "Forked reply.").await;
    reopened.shutdown().await;
    supplier.finish();
}
