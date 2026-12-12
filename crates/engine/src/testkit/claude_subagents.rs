//! Claude Code's own subagents through the engine, recorded
//! from Claude Code 2.1.337 against the loopback model of
//! `claude_subagents_model`, and replayed in every run:
//!
//! - `subagent_foreground`: the subagent runs a command the person allows;
//!   its item is read while it waits and after it finishes.
//! - `subagent_stop`: the person stops the subagent; its parent's turn goes on.
//! - `subagent_background`: the parent's turn ends first; the subagent's
//!   request reaches the person between turns, its item changes after its
//!   turn ended, and Claude Code's own turn after it is told as a turn.
//!
//! Each then restarts the engine and reads the thread from Claude Code's
//! history. `interface_data` writes each replay's data for the interface.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::claude_subagents_model::{self as model, CARRIED_ON, DONE, NOTIFIED};
use super::conformance::supply::{Native, Recording};
use crate::harness::recorded_tests::{RECORDING, Scratch, places};
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Foreground,
    Stop,
    Background,
}

const CASES: [Case; 3] = [Case::Foreground, Case::Stop, Case::Background];

impl Case {
    fn name(self) -> &'static str {
        match self {
            Case::Foreground => "subagent_foreground",
            Case::Stop => "subagent_stop",
            Case::Background => "subagent_background",
        }
    }

    fn ask(self) -> &'static str {
        match self {
            Case::Foreground => model::FOREGROUND,
            Case::Stop => model::STOP,
            Case::Background => model::BACKGROUND,
        }
    }

    /// The turns the scenario runs to: the person's, and for a background subagent Claude Code's own after it.
    fn turns(self) -> usize {
        if self == Case::Background { 2 } else { 1 }
    }
}

/// What a run of the scenario saw.
#[derive(Default)]
struct Seen {
    thread: Option<ThreadId>,
    /// Every event, in order.
    events: Vec<Event>,
    /// Each turn's end, at its place in `events`.
    ended: Vec<(usize, TurnId, TurnState)>,
    /// Each time the subagent's item was told: its place in `events`, its turn and the item.
    subagent: Vec<(usize, TurnId, Item)>,
    /// For each request asked of the person, whether a turn of the thread was running.
    asked_in_turn: Vec<bool>,
    /// The thread as read, after how many events.
    reads: Vec<(usize, ThreadView)>,
    before: Option<Snapshot>,
    after: Option<Snapshot>,
}

impl Seen {
    fn thread(&self) -> &ThreadId {
        self.thread.as_ref().expect("the thread started")
    }

    /// Takes in `event`; `running` is the turn of the thread that runs.
    fn take(&mut self, event: Event, running: &mut Option<TurnId>) {
        let at = self.events.len();
        match &event {
            Event::TurnStarted { thread, turn } if Some(thread) == self.thread.as_ref() => *running = Some(turn.clone()),
            Event::TurnEnded { thread, turn, state } if Some(thread) == self.thread.as_ref() => {
                *running = None;
                self.ended.push((at, turn.clone(), state.clone()));
            }
            Event::Item { thread, turn, item } if Some(thread) == self.thread.as_ref() && matches!(item.body, ItemBody::NativeSubagent { .. }) => {
                self.subagent.push((at, turn.clone(), item.clone()));
            }
            Event::Pending { request } if Some(&request.thread) == self.thread.as_ref() => self.asked_in_turn.push(running.is_some()),
            _ => {}
        }
        self.events.push(event);
    }
}

fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: Vec::new(), workflow: None, threads: Vec::new() }
}

/// The scenario `case` on `engine`, to the end of its last turn.
async fn scenario(engine: &Engine, root: &Path, case: Case) -> Seen {
    let project = engine.add_project(root.join("project")).await.unwrap();
    let mut seen = Seen { before: Some(engine.snapshot()), ..Seen::default() };
    let mut events = engine.subscribe();
    seen.thread = Some(engine.start_thread(&project.id, Harness::ClaudeCode, message(case.ask()), unset()).await.unwrap());
    let thread = seen.thread().clone();
    let (mut running, mut stopped, mut asked) = (None, false, None);
    while seen.ended.len() < case.turns() {
        let next = tokio::time::timeout(Duration::from_secs(60), events.recv()).await.expect("an event in time").unwrap().event;
        seen.take(next.clone(), &mut running);
        match next {
            Event::Pending { request } if request.thread == thread && case == Case::Foreground => asked = Some(request),
            Event::Pending { request } if request.thread == thread => allow(engine, &request).await,
            Event::Thread { thread: summary } if summary.id == thread && summary.status == ThreadStatus::NeedsApproval && asked.is_some() => {
                read(engine, &mut seen, &mut events, &mut running).await;
                allow(engine, &asked.take().unwrap()).await;
            }
            Event::Item { item: Item { body: ItemBody::NativeSubagent { id, status: NativeSubagentStatus::Running, .. }, .. }, .. } if case == Case::Stop && !stopped => {
                stopped = true;
                engine.stop_subagent(&thread, &id).await.unwrap();
            }
            _ => {}
        }
    }
    if case == Case::Stop {
        let (_, _, item) = seen.subagent.last().unwrap();
        let again = engine.stop_subagent(&thread, parts(item).0).await;
        assert_eq!(again, Err(EngineError::Invalid { message: "That subagent is not running.".into() }), "stopped once, refused before Claude Code is asked again");
    }
    read(engine, &mut seen, &mut events, &mut running).await;
    seen.after = Some(engine.snapshot());
    seen
}

async fn allow(engine: &Engine, request: &PendingRequest) {
    let Request::Choice { options, .. } = &request.request else { panic!("{request:?}") };
    let allow = options.iter().find(|o| o.id == "allow").expect("an allow");
    engine.answer(&request.id, Answer::Choice { id: allow.id.clone() }).await.unwrap();
}

/// The thread read once every event told so far is taken in.
async fn read(engine: &Engine, seen: &mut Seen, events: &mut broadcast::Receiver<Numbered>, running: &mut Option<TurnId>) {
    while let Ok(numbered) = events.try_recv() {
        seen.take(numbered.event, running);
    }
    let view = engine.read_thread(seen.thread()).await.unwrap();
    seen.reads.push((seen.events.len(), view));
}

/// The subagent's items in `view`'s turns: its turn's position and the item.
fn subagents_in(view: &ThreadView) -> Vec<(usize, Item)> {
    view.turns.iter().enumerate().flat_map(|(n, t)| t.items.iter().filter(|i| matches!(i.body, ItemBody::NativeSubagent { .. })).map(move |i| (n, i.clone()))).collect()
}

fn texts(items: &[Item]) -> Vec<String> {
    items.iter().filter_map(|i| if let ItemBody::AgentMessage { text, .. } = &i.body { Some(text.clone()) } else { None }).collect()
}

/// The subagent's item: its id, status, own items and result.
fn parts(item: &Item) -> (&str, NativeSubagentStatus, &[Item], Option<&str>) {
    let ItemBody::NativeSubagent { id, status, items, result, .. } = &item.body else { panic!("{item:?}") };
    (id, *status, items, result.as_deref())
}

/// The subagent's own tool call, finished as `status`, in `items`.
fn ran(items: &[Item], status: ToolCallStatus) -> bool {
    items.iter().any(|i| matches!(&i.body, ItemBody::ToolCall { tool, status: s, .. } if tool == "Bash" && *s == status))
}

/// What every case holds: one subagent, in the turn whose call started it, told
/// as each frame came, and nothing it said shown as the parent's own.
fn check(case: Case, seen: &Seen) {
    let (_, first, _) = &seen.subagent[0];
    assert!(seen.subagent.iter().all(|(_, turn, item)| turn == first && item.id == seen.subagent[0].2.id), "one subagent item, in the turn that started it");
    assert!(seen.subagent.len() >= 3, "told as its frames came: {}", seen.subagent.len());
    let finished_early = seen.subagent.iter().find(|(_, _, item)| item.done && parts(item).1 == NativeSubagentStatus::Running);
    assert_eq!(finished_early, None, "a subagent still running is never told done");
    let (_, last) = seen.reads.last().unwrap();
    let shown = subagents_in(last);
    assert_eq!(shown.len(), 1, "{shown:?}");
    let (id, status, items, result) = parts(&shown[0].1);
    assert_eq!(Some(id), seen.subagent.last().map(|(_, _, i)| parts(i).0));
    let top: Vec<String> = last.turns.iter().flat_map(|t| texts(&t.items)).collect();
    assert!(!top.iter().any(|t| t == DONE || t == model::HOLDING), "the subagent's words are its item's, not the parent's: {top:?}");
    match case {
        Case::Foreground => {
            let (_, mid) = &seen.reads[0];
            let at_ask = subagents_in(mid);
            let (_, during, so_far, none) = parts(&at_ask[0].1);
            assert_eq!((during, none), (NativeSubagentStatus::Running, None), "read while it runs");
            assert!(ran(so_far, ToolCallStatus::Running), "what it has done so far: {so_far:?}");
            // In the foreground its last message comes as its call's result alone, not a frame of its own.
            assert_eq!((status, result), (NativeSubagentStatus::Completed, Some(DONE)));
            assert!(ran(items, ToolCallStatus::Completed), "{items:?}");
            assert_eq!(seen.asked_in_turn, [true]);
        }
        Case::Stop => {
            assert_eq!(status, NativeSubagentStatus::Stopped);
            let stopped = seen.subagent.iter().find(|(_, _, i)| parts(i).1 == NativeSubagentStatus::Stopped).expect("told stopped").0;
            let (ended, turn, state) = &seen.ended[0];
            assert!(stopped < *ended && turn == first && *state == TurnState::Completed, "the parent's turn went on after the stop, and completed");
            assert_eq!(texts(&last.turns[shown[0].0].items).last().map(String::as_str), Some(CARRIED_ON));
        }
        Case::Background => {
            let (first_end, turn, _) = &seen.ended[0];
            assert_eq!(turn, first);
            assert!(seen.subagent.iter().any(|(at, _, _)| at > first_end), "its item changed after its turn ended");
            assert_eq!(seen.asked_in_turn, [false], "its request reached the person between turns");
            assert_eq!((status, result), (NativeSubagentStatus::Completed, Some(DONE)));
            assert!(ran(items, ToolCallStatus::Completed));
            let own = last.turns.last().unwrap();
            assert!(!own.items.iter().any(|i| matches!(i.body, ItemBody::UserMessage { .. })), "Claude Code's own turn, which no one sent: {own:?}");
            assert_eq!(texts(&own.items), [NOTIFIED]);
            assert!(seen.ended.iter().all(|(_, _, s)| *s == TurnState::Completed));
        }
    }
}

/// The thread as Claude Code's history gives it after a restart: the same subagent, as it ended.
fn check_history(case: Case, seen: &Seen, history: &ThreadView) {
    let live = &subagents_in(&seen.reads.last().unwrap().1)[0].1;
    let kept = subagents_in(history);
    assert_eq!(kept.len(), 1, "{history:?}");
    let (id, status, items, result) = parts(&kept[0].1);
    let (live_id, live_status, _, live_result) = parts(live);
    assert_eq!((id, status, result), (live_id, live_status, live_result), "{kept:?}");
    if case != Case::Stop {
        assert!(ran(items, ToolCallStatus::Completed) && texts(items) == [DONE], "its own conversation, read again: {items:?}");
    }
    if case == Case::Background {
        let own = history.turns.last().unwrap();
        assert!(!own.items.iter().any(|i| matches!(i.body, ItemBody::UserMessage { .. })) && texts(&own.items) == [NOTIFIED], "{own:?}");
    }
}

fn engine(root: &Path, binary: Option<PathBuf>) -> Engine {
    let own = |h: Harness| {
        let path_override = if h == Harness::ClaudeCode { binary.clone() } else { Some(root.join(format!("absent-{}", h.name().replace(' ', "-")))) };
        (h, HarnessConfig { path_override, ..HarnessConfig::default() })
    };
    let harnesses = HarnessesConfig { managed_dir: Some(root.join("managed")), allow_managed_installs: false, check_updates: false, each: Harness::ALL.map(own).into() };
    Engine::new(EngineConfig { harnesses, state_dir: root.join("state"), workflow_roots: vec![], tools: None, external: Vec::new() }).unwrap()
}

/// An engine over `native`, as the replay publishes the recorded version where a live run probes it.
async fn over(root: &Path, binary: Option<PathBuf>, native: &Arc<Native>, version: Option<&str>) -> Engine {
    let engine = engine(root, binary);
    let _ = engine.inner().harnesses.suppliers.set(native.clone());
    engine.checked().await;
    if let Some(version) = version {
        let ready = InstallState::Ready { version: version.into(), path: "/work/claude".into(), update_available: None, rollback_version: None };
        engine.inner().installs.publish(Harness::ClaudeCode, ready);
    }
    engine
}

/// Claude Code's conversations in the run's profile, each file's rows.
fn conversations(root: &Path) -> Vec<(usize, String, Vec<Value>)> {
    let mut found = Vec::new();
    let mut folders = vec![root.join("profile/projects")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "jsonl" || e == "json") {
                let rows = std::fs::read_to_string(&path).unwrap().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
                found.push((1, path.display().to_string(), rows));
            }
        }
    }
    found.sort_by(|a, b| a.1.cmp(&b.1));
    found
}

/// The scenario, a restart and the thread read from history.
async fn run(root: &Path, case: Case, binary: Option<PathBuf>, native: &Arc<Native>, recording: Option<&Recording>) -> (Seen, ThreadView) {
    let version = recording.map(|r| r.version().expect("the recording names its version"));
    let first = over(root, binary.clone(), native, version.as_deref()).await;
    let seen = tokio::time::timeout(Duration::from_secs(90), scenario(&first, root, case)).await.expect("the scenario finished in time");
    first.shutdown().await;
    if let Some(recording) = recording {
        recording.restore(&places(root), 1);
    }
    let again = over(root, binary, native, version.as_deref()).await;
    let history = again.read_thread(seen.thread()).await.unwrap();
    again.shutdown().await;
    (seen, history)
}

/// Live, in the isolated run: the scenario on the installed Claude Code, its frames and files kept as the recording.
async fn record(root: &Path, case: Case) {
    let binary = PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap());
    let probed = chirality_engine_anchor::probe(&binary, None, &[std::ffi::OsStr::new("--version")]).await.unwrap().version;
    assert!(probed.contains("2.1.337"), "{probed} is not Claude Code's Tested Version");
    let native = Native::live(places(root));
    let mut files = Vec::new();
    let (seen, history) = {
        let first = over(root, Some(binary.clone()), &native, None).await;
        let seen = scenario(&first, root, case).await;
        first.shutdown().await;
        files.extend(conversations(root));
        let again = over(root, Some(binary), &native, None).await;
        let history = again.read_thread(seen.thread()).await.unwrap();
        again.shutdown().await;
        (seen, history)
    };
    check(case, &seen);
    check_history(case, &seen, &history);
    std::fs::write(root.join(RECORDING), native.recording("claude-code.stream-json", "2.1.337", case.name(), files).text()).unwrap();
}

/// In the replay's child: the recording of `case` played through the engine,
/// every check made, and the interface's data from it written to `data.json`.
async fn replay_here(root: &Path, case: Case) {
    let recording = Recording::read(&super::transcript::fixture_of("claude", case.name()));
    let native = Native::replay(places(root), &recording);
    let (seen, history) = run(root, case, None, &native, Some(&recording)).await;
    native.finish();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(native.failure(), None, "every recorded frame was sent, and none differed");
    check(case, &seen);
    check_history(case, &seen, &history);
    let reads: Vec<Value> = seen.reads.iter().map(|(at, view)| json!({ "afterEvents": at, "view": view })).collect();
    let data = json!({ "before": seen.before, "events": seen.events, "after": seen.after, "reads": reads, "workflows": [], "instructions": {} });
    let text = data.to_string().replace(&root.display().to_string(), "/work/run");
    std::fs::write(root.join("data.json"), super::conformance::interface::stable_data(&text)).unwrap();
}

/// The recording of `case` replayed in a child of its own, whose Claude Code
/// profile, where history is read after the restart, is the run's: the
/// interface's data it wrote.
async fn replayed(case: Case) -> String {
    use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec};
    let scratch = Scratch::new();
    let root = scratch.0.clone();
    for folder in ["profile", "userhome", "tmp"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let test = std::env::current_exe().unwrap();
    let name = format!("testkit::claude_subagents::replay_{}", case.name());
    let args: Vec<&std::ffi::OsStr> = ["--ignored", "--exact", &name, "--nocapture"].map(std::ffi::OsStr::new).into();
    let folder = |f: &str| root.join(f).into_os_string();
    let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("HOME".into(), folder("userhome")),
        ("TMPDIR".into(), folder("tmp")),
        ("CLAUDE_CONFIG_DIR".into(), folder("profile")),
        ("CHIRALITY_SUBAGENT_REPLAY".into(), root.clone().into_os_string()),
    ];
    // A measured run measures the child too.
    env.extend(std::env::var_os("LLVM_PROFILE_FILE").map(|profile| ("LLVM_PROFILE_FILE".into(), profile)));
    let env: Vec<(&std::ffi::OsStr, Option<&std::ffi::OsStr>)> = env.iter().map(|(k, v)| (k.as_os_str(), Some(v.as_os_str()))).collect();
    let spec = SpawnSpec { args: &args, env: &env, env_clear: true, current_dir: Some(&root), stdout: Pipe::Inherit, stderr: Pipe::Inherit, ..SpawnSpec::default() };
    let child = Anchor::open(&test, None).unwrap().spawn(&spec).unwrap().stop_handle();
    let exit = tokio::time::timeout(Duration::from_secs(120), child.exited()).await.expect("the replay finished in time");
    assert!(exit.success(), "the replay of {} failed", case.name());
    std::fs::read_to_string(root.join("data.json")).unwrap()
}

/// The interface's replay data from the recording `name`, as `interface_data` writes it.
pub(super) async fn interface_data(name: &str) -> String {
    let case = CASES.into_iter().find(|c| c.name() == name.trim_start_matches("claudeCode_")).expect("a case");
    replayed(case).await
}

/// The names `interface_data` writes this module's data under.
pub(super) fn interface_names() -> Vec<String> {
    CASES.iter().map(|c| format!("claudeCode_{}", c.name())).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_foreground_subagent_is_read_while_it_runs_and_after() {
    replayed(Case::Foreground).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_subagent_stops_alone_and_its_parents_turn_goes_on() {
    replayed(Case::Stop).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_background_subagent_is_followed_after_its_turn_and_claude_codes_own_turn_is_told() {
    replayed(Case::Background).await;
}

async fn replay_child(case: Case) {
    let Some(root) = std::env::var_os("CHIRALITY_SUBAGENT_REPLAY").map(PathBuf::from) else { return };
    replay_here(&root, case).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the child a replay makes"]
async fn replay_subagent_foreground() {
    replay_child(Case::Foreground).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the child a replay makes"]
async fn replay_subagent_stop() {
    replay_child(Case::Stop).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the child a replay makes"]
async fn replay_subagent_background() {
    replay_child(Case::Background).await;
}

/// Records `fixtures/claude/subagent_*.ndjson` from the installed Claude
/// Code (`CHIRALITY_TEST_CLAUDE`), against the loopback model.
#[tokio::test]
#[ignore = "runs the installed Claude Code to record its frames"]
async fn record_claude_code_subagents() {
    let binary = PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").expect("CHIRALITY_TEST_CLAUDE names the installed claude"));
    for case in CASES {
        let root = super::harness::Run::new(&super::harness::scratch(), case.name()).root;
        std::fs::create_dir_all(root.join("profile")).unwrap();
        let url = model::start().await;
        super::claude_scratch::run(&binary, &root, &url, &format!("testkit::claude_subagents::isolated_{}", case.name()), true).await;
        super::frames::keep(&root, "claude", case.name(), &binary);
        std::fs::remove_dir_all(root).unwrap();
    }
}

async fn isolated(case: Case) {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(PathBuf::from) else { return };
    record(&root, case).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_claude_code_subagents"]
async fn isolated_subagent_foreground() {
    isolated(Case::Foreground).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_claude_code_subagents"]
async fn isolated_subagent_stop() {
    isolated(Case::Stop).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by record_claude_code_subagents"]
async fn isolated_subagent_background() {
    isolated(Case::Background).await;
}
