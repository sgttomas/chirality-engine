use super::*;
use crate::NativeSubagentStatus;

fn none() -> Kept<'static> {
    Kept { agent_of: &|_| None, read: &|_, _| None }
}
use serde_json::json;

fn msg(id: &str, parent: Option<&str>, kind: &str, content: Value) -> Value {
    json!({"uuid":id,"parentUuid":parent,"sessionId":"native","cwd":"/p","type":kind,"message":{"content":content}})
}

fn project(rows: &[Value]) -> Result<Vec<Turn>> {
    let text = rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
    project_rows(text.as_bytes(), "/p", "native", &none()).map(|(turns, _)| turns)
}

#[test]
fn reads_the_current_branch_and_parallel_blocks_across_a_directory_change() {
    let user = msg("start", None, "user", json!("Hello"));
    let removed = msg(
        "abandoned",
        Some("start"),
        "assistant",
        json!([{"type":"text","text":"old answer"}]),
    );
    let mut tool = msg(
        "call",
        Some("start"),
        "assistant",
        json!([{"type":"tool_use","name":"Bash","id":"tool-1","input":{"command":"cd sub && pwd"}}]),
    );
    tool["message"]["id"] = json!("response");
    let mut sibling = msg("parallel", Some("start"), "assistant", json!([{"type":"text","text":"Processing"}]));
    sibling["message"]["id"] = json!("response");
    let mut result = msg(
        "output",
        Some("call"),
        "user",
        json!([{"type":"tool_result","tool_use_id":"tool-1","content":"/p/sub"}]),
    );
    result["cwd"] = json!("/p/sub");
    let mut answer = msg("answer", Some("parallel"), "assistant", json!([{"type":"text","text":"Done"}]));
    answer["cwd"] = json!("/p/sub");
    let mut side = msg("helper", Some("answer"), "user", json!("private subagent work"));
    side["isSidechain"] = json!(true);
    let turns = project(&[user, removed, tool, sibling, result, answer, side]).unwrap();
    assert_eq!(turns.len(), 1);
    assert!(
        turns[0]
            .items
            .iter()
            .any(|i| matches!(&i.body, ItemBody::ToolCall{status:ToolCallStatus::Completed,result:Some(s),..} if s=="/p/sub"))
    );
    assert!(
        turns[0]
            .items
            .iter()
            .any(|i| matches!(&i.body, ItemBody::AgentMessage { text, .. } if text=="Done"))
    );
    assert!(
        !turns[0]
            .items
            .iter()
            .any(|i| matches!(&i.body,ItemBody::AgentMessage { text, .. } if text=="old answer"))
    );
}

#[test]
fn refuses_a_different_project_or_native_session_in_the_known_file() {
    let mut root = msg("start", None, "user", json!("Hello"));
    root["cwd"] = json!("/elsewhere");
    assert!(project(&[root.clone()]).is_err());
    root["cwd"] = json!("/p");
    let mut next = msg("next", Some("start"), "assistant", json!([]));
    next["sessionId"] = json!("another");
    assert!(project(&[root, next]).is_err());
}

#[cfg(unix)]
#[test]
fn symlinked_transcripts_and_directories_are_never_followed() {
    use std::fs;
    use std::os::unix::fs::symlink;
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(base.join("profile/projects/key")).unwrap();
    fs::write(base.join("outside"), "unrelated data").unwrap();
    symlink(base.join("outside"), base.join("profile/projects/key/session.jsonl")).unwrap();
    assert!(open_in(&base.join("profile"), &["projects", "key", "session.jsonl"]).is_err());
    symlink(base.join("profile/projects/key"), base.join("profile/projects/link")).unwrap();
    assert!(open_in(&base.join("profile"), &["projects", "link", "session.jsonl"]).is_err());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn project_keys_match_the_native_utf16_truncation_and_hash() {
    assert_eq!(project_key("/scratch/🦦 plan"), "-scratch----plan");
    let long = format!("/{}", "a".repeat(200));
    assert_eq!(project_key(&long), format!("-{}-b6ymvl", "a".repeat(199)));
}

#[test]
fn a_fork_through_a_turn_is_cut_at_the_last_message_of_its_reply_on_the_resumed_branch() {
    let first = msg("first", None, "user", json!("One"));
    let mut call = msg("call", Some("first"), "assistant", json!([{"type":"tool_use","name":"Bash","id":"tool-1","input":{}}]));
    call["message"]["id"] = json!("response");
    let mut sibling = msg("side", Some("first"), "assistant", json!([{"type":"text","text":"Beside"}]));
    sibling["message"]["id"] = json!("response");
    let result = msg("result", Some("call"), "user", json!([{"type":"tool_result","tool_use_id":"tool-1","content":"ok"}]));
    let mut reply = msg("reply", Some("result"), "assistant", json!([{"type":"text","text":"Done"}]));
    reply["message"]["id"] = json!("final");
    let mut beside = msg("beside", Some("result"), "assistant", json!([{"type":"text","text":"And more"}]));
    beside["message"]["id"] = json!("final");
    let mut synthetic = msg("synthetic", Some("reply"), "assistant", json!([{"type":"text","text":"No response requested."}]));
    synthetic["message"]["model"] = json!("<synthetic>");
    let second = msg("second", Some("synthetic"), "user", json!("Two"));
    let rows = [first, call, sibling, result, reply, beside, synthetic, second];
    let text = rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
    let (turns, cuts) = project_rows(text.as_bytes(), "/p", "native", &none()).unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(cuts.get(&TurnId("first".into())).map(String::as_str), Some("reply"), "the reply's last message, not a sibling block or a synthetic one");
    assert_eq!(cuts.get(&TurnId("second".into())), None, "a turn with no reply has nowhere to cut");
}

/// A background subagent's call, its launch, and its parent's reply ending the first turn.
fn launched() -> Vec<Value> {
    let first = msg("u1", None, "user", json!("Start it."));
    let call = msg("call", Some("u1"), "assistant", json!([{"type":"tool_use","name":"Agent","id":"toolu_bg","input":{"prompt":"Work."}}]));
    let mut result = msg("launch", Some("call"), "user", json!([{"type":"tool_result","tool_use_id":"toolu_bg","content":"Launched."}]));
    result["toolUseResult"] = json!({"agentId":"abc","status":"async_launched"});
    let mut waiting = msg("waiting", Some("launch"), "assistant", json!([{"type":"text","text":"Waiting."}]));
    waiting["message"]["stop_reason"] = json!("end_turn");
    vec![first, call, result, waiting]
}

fn told(ended: &str) -> String {
    format!("<task-notification>\n<tool-use-id>toolu_bg</tool-use-id>\n<status>{ended}</status>\n<result>It is done.</result>\n</task-notification>")
}

fn subagent(turns: &[Turn]) -> (NativeSubagentStatus, Option<String>, usize) {
    let found = turns.iter().flat_map(|t| &t.items).find_map(|i| match &i.body {
        ItemBody::NativeSubagent { status, result, items, .. } => Some((*status, result.clone(), items.len())),
        _ => None,
    });
    found.expect("its subagent's item")
}

/// A notification that comes as the person's next message begins its turn is
/// told in that turn, which a fork through it is cut at, and makes no turn of its own.
#[test]
fn a_notification_before_a_turns_reply_is_told_in_that_turn() {
    let mut rows = launched();
    rows.push(msg("u2", Some("waiting"), "user", json!("And the second?")));
    let mut notice = msg("notice", Some("u2"), "user", json!(told("completed")));
    notice["origin"] = json!({"kind":"task-notification"});
    rows.push(notice);
    let mut answer = msg("answer", Some("notice"), "assistant", json!([{"type":"text","text":"The second."}]));
    answer["message"]["stop_reason"] = json!("end_turn");
    rows.push(answer);
    let text = rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
    let (turns, cuts) = project_rows(text.as_bytes(), "/p", "native", &none()).unwrap();
    let ids: Vec<_> = turns.iter().map(|t| t.id.0.as_str()).collect();
    assert_eq!(ids, ["u1", "u2"], "no turn of its own");
    assert!(matches!(&turns[1].items[1].body, ItemBody::AgentMessage { text, .. } if text == "The second."));
    assert_eq!(cuts.get(&TurnId("u2".into())).map(String::as_str), Some("answer"));
}

/// A subagent that ended while its parent's next turn ran, which Claude Code
/// keeps as a queued command, is read as it ended.
#[test]
fn a_subagent_that_ended_in_a_later_turn_is_read_as_it_ended() {
    let mut rows = launched();
    rows.push(msg("u2", Some("waiting"), "user", json!("And the second?")));
    rows.push(json!({"type":"attachment","uuid":"queued","parentUuid":"u2","sessionId":"native","cwd":"/p","attachment":{"type":"queued_command","prompt":told("completed")}}));
    rows.push(json!({"type":"attachment","uuid":"other","parentUuid":"queued","sessionId":"native","cwd":"/p","attachment":{"type":"queued_command"}}));
    let text = rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
    let read = |_: &str, _: &str| Some(sidechain::Sidechain { items: Vec::new(), stopped: false });
    let (turns, _) = project_rows(text.as_bytes(), "/p", "native", &Kept { agent_of: &|_| None, read: &read }).unwrap();
    assert_eq!(subagent(&turns), (NativeSubagentStatus::Completed, Some("It is done.".into()), 0));
}

/// A fork through a turn whose subagent ran holds that subagent's own conversation, which
/// Claude Code keeps beside the session it was forked from.
#[test]
fn a_fork_reads_its_sources_subagents_beside_its_source() {
    use std::fs;
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let project = base.join("profile/projects/key");
    fs::create_dir_all(project.join("source/subagents")).unwrap();
    fs::write(project.join("source.jsonl"), "").unwrap();
    let sub = json!({"type":"assistant","message":{"content":[{"type":"text","text":"Its own words."}]}});
    fs::write(project.join("source/subagents/agent-abc.jsonl"), sub.to_string()).unwrap();
    fs::write(project.join("source/subagents/agent-abc.meta.json"), json!({"toolUseId":"toolu_bg"}).to_string()).unwrap();
    let mut rows = launched();
    rows[2]["toolUseResult"] = json!({"agentId":"abc","status":"completed","content":[{"type":"text","text":"Done."}]});
    let text = rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
    fs::write(project.join("native.jsonl"), text).unwrap();
    let (turns, _) = read_in(&base.join("profile"), "key", "/p", "native").unwrap();
    assert_eq!(subagent(&turns), (NativeSubagentStatus::Completed, Some("Done.".into()), 1));
    fs::remove_dir_all(base).unwrap();
}

fn joined(rows: &[Value]) -> String {
    rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")
}

/// Only the branch Claude Code resumes tells how a subagent ended: one a discarded branch says failed stays completed.
#[test]
fn review_only_the_selected_branches_queued_completion_is_reloaded() {
    let mut rows = launched();
    let attach = |id: &str, parent: &str, status: &str| json!({"type":"attachment","uuid":id,"parentUuid":parent,"sessionId":"native","cwd":"/p","attachment":{"type":"queued_command","prompt":told(status)}});
    rows.push(attach("selected-notice", "waiting", "completed"));
    rows.push(attach("abandoned-notice", "waiting", "failed"));
    rows.push(msg("selected-reply", Some("selected-notice"), "assistant", json!([{"type":"text","text":"Reply on selected branch"}])));
    let (turns, _) = project_rows(joined(&rows).as_bytes(), "/p", "native", &none()).unwrap();
    assert_eq!(subagent(&turns).0, NativeSubagentStatus::Completed);
}

/// A result only a discarded branch holds is not the current branch's.
#[test]
fn review_discarded_branch_result_stays_off_the_current_branch() {
    let mut rows = launched();
    let prompt = told("completed").replace("It is done.", "EXCLUSIVELY_IN_ABANDONED_BRANCH");
    rows.push(json!({"type":"attachment","uuid":"discarded","parentUuid":"waiting","sessionId":"native","cwd":"/p","attachment":{"type":"queued_command","prompt":prompt}}));
    rows.push(msg("selected-turn", Some("waiting"), "user", json!("Continue from waiting.")));
    rows.push(msg("selected-reply", Some("selected-turn"), "assistant", json!([{"type":"text","text":"Current reply."}])));
    let (turns, _) = project_rows(joined(&rows).as_bytes(), "/p", "native", &none()).unwrap();
    assert_ne!(subagent(&turns).1.as_deref(), Some("EXCLUSIVELY_IN_ABANDONED_BRANCH"));
}

/// Beside other sessions, a subagent's conversation is read only from the one
/// whose files say the call started it: another's of the same name is not.
#[test]
fn a_subagent_is_read_beside_another_session_only_where_its_call_started_it() {
    use std::fs;
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let project = base.join("profile/projects/key");
    let said = |text: &str| json!({"type":"assistant","message":{"content":[{"type":"text","text":text}]}}).to_string();
    for (session, call, text) in [("other", "toolu_other", "Not its words."), ("source", "toolu_bg", "Its own words.")] {
        fs::create_dir_all(project.join(format!("{session}/subagents"))).unwrap();
        fs::write(project.join(format!("{session}/subagents/agent-abc.jsonl")), said(text)).unwrap();
        fs::write(project.join(format!("{session}/subagents/agent-abc.meta.json")), json!({"toolUseId": call}).to_string()).unwrap();
    }
    let mut rows = launched();
    rows[2]["toolUseResult"] = json!({"agentId":"abc","status":"completed","content":[{"type":"text","text":"Done."}]});
    fs::write(project.join("native.jsonl"), joined(&rows)).unwrap();
    let (turns, _) = read_in(&base.join("profile"), "key", "/p", "native").unwrap();
    let items = turns.iter().flat_map(|t| &t.items).find_map(|i| match &i.body {
        ItemBody::NativeSubagent { items, .. } => Some(items.clone()),
        _ => None,
    });
    let texts: Vec<_> = items.unwrap().into_iter().filter_map(|i| if let ItemBody::AgentMessage { text, .. } = i.body { Some(text) } else { None }).collect();
    assert_eq!(texts, ["Its own words."]);
    fs::remove_dir_all(project.join("source")).unwrap();
    let (turns, _) = read_in(&base.join("profile"), "key", "/p", "native").unwrap();
    assert_eq!(subagent(&turns).2, 0, "another call's subagent of the same name is not this one's");
    fs::remove_dir_all(base).unwrap();
}
