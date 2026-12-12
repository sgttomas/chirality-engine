//! Claude Code's full access is a person's selection confirmed by the
//! supplier, and a grant to assign only for the command and lease that agree.

use serde_json::{Value, json};

use crate::api::*;
use crate::ceiling_tests::{SENT, message};
use crate::ports::HarnessAdapter;
use crate::testkit::ceiling::*;
use crate::testkit::frames::{StandIn, stand_in};
use crate::testkit::transcript::Entry;
use Harness::{Antigravity, ClaudeCode};

const MODE: &str = "permissionMode";
const FULL: &str = "bypassPermissions";

#[tokio::test]
async fn a_refused_missing_unknown_or_lower_confirmation_starts_no_turn() {
    for report in [None, Some(json!({})), Some(json!({"mode":"other"})), Some(json!({"mode":"acceptEdits"}))] {
        let natives = Natives::new();
        let mut entries = set_to(ClaudeCode, text_turn(ClaudeCode), Some((FULL, FULL)));
        for entry in &mut entries {
            if let Entry::EmitInbound { frame, .. } = entry
                && frame["response"]["response"]["mode"] == FULL
            {
                if let Some(report) = &report {
                    frame["response"]["response"] = report.clone();
                } else {
                    frame["response"]["subtype"] = json!("error");
                    frame["response"]["error"] = json!("Mode unavailable");
                }
            }
        }
        let (opened, played) = natives.start(ClaudeCode, entries, SENT, selecting(MODE, FULL), None).await;
        assert!(matches!(opened, Err(EngineError::Invalid { .. })), "{report:?}: {opened:?}");
        assert!(natives.closed(played).await.is_err_and(|e| e.contains("before sending user")));
        assert!(natives.hub.store.native_ids(&natives.project.id).is_empty());
    }
}

#[tokio::test]
async fn an_assignment_cannot_select_full_access_even_under_a_full_ceiling() {
    let natives = Natives::new();
    let mut settings = selecting(MODE, FULL);
    settings.access = Access::FullAccess;
    let entries = set_to(ClaudeCode, text_turn(ClaudeCode), Some(("acceptEdits", "acceptEdits")));
    let (opened, played) = natives.turned(ClaudeCode, entries, SENT, settings, Some(Access::FullAccess)).await;
    assert_eq!(natives.adapter(ClaudeCode).access_ceiling(&opened.unwrap()), Some(Access::Ask));
    natives.closed(played).await.unwrap();
}

async fn reply(cli: &mut StandIn, subtype: &str, response: Value) {
    let request = cli.next().await.unwrap();
    assert_eq!(request["request"]["subtype"], subtype);
    cli.say(&json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":response}}));
}

/// A live lease, after the mode control and before the turn's own init.
async fn selected(natives: &Natives) -> (StandIn, ToolCall, Value) {
    let (frames, mut cli) = stand_in();
    natives.given.frames.lock().unwrap().push_back(frames);
    let mut events = natives.events.subscribe();
    let adapter = natives.adapter(ClaudeCode);
    let project = natives.project.id.clone();
    let opening = tokio::spawn(async move { adapter.open(&project, message(SENT), selecting(MODE, FULL)).await });
    let recorded = crate::testkit::transcript::read_at(&fixture("conformance/pairs/refused-claudeCode-antigravity.ndjson"));
    for entry in recorded {
        if let Entry::EmitInbound { frame, .. } = entry {
            let response = frame["response"]["response"].clone();
            if response["mcp_servers_applied"] == true {
                reply(&mut cli, "initialize", response).await;
            } else if response["mcpServers"].is_array() {
                reply(&mut cli, "mcp_status", response).await;
                break;
            }
        }
    }
    reply(&mut cli, "set_permission_mode", json!({"mode":FULL})).await;
    let user = cli.next().await.unwrap();
    assert_eq!(user["type"], "user");
    let thread = opening.await.unwrap().unwrap();
    let turn = loop {
        if let Event::TurnStarted { turn, .. } = events.recv().await.unwrap().event {
            break turn;
        }
    };
    let call = ToolCall { thread, turn, project: natives.project.id.clone(), item: ItemId("one".into()), namespace: Some("chirality".into()), tool: "assign".into(), arguments: "{}".into() };
    cli.say(&json!({"type":"command_lifecycle","state":"started","session_id":user["session_id"],"command_uuid":user["uuid"]}));
    (cli, call, user)
}

fn init(user: &Value, mode: &str) -> Value {
    json!({"type":"system","subtype":"init","session_id":user["session_id"],"permissionMode":mode})
}

#[tokio::test]
async fn only_the_running_command_can_assign_and_a_lower_report_during_open_withholds_the_brief() {
    let natives = Natives::served();
    let (cli, call, user) = selected(&natives).await;
    let lead = natives.adapter(ClaudeCode);
    let refused = Err(EngineError::access_ceiling(Antigravity, Access::Unknown));
    assert_eq!(lead.assignment_ceiling(&call).check(Antigravity), refused, "no init");
    cli.say(&init(&user, FULL));
    cli.taken().await;
    let grant = lead.assignment_ceiling(&call);
    assert_eq!(grant.level, Access::FullAccess);
    assert_eq!(grant.check(Antigravity), Ok(()));
    for foreign in [ToolCall { turn: TurnId("other".into()), ..call.clone() }, ToolCall { project: ProjectId("other".into()), ..call.clone() }] {
        assert_eq!(lead.assignment_ceiling(&foreign).check(Antigravity), refused);
    }
    let (frames, mut worker) = stand_in();
    natives.given.frames.lock().unwrap().push_back(frames);
    let target = natives.adapter(Antigravity);
    let project = natives.project.id.clone();
    let opening = tokio::spawn(async move { target.open_assigned(&project, message("brief"), selecting("mode", "default"), grant).await });
    let initialize = worker.next().await.unwrap();
    worker.say(&json!({"jsonrpc":"2.0","id":initialize["id"],"result":{"protocolVersion":1}}));
    let new = worker.next().await.unwrap();
    assert_eq!(new["method"], "session/new");
    cli.say(&json!({"type":"system","subtype":"status","session_id":user["session_id"],"permissionMode":"plan"}));
    cli.taken().await;
    assert_eq!(lead.access_ceiling(&call.thread), Some(Access::ReadOnly));
    let response = json!({"jsonrpc":"2.0","id":new["id"],"result":session_new(&text_turn(Antigravity))});
    worker.say(&response);
    discover(&new, &response).await;
    assert_eq!(opening.await.unwrap(), Err(EngineError::access_ceiling(Antigravity, Access::Unknown)));
    assert!(worker.next().await.is_none(), "no prompt reached Antigravity");
    assert_eq!(natives.hub.store.native_ids(&natives.project.id), [call.thread]);
    natives.hub.close(None).await;
}

#[tokio::test]
async fn no_grant_survives_completion_fork_saved_settings_or_a_report() {
    let natives = Natives::served();
    let (mut cli, call, user) = selected(&natives).await;
    let lead = natives.adapter(ClaudeCode);
    let mut events = natives.events.subscribe();
    cli.say(&init(&user, FULL));
    cli.say(&json!({"type":"assistant","uuid":"reply","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}));
    cli.taken().await;
    let grant = lead.assignment_ceiling(&call);
    assert_eq!(grant.check(Antigravity), Ok(()));
    cli.say(&json!({"type":"result","subtype":"success","is_error":false}));
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    assert_eq!(grant.check(Antigravity), Err(EngineError::access_ceiling(Antigravity, Access::Unknown)));
    let saved = |id| natives.hub.store.native_summary(id).unwrap().settings.unwrap();
    assert_eq!(saved(&call.thread).value(MODE), None);
    natives.hub.store.change_native(&call.thread, |t| t.settings = Some(selecting(MODE, FULL)));
    let fork = lead.fork(&call.thread, &call.turn).await.unwrap();
    assert_eq!(saved(&fork).value(MODE), None);
    let delivery = lead.delivery_settings(saved(&call.thread));
    assert_eq!(delivery.value(MODE), None);
    let sending = tokio::spawn(async move { lead.prompt(&call.thread, message("report"), delivery).await });
    let request = cli.next().await.unwrap();
    assert_eq!(request["request"], json!({"subtype":"set_permission_mode","mode":"default"}));
    cli.say(&json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":{"mode":"default"}}}));
    assert_eq!(cli.next().await.unwrap()["type"], "user");
    sending.await.unwrap().unwrap();
    natives.hub.close(None).await;
}

#[tokio::test]
async fn a_person_can_select_full_access_after_listing_options_but_an_assignment_cannot_take_that_draft() {
    let natives = Natives::new();
    let project = &natives.project.id;
    let select = async |settings: Option<TurnSettings>| {
        let (frames, mut cli) = stand_in();
        natives.given.frames.lock().unwrap().push_back(frames);
        let person = natives.adapter(ClaudeCode);
        let listing = person.options(project, None, settings.clone());
        let supplying = async {
            reply(&mut cli, "initialize", initialized()).await;
            if settings.is_some() {
                reply(&mut cli, "set_permission_mode", json!({"mode":FULL})).await;
            }
        };
        let (menu, _) = tokio::join!(listing, supplying);
        let option = menu.unwrap().into_iter().find(|o| o.id == MODE).unwrap();
        assert!(option.choices.iter().any(|c| c.id == FULL));
        assert_eq!(option.current, if settings.is_some() { FULL } else { "default" });
        cli
    };
    let mut manual = select(None).await;
    let mut chosen = select(Some(selecting(MODE, FULL))).await;
    assert!(manual.next().await.is_none(), "the manual draft closed");
    let (opened, played) = natives.turned(ClaudeCode, text_turn(ClaudeCode), SENT, selecting(MODE, FULL), Some(Access::ReadOnly)).await;
    assert!(chosen.next().await.is_none(), "the opted-in draft closed");
    assert_eq!(natives.adapter(ClaudeCode).access_ceiling(&opened.unwrap()), Some(Access::ReadOnly));
    natives.closed(played).await.unwrap();
}

#[tokio::test]
async fn unsolicited_full_access_at_initialize_or_mode_change_closes_before_the_prompt() {
    for at_start in [true, false] {
        let natives = Natives::new();
        let mut entries = set_to(ClaudeCode, text_turn(ClaudeCode), (!at_start).then_some(("acceptEdits", FULL)));
        if at_start {
            let mode = entries.iter_mut().find_map(|e| match e {
                Entry::EmitInbound { frame, .. } => frame.pointer_mut("/response/response/current_permission_mode"),
                _ => None,
            }).unwrap();
            *mode = json!(FULL);
        }
        let (opened, played) = natives.run(ClaudeCode, entries, SENT, selecting(MODE, "acceptEdits"), None).await;
        let reason = if at_start { "Claude Code started in full access without a selection." } else { "Claude Code reported full access without a confirmed selection." };
        assert_eq!(opened, Err(crate::harness::invalid(reason)));
        assert!(played.is_err_and(|e| e.contains("before sending user")));
        assert!(natives.hub.store.native_ids(&natives.project.id).is_empty());
    }
}

#[tokio::test]
async fn an_antigravity_session_cannot_confirm_full_access() {
    let natives = Natives::new();
    let (opened, played) = natives.turned(Antigravity, text_turn(Antigravity), SENT, selecting("model", "gemini-3.1-pro"), Some(Access::FullAccess)).await;
    let thread = opened.unwrap();
    let turn = natives.hub.history(&thread).await.unwrap().0.pop().unwrap().id;
    let project = &natives.project.id;
    let slot = natives.hub.session_slot(&natives.hub.session_key(project, Antigravity, Some(&thread)).unwrap()).unwrap();
    let session = slot.open().lock().await.as_ref().unwrap().session.clone();
    assert!(session.alive() && session.can_reopen());
    assert!(!session.allows_full_access());
    assert!(!session.full_access(&thread, &turn, project));
    natives.closed(played).await.unwrap();
}

fn initialized() -> Value {
    json!({"models":[{"value":"default","displayName":"Default"}],"current_permission_mode":"default"})
}

#[tokio::test]
async fn switching_to_full_access_leaves_a_subagents_unanswered_request_in_place() {
    let natives = Natives::new();
    let (frames, mut cli) = stand_in();
    natives.given.frames.lock().unwrap().push_back(frames);
    let mut events = natives.events.subscribe();
    let lead = natives.adapter(ClaudeCode);
    let project = &natives.project.id;
    let start = lead.open(project, message(SENT), selecting(MODE, "default"));
    let (opened, ()) = tokio::join!(start, reply(&mut cli, "initialize", initialized()));
    let thread = opened.unwrap();
    let user = cli.next().await.unwrap();
    assert_eq!(user["type"], "user");
    cli.say(&user);
    cli.say(&json!({"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"Bash","agent_id":"a1","input":{"command":"echo test"}}}));
    let asked = pending(&mut events).await;
    cli.say(&json!({"type":"result","subtype":"success","is_error":false}));
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    let change = lead.options(project, Some(&thread), Some(selecting(MODE, FULL))).await;
    assert_eq!(change, Err(crate::harness::invalid("Wait for Claude Code's work to end before changing access.")));
    lead.answer(&asked.id, Answer::Choice { id: "allow".into() }).await.unwrap();
    let answer = cli.next().await.unwrap();
    assert_eq!(answer["response"]["request_id"], "r");
    assert_eq!(answer["response"]["response"]["behavior"], "allow");
    natives.hub.close(None).await;
}

#[tokio::test]
async fn a_fork_without_saved_settings_reopens_only_under_its_own_session_id() {
    let natives = Natives::new();
    let lead = natives.adapter(ClaudeCode);
    let project = &natives.project.id;
    let (source, played) = natives.turned(ClaudeCode, text_turn(ClaudeCode), SENT, selecting(MODE, "default"), None).await;
    let source = source.unwrap();
    let turn = natives.hub.history(&source).await.unwrap().0.pop().unwrap().id;
    natives.hub.store.change_native(&source, |t| t.settings = None);
    let listing = async |id: &ThreadId, full: bool| {
        let (frames, mut cli) = stand_in();
        natives.given.frames.lock().unwrap().push_back(frames);
        let open = lead.options(project, Some(id), full.then(|| selecting(MODE, FULL)));
        let supply = async {
            reply(&mut cli, "initialize", initialized()).await;
            if full {
                reply(&mut cli, "set_permission_mode", json!({"mode":FULL})).await;
            }
        };
        let (options, ()) = tokio::join!(open, supply);
        (options, cli)
    };
    // Claude Code normalizes the UUID on resume. A different routing key must not take that session.
    *natives.given.session.lock().unwrap() = Some("00000000-0000-0000-0000-00000000AAAA".into());
    let mismatched = lead.fork(&source, &turn).await.unwrap();
    assert!(natives.hub.store.native_summary(&mismatched).unwrap().settings.is_none());
    let (opened, mut wrong) = listing(&mismatched, false).await;
    assert_eq!(opened, Err(crate::harness::invalid("The requested session could not be opened.")));
    assert!(wrong.next().await.is_none());
    *natives.given.session.lock().unwrap() = None;
    let fork = lead.fork(&source, &turn).await.unwrap();
    let (manual, mut first) = listing(&fork, false).await;
    assert!(manual.unwrap().iter().any(|o| o.id == MODE && o.current == "default"));
    let (selected, _second) = listing(&fork, true).await;
    assert!(first.next().await.is_none());
    assert!(selected.unwrap().iter().any(|o| o.id == MODE && o.current == FULL));
    assert_eq!(natives.hub.store.native_summary(&fork).unwrap().settings.unwrap().value(MODE), None);
    natives.closed(played).await.unwrap();
}

#[tokio::test]
async fn a_follow_up_keeps_a_confirmed_mode_below_full_access() {
    let natives = Natives::new();
    let lead = natives.adapter(ClaudeCode);
    let (frames, mut cli) = stand_in();
    natives.given.frames.lock().unwrap().push_back(frames);
    let mut events = natives.events.subscribe();
    let first = lead.open(&natives.project.id, message(SENT), selecting(MODE, "acceptEdits"));
    let supply = async {
        reply(&mut cli, "initialize", initialized()).await;
        reply(&mut cli, "set_permission_mode", json!({"mode":"acceptEdits"})).await;
    };
    let (thread, ()) = tokio::join!(first, supply);
    let thread = thread.unwrap();
    let user = cli.next().await.unwrap();
    assert_eq!(user["type"], "user");
    cli.say(&user);
    cli.say(&init(&user, "acceptEdits"));
    cli.say(&json!({"type":"result","subtype":"success","is_error":false}));
    assert_eq!(turn_ended(&mut events).await, TurnState::Completed);
    let follow = lead.prompt(&thread, message("again"), TurnSettings { access: Access::Unknown, values: Default::default() });
    let next = async {
        let sent = cli.next().await.unwrap();
        assert_eq!(sent["type"], "user", "no permission mode change before the next prompt");
        assert_eq!(sent["message"]["content"], "again");
    };
    let (sent, ()) = tokio::join!(follow, next);
    sent.unwrap();
    assert_eq!(lead.access_ceiling(&thread), Some(Access::Ask));
    natives.hub.close(None).await;
}

#[tokio::test]
async fn a_claude_grant_withdrawn_during_codex_start_leaves_no_worker_or_brief() {
    use crate::testkit::scripted_codex::{engine, listed};
    let natives = Natives::served();
    let (cli, call, user) = selected(&natives).await;
    cli.say(&init(&user, FULL));
    cli.taken().await;
    let lead = natives.adapter(ClaudeCode);
    let grant = lead.assignment_ceiling(&call);
    assert_eq!(grant.level, Access::FullAccess);
    let (engine, mut wire, root) = engine("withdrawn-during-start").await;
    let mut events = engine.subscribe();
    let target = engine.harness_adapter(Harness::Codex).clone();
    let project = engine.snapshot().projects[0].id.clone();
    let opening = tokio::spawn(async move { target.open_assigned(&project, message("brief"), selecting("model", "m"), grant).await });
    let request = next(&mut wire).await;
    assert_eq!(request["method"], "thread/start");
    cli.say(&json!({"type":"system","subtype":"status","session_id":user["session_id"],"permissionMode":"plan"}));
    cli.taken().await;
    assert_eq!(lead.access_ceiling(&call.thread), Some(Access::ReadOnly));
    let mut thread = listed(&root.join("project").canonicalize().unwrap());
    thread["id"] = json!("withdrawn");
    wire.send(json!({"id":request["id"], "result":{
        "thread":thread, "sandbox":codex_policy("dangerFullAccess", false), "approvalPolicy":"never",
        "approvalsReviewer":"user", "activePermissionProfile":null
    }}));
    let released = next(&mut wire).await;
    assert_eq!(released["method"], "thread/unsubscribe", "a revoked assignment must not start its turn");
    assert_eq!(released["params"]["threadId"], "withdrawn");
    wire.send(json!({"id":released["id"],"result":{"status":"unsubscribed"}}));
    assert_eq!(opening.await.unwrap(), Err(EngineError::access_ceiling(Harness::Codex, Access::Unknown)));
    engine.gate().flush().await;
    assert!(!engine.snapshot().threads.iter().any(|t| t.id.0 == "withdrawn"));
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event.event, Event::Thread { thread } if thread.id.0 == "withdrawn"));
    }
    assert!(wire.from_engine.try_recv().is_err());
    natives.hub.close(None).await;
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn codex_rechecks_the_assignment_after_admission_before_the_brief() {
    use crate::Reach;
    use crate::ports::AssignmentCeiling;
    use crate::testkit::scripted_codex::{engine, listed};
    let (engine, mut wire, root) = engine("withdrawn-before-brief").await;
    let target = engine.harness_adapter(Harness::Codex).clone();
    let project = engine.snapshot().projects[0].id.clone();
    let refused = Err(EngineError::access_ceiling(Harness::Codex, Access::Unknown));
    let expired = AssignmentCeiling { level: Access::FullAccess, active: Some(Box::new(|| false)) };
    assert_eq!(target.open_assigned(&project, message("brief"), selecting("model", "m"), expired).await, refused);
    assert!(wire.from_engine.try_recv().is_err());

    let store = engine.inner().store.clone();
    let child = ThreadId("before-brief".into());
    let until_adoption = AssignmentCeiling {
        level: Access::FullAccess,
        active: Some(Box::new(move || store.thread(&child).is_none())),
    };
    let opening = tokio::spawn(async move { target.open_assigned(&project, message("brief"), selecting("model", "m"), until_adoption).await });
    let mut thread = listed(&root.join("project").canonicalize().unwrap());
    thread["id"] = json!("before-brief");
    wire.answer("thread/start", json!({
        "thread":thread, "sandbox":codex_policy("readOnly", false), "approvalPolicy":"on-request",
        "approvalsReviewer":"user", "activePermissionProfile":null
    })).await;
    wire.answer("thread/unsubscribe", json!({"status":"unsubscribed"})).await;
    assert_eq!(opening.await.unwrap(), refused);
    engine.gate().flush().await;
    assert!(!engine.snapshot().threads.iter().any(|t| t.id.0 == "before-brief"));
    assert!(wire.from_engine.try_recv().is_err());
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn an_expired_assignment_does_not_open_a_native_session() {
    for target in [ClaudeCode, Antigravity] {
        let natives = Natives::new();
        let expired = crate::ports::AssignmentCeiling { level: Access::FullAccess, active: Some(Box::new(|| false)) };
        let result = natives.adapter(target).open_assigned(&natives.project.id, message("brief"), selecting("model", "default"), expired).await;
        crate::ceiling_tests::refused(&natives, target, result, Access::Unknown);
    }
}
