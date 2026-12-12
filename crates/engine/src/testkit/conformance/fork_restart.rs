//! A Claude Code fork never sent a message, across a restart: the routing
//! index keeps where it was forked and nothing said in it, and the engine
//! started again lists it, reads its source's conversation up to there, and
//! has Claude Code make it once it is sent a message. Over the frames
//! recorded for `recorded/claudeCode/fork.ndjson`, in a child whose Claude Code
//! profile, where its source's history is read, is the run's.

use std::path::PathBuf;
use std::time::Duration;

use super::drive;
use super::fork_refusals::{self, ended, message, native_id, routed, settings};
use super::run::places;
use super::supply::Recording;
use crate::harness::recorded_tests::Scratch;
use crate::*;

const ROOT: &str = "CHIRALITY_FORK_RESTART";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_never_sent_a_message_outlasts_a_restart_and_is_made_once_sent() {
    use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec};
    let scratch = Scratch::new();
    let root = scratch.0.clone();
    for folder in ["profile", "userhome", "tmp"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let test = std::env::current_exe().unwrap();
    let args: Vec<&std::ffi::OsStr> = ["--ignored", "--exact", "testkit::conformance::fork_restart::isolated_fork_restart", "--nocapture"].map(std::ffi::OsStr::new).into();
    let folder = |f: &str| root.join(f).into_os_string();
    let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("HOME".into(), folder("userhome")),
        ("TMPDIR".into(), folder("tmp")),
        ("CLAUDE_CONFIG_DIR".into(), folder("profile")),
        (ROOT.into(), root.clone().into_os_string()),
    ];
    // A measured run measures the child too.
    env.extend(std::env::var_os("LLVM_PROFILE_FILE").map(|profile| ("LLVM_PROFILE_FILE".into(), profile)));
    let env: Vec<(&std::ffi::OsStr, Option<&std::ffi::OsStr>)> = env.iter().map(|(k, v)| (k.as_os_str(), Some(v.as_os_str()))).collect();
    let spec = SpawnSpec { args: &args, env: &env, env_clear: true, current_dir: Some(&root), stdout: Pipe::Inherit, stderr: Pipe::Inherit, ..SpawnSpec::default() };
    let child = Anchor::open(&test, None).unwrap().spawn(&spec).unwrap().stop_handle();
    let exit = tokio::time::timeout(Duration::from_secs(120), child.exited()).await.expect("the run finished in time");
    assert!(exit.success(), "the fork's restart failed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the child a_fork_never_sent_a_message_outlasts_a_restart_and_is_made_once_sent makes"]
async fn isolated_fork_restart() {
    let root = PathBuf::from(std::env::var_os(ROOT).expect("the run's folder"));
    let mut recording = Recording::read(&super::recorded(Harness::ClaudeCode, "fork"));
    recording.sessions.truncate(3);
    let sessions = |range: std::ops::Range<usize>| Recording { sessions: recording.sessions[range].to_vec(), files: Vec::new() };
    let (engine, native) = fork_refusals::engine(&root, Some(&sessions(0..2))).await;
    let native = native.unwrap();
    let project = engine.add_project(root.join("project")).await.unwrap();
    let mut events = engine.subscribe();
    let thread = drive::start(Harness::ClaudeCode, &engine, &project.id, message("STUB[one] First."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    drive::send(&engine, &thread, message("STUB[two] Second."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &thread).await, TurnState::Completed);
    let first = engine.read_thread(&thread).await.unwrap().turns[0].clone();
    let fork = engine.fork(&thread, &first.id).await.unwrap();
    engine.shutdown().await;
    assert_eq!(native.failure(), None, "nothing of the fork reached Claude Code");

    let index = routed(&root);
    let routes: serde_json::Value = serde_json::from_str(&index).unwrap();
    let route = routes["threads"].as_array().unwrap().iter().find(|r| r["native"] == native_id(&fork)).cloned().expect("the fork is routed");
    let point = route["fork"].as_object().expect("where it was forked");
    assert_eq!((point.len(), &point["from"]), (2, &serde_json::json!(thread.0)), "the thread forked and a message's id: {route}");
    for said in ["Second.", "Reply one.", "Reply two."] {
        assert!(!index.contains(said), "nothing said in the conversation is kept: {said}");
    }

    recording.restore(&places(&root), 1);
    let (engine, native) = fork_refusals::engine(&root, Some(&sessions(1..2))).await;
    let native = native.unwrap();
    let listed = engine.snapshot().threads.into_iter().find(|t| t.id == fork).expect("the fork is listed after a restart");
    assert_eq!(listed.forked_from.as_ref(), Some(&thread));
    let held = engine.read_thread(&fork).await.unwrap();
    let bodies = |turns: &[Turn]| turns.iter().map(|t| t.items.iter().map(|i| i.body.clone()).collect::<Vec<_>>()).collect::<Vec<_>>();
    assert_eq!(bodies(&held.turns), bodies(&[first]), "its source's conversation through the turn it was forked at, as Claude Code keeps it");
    let mut events = engine.subscribe();
    drive::send(&engine, &fork, message("STUB[forked] Go on from the first."), &settings(&engine)).await.unwrap();
    assert_eq!(ended(&mut events, &fork).await, TurnState::Completed);
    // As Claude Code makes the fork, before any shutdown, the index lets go of where it was forked.
    let made = routed(&root);
    let routes: serde_json::Value = serde_json::from_str(&made).unwrap();
    let route = routes["threads"].as_array().unwrap().iter().find(|r| r["native"] == native_id(&fork)).cloned().unwrap();
    assert_eq!(route.get("fork"), None, "Claude Code keeps the fork now");
    let forked = bodies(&engine.read_thread(&fork).await.unwrap().turns);
    engine.shutdown().await;
    assert_eq!(native.failure(), None, "Claude Code made the fork from its source at the message");
    native.finish();

    // An engine that stopped with no shutdown at all leaves the index as it was then: the fork opens as Claude Code keeps it.
    std::fs::write(root.join("state/routing.json"), made).unwrap();
    let (engine, native) = fork_refusals::engine(&root, Some(&sessions(2..3))).await;
    let native = native.unwrap();
    let again = engine.read_thread(&fork).await.unwrap();
    assert_eq!((again.turns.len(), bodies(&again.turns)), (2, forked), "both its turns, read again");
    engine.shutdown().await;
    assert_eq!(native.failure(), None, "Claude Code resumed the fork it keeps");
    native.finish();
}
