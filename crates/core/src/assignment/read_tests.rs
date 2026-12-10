use super::*;
use crate::assignment::{mark, shaped};

fn turn(id: &str, state: TurnState, items: Vec<ItemBody>) -> Turn {
    let items = items.into_iter().enumerate().map(|(n, body)| Item { id: ItemId(format!("{id}-{n}")), body, done: true }).collect();
    Turn { id: TurnId(id.into()), items, state }
}

fn user(text: &str) -> ItemBody {
    ItemBody::UserMessage { text: text.into(), attachments: vec![], workflow: None, threads: vec![], from: None }
}

fn said(text: &str) -> ItemBody {
    ItemBody::AgentMessage { text: text.into() }
}

fn failed() -> TurnState {
    TurnState::Failed { message: "boom".into() }
}

fn header(title: &str) -> Header {
    Header { thread: ThreadId("t".into()), title: Some(title.into()), project: Some("Bridge".into()), status: ThreadStatus::Idle, error: None }
}

fn args(view: View, before: Option<String>, limit: Option<usize>) -> ReadArgs {
    ReadArgs { thread: "t".into(), view, before, limit }
}

fn kinds(answer: &Value) -> Vec<String> {
    answer["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap().to_string()).collect()
}

fn texts(answer: &Value) -> Vec<String> {
    answer["items"].as_array().unwrap().iter().map(|i| i["text"].as_str().unwrap().to_string()).collect()
}

#[test]
fn only_a_completed_turns_last_word_is_its_final_reply() {
    let turns = vec![
        turn("1", TurnState::Completed, vec![user("Check."), said("Looking."), said("Fine.")]),
        turn("2", TurnState::Running, vec![user("Go on."), said("Halfway.")]),
        turn("3", TurnState::Interrupted, vec![user("Stop."), said("Let me look first.")]),
        turn("4", failed(), vec![user("Fail."), said("Trying.")]),
    ];
    let read = answer(header("Piles"), &args(View::Messages, None, None), &turns).unwrap();
    assert_eq!(kinds(&read), ["turnFailed", "update", "person", "update", "person", "update", "person", "reply", "person"]);
    let items = read["items"].as_array().unwrap();
    assert_eq!((items[1]["turn"].as_str(), items[3]["turn"].as_str(), items[5]["turn"].as_str()), (Some("failed"), Some("stopped"), Some("running")));
    assert_eq!(items[7]["text"], "Fine.");
    let activity = answer(header("Piles"), &args(View::Activity, None, None), &turns).unwrap();
    assert_eq!(kinds(&activity)[7..], ["reply", "message", "person"], "the activity view shows the turn's other messages");
}

#[test]
fn activity_says_what_each_piece_of_work_was() {
    let command = ItemBody::Command { command: "ls".into(), cwd: "/p".into(), output: "a.md".into(), exit_code: Some(0) };
    let change = ItemBody::FileChange { files: vec![FileDiff { path: "/p/a.md".into(), diff: String::new() }] };
    let tool = ItemBody::ToolCall { server: Some("estimate".into()), tool: "plot".into(), arguments: "{}".into(), status: ToolCallStatus::Failed, result: Some("no".into()), images: vec![] };
    let assign = ItemBody::ToolCall { server: Some("chirality".into()), tool: "assign".into(), arguments: r#"{"brief": "Go."}"#.into(), status: ToolCallStatus::Running, result: None, images: vec![] };
    let others = vec![
        ItemBody::WebSearch { query: "piles".into() },
        ItemBody::Error { message: "lost".into() },
        ItemBody::Subagent { thread: ThreadId("s".into()), path: "/root/w".into(), activity: SubagentActivity::Started },
        ItemBody::SubagentTool { tool: SubagentTool::Wait, status: ToolCallStatus::Completed, threads: vec![], prompt: None },
        ItemBody::Reasoning { summary: "hmm".into() },
    ];
    let mut items = vec![user("Do it."), command, change, tool, assign];
    items.extend(others);
    let turns = shaped(vec![turn("1", TurnState::Completed, items)]);
    let read = answer(header("Piles"), &args(View::Activity, None, None), &turns).unwrap();
    assert_eq!(kinds(&read), ["tool", "subagent", "error", "webSearch", "tool", "tool", "fileChange", "command", "person"]);
    let items = read["items"].as_array().unwrap();
    assert_eq!((items[4]["name"].as_str(), items[4]["status"].as_str(), items[4]["text"].as_str()), (Some("chirality.assign"), Some("inProgress"), Some("Go.")));
    assert_eq!((items[5]["name"].as_str(), items[5]["status"].as_str(), items[5]["result"].as_str()), (Some("estimate.plot"), Some("failed"), Some("no")));
    assert_eq!((items[7]["command"].as_str(), items[7]["exitCode"].as_i64(), items[7]["output"].as_str()), (Some("ls"), Some(0), Some("a.md")));
    assert_eq!(kinds(&answer(header("Piles"), &args(View::Messages, None, None), &turns).unwrap()), ["person"], "the messages view leaves the work out");
}

#[test]
fn every_field_is_cut_the_header_too() {
    let title = "t".repeat(30_000);
    let files = (0..600).map(|n| FileDiff { path: format!("/p/{}{n}.md", "d".repeat(300)).into(), diff: String::new() }).collect();
    let turns = vec![turn("1", TurnState::Completed, vec![ItemBody::FileChange { files }])];
    let mut h = header(&title);
    h.error = Some("e".repeat(30_000));
    let read = answer(h, &args(View::Activity, None, None), &turns).unwrap();
    assert!(read.to_string().len() <= ANSWER_LIMIT, "{}", read.to_string().len());
    assert!(read["title"].as_str().unwrap().ends_with("[cut: 29800 more characters]"));
    assert!(read["error"].as_str().unwrap().ends_with("[cut: 29400 more characters]"));
    let change = &read["items"][0];
    assert_eq!((change["files"].as_array().unwrap().len(), change["moreFiles"].as_u64()), (20, Some(580)));
    assert!(change["files"][0].as_str().unwrap().contains("[cut:"));
}

#[test]
fn a_first_item_too_big_is_cut_until_it_fits() {
    // Each of these characters takes six bytes in JSON.
    let heavy = "\u{1}".repeat(20_000);
    let turns = vec![turn("1", TurnState::Completed, vec![user("First.")]), turn("2", TurnState::Completed, vec![user(&heavy), said(&heavy)])];
    let mut h = header(&heavy);
    h.error = Some(heavy.clone());
    let read = answer(h, &args(View::Messages, None, None), &turns).unwrap();
    assert!(read.to_string().len() <= ANSWER_LIMIT, "{}", read.to_string().len());
    assert_eq!(read["items"].as_array().unwrap().len(), 1, "the first item, cut to fit");
    assert_eq!(read["more"], true);
}

#[test]
fn paging_back_shows_every_item_once_and_ends() {
    let long = "x".repeat(5000);
    let turns: Vec<Turn> = (0..20).map(|n| turn(&n.to_string(), TurnState::Completed, vec![user(&long), said(&format!("Reply {n}."))])).collect();
    let (mut before, mut seen) = (None, Vec::new());
    for _ in 0..100 {
        let read = answer(header("Piles"), &args(View::Messages, before.clone(), Some(7)), &turns).unwrap();
        assert!(read.to_string().len() <= ANSWER_LIMIT);
        let items = read["items"].as_array().unwrap();
        assert!(!items.is_empty(), "every answer shows something");
        seen.extend(texts(&read));
        match read["before"].as_str() {
            Some(next) if read["more"] == true => before = Some(next.to_string()),
            _ => break,
        }
    }
    assert_eq!(seen.len(), 40, "two items for each of 20 turns");
    let replies: Vec<&String> = seen.iter().filter(|t| t.starts_with("Reply")).collect();
    assert_eq!((replies.first().map(|s| s.as_str()), replies.last().map(|s| s.as_str())), (Some("Reply 19."), Some("Reply 0.")));
}

#[test]
fn going_on_after_new_turns_came_starts_where_the_last_answer_stopped() {
    let numbered = |range: std::ops::Range<usize>| range.map(|n| turn(&n.to_string(), TurnState::Completed, vec![user(&format!("Ask {n}.")), said(&format!("Reply {n}."))])).collect::<Vec<_>>();
    let older = numbered(0..12);
    let first = answer(header("Piles"), &args(View::Messages, None, Some(7)), &older).unwrap();
    assert_eq!(texts(&first).last().map(String::as_str), Some("Reply 8."));
    let grown: Vec<Turn> = older.into_iter().chain(numbered(12..18)).collect();
    let before = first["before"].as_str().map(str::to_string);
    let next = answer(header("Piles"), &args(View::Messages, before, Some(3)), &grown).unwrap();
    assert_eq!(texts(&next), ["Ask 8.", "Reply 7.", "Ask 7."]);
    let gone = serde_json::to_string(&Cursor { turn: "99".into(), item: 0 }).unwrap();
    assert_eq!(answer(header("Piles"), &args(View::Messages, Some(gone), None), &grown), Err("The turn `before` names is no longer in the thread.".into()));
}

#[test]
fn ids_are_cut_and_an_item_that_cannot_fit_is_not_shown() {
    let from = MessageFrom { thread: ThreadId("i".repeat(30_000)), title: None, report: None };
    let turns = shaped(vec![turn("1", TurnState::Completed, vec![user(&mark::marked(&from, "Go."))])]);
    let read = answer(header("Piles"), &args(View::Messages, None, None), &turns).unwrap();
    assert!(read["items"][0]["from"]["thread"].as_str().unwrap().ends_with("[cut: 29800 more characters]"), "{}", read["items"][0]);
    assert_eq!((read["items"][0]["kind"].as_str(), read["items"][0]["text"].as_str()), (Some("message"), Some("Go.")));
    let one = turn("1", TurnState::Completed, vec![said(&"x".repeat(5000))]);
    let items = TurnItems::new(&one, View::Messages);
    let value = items.entry(0, FULL).unwrap();
    assert_eq!(fit(&items, 0, value, 40), json!({"kind": "reply", "text": "[too large to show]"}));
}

#[test]
fn a_cursor_not_given_or_too_long_is_refused_and_none_given_is_too_long() {
    let turns: Vec<Turn> = (0..3).map(|n| turn(&n.to_string(), TurnState::Completed, vec![user("Go."), said("Done.")])).collect();
    let refused = Err("`before` is not one a read gave.".to_string());
    let long = serde_json::to_string(&Cursor { turn: "1".repeat(40_000), item: 0 }).unwrap();
    assert_eq!(answer(header("Piles"), &args(View::Messages, Some(long), None), &turns), refused);
    assert_eq!(answer(header("Piles"), &args(View::Messages, Some("7".into()), None), &turns), refused);
    // A turn id too long to give back ends the answer where it stops.
    let named = vec![turn(&"n".repeat(2000), TurnState::Completed, vec![user("Go."), said("Done.")])];
    let read = answer(header("Piles"), &args(View::Messages, None, Some(1)), &named).unwrap();
    assert_eq!((kinds(&read), &read["more"], read.get("before")), (vec!["reply".to_string()], &json!(false), None));
    let report = MessageFrom { thread: ThreadId("w".into()), title: Some("W".into()), report: Some(TurnEnd::Stopped) };
    let reported = shaped(vec![turn("1", TurnState::Completed, vec![user(&mark::marked(&report, "Halted."))])]);
    let read = answer(header("Piles"), &args(View::Messages, None, None), &reported).unwrap();
    assert_eq!((read["items"][0]["kind"].as_str(), read["items"][0]["from"]["title"].as_str()), (Some("report"), Some("W")));
}

#[test]
fn each_turn_is_said_in_one_word() {
    let words: Vec<&str> = [TurnState::Running, TurnState::Completed, TurnState::Interrupted, failed()].iter().map(turn_word).collect();
    assert_eq!(words, ["running", "completed", "stopped", "failed"]);
}
