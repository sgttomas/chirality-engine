//! A thread started under its assigner's ceiling rises only through its
//! harness's own request: on each harness's recorded frames the request
//! reaches the person as the supplier sent it, nothing answers it meanwhile,
//! and the command runs, giving its recorded output, only once the person
//! grants it.

use std::time::Duration;

use serde_json::Value;
use tokio::sync::broadcast::Receiver;

use crate::api::*;
use crate::ports::HarnessAdapter;
use crate::testkit::ceiling::*;
use crate::testkit::scripted_codex::engine;
use crate::testkit::transcript::{self, Entry};

const ASKED: &str = "STUB[approve] Run the check.";
/// What the recorded command printed.
const RAN: &str = "conformance-ok";

/// Whether the recorded command's output is in `turns`.
fn ran(turns: &[Turn]) -> bool {
    outputs(turns).iter().any(|output| output.contains(RAN))
}

/// While the person has not answered: no command gave output or ended, no
/// tool gave a result, and the turn did not end.
async fn unanswered(events: &mut Receiver<Numbered>) {
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(event) = events.try_recv() {
        let ran = match &event.event {
            Event::Item { item, .. } => match &item.body {
                ItemBody::Command { output, exit_code, .. } => !output.is_empty() || exit_code.is_some(),
                ItemBody::ToolCall { result, .. } => result.is_some(),
                _ => false,
            },
            Event::ItemDelta { kind, .. } => *kind == TextKind::Command,
            Event::TurnEnded { .. } | Event::Resolved { .. } => true,
            _ => false,
        };
        assert!(!ran, "before the person answered: {event:?}");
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
    let natives = Natives::served();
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
    assert!(!ran(&natives.hub.history(&thread).await.unwrap().0), "the command has not run");
    natives.adapter(Harness::ClaudeCode).answer(&asked.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    assert!(ran(&natives.hub.history(&thread).await.unwrap().0), "the command ran once allowed");
    natives.closed(played).await.expect("the allow reached Claude Code with the input it sent, and the command ran after it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn antigravity_under_full_access_still_runs_a_command_only_once_the_person_allows_it() {
    let natives = Natives::served();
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
    assert!(!ran(&natives.hub.history(&thread).await.unwrap().0), "the command has not run");
    natives.adapter(Harness::Antigravity).answer(&asked.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    assert!(ran(&natives.hub.history(&thread).await.unwrap().0), "the command ran once allowed");
    natives.closed(played).await.expect("the choice reached Antigravity as offered, and the command ran after it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_under_a_read_only_ceiling_runs_a_command_only_once_the_person_accepts_it() {
    let (engine, mut wire, root) = engine("ceiling-request").await;
    let project = root.join("project").canonicalize().unwrap();
    let mut events = engine.subscribe();
    let reports = Reports { sandbox: codex_policy("readOnly", false), approval: "on-request" };
    let codex = codex_open(&engine, &mut wire, &project, "child", selecting("model", "m"), Access::ReadOnly, reports).await;
    let thread = codex.opened.expect("started read only");
    assert_eq!(codex.start["sandbox"], "read-only");
    // Codex's frames as recorded at its Tested Version, for this thread's turn.
    let here = |frame: &Value| -> Value {
        let text = frame.to_string().replace("00000000-0000-0000-0000-000000000002", &thread.0).replace("00000000-0000-0000-0000-000000000003", "child-turn");
        serde_json::from_str(&text.replace("<project>", &project.display().to_string())).unwrap()
    };
    let entries = transcript::read_at(&fixture("conformance/recorded/codex/approval.ndjson"));
    let at = entries.iter().position(|e| matches!(e, Entry::EmitInbound { frame, .. } if frame["method"] == "item/commandExecution/requestApproval")).unwrap();
    let (Entry::EmitInbound { frame: request, .. }, Entry::ExpectOutbound { frame: answer, .. }) = (&entries[at], &entries[at + 1]) else { panic!("the recorded request and its answer") };
    let request = here(request);
    wire.send(request.clone());
    let asked = pending(&mut events).await;
    let params = &request["params"];
    assert_eq!(asked.request, Request::Command { command: params["command"].as_str().unwrap().into(), cwd: project.clone(), reason: params["reason"].as_str().map(String::from) });
    unanswered(&mut events).await;
    assert!(tokio::time::timeout(Duration::from_millis(300), wire.from_engine.recv()).await.is_err(), "nothing answered Codex for the person");
    engine.harness_adapter(Harness::Codex).answer(&asked.id, Answer::Allow).await.unwrap();
    assert_eq!(&next(&mut wire).await, answer, "the person's accept, as Codex took it when recorded");
    // Then the command runs, as recorded, through the end of its turn.
    let after = entries[at + 2..].iter().map_while(|e| match e {
        Entry::EmitInbound { frame, .. } => Some(here(frame)),
        _ => None,
    });
    for frame in after {
        wire.send(frame);
    }
    let ran = async {
        let (mut output, mut ended) = (None, None);
        while ended.is_none() {
            match events.recv().await.unwrap().event {
                Event::Item { item: Item { body: ItemBody::Command { output: o, exit_code, .. }, .. }, .. } if !o.is_empty() => output = Some((o, exit_code)),
                Event::TurnEnded { thread: t, state, .. } if t == thread => ended = Some(state),
                _ => {}
            }
        }
        (output, ended)
    };
    let (output, ended) = tokio::time::timeout(Duration::from_secs(10), ran).await.expect("the turn ended");
    assert_eq!((output, ended), (Some((RAN.to_string(), Some(0))), Some(TurnState::Completed)), "the command ran once accepted");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
