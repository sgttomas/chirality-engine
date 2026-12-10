//! How a message and a call to the engine's own tools look on every harness:
//! a message whose text begins with another thread's mark is from that
//! thread, and a call to a `chirality` tool over the tool plane is the agent's
//! work with another thread.

use serde_json::Value;

use super::{NAMESPACE, mark};
use crate::api::*;

/// A tool of the namespace, by its name.
pub(super) fn tool(name: &str) -> Option<ThreadTool> {
    Some(match name {
        "assign" => ThreadTool::Assign,
        "message" => ThreadTool::Message,
        "threads" => ThreadTool::Threads,
        "read" => ThreadTool::Read,
        "close" => ThreadTool::Close,
        _ => return None,
    })
}

/// The item as every harness's is shown: another thread's message with its
/// sender and its own text, and a call to the engine's tools as the work it did.
pub fn shape(item: &mut Item) {
    match &mut item.body {
        ItemBody::UserMessage { text, from, .. } if from.is_none() => {
            if let Some((sender, rest)) = mark::parse(text) {
                *text = rest.to_string();
                *from = Some(sender);
            }
        }
        ItemBody::ToolCall { server: Some(server), tool: name, arguments, status, result, .. } if server == NAMESPACE => {
            let Some(tool) = tool(name) else { return };
            let arguments: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
            let text = |key: &str| arguments.get(key).and_then(Value::as_str).map(str::to_string);
            let (thread, sent) = match tool {
                ThreadTool::Assign => {
                    let made = result.as_deref().filter(|_| *status == ToolCallStatus::Completed).and_then(|r| serde_json::from_str::<Value>(r).ok());
                    (made.and_then(|r| r["thread"].as_str().map(|t| ThreadId(t.into()))), text("brief"))
                }
                ThreadTool::Message => (text("thread").map(ThreadId), text("text")),
                ThreadTool::Threads => (None, None),
                ThreadTool::Close | ThreadTool::Read => (text("thread").map(ThreadId), None),
            };
            item.body = ItemBody::ThreadTool { tool, thread, text: sent, status: *status };
        }
        _ => {}
    }
}

/// `turns`, each item shaped as every harness's are.
pub fn shaped(mut turns: Vec<Turn>) -> Vec<Turn> {
    turns.iter_mut().flat_map(|t| t.items.iter_mut()).for_each(shape);
    turns
}

/// The turns `history` holds, shaped: none of a thread its supplier has not kept.
pub(crate) fn kept(history: crate::ports::History) -> Vec<Turn> {
    match history {
        crate::ports::History::Turns(turns) | crate::ports::History::Fenced { turns, .. } => shaped(turns),
        crate::ports::History::Unkept { .. } => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(tool: &str, arguments: &str, result: Option<&str>, status: ToolCallStatus) -> ItemBody {
        let body = ItemBody::ToolCall { server: Some(NAMESPACE.into()), tool: tool.into(), arguments: arguments.into(), status, result: result.map(String::from), images: vec![] };
        let mut item = Item { id: ItemId("i".into()), body, done: true };
        shape(&mut item);
        item.body
    }

    #[test]
    fn a_call_shows_as_the_work_with_the_other_thread() {
        use ToolCallStatus::*;
        let assigned = call("assign", r#"{"title": "Piles", "brief": "Check them."}"#, Some(r#"{"thread":"t2"}"#), Completed);
        assert_eq!(assigned, ItemBody::ThreadTool { tool: ThreadTool::Assign, thread: Some(ThreadId("t2".into())), text: Some("Check them.".into()), status: Completed });
        assert!(matches!(call("assign", r#"{"brief": "b"}"#, None, Running), ItemBody::ThreadTool { thread: None, status: Running, .. }));
        assert!(matches!(call("assign", "{}", Some("There is no project \"x\"."), Failed), ItemBody::ThreadTool { thread: None, status: Failed, .. }));
        let sent = call("message", r#"{"thread": "t2", "text": "And the deck."}"#, None, Completed);
        assert_eq!(sent, ItemBody::ThreadTool { tool: ThreadTool::Message, thread: Some(ThreadId("t2".into())), text: Some("And the deck.".into()), status: Completed });
        assert_eq!(call("threads", "{}", None, Completed), ItemBody::ThreadTool { tool: ThreadTool::Threads, thread: None, text: None, status: Completed });
        assert_eq!(call("read", r#"{"thread": "t3"}"#, None, Completed), ItemBody::ThreadTool { tool: ThreadTool::Read, thread: Some(ThreadId("t3".into())), text: None, status: Completed });
        assert_eq!(call("close", "not json", None, Failed), ItemBody::ThreadTool { tool: ThreadTool::Close, thread: None, text: None, status: Failed });
        assert!(matches!(call("other", "{}", None, Completed), ItemBody::ToolCall { .. }), "not one of the engine's tools");
        let mut app = Item { id: ItemId("i".into()), body: ItemBody::ToolCall { server: Some("estimate".into()), tool: "read".into(), arguments: "{}".into(), status: Completed, result: None, images: vec![] }, done: true };
        let before = app.clone();
        shape(&mut app);
        assert_eq!(app, before, "an application's tool of the same name");
    }

    #[test]
    fn a_marked_message_is_from_its_sender_with_its_own_text() {
        let from = MessageFrom { thread: ThreadId("antigravity:a".into()), title: Some("Lead".into()), report: Some(TurnEnd::Stopped) };
        let message = |text: String, from| ItemBody::UserMessage { text, attachments: vec![], workflow: None, threads: vec![], from };
        let turn = Turn { id: TurnId("t".into()), items: vec![Item { id: ItemId("u".into()), body: message(mark::marked(&from, "The deck is fine."), None), done: true }], state: TurnState::Completed };
        let shaped = shaped(vec![turn]);
        assert_eq!(shaped[0].items[0].body, message("The deck is fine.".into(), Some(from.clone())));
        let mut already = Item { id: ItemId("u".into()), body: message(mark::marked(&from, "x"), Some(from.clone())), done: true };
        let before = already.clone();
        shape(&mut already);
        assert_eq!(already, before, "a message whose sender is known is left as it is");
    }
}
