//! The routing index across restarts on all three harnesses, with no
//! supplier process: Codex is the scripted one, and each Claude Code and
//! Antigravity session is made of frames their runtimes were recorded
//! sending (`model_and_settings`, then `restart`'s resumed session taking the
//! same settings), played at the frame transport seam.
//!
//! Threads started with settings other than the default open, after the
//! default changes and the engine restarts, on their own harness with their
//! own settings; the index holds nothing said in them; and with Claude Code's
//! executable gone, the other threads list and open while its own stays in the
//! index. The run is a child of its own, so Claude Code's profile is a scratch one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::drive::{self, Settings};
use super::scenario::Configure;
use super::supply::{Kept, Native, Recording};
use crate::Engine;
use crate::Reach;
use crate::api::*;
use crate::testkit::CodexSettings;
use crate::testkit::fake::{FakeCodex, Wire};
use crate::testkit::harness::{Run, run_isolated, scratch, text};
use crate::testkit::transcript::Entry;

const CHILD: &str = "CHIRALITY_ROUTES_CHILD";
const REFUSALS: &str = "CHIRALITY_ROUTES_REFUSALS";
const CASE: &str = "testkit::conformance::restart_routes::isolated_restart_routes";
/// Text said in each conversation, after its first message (which titles it).
const SAID: [&str; 4] = ["Survey sentinel 7Q-PLINTH", "Hello from the stub.", "Same settings.", "STUB[again] Once more."];
const NATIVE: [Harness; 2] = [Harness::Antigravity, Harness::ClaudeCode];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn threads_open_after_a_restart_on_their_harness_with_their_settings() {
    restart_routes(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn withheld_settings_cannot_replace_the_choices_restored_after_restart() {
    restart_routes(true).await;
}

async fn restart_routes(attempt_changes: bool) {
    let run = Run::new(&scratch(), "routes");
    for harness in NATIVE {
        for name in ["model_and_settings", "restart"] {
            std::fs::copy(super::recorded(harness, name), run.root.join(format!("{}-{name}.ndjson", super::child::key(harness)))).unwrap();
        }
    }
    let folder = |name: &str| std::ffi::OsString::from(run.root.join(name));
    let mut env = vec![("HOME", folder("userhome")), ("TMPDIR", folder("tmp")), ("CLAUDE_CONFIG_DIR", folder("profile")), ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".into()), (CHILD, run.root.clone().into())];
    if attempt_changes {
        env.push((REFUSALS, "1".into()));
    }
    let test = std::env::current_exe().unwrap();
    assert!(run_isolated(&test, &run.root, CASE, &env, Duration::from_secs(90)).await, "the isolated run failed");
    std::fs::remove_dir_all(&run.root).unwrap();
}

fn recording(root: &Path, harness: Harness, name: &str) -> Recording {
    Recording::read(&root.join(format!("{}-{name}.ndjson", super::child::key(harness))))
}

fn sent(entry: &Entry) -> Option<&Value> {
    match entry {
        Entry::ExpectOutbound { frame, .. } => Some(frame),
        _ => None,
    }
}

/// A resumed session as `restart` recorded its start, then taking the settings
/// `model_and_settings` recorded being chosen, before that session's first message.
fn resumed(root: &Path, harness: Harness) -> Vec<Entry> {
    let restarted = recording(root, harness, "restart").sessions.remove(1);
    let chosen = recording(root, harness, "model_and_settings").sessions.remove(0);
    let first_message = |e: &Entry| sent(e).is_some_and(|f| f["method"] == "session/prompt" || f["type"] == "user");
    let opened = restarted.iter().position(first_message).expect("the resumed session's first message");
    let choosing = chosen.iter().position(|e| sent(e).is_some_and(|f| f["method"] == "session/set_config_option" || f["request"]["subtype"] == "set_model")).expect("a choice");
    let until = chosen.iter().position(first_message).expect("the first message");
    let mut session = restarted[..opened].to_vec();
    session.extend(chosen[choosing..until].iter().cloned());
    session
}

/// Claude Code's own record of the conversation `restart` resumed, kept for the one first started here.
fn keep_claude_record(root: &Path, session: &str) {
    let restarted = recording(root, Harness::ClaudeCode, "restart");
    let resumed = super::supply::recorded_session(&restarted.sessions[0]).expect("restart's session");
    let files = restarted.files.into_iter().map(|Kept::SupplierFile { restart, path, lines }| {
        let lines = lines.into_iter().map(|l| serde_json::from_str(&l.to_string().replace(&resumed, session)).unwrap()).collect();
        Kept::SupplierFile { restart, path: path.replace(&resumed, session), lines }
    });
    Recording { sessions: Vec::new(), files: files.collect() }.restore(&super::run::places(root), 1);
}

fn config(root: &Path, codex_settings: Vec<String>) -> EngineConfig {
    let path = |name: &str| HarnessConfig { path_override: Some(root.join(name)), ..HarnessConfig::default() };
    let codex = HarnessConfig { home: Some(root.join("home")), settings: codex_settings, ..HarnessConfig::default() };
    let each = [(Harness::Codex, codex), (Harness::Antigravity, path("agy")), (Harness::ClaudeCode, path("claude"))].into();
    EngineConfig {
        harnesses: HarnessesConfig { managed_dir: Some(root.join("managed")), allow_managed_installs: false, check_updates: false, each },
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    }
}

/// An engine over the scripted Codex and `sessions`.
fn made(root: &Path, codex_settings: Vec<String>, sessions: Vec<Vec<Entry>>) -> (Engine, Arc<FakeCodex>, tokio::sync::mpsc::UnboundedReceiver<Wire>, Arc<Native>) {
    let (codex, wires) = FakeCodex::new();
    let engine = Engine::made_with(config(root, codex_settings), codex.clone(), None).expect("the engine is made");
    let native = Native::replay(super::run::places(root), &Recording { sessions, files: Vec::new() });
    let _ = engine.inner().harnesses.suppliers.set(native.clone());
    (engine, codex, wires, native)
}

/// Waits for each harness's check, installs those in `ready`, and starts
/// Codex, its listing of the project answered with `listed`.
async fn started(engine: &Engine, wires: &mut tokio::sync::mpsc::UnboundedReceiver<Wire>, ready: &[Harness], listed: Vec<Value>) -> Wire {
    engine.checked().await;
    for harness in ready {
        let install = InstallState::Ready { version: super::tested(*harness).into(), path: format!("/work/{}", harness.prefix()).into(), update_available: None, rollback_version: None };
        engine.inner().installs.publish(*harness, install);
    }
    let connecting = tokio::spawn({
        let engine = engine.clone();
        async move { engine.connect().await }
    });
    let mut wire = wires.recv().await.expect("a connection");
    if !engine.snapshot().projects.is_empty() {
        wire.answer("thread/list", json!({"data": listed, "nextCursor": null})).await;
    }
    connecting.await.unwrap().expect("Codex starts");
    wire
}

async fn turn_ended(events: &mut tokio::sync::broadcast::Receiver<Numbered>, thread: &ThreadId) {
    let ended = async {
        loop {
            if let Event::TurnEnded { thread: t, .. } = events.recv().await.expect("events").event
                && &t == thread
            {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), ended).await.expect("the turn ends");
}

/// The Codex thread as Codex has it.
fn codex_thread(cwd: &Path) -> Value {
    json!({"id": "codex-thread", "status": {"type": "idle"}, "cwd": cwd.display().to_string(), "preview": "Plan the survey.", "model": "gpt-6.2-astra", "reasoningEffort": "high", "updatedAt": 1})
}

fn codex_settings() -> TurnSettings {
    CodexSettings { model: "gpt-6.2-astra".into(), effort: Some(Effort("high".into())), access: Access::FullAccess }.told()
}

/// A Codex thread with settings other than the default, its first turn saying a sentinel.
async fn start_codex(engine: &Engine, wire: &mut Wire, project: &Project) -> ThreadId {
    let mut events = engine.subscribe();
    let starting = tokio::spawn({
        let (engine, project) = (engine.clone(), project.id.clone());
        async move { engine.start_thread(&project, Harness::Codex, text("Plan the survey."), codex_settings()).await }
    });
    wire.answer("thread/start", json!({"thread": codex_thread(&project.path)})).await;
    wire.answer("turn/start", json!({"turn": {"id": "turn-1", "items": [], "status": "inProgress", "error": null}})).await;
    let thread = starting.await.unwrap().expect("the Codex thread starts");
    wire.send(json!({"method": "item/agentMessage/delta", "params": {"threadId": "codex-thread", "turnId": "turn-1", "itemId": "msg-1", "delta": SAID[0]}}));
    wire.send(json!({"method": "turn/completed", "params": {"threadId": "codex-thread", "turn": {"id": "turn-1", "items": [], "status": "completed", "error": null}}}));
    turn_ended(&mut events, &thread).await;
    thread
}

/// A thread on a session harness with another model and setting than the
/// supplier's own, as `model_and_settings` recorded: two turns.
async fn start_native(engine: &Engine, harness: Harness, project: &ProjectId) -> (ThreadId, TurnSettings) {
    let configured = drive::configure(harness, engine, project, &Configure::Another(vec!["model".into(), "setting".into()])).await;
    let mut events = engine.subscribe();
    let thread = drive::start(harness, engine, project, text("STUB[greet] Say hello."), &configured.settings).await.expect("the thread starts");
    turn_ended(&mut events, &thread).await;
    drive::send(engine, &thread, text(SAID[3]), &configured.settings).await.expect("the message goes");
    turn_ended(&mut events, &thread).await;
    let Settings::Native(chosen) = configured.settings else { unreachable!("a session harness's settings") };
    (thread, chosen)
}

/// What the routing index holds, as it is on disk: each thread's native id, and its whole text.
fn index(root: &Path) -> (Vec<String>, String) {
    let text = std::fs::read_to_string(root.join("state/routing.json")).expect("the routing index is written");
    let stored: Value = serde_json::from_str(&text).unwrap();
    let mut natives: Vec<String> = stored["threads"].as_array().unwrap().iter().map(|t| t["native"].as_str().unwrap().to_string()).collect();
    natives.sort();
    (natives, text)
}

fn chose(options: &[HarnessOption], chosen: &TurnSettings) -> bool {
    chosen.values.iter().all(|(id, value)| options.iter().any(|o| &o.id == id && &o.current == value))
}

async fn read_codex(engine: &Engine, wire: &mut Wire, thread: &ThreadId, cwd: &Path) -> ThreadView {
    let reading = tokio::spawn({
        let (engine, thread) = (engine.clone(), thread.clone());
        async move { engine.read_thread(&thread).await }
    });
    wire.answer("thread/read", json!({"thread": codex_thread(cwd)})).await;
    wire.answer("thread/turns/list", json!({"data": [], "nextCursor": null})).await;
    reading.await.unwrap().expect("the Codex thread opens")
}

/// On the second run only, try one different offered value at a time
/// before shutdown. Exactly the same supplier recordings must still fit.
async fn withhold_changes(engine: &Engine, project: &ProjectId, thread: &ThreadId, harness: Harness) -> TurnSettings {
    let selected = || engine.snapshot().threads.into_iter().find(|s| &s.id == thread).unwrap().settings.unwrap();
    let before = selected();
    let options = engine.harness_options(project, harness, Some(thread), None).await.unwrap();
    let mut tried = Vec::new();
    for option in &options {
        let Some(other) = option.choices.iter().find(|c| c.id != option.current && c.id != "bypassPermissions") else { continue };
        let expected = TurnSettings { access: Access::Unknown, values: [(option.id.clone(), other.id.clone())].into() };
        let start = engine.try_start_turn(project, thread, text("Keep this with the host."), expected);
        assert_eq!(tokio::time::timeout(Duration::from_secs(5), start).await.unwrap().unwrap(), TurnAdmission::NeedsPreparation);
        assert_eq!(selected(), before);
        assert_eq!(engine.harness_options(project, harness, Some(thread), None).await.unwrap(), options);
        assert!(engine.snapshot().queued.is_none());
        tried.push(option.id.as_str());
    }
    assert!(tried.contains(&"model") && tried.len() >= 2, "{harness:?}: {tried:?}");
    before
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run by each isolated restart comparison"]
async fn isolated_restart_routes() {
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else { return };
    let chosen_sessions = NATIVE.map(|h| recording(&root, h, "model_and_settings").sessions.remove(0)).to_vec();

    // Threads on each harness, with settings other than the default.
    let (engine, _codex, mut wires, native) = made(&root, Vec::new(), chosen_sessions);
    let mut wire = started(&engine, &mut wires, &NATIVE, Vec::new()).await;
    let adding = tokio::spawn({
        let engine = engine.clone();
        let folder = root.join("project");
        async move { engine.add_project(folder).await }
    });
    wire.answer("thread/list", json!({"data": [], "nextCursor": null})).await;
    let project = adding.await.unwrap().expect("the project is added");
    let codex = start_codex(&engine, &mut wire, &project).await;
    let (agy, agy_chosen) = start_native(&engine, Harness::Antigravity, &project.id).await;
    let (claude, claude_chosen) = start_native(&engine, Harness::ClaudeCode, &project.id).await;
    let mut saved = Vec::new();
    if std::env::var_os(REFUSALS).is_some() {
        for (id, harness) in [(&agy, Harness::Antigravity), (&claude, Harness::ClaudeCode)] {
            saved.push((id, withhold_changes(&engine, &project.id, id, harness).await));
        }
    }
    engine.shutdown().await;
    assert_eq!(native.failure(), None);
    native.finish();
    let (natives, text) = index(&root);
    assert_eq!(natives.len(), 3, "{text}");
    assert!(SAID.iter().all(|said| !text.contains(said)), "the index holds what was said: {text}");
    keep_claude_record(&root, claude.0.split_once(':').unwrap().1);

    // The default changes and the engine restarts: each thread opens on its harness with its own settings.
    let resumed_sessions = NATIVE.map(|h| resumed(&root, h)).to_vec();
    let (engine, _codex, mut wires, native) = made(&root, vec!["model=\"gpt-6.1-terra\"".into()], resumed_sessions);
    let summary = |engine: &Engine, id: &ThreadId| engine.snapshot().threads.into_iter().find(|t| &t.id == id).expect("listed from the index");
    for (id, settings) in saved {
        assert_eq!(summary(&engine, id).settings, Some(settings));
    }
    assert_eq!((summary(&engine, &codex).harness, summary(&engine, &codex).settings), (Harness::Codex, Some(codex_settings())));
    for (thread, harness, chosen) in [(&agy, Harness::Antigravity, &agy_chosen), (&claude, Harness::ClaudeCode, &claude_chosen)] {
        let listed = summary(&engine, thread);
        assert_eq!(listed.harness, harness);
        assert!(drive::kept(&listed, &Settings::Native(chosen.clone())), "{listed:?} lost {chosen:?}");
    }
    let mut wire = started(&engine, &mut wires, &NATIVE, vec![codex_thread(&project.path)]).await;
    let view = read_codex(&engine, &mut wire, &codex, &project.path).await;
    assert_eq!(view.summary.settings, Some(codex_settings()), "its own access, which Codex's listing does not give");
    for (thread, harness, chosen) in [(&agy, Harness::Antigravity, &agy_chosen), (&claude, Harness::ClaudeCode, &claude_chosen)] {
        let options = engine.harness_options(&project.id, harness, Some(thread), None).await.expect("the thread opens on its harness");
        assert!(chose(&options, chosen), "{harness:?} opened without {chosen:?}: {options:?}");
    }
    engine.shutdown().await;
    assert_eq!(native.failure(), None);
    native.finish();

    // Claude Code's executable is gone: the other threads list and open, and its own stays in the index.
    let (engine, _codex, mut wires, native) = made(&root, Vec::new(), vec![resumed(&root, Harness::Antigravity)]);
    let mut wire = started(&engine, &mut wires, &[Harness::Antigravity], vec![codex_thread(&project.path)]).await;
    let mut ids: Vec<String> = engine.snapshot().threads.into_iter().map(|t| t.id.0).collect();
    ids.sort();
    assert_eq!(ids, [agy.0.clone(), claude.0.clone(), codex.0.clone()]);
    read_codex(&engine, &mut wire, &codex, &project.path).await;
    let options = engine.harness_options(&project.id, Harness::Antigravity, Some(&agy), None).await.expect("Antigravity's thread opens");
    assert!(chose(&options, &agy_chosen));
    assert!(engine.harness_options(&project.id, Harness::ClaudeCode, Some(&claude), None).await.is_err(), "Claude Code cannot start");
    engine.shutdown().await;
    assert_eq!(native.failure(), None);
    native.finish();
    let (after, text) = index(&root);
    assert_eq!(after, natives, "every thread stays in the index");
    assert!(SAID.iter().all(|said| !text.contains(said)), "{text}");
}
