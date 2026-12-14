use std::cell::Cell;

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
    ItemBody::AgentMessage { text: text.into(), phase: None }
}

fn said_as(text: &str, phase: MessagePhase) -> ItemBody {
    ItemBody::AgentMessage { text: text.into(), phase: Some(phase) }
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

/// Reads over `turns` (oldest first), which the supplier gives `per` at a
/// time newest first from an offset; counts the pages asked for.
async fn read_paged(header: Header, args: &ReadArgs, turns: &[Turn], per: usize, asked: &Cell<usize>) -> std::result::Result<Value, String> {
    let newest: Vec<Turn> = turns.iter().rev().cloned().collect();
    let fetch = |page: Option<String>| {
        asked.set(asked.get() + 1);
        let at: usize = page.map_or(0, |c| c.trim_start_matches('c').parse().unwrap());
        let turns = newest.iter().skip(at).take(per).cloned().collect();
        let next = (at + per < newest.len()).then(|| format!("c{}", at + per));
        async move { Ok(TurnsPage { turns, next }) }
    };
    answer(header, args, fetch).await
}

/// Reads over `turns` (oldest first), given whole in one page.
async fn read_all(header: Header, args: &ReadArgs, turns: &[Turn]) -> std::result::Result<Value, String> {
    read_paged(header, args, turns, usize::MAX / 2, &Cell::new(0)).await
}

fn kinds(answer: &Value) -> Vec<String> {
    answer["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap().to_string()).collect()
}

fn texts(answer: &Value) -> Vec<String> {
    answer["items"].as_array().unwrap().iter().map(|i| i["text"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn only_a_completed_turns_last_word_is_its_final_reply() {
    let turns = vec![
        // Commentary after the final answer is not the reply.
        turn("1", TurnState::Completed, vec![user("Check."), said_as("Looking.", MessagePhase::Commentary), said_as("Fine.", MessagePhase::FinalAnswer), said_as("Noted.", MessagePhase::Commentary)]),
        turn("2", TurnState::Running, vec![user("Go on."), said("Halfway.")]),
        turn("3", TurnState::Interrupted, vec![user("Stop."), said_as("Let me look first.", MessagePhase::Commentary)]),
        turn("4", failed(), vec![user("Fail."), said("Trying.")]),
    ];
    let read = read_all(header("Piles"), &args(View::Messages, None, None), &turns).await.unwrap();
    assert_eq!(kinds(&read), ["turnFailed", "update", "person", "update", "person", "update", "person", "reply", "person"]);
    let items = read["items"].as_array().unwrap();
    assert_eq!((items[1]["turn"].as_str(), items[3]["turn"].as_str(), items[5]["turn"].as_str()), (Some("failed"), Some("stopped"), Some("running")));
    assert_eq!((items[3]["phase"].as_str(), items[5]["phase"].as_str()), (Some("commentary"), None));
    assert_eq!(items[7]["text"], "Fine.");
    let activity = read_all(header("Piles"), &args(View::Activity, None, None), &turns).await.unwrap();
    assert_eq!(kinds(&activity)[7..], ["message", "reply", "message", "person"], "the activity view shows the turn's other messages");
    assert_eq!(texts(&activity)[7..9], ["Noted.", "Fine."]);
}

#[tokio::test]
async fn activity_says_what_each_piece_of_work_was() {
    let command = ItemBody::Command { command: "ls".into(), cwd: "/p".into(), output: "a.md".into(), exit_code: Some(0), status: Some(WorkStatus::Completed) };
    let change = ItemBody::FileChange { files: vec![FileDiff { path: "/p/a.md".into(), diff: String::new(), operation: None }], status: None };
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
    let read = read_all(header("Piles"), &args(View::Activity, None, None), &turns).await.unwrap();
    assert_eq!(kinds(&read), ["tool", "subagent", "error", "webSearch", "tool", "tool", "fileChange", "command", "person"]);
    let items = read["items"].as_array().unwrap();
    assert_eq!((items[4]["name"].as_str(), items[4]["status"].as_str(), items[4]["text"].as_str()), (Some("chirality.assign"), Some("inProgress"), Some("Go.")));
    assert_eq!((items[5]["name"].as_str(), items[5]["status"].as_str(), items[5]["result"].as_str()), (Some("estimate.plot"), Some("failed"), Some("no")));
    assert_eq!((items[7]["command"].as_str(), items[7]["exitCode"].as_i64(), items[7]["output"].as_str()), (Some("ls"), Some(0), Some("a.md")));
    assert_eq!((items[7]["status"].as_str(), &items[6]["status"]), (Some("completed"), &Value::Null), "a status the supplier did not give is not made up");
    assert_eq!(kinds(&read_all(header("Piles"), &args(View::Messages, None, None), &turns).await.unwrap()), ["person"], "the messages view leaves the work out");
}

#[tokio::test]
async fn activity_says_how_each_piece_of_work_went() {
    let command = |status| ItemBody::Command { command: "ls".into(), cwd: "/p".into(), output: String::new(), exit_code: None, status: Some(status) };
    let change = |status| ItemBody::FileChange { files: vec![FileDiff { path: "/p/a.md".into(), diff: String::new(), operation: None }], status: Some(status) };
    let work = vec![user("Do it."), command(WorkStatus::Declined), command(WorkStatus::Running), change(WorkStatus::Failed), change(WorkStatus::Completed), said("Done.")];
    let read = read_all(header("Piles"), &args(View::Activity, None, None), &[turn("1", TurnState::Completed, work)]).await.unwrap();
    let statuses: Vec<(&str, &str)> = read["items"].as_array().unwrap().iter().filter_map(|i| Some((i["kind"].as_str()?, i["status"].as_str()?))).collect();
    assert_eq!(statuses, [("fileChange", "completed"), ("fileChange", "failed"), ("command", "inProgress"), ("command", "declined")]);
}

#[tokio::test]
async fn every_field_is_cut_the_header_too() {
    let title = "t".repeat(30_000);
    let files = (0..600).map(|n| FileDiff { path: format!("/p/{}{n}.md", "d".repeat(300)).into(), diff: String::new(), operation: None }).collect();
    let turns = vec![turn("1", TurnState::Completed, vec![ItemBody::FileChange { files, status: None }])];
    let mut h = header(&title);
    h.error = Some("e".repeat(30_000));
    let read = read_all(h, &args(View::Activity, None, None), &turns).await.unwrap();
    assert!(read.to_string().len() <= ANSWER_LIMIT, "{}", read.to_string().len());
    assert!(read["title"].as_str().unwrap().ends_with("[cut: 29800 more characters]"));
    assert!(read["error"].as_str().unwrap().ends_with("[cut: 29400 more characters]"));
    let change = &read["items"][0];
    assert_eq!((change["files"].as_array().unwrap().len(), change["moreFiles"].as_u64()), (20, Some(580)));
    assert!(change["files"][0].as_str().unwrap().contains("[cut:"));
}

#[tokio::test]
async fn a_first_item_too_big_is_cut_until_it_fits() {
    // Each of these characters takes six bytes in JSON.
    let heavy = "\u{1}".repeat(20_000);
    let turns = vec![turn("1", TurnState::Completed, vec![user("First.")]), turn("2", TurnState::Completed, vec![user(&heavy), said(&heavy)])];
    let mut h = header(&heavy);
    h.error = Some(heavy.clone());
    let read = read_all(h, &args(View::Messages, None, None), &turns).await.unwrap();
    assert!(read.to_string().len() <= ANSWER_LIMIT, "{}", read.to_string().len());
    assert_eq!(read["items"].as_array().unwrap().len(), 1, "the first item, cut to fit");
    assert_eq!(read["more"], true);
    let kept = read["items"][0]["text"].as_str().unwrap();
    assert!(kept.starts_with('\u{1}') && kept.chars().filter(|c| *c == '\u{1}').count() > 2 * LEAST.text, "cut no further than it must: {} kept", kept.chars().count());
}

#[tokio::test]
async fn paging_back_shows_every_item_once_and_ends() {
    let long = "x".repeat(5000);
    let turns: Vec<Turn> = (0..20).map(|n| turn(&n.to_string(), TurnState::Completed, vec![user(&long), said(&format!("Reply {n}."))])).collect();
    let (mut before, mut seen) = (None, Vec::new());
    for _ in 0..100 {
        let read = read_paged(header("Piles"), &args(View::Messages, before.clone(), Some(7)), &turns, 5, &Cell::new(0)).await.unwrap();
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

#[tokio::test]
async fn going_on_after_new_turns_came_starts_where_the_last_answer_stopped() {
    let numbered = |range: std::ops::Range<usize>| range.map(|n| turn(&n.to_string(), TurnState::Completed, vec![user(&format!("Ask {n}.")), said(&format!("Reply {n}."))])).collect::<Vec<_>>();
    let older = numbered(0..12);
    let first = read_paged(header("Piles"), &args(View::Messages, None, Some(7)), &older, 5, &Cell::new(0)).await.unwrap();
    assert_eq!(texts(&first).last().map(String::as_str), Some("Reply 8."));
    let grown: Vec<Turn> = older.into_iter().chain(numbered(12..18)).collect();
    let before = first["before"].as_str().map(str::to_string);
    // Six turns more, which move every older one on by more than a page.
    let next = read_paged(header("Piles"), &args(View::Messages, before, Some(3)), &grown, 5, &Cell::new(0)).await.unwrap();
    assert_eq!(texts(&next), ["Ask 8.", "Reply 7.", "Ask 7."]);
    let gone = serde_json::to_string(&Cursor { page: None, turn: Some("99".into()), item: 0 }).unwrap();
    assert_eq!(read_paged(header("Piles"), &args(View::Messages, Some(gone), None), &grown, 5, &Cell::new(0)).await, Err("The turn `before` names is no longer in the thread.".into()));
}

#[tokio::test]
async fn ids_are_cut_and_an_item_that_cannot_fit_is_not_shown() {
    let from = MessageFrom { thread: ThreadId("i".repeat(30_000)), title: None, report: None };
    let turns = shaped(vec![turn("1", TurnState::Completed, vec![user(&mark::marked(&from, "Go."))])]);
    let read = read_all(header("Piles"), &args(View::Messages, None, None), &turns).await.unwrap();
    assert!(read["items"][0]["from"]["thread"].as_str().unwrap().ends_with("[cut: 29800 more characters]"), "{}", read["items"][0]);
    assert_eq!((read["items"][0]["kind"].as_str(), read["items"][0]["text"].as_str()), (Some("message"), Some("Go.")));
    let one = turn("1", TurnState::Completed, vec![said(&"x".repeat(5000))]);
    let items = TurnItems::new(&one, View::Messages);
    let value = items.entry(0, FULL).unwrap();
    assert_eq!(fit(&items, 0, value, 40), json!({"kind": "reply", "text": "[too large to show]"}));
}

#[tokio::test]
async fn a_cursor_not_given_or_too_long_is_refused_and_none_given_is_too_long() {
    let turns: Vec<Turn> = (0..3).map(|n| turn(&n.to_string(), TurnState::Completed, vec![user("Go."), said("Done.")])).collect();
    let refused = Err("`before` is not one a read gave.".to_string());
    let long = serde_json::to_string(&Cursor { page: None, turn: Some("1".repeat(40_000)), item: 0 }).unwrap();
    assert_eq!(read_all(header("Piles"), &args(View::Messages, Some(long), None), &turns).await, refused);
    assert_eq!(read_all(header("Piles"), &args(View::Messages, Some("7".into()), None), &turns).await, refused);
    // A turn id too long to give back ends the answer where it stops.
    let named = vec![turn(&"n".repeat(2000), TurnState::Completed, vec![user("Go."), said("Done.")])];
    let read = read_all(header("Piles"), &args(View::Messages, None, Some(1)), &named).await.unwrap();
    assert_eq!((kinds(&read), &read["more"], read.get("before")), (vec!["reply".to_string()], &json!(false), None));
    let report = MessageFrom { thread: ThreadId("w".into()), title: Some("W".into()), report: Some(TurnEnd::Stopped) };
    let reported = shaped(vec![turn("1", TurnState::Completed, vec![user(&mark::marked(&report, "Halted."))])]);
    let read = read_all(header("Piles"), &args(View::Messages, None, None), &reported).await.unwrap();
    assert_eq!((read["items"][0]["kind"].as_str(), read["items"][0]["from"]["title"].as_str()), (Some("report"), Some("W")));
}

#[tokio::test]
async fn a_read_asks_the_supplier_for_no_more_pages_than_its_answer_needs() {
    let turns: Vec<Turn> = (0..20).map(|n| turn(&n.to_string(), TurnState::Completed, vec![user("Go."), said(&format!("Reply {n}."))])).collect();
    let asked = Cell::new(0);
    let read = read_paged(header("Piles"), &args(View::Messages, None, Some(1)), &turns, 5, &asked).await.unwrap();
    assert_eq!((texts(&read), asked.get(), &read["more"]), (vec!["Reply 19.".to_string()], 1, &json!(true)), "one item of a thread of four pages reads one");
    // Going on reads from the page it stopped on, not from the newest.
    let (mut before, mut seen) = (read["before"].as_str().map(str::to_string), texts(&read));
    while let Some(next) = before {
        asked.set(0);
        let read = read_paged(header("Piles"), &args(View::Messages, Some(next), Some(9)), &turns, 5, &asked).await.unwrap();
        assert!(asked.get() <= 2, "{} pages for nine items", asked.get());
        seen.extend(texts(&read));
        before = read["before"].as_str().map(str::to_string);
    }
    assert_eq!((seen.len(), seen.last().map(String::as_str)), (40, Some("Go.")));
}

#[tokio::test]
async fn a_supplier_page_too_long_to_give_back_goes_on_from_the_turn_alone() {
    // The answer stops on the second page, whose cursor is too long to give back.
    let fetch = |cursor: Option<String>| {
        let (id, next) = match cursor.as_deref() {
            None => ("new", Some("q".repeat(2200))),
            Some(s) if s.len() == 2200 => ("older", None),
            Some(other) => panic!("no such page {other}"),
        };
        let turns = vec![turn(id, TurnState::Completed, vec![user("Ask."), said(id)])];
        async move { Ok(TurnsPage { turns, next }) }
    };
    let first = answer(header("Piles"), &args(View::Messages, None, Some(3)), fetch).await.unwrap();
    assert_eq!(texts(&first), ["new", "Ask.", "older"]);
    let before = first["before"].as_str().expect("the older question remains");
    let cursor: Cursor = serde_json::from_str(before).unwrap();
    assert_eq!(cursor, Cursor { page: None, turn: Some("older".into()), item: 1 }, "the page left out, the turn kept");
    let next = answer(header("Piles"), &args(View::Messages, Some(before.into()), None), fetch).await.unwrap();
    assert_eq!((texts(&next), &next["more"]), (vec!["Ask.".to_string()], &json!(false)));
}

#[tokio::test]
async fn going_on_past_more_pages_than_one_read_looks_through_reaches_the_oldest() {
    // Twenty-three pages of work alone, each cursor too long to give back, and a message on the last.
    let fetch = |cursor: Option<String>| {
        let at = cursor.map_or(0, |s| s.trim_start_matches('x').parse::<usize>().unwrap());
        let body = if at == 22 { user("The older message.") } else { ItemBody::Reasoning { summary: "Thinking.".into() } };
        let next = (at < 22).then(|| format!("{}{}", "x".repeat(2048), at + 1));
        let page = TurnsPage { turns: vec![turn(&at.to_string(), TurnState::Completed, vec![body])], next };
        async move { Ok(page) }
    };
    let (mut before, mut seen) = (None, Vec::new());
    for _ in 0..5 {
        let read = answer(header("Piles"), &args(View::Messages, before.clone(), None), fetch).await.unwrap();
        seen.extend(texts(&read));
        match read["before"].as_str() {
            Some(next) => {
                assert_ne!(Some(next), before.as_deref(), "every answer with more goes further");
                before = Some(next.to_string());
            }
            None => break,
        }
    }
    assert_eq!(seen, ["The older message."]);
    assert_eq!(before.as_deref().map(|b| serde_json::from_str::<Cursor>(b).unwrap().turn), Some(Some("19".into())), "one read looked through twenty pages");
}

#[tokio::test]
async fn a_cursor_naming_a_place_no_read_gave_is_refused() {
    let turns = vec![turn("t", TurnState::Completed, vec![user("One."), said("Two.")])];
    let past = serde_json::to_string(&Cursor { page: None, turn: Some("t".into()), item: 4 }).unwrap();
    assert_eq!(read_all(header("Piles"), &args(View::Messages, Some(past), None), &turns).await, Err("`before` is not one a read gave.".into()));
    let last = serde_json::to_string(&Cursor { page: None, turn: Some("t".into()), item: 3 }).unwrap();
    assert!(read_all(header("Piles"), &args(View::Messages, Some(last), None), &turns).await.is_ok(), "after a failed turn's failure, the furthest a read gives");
}

#[tokio::test]
async fn a_supplier_that_cannot_give_the_turns_says_so() {
    let fetch = |_| async { Err::<TurnsPage, _>("Codex is not running.".to_string()) };
    assert_eq!(answer(header("Piles"), &args(View::Messages, None, None), fetch).await, Err("Codex is not running.".into()));
}

#[tokio::test]
async fn a_read_looks_through_so_many_pages_and_goes_on_from_where_it_stopped() {
    // Thirty turns of work alone, one to a page: the messages view shows none of them.
    let quiet: Vec<Turn> = (0..30).map(|n| turn(&n.to_string(), TurnState::Completed, vec![ItemBody::Reasoning { summary: "hmm".into() }])).collect();
    let asked = Cell::new(0);
    let read = read_paged(header("Piles"), &args(View::Messages, None, None), &quiet, 1, &asked).await.unwrap();
    assert_eq!((kinds(&read).len(), asked.get(), &read["more"]), (0, MOST_PAGES, &json!(true)));
    let cursor: Cursor = serde_json::from_str(read["before"].as_str().unwrap()).unwrap();
    assert_eq!(cursor, Cursor { page: Some("c19".into()), turn: Some("10".into()), item: 0 }, "after the last turn read");
    let rest = read_paged(header("Piles"), &args(View::Messages, read["before"].as_str().map(String::from), None), &quiet, 1, &Cell::new(0)).await.unwrap();
    assert_eq!(rest["more"], false, "the rest within one more read");
    // A turn further than so many pages: the pages read to find it are not counted.
    let far = serde_json::to_string(&Cursor { page: None, turn: Some("1".into()), item: 0 }).unwrap();
    let asked = Cell::new(0);
    let read = read_paged(header("Piles"), &args(View::Messages, Some(far), None), &quiet, 1, &asked).await.unwrap();
    assert_eq!((asked.get(), &read["more"]), (30, &json!(false)), "found on the 29th page, and the last read after it");
}

#[tokio::test]
async fn going_on_from_a_suppliers_page_asks_it_for_that_page() {
    let turns: Vec<Turn> = (0..3).map(|n| turn(&n.to_string(), TurnState::Completed, vec![user("Go."), said(&format!("Reply {n}."))])).collect();
    let before = serde_json::to_string(&Cursor { page: Some("c1".into()), turn: Some("1".into()), item: 1 }).unwrap();
    let read = read_paged(header("Piles"), &args(View::Messages, Some(before), None), &turns, 1, &Cell::new(0)).await.unwrap();
    assert_eq!(texts(&read), ["Go.", "Reply 0.", "Go."]);
}

#[test]
fn each_turn_is_said_in_one_word() {
    let words: Vec<&str> = [TurnState::Running, TurnState::Completed, TurnState::Interrupted, failed()].iter().map(turn_word).collect();
    assert_eq!(words, ["running", "completed", "stopped", "failed"]);
}

#[test]
fn an_item_with_exactly_room_for_its_json_and_separator_is_kept_whole() {
    let turn = turn("one", TurnState::Completed, vec![said(&"x".repeat(FULL.text))]);
    let items = TurnItems::new(&turn, View::Messages);
    let reply = items.entry(0, FULL).unwrap();
    let room = serde_json::to_vec(&reply).unwrap().len() + 1;
    assert_eq!(fit(&items, 0, reply.clone(), room), reply);
    assert_ne!(fit(&items, 0, reply.clone(), room - 1), reply);
}

#[tokio::test]
async fn an_answer_reserves_the_escaped_cursor_and_includes_the_last_item_that_fits() {
    let read = args(View::Messages, None, None);
    let empty = read_all(header("Piles"), &read, &[]).await.unwrap();
    let header_bytes = serde_json::to_vec(&empty).unwrap().len() + 1;
    let item_bytes = serde_json::to_vec(&json!({"kind": "person", "text": ""})).unwrap().len() + 1;
    let text_bytes = ANSWER_LIMIT - 2 * MOST_CURSOR - header_bytes - 8 * item_bytes;
    let each = text_bytes / 8;
    let last = text_bytes - 7 * each;
    assert!(last < FULL.text);
    for extra in [0, 1] {
        let mut items = vec![user(&"x".repeat(last + extra))];
        items.extend((0..7).map(|_| user(&"x".repeat(each))));
        let turns = [turn("one", TurnState::Completed, items)];
        let answer = read_all(header("Piles"), &read, &turns).await.unwrap();
        assert_eq!(texts(&answer).len(), 8 - extra);
        assert_eq!(answer["more"], extra == 1);
    }
}

#[tokio::test]
async fn a_cursor_at_the_byte_limit_keeps_its_supplier_page() {
    let mut cursor = Cursor { page: Some(String::new()), turn: Some("old".into()), item: 1 };
    let room = MOST_CURSOR - serde_json::to_vec(&cursor).unwrap().len();
    let page = "p".repeat(room);
    cursor.page = Some(page.clone());
    let fetch = |at: Option<String>| {
        let (id, next) = if at.is_none() { ("new", Some(page.clone())) } else { ("old", None) };
        let turns = vec![turn(id, TurnState::Completed, vec![user(id)])];
        async move { Ok(TurnsPage { turns, next }) }
    };
    let result = answer(header("Piles"), &args(View::Messages, None, Some(1)), fetch).await.unwrap();
    let before = result["before"].as_str().unwrap();
    assert_eq!(before.len(), MOST_CURSOR);
    assert_eq!(serde_json::from_str::<Cursor>(before).unwrap(), cursor);
}

#[tokio::test]
async fn an_empty_page_ends_a_read_even_if_it_names_a_next_page() {
    let fetch = |page: Option<String>| {
        assert!(page.is_none(), "an empty page ends the read");
        async { Ok(TurnsPage { turns: vec![], next: Some("again".into()) }) }
    };
    let result = answer(header("Piles"), &args(View::Messages, None, None), fetch).await.unwrap();
    assert!(texts(&result).is_empty());
    assert_eq!(result["more"], false);
}
