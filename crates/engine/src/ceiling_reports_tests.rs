//! A thread opened under its assigner's ceiling starts on what its own
//! supplier reports: a level above the ceiling, or none reported at all,
//! starts no turn and leaves no thread, while a level below the one asked is
//! taken. An assigner's ceiling follows what its supplier reports as it runs.

use std::time::Duration;

use serde_json::json;

use crate::api::*;
use crate::ceiling_tests::SENT;
use crate::ports::HarnessAdapter;
use crate::testkit::ceiling::*;
use crate::testkit::scripted_codex::{engine, listed};
use crate::testkit::transcript::{self, Entry};

use Access::*;

/// No turn started and no thread was told of.
fn untold(events: &mut tokio::sync::broadcast::Receiver<Numbered>, about: impl Fn(&ThreadId) -> bool) {
    for event in std::iter::from_fn(|| events.try_recv().ok()) {
        match &event.event {
            Event::Thread { thread } => assert!(!about(&thread.id), "{event:?}"),
            Event::ThreadRemoved { thread } | Event::TurnStarted { thread, .. } => assert!(!about(thread), "{event:?}"),
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_reporting_a_mode_above_the_ceiling_or_none_is_sent_no_message() {
    // It answers the mode asked for with a higher one.
    let natives = Natives::new();
    let mut events = natives.events.subscribe();
    let entries = set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), Some(("acceptEdits", "bypassPermissions")));
    let (opened, played) = natives.start(Harness::ClaudeCode, entries, SENT, selecting("permissionMode", "acceptEdits"), Some(Ask)).await;
    assert_eq!(opened, Err(EngineError::access_ceiling(Harness::ClaudeCode, Ask)));
    assert!(natives.closed(played).await.is_err_and(|e| e.contains("before sending user")), "no message reached Claude Code");
    assert!(natives.hub.store.native_ids(&natives.project.id).is_empty(), "no thread was made");
    untold(&mut events, |_| true);
    // Its `initialize` names no mode, and none is asked for under a read-only ceiling: its mode is not assumed.
    let natives = Natives::new();
    let mut events = natives.events.subscribe();
    let (opened, played) = natives.start(Harness::ClaudeCode, unnamed(None), SENT, selecting("model", "default"), Some(ReadOnly)).await;
    assert_eq!(opened, Err(EngineError::access_ceiling(Harness::ClaudeCode, ReadOnly)));
    assert!(natives.closed(played).await.is_err_and(|e| e.contains("before sending user")), "no message reached Claude Code");
    assert!(natives.hub.store.native_ids(&natives.project.id).is_empty(), "no thread was made");
    untold(&mut events, |_| true);
    // Nor under full access: no first turn runs on a mode Claude Code has not reported.
    let natives = Natives::new();
    let (opened, played) = natives.start(Harness::ClaudeCode, unnamed(None), SENT, selecting("permissionMode", "default"), Some(FullAccess)).await;
    assert_eq!(opened, Err(EngineError::access_ceiling(Harness::ClaudeCode, FullAccess)));
    assert!(natives.closed(played).await.is_err_and(|e| e.contains("before sending user")), "no message reached Claude Code");
    assert!(natives.hub.store.native_ids(&natives.project.id).is_empty(), "no thread was made");
}

/// Claude Code's recorded text turn, its `initialize` naming no mode, its
/// session set to `set` where one is given.
fn unnamed(set: Option<&str>) -> Vec<Entry> {
    let mut entries = set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), set.map(|mode| (mode, mode)));
    let initialized = entries.iter_mut().find_map(|e| match e {
        Entry::EmitInbound { frame, .. } => frame.pointer_mut("/response/response").filter(|r| r["current_permission_mode"].is_string()),
        _ => None,
    });
    initialized.expect("the recorded initialize").as_object_mut().unwrap().remove("current_permission_mode");
    entries
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_code_mode_its_initialize_does_not_name_is_known_once_reported() {
    // Set for the thread: the answer to `set_permission_mode` reports it.
    let natives = Natives::new();
    let (opened, played) = natives.turned(Harness::ClaudeCode, unnamed(Some("acceptEdits")), SENT, selecting("permissionMode", "acceptEdits"), Some(Ask)).await;
    let thread = opened.expect("started once Claude Code reports acceptEdits");
    assert_eq!(natives.adapter(Harness::ClaudeCode).access_ceiling(&thread), Some(Ask));
    natives.closed(played).await.expect("the recording replayed");
    // Not set: unknown until the turn's `system/init` reports it.
    let natives = Natives::new();
    let (opened, played) = natives.turned(Harness::ClaudeCode, unnamed(None), SENT, selecting("model", "default"), None).await;
    let thread = opened.expect("an unbounded thread opens");
    assert_eq!(natives.adapter(Harness::ClaudeCode).access_ceiling(&thread), Some(ReadOnly), "default, as its turn reported");
    natives.closed(played).await.expect("the recording replayed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_code_assigners_ceiling_is_the_mode_its_supplier_last_reported() {
    let natives = Natives::served();
    let mut events = natives.events.subscribe();
    let recorded = transcript::read_at(&fixture("conformance/recorded/claudeCode/approval.ndjson"));
    let mut entries = set_to(Harness::ClaudeCode, recorded, Some(("acceptEdits", "acceptEdits")));
    // Mid-turn, before it asks the person anything, Claude Code reports `plan`.
    let status = entries.iter_mut().find_map(|e| match e {
        Entry::EmitInbound { frame, .. } if frame["type"] == "system" && frame["subtype"] == "status" => Some(frame),
        _ => None,
    });
    status.expect("a recorded status")["permissionMode"] = json!("plan");
    let (opened, played) = natives.start(Harness::ClaudeCode, entries, "STUB[approve] Run the check.", selecting("permissionMode", "acceptEdits"), None).await;
    let thread = opened.expect("opened in acceptEdits");
    let asked = pending(&mut events).await;
    let adapter = natives.adapter(Harness::ClaudeCode);
    assert_eq!(adapter.access_ceiling(&thread), Some(ReadOnly), "plan, as reported mid-turn, not the acceptEdits it was opened at");
    adapter.answer(&asked.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    natives.closed(played).await.expect("the recording replayed");
    assert_eq!(adapter.access_ceiling(&thread), Some(Unknown), "not known once its session has gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_code_assigner_whose_supplier_has_ended_gives_an_unknown_ceiling() {
    let natives = Natives::new();
    // Claude Code reports acceptEdits, finishes the turn, then ends on its own.
    let mut entries = set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), Some(("acceptEdits", "acceptEdits")));
    entries.push(Entry::RuntimeExit);
    let (opened, played) = natives.turned(Harness::ClaudeCode, entries, SENT, selecting("permissionMode", "acceptEdits"), None).await;
    let thread = opened.expect("opened in acceptEdits");
    let adapter = natives.adapter(Harness::ClaudeCode);
    let ended = async {
        while adapter.access_ceiling(&thread) != Some(Unknown) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), ended).await.expect("unknown once Claude Code has ended");
    natives.closed(played).await.expect("the recording replayed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_takes_a_lower_reported_level_and_refuses_a_higher_one_without_a_word() {
    let (engine, mut wire, root) = engine("ceiling-reported").await;
    let project = root.join("project").canonicalize().unwrap();
    // Asked for a workspace, Codex reports read only: within, so the turn starts.
    let settings = TurnSettings { access: Ask, values: [("model".to_string(), "m".to_string())].into() };
    let lower = Reports { sandbox: codex_policy("readOnly", false), approval: "on-request" };
    let codex = codex_open(&engine, &mut wire, &project, "lower", settings, Ask, lower).await;
    assert_eq!(codex.opened, Ok(ThreadId("lower".into())));
    assert_eq!(codex.start["sandbox"], "workspace-write");
    assert_eq!(codex.unsubscribed, None);
    // Its first turn runs read only, as Codex started it, not at the workspace asked for.
    let turn = codex.turn.expect("a turn once Codex reports the level");
    assert_eq!((turn["sandboxPolicy"]["type"].as_str(), turn["approvalPolicy"].as_str()), (Some("readOnly"), Some("on-request")), "{turn}");
    // Above the ceiling, or granting what it asks of no one: refused, unsubscribed, never told of.
    let mut events = engine.subscribe();
    let above = [
        (ReadOnly, Reports { sandbox: codex_policy("workspaceWrite", false), approval: "on-request" }),
        (Ask, Reports { sandbox: codex_policy("workspaceWrite", true), approval: "on-request" }),
        (ReadOnly, Reports { sandbox: codex_policy("readOnly", false), approval: "never" }),
        (Ask, Reports { sandbox: codex_policy("workspaceWrite", false), approval: "never" }),
        (Ask, Reports { sandbox: codex_policy("dangerFullAccess", false), approval: "never" }),
    ];
    for (n, (ceiling, reports)) in above.into_iter().enumerate() {
        let child = format!("refused-{n}");
        let codex = codex_open(&engine, &mut wire, &project, &child, selecting("model", "m"), ceiling, reports).await;
        assert_eq!(codex.opened, Err(EngineError::access_ceiling(Harness::Codex, ceiling)), "{child}");
        assert_eq!((codex.turn, codex.unsubscribed), (None, Some(json!({ "threadId": child }))), "{child}");
        // Codex's own news of the thread is not taken in either.
        let mut thread = listed(&project);
        thread["id"] = json!(child);
        wire.send(json!({ "method": "thread/started", "params": { "thread": thread } }));
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    untold(&mut events, |id| id.0.starts_with("refused-"));
    assert!(engine.snapshot().threads.iter().all(|t| !t.id.0.starts_with("refused-")), "no refused thread is listed");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
