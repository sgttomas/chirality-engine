//! Recorded Claude Code and Antigravity frames through the frame transport
//! seam: the adapters as they run, with a recording where the process would
//! be. The ignored tests are the isolated halves of the runs that record those
//! frames from the installed runtimes (`testkit::claude`, `testkit::antigravity`).

use super::*;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chirality_engine_adapters::harness::adapter::NativeSession;
use chirality_engine_adapters::harness::output::Live;
use chirality_engine_adapters::harness::Open;
use crate::api::*;
use crate::harness::install::Installs;
use chirality_engine_adapters::installed::Launcher;
use crate::frames::Frames;
use crate::testkit::frames::{Tape, play, stand_in, taped};
use crate::testkit::transcript::{self, Entry, Places};

/// What the recorded turn was sent, and what the stub model answered.
const SENT: &str = "STUB[hello] go";
const ANSWER: &str = "Hello from the stub.";
/// Where each isolated run leaves its recording, under its scratch root.
pub(crate) const RECORDING: &str = "frames.ndjson";

pub(crate) struct Scratch(pub(crate) std::path::PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("chirality-recorded-{}-{}", std::process::id(), output::next_id("test")));
        std::fs::create_dir_all(dir.join("project")).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The run's folders, and the project's as Claude Code names it in its profile
/// (every character but letters and digits a dash).
pub(crate) fn places(root: &Path) -> Places {
    let path = |p: std::path::PathBuf| p.display().to_string();
    let project = path(root.join("project"));
    let key = project.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Places::new(vec![("<project>".into(), project), ("<root>".into(), path(root.to_path_buf())), ("<project-key>".into(), key)])
}

pub(crate) fn project(root: &Path) -> Project {
    crate::projects::project_for(&root.join("project")).unwrap()
}

/// One turn of [`SENT`] on `session`, as a new thread of `harness` in the
/// project under `root`: the agent's text, and how the turn ended.
async fn turn(root: &Path, harness: Harness, session: Arc<dyn NativeSession>) -> (String, TurnState) {
    let project = project(root);
    let (store, native) = super::native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(root, None, None, None));
    let hub = over_installs(installs, Default::default(), None, native);
    let slot = hub.session_slot(&hub.session_key(&project.id, harness, None).unwrap()).unwrap();
    let live = Live { turns: session.take_history(), ready: tokio::sync::watch::channel(false).0 };
    *slot.open().lock().await = Some(Open { tools: None, session, live: Arc::new(Mutex::new(live)), worker: None, running: None });
    let mut events = store.subscribe();
    let message = Message { text: SENT.into(), attachments: vec![], workflow: None, threads: vec![] };
    let id = hub.send(project.id.clone(), harness, None, message, Default::default(), SENT.into()).await.unwrap();
    let ended = async {
        loop {
            if let Event::TurnEnded { state, .. } = events.recv().await.unwrap().event {
                return state;
            }
        }
    };
    let state = tokio::time::timeout(Duration::from_secs(60), ended).await.expect("the turn ended in time");
    let (turns, _) = hub.history(&id).await.unwrap();
    let said = |item: &Item| match &item.body {
        ItemBody::AgentMessage { text, .. } => Some(text.clone()),
        _ => None,
    };
    let text = turns.iter().flat_map(|turn| &turn.items).filter_map(said).collect();
    hub.close(None).await;
    (text, state)
}

/// What a replay gives, which waits only so long for the adapter and the recording to finish.
async fn in_time<T>(replaying: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), replaying).await.expect("the replay finished in time")
}

fn recording(supplier: &str) -> Vec<Entry> {
    transcript::read_at(&transcript::fixture_of(supplier, "text_turn"))
}

#[tokio::test]
async fn recorded_claude_code_frames_replay_through_the_frame_transport_seam() {
    let root = Scratch::new();
    let entries = recording("claude");
    // The session's id is the adapter's to choose: the recorded one is chosen again.
    let id = entries.iter().find_map(|entry| match entry {
        Entry::ExpectOutbound { frame, .. } if frame["type"] == "user" => frame["session_id"].as_str().map(String::from),
        _ => None,
    });
    let (frames, supplier) = stand_in();
    let played = tokio::spawn(play(entries, places(&root.0), supplier));
    let session = in_time(claude::over(frames, id.expect("a recorded user message"), Vec::new(), true, None, &[], ToolPolicy::default())).await.unwrap();
    assert_eq!(in_time(turn(&root.0, Harness::ClaudeCode, session)).await, (ANSWER.to_string(), TurnState::Completed));
    in_time(played).await.unwrap().expect("every recorded frame was sent, and none differed");
}

#[tokio::test]
async fn recorded_antigravity_frames_replay_through_the_frame_transport_seam() {
    let root = Scratch::new();
    let (frames, supplier) = stand_in();
    let played = tokio::spawn(play(recording("antigravity"), places(&root.0), supplier));
    let session = in_time(antigravity::over(frames, &project(&root.0), None, None, &[])).await.unwrap();
    assert_eq!(session.fork_point(&TurnId("turn".into())), None, "an Antigravity session has nowhere to fork");
    assert_eq!(session.stop_subagent("task").await, Err(crate::ports::unavailable()), "nor a subagent to stop");
    assert_eq!(in_time(turn(&root.0, Harness::Antigravity, session)).await, (ANSWER.to_string(), TurnState::Completed));
    in_time(played).await.unwrap().expect("every recorded frame was sent, and none differed");
}

/// The installed runtime `harness`, launched as the engine launches it, with
/// its frames taped: the tape, the version it reported, and its frames.
pub(super) async fn taped_launch(root: &Path, harness: Harness, binary: std::path::PathBuf, frames: impl FnOnce(chirality_engine_adapters::installed::Launchable) -> Result<Frames>) -> (Arc<Tape>, String, Frames) {
    let (antigravity, claude_code) = if harness == Harness::Antigravity { (Some(binary), None) } else { (None, Some(binary)) };
    let installs = Installs::alone(&crate::testkit::harness::harnesses(root, None, antigravity, claude_code));
    let launch = crate::managed::Managed::over(&installs).launch(harness).await.unwrap();
    let InstallState::Ready { version, .. } = installs.store().harness(harness).install else { panic!("the runtime is ready") };
    let tape = Arc::new(Tape::default());
    (tape.clone(), version, taped(frames(launch).unwrap(), tape))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_claude_code_frames"]
async fn isolated_claude_code_recording() {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(std::path::PathBuf::from) else { return };
    let binary = std::path::PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap());
    let (project, policy) = (project(&root), ToolPolicy::default());
    let id = uuid::Uuid::new_v4().to_string();
    let (tape, version, frames) = taped_launch(&root, Harness::ClaudeCode, binary, |launch| claude::launch(launch, &project.path, &id, claude::Begin::New, false, &[], policy)).await;
    let session = claude::over(frames, id, Vec::new(), true, None, &[], policy).await.unwrap();
    assert_eq!(turn(&root, Harness::ClaudeCode, session).await, (ANSWER.to_string(), TurnState::Completed));
    transcript::write_at(&root.join(RECORDING), &tape.finish("claude-code.stream-json", &version, "text_turn", places(&root)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_antigravity_frames"]
async fn isolated_antigravity_recording() {
    let Some(root) = std::env::var_os("CHIRALITY_AGY_TEST_ROOT").map(std::path::PathBuf::from) else { return };
    let binary = std::path::PathBuf::from(std::env::var_os("CHIRALITY_TEST_AGY").unwrap());
    let project = project(&root);
    let (tape, version, frames) = taped_launch(&root, Harness::Antigravity, binary, |launch| antigravity::launch(launch, &project.path, None)).await;
    let session = antigravity::over(frames, &project, None, None, &[]).await.unwrap();
    assert_eq!(turn(&root, Harness::Antigravity, session).await, (ANSWER.to_string(), TurnState::Completed));
    transcript::write_at(&root.join(RECORDING), &tape.finish("antigravity.acp", &version, "text_turn", places(&root)));
}
