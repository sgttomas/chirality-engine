use super::*;

fn none() -> Kept<'static> {
    Kept { agent_of: &|_| None, read: &|_| None }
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
