//! What a Claude Code fork is refused, and how one Claude Code was never sent
//! a message outlasts the engine, over the frames the conformance suite recorded from Claude
//! Code at its Tested Version (`recorded/claudeCode/fork.ndjson` and
//! `stop.ndjson`): the engine's public API, a recording where the process
//! would be.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::drive::{self, Settings};
use super::run::places;
use super::supply::{Native, Recording};
use crate::*;
use crate::harness::recorded_tests::Scratch;

/// The engine the conformance runner makes, its Claude Code `recording`'s
/// sessions where the processes would be; none on a second start.
pub(super) async fn engine(root: &Path, recording: Option<&Recording>) -> (Engine, Option<Arc<Native>>) {
    let absent = |h: Harness| (h, HarnessConfig { path_override: Some(root.join(format!("absent-{}", h.name().replace(' ', "-")))), ..HarnessConfig::default() });
    let harnesses = HarnessesConfig { managed_dir: Some(root.join("managed")), allow_managed_installs: false, check_updates: false, each: Harness::ALL.map(absent).into() };
    let engine = Engine::new(EngineConfig { harnesses, state_dir: root.join("state"), workflow_roots: Vec::new(), tools: None, external: Vec::new() }).unwrap();
    let native = recording.map(|recording| Native::replay(places(root), recording));
    if let Some(native) = &native {
        let _ = engine.inner().harnesses.suppliers.set(native.clone());
    }
    engine.checked().await;
    let version = recording.and_then(Recording::version).unwrap_or_else(|| "2.1.337".into());
    let ready = InstallState::Ready { version, path: "/work/claude-code".into(), update_available: None, rollback_version: None };
    engine.inner().installs.publish(Harness::ClaudeCode, ready);
    let _ = engine.connect().await;
    (engine, native)
}

pub(super) fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: Vec::new(), workflow: None, threads: Vec::new() }
}

/// The next event of `thread` that `pick` takes.
async fn next<T>(events: &mut tokio::sync::broadcast::Receiver<Numbered>, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
    let waited = async {
        loop {
            if let Some(found) = pick(&events.recv().await.unwrap().event) {
                return found;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), waited).await.expect("the event in time")
}

pub(super) async fn ended(events: &mut tokio::sync::broadcast::Receiver<Numbered>, thread: &ThreadId) -> TurnState {
    next(events, |e| match e {
        Event::TurnEnded { thread: t, state, .. } if t == thread => Some(state.clone()),
        _ => None,
    })
    .await
}

pub(super) fn settings(engine: &Engine) -> Settings {
    drive::default_settings(Harness::ClaudeCode, engine)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_claude_code_was_never_sent_a_message_is_not_forked_and_outlasts_the_engine() {
    let scratch = Scratch::new();
    let root = scratch.0.clone();
    let mut recording = Recording::read(&super::recorded(Harness::ClaudeCode, "fork"));
    // The thread forked, alone: the fork is never sent a message, so its session never starts.
    recording.sessions.truncate(1);
    recording.files.clear();
    let (engine, native) = engine(&root, Some(&recording)).await;
    let native = native.unwrap();
    let project = engine.add_project(root.join("project")).await.unwrap();
    let mut events = engine.subscribe();
    let thread = drive::start(Harness::ClaudeCode, &engine, &project.id, message("STUB[one] First."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    drive::send(&engine, &thread, message("STUB[two] Second."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    let first = engine.read_thread(&thread).await.unwrap().turns[0].id.clone();

    let unknown = engine.fork(&thread, &TurnId("no-such-turn".into())).await;
    assert!(matches!(unknown, Err(EngineError::NotFound { .. })), "{unknown:?}");
    let fork = engine.fork(&thread, &first).await.unwrap();
    let listed = engine.snapshot().threads.into_iter().find(|t| t.id == fork).expect("the fork is listed");
    assert_eq!(listed.forked_from.as_ref(), Some(&thread));
    let again = engine.fork(&fork, &first).await;
    assert_eq!(again, Err(EngineError::Invalid { message: "Send this thread a message before forking it.".into() }), "Claude Code keeps nothing of it to fork");
    assert_eq!(engine.harness_adapter(Harness::Antigravity).fork(&thread, &first).await, Err(crate::ports::unavailable()), "Antigravity declares no fork");
    assert_eq!(engine.harness_adapter(Harness::Codex).stop_subagent(&thread, "task").await, Err(crate::ports::unavailable()), "Codex's own subagents are threads, stopped as threads");
    engine.shutdown().await;
    assert_eq!(native.failure(), None, "nothing of the fork reached Claude Code");
    native.finish();

    let index = routed(&root);
    assert!(index.contains(&native_id(&thread)) && index.contains(&native_id(&fork)), "the routing index keeps the thread forked and the fork: {index}");
    let (again, _) = self::engine(&root, None).await;
    let threads: Vec<(ThreadId, Option<ThreadId>)> = again.snapshot().threads.into_iter().map(|t| (t.id, t.forked_from)).collect();
    assert!(threads.contains(&(fork, Some(thread.clone()))) && threads.contains(&(thread, None)), "after a restart, the thread forked and its fork: {threads:?}");
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_claude_code_turn_is_not_forked() {
    let scratch = Scratch::new();
    let root = scratch.0.clone();
    let recording = Recording::read(&super::recorded(Harness::ClaudeCode, "stop"));
    let (engine, native) = engine(&root, Some(&recording)).await;
    let native = native.unwrap();
    let project = engine.add_project(root.join("project")).await.unwrap();
    let mut events = engine.subscribe();
    let thread = drive::start(Harness::ClaudeCode, &engine, &project.id, message("STUB[greet] Say hello."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    drive::send(&engine, &thread, message("STUB[hold] Take your time."), &settings(&engine)).await.unwrap();
    let running = next(&mut events, |e| match e {
        Event::TurnStarted { thread: t, turn } if *t == thread => Some(turn.clone()),
        _ => None,
    })
    .await;
    // The recording holds the turn here until the engine asks Claude Code to stop.
    next(&mut events, |e| matches!(e, Event::ItemDelta { thread: t, .. } if *t == thread).then_some(())).await;
    let refused = engine.fork(&thread, &running).await;
    assert_eq!(refused, Err(EngineError::Invalid { message: "A turn can be forked once it has ended.".into() }));
    assert_eq!(engine.snapshot().threads.len(), 1, "no fork is listed");
    engine.interrupt(&thread).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Interrupted);
    drive::send(&engine, &thread, message("STUB[after] Carry on."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    engine.shutdown().await;
    assert_eq!(native.failure(), None, "the refused fork sent Claude Code nothing");
    native.finish();
}

/// The thread forked through its first turn, and its fork sent one message,
/// over the recorded sessions of both: the engine, the thread, its first turn and the fork.
async fn kept_fork(root: &Path) -> (Engine, Arc<Native>, ThreadId, TurnId, ThreadId) {
    let mut recording = Recording::read(&super::recorded(Harness::ClaudeCode, "fork"));
    recording.sessions.truncate(2);
    recording.files.clear();
    let (engine, native) = engine(root, Some(&recording)).await;
    let project = engine.add_project(root.join("project")).await.unwrap();
    let mut events = engine.subscribe();
    let thread = drive::start(Harness::ClaudeCode, &engine, &project.id, message("STUB[one] First."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    drive::send(&engine, &thread, message("STUB[two] Second."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    let first = engine.read_thread(&thread).await.unwrap().turns[0].id.clone();
    let fork = engine.fork(&thread, &first).await.unwrap();
    drive::send(&engine, &fork, message("STUB[forked] Go on from the first."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &fork).await, TurnState::Completed);
    (engine, native.unwrap(), thread, first, fork)
}

pub(super) fn routed(root: &Path) -> String {
    std::fs::read_to_string(root.join("state/routing.json")).unwrap()
}

pub(super) fn native_id(thread: &ThreadId) -> String {
    thread.0.split_once(':').unwrap().1.to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_claude_code_keeps_outlasts_the_engine() {
    let scratch = Scratch::new();
    let (engine, native, _, _, fork) = kept_fork(&scratch.0).await;
    engine.shutdown().await;
    assert_eq!(native.failure(), None);
    native.finish();
    assert!(routed(&scratch.0).contains(&native_id(&fork)), "the fork Claude Code keeps stays in the routing index");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_claude_code_keeps_is_forked_again_through_a_turn_it_was_forked_with() {
    let scratch = Scratch::new();
    let (engine, native, _, first, fork) = kept_fork(&scratch.0).await;
    let again = engine.fork(&fork, &first).await.unwrap();
    let listed = engine.snapshot().threads.into_iter().find(|t| t.id == again).expect("the fork's fork is listed");
    assert_eq!(listed.forked_from.as_ref(), Some(&fork));
    engine.shutdown().await;
    assert_eq!(native.failure(), None);
    native.finish();
    let index = routed(&scratch.0);
    let routes: serde_json::Value = serde_json::from_str(&index).unwrap();
    let route = |t: &ThreadId| routes["threads"].as_array().unwrap().iter().find(|r| r["native"] == native_id(t)).cloned().unwrap_or_else(|| panic!("{t:?} is routed: {index}"));
    assert_eq!(route(&fork).get("fork"), None, "the fork Claude Code keeps is its own");
    assert_eq!(route(&again)["fork"]["from"], serde_json::json!(fork.0), "its unsent fork stays, to be made once sent");
}
