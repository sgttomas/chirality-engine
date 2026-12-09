//! A thread started under its assigner's ceiling rises only through its
//! harness's own request (DEL-04-04 AC-004): on each harness's recorded
//! frames the request reaches the person as the supplier sent it, nothing
//! answers it meanwhile, and the action runs only once the person grants it.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;

use crate::api::*;
use crate::ports::HarnessAdapter;
use crate::testkit::ceiling::*;
use crate::testkit::scripted_codex::engine;
use crate::testkit::transcript::{self, Entry};

const ASKED: &str = "STUB[approve] Run the check.";

/// The next request put to the person.
async fn pending(events: &mut Receiver<Numbered>) -> PendingRequest {
    let asked = async {
        loop {
            if let Event::Pending { request } = events.recv().await.unwrap().event {
                return request;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), asked).await.expect("a request reached the person")
}

/// Nothing ended the turn while the person had not answered.
async fn unanswered(events: &mut Receiver<Numbered>) {
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event.event, Event::TurnEnded { .. } | Event::Resolved { .. }), "{event:?}");
    }
}

fn recording(path: &str) -> (Vec<Entry>, Value) {
    let entries = transcript::read_at(&fixture(path));
    let request = entries.iter().find_map(|e| match e {
        Entry::EmitInbound { frame, .. } if frame["request"]["subtype"] == "can_use_tool" => Some(frame["request"].clone()),
        Entry::EmitInbound { frame, .. } if frame["method"] == "session/request_permission" => Some(frame["params"].clone()),
        _ => None,
    });
    (entries, request.expect("the recorded request"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_code_under_a_read_only_ceiling_runs_a_command_only_once_the_person_allows_it() {
    let natives = Natives::new();
    let mut events = natives.events.subscribe();
    let (entries, recorded) = recording("conformance/recorded/claudeCode/approval.ndjson");
    let settings = TurnSettings { access: Access::Unknown, values: Default::default() };
    let (opened, played) = natives.start(Harness::ClaudeCode, entries, ASKED, settings, Some(Access::ReadOnly)).await;
    let thread = opened.expect("started in its read-only mode");
    let asked = pending(&mut events).await;
    assert_eq!(asked.thread, thread);
    let Request::Choice { detail: Some(detail), options, .. } = &asked.request else { panic!("{asked:?}") };
    assert!(detail.contains(&serde_json::to_string_pretty(&recorded["input"]).unwrap()), "the command as Claude Code asked: {detail}");
    assert_eq!(options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["allow", "deny"]);
    unanswered(&mut events).await;
    assert!(!played.is_finished(), "Claude Code is still waiting for the person");
    natives.adapter(Harness::ClaudeCode).answer(&asked.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    natives.closed(played).await.expect("the allow reached Claude Code with the input it sent, and the command ran after it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn antigravity_under_full_access_still_runs_a_command_only_once_the_person_allows_it() {
    let natives = Natives::new();
    let mut events = natives.events.subscribe();
    let (entries, recorded) = recording("conformance/recorded/antigravity/approval.ndjson");
    let settings = TurnSettings { access: Access::Unknown, values: Default::default() };
    let (opened, played) = natives.start(Harness::Antigravity, entries, ASKED, settings, Some(Access::FullAccess)).await;
    let thread = opened.expect("started in its default mode");
    let asked = pending(&mut events).await;
    assert_eq!(asked.thread, thread);
    let Request::Choice { detail, options, .. } = &asked.request else { panic!("{asked:?}") };
    assert_eq!(detail.as_deref(), Some(recorded["toolCall"]["rawInput"].to_string().as_str()), "the command as Antigravity asked");
    let offered: Vec<&str> = recorded["options"].as_array().unwrap().iter().map(|o| o["optionId"].as_str().unwrap()).collect();
    assert_eq!(options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), offered, "the choices Antigravity offered");
    unanswered(&mut events).await;
    assert!(!played.is_finished(), "Antigravity is still waiting for the person");
    natives.adapter(Harness::Antigravity).answer(&asked.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    natives.closed(played).await.expect("the choice reached Antigravity as offered, and the command ran after it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_under_a_read_only_ceiling_runs_a_command_only_once_the_person_accepts_it() {
    let (engine, mut wire, root) = engine("ceiling-request").await;
    let project = root.join("project").canonicalize().unwrap();
    let mut events = engine.subscribe();
    let codex = codex_open(&engine, &mut wire, &project, "child", selecting("model", "m"), Access::ReadOnly, false).await;
    let thread = codex.opened.expect("started read only");
    assert_eq!(codex.start["sandbox"], "read-only");
    // Codex's request as recorded at its Tested Version, for this thread's turn.
    let entries = transcript::read_at(&fixture("conformance/recorded/codex/approval.ndjson"));
    let at = entries.iter().position(|e| matches!(e, Entry::EmitInbound { frame, .. } if frame["method"] == "item/commandExecution/requestApproval")).unwrap();
    let (Entry::EmitInbound { frame: request, .. }, Entry::ExpectOutbound { frame: answer, .. }) = (&entries[at], &entries[at + 1]) else { panic!("the recorded request and its answer") };
    let mut request = request.clone();
    request["params"]["threadId"] = json!(thread.0);
    request["params"]["turnId"] = json!("child-turn");
    request["params"]["cwd"] = json!(project.display().to_string());
    wire.send(request.clone());
    let asked = pending(&mut events).await;
    let params = &request["params"];
    assert_eq!(asked.request, Request::Command { command: params["command"].as_str().unwrap().into(), cwd: project.clone(), reason: params["reason"].as_str().map(String::from) });
    unanswered(&mut events).await;
    assert!(tokio::time::timeout(Duration::from_millis(300), wire.from_engine.recv()).await.is_err(), "nothing answered Codex for the person");
    engine.harness_adapter(Harness::Codex).answer(&asked.id, Answer::Allow).await.unwrap();
    assert_eq!(&next(&mut wire).await, answer, "the person's accept, as Codex took it when recorded");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
