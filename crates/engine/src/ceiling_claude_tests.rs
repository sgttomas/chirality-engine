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
            reply(&mut cli, "initialize", json!({"models":[{"value":"default","displayName":"Default"}],"current_permission_mode":"default"})).await;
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
