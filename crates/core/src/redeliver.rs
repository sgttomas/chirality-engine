//! A message from another thread whose supplier stopped as it was sent: it
//! may or may not have reached it. Its thread stays taken until the supplier
//! is back and its history says which: where a turn after the last one known
//! when it was sent opened with this message, it was delivered and is not
//! sent again; otherwise it is sent then, once, unless it was dropped
//! meanwhile. Past [`BACK`], however long its supplier takes to answer, it is
//! told on the receiving thread as not delivered.

use std::sync::Arc;
use std::time::Duration;

use crate::api::*;
use crate::assignment::{mark, shaped};
use crate::engine::Core;
use crate::ports::History;
use crate::queue::{Delivery, Queued, Sender};

/// How long a delivery waits for its supplier to come back.
#[cfg(not(any(test, feature = "testkit")))]
const BACK: Duration = Duration::from_secs(120);
#[cfg(any(test, feature = "testkit"))]
const BACK: Duration = Duration::from_secs(10);

/// How often it looks.
const STEP: Duration = Duration::from_millis(300);

/// Whether a send failed because its supplier is not running, so it may not have reached it.
pub(crate) fn uncertain(error: &EngineError) -> bool {
    matches!(error, EngineError::Unavailable { .. })
}

/// Settles `entry`, whose delivery `token` keeps its thread taken, in a task
/// of its own; `after`: the thread's last turn known when it was sent.
pub(crate) fn settle(core: Arc<Core>, entry: Queued, token: u64, after: Option<TurnId>) {
    tokio::spawn(async move {
        let settled = settled(&core, &entry, after.as_ref()).await;
        core.store.turns().delivered(&entry.to, token, settled.as_ref().is_ok_and(|running| *running));
        if let Err(error) = settled {
            core.not_delivered(entry.harness, &entry.to, &error);
        }
        core.gate.flush().await;
    });
}

/// Whether the message's turn runs now, once its supplier is back: found in
/// the thread's history, or sent then. `Err` when it cannot be delivered.
async fn settled(core: &Core, entry: &Queued, after: Option<&TurnId>) -> Result<bool> {
    let adapter = core.adapter(entry.harness);
    let deadline = tokio::time::Instant::now() + BACK;
    let late = |_| EngineError::Unavailable { harness: entry.harness, message: "it was not back in time".into() };
    loop {
        tokio::time::sleep(STEP).await;
        let found = match tokio::time::timeout_at(deadline, adapter.history(&entry.to)).await.map_err(late)? {
            Ok(history) => opened(history, after, &entry.message.text),
            Err(error) if uncertain(&error) => continue,
            Err(error) => return Err(error),
        };
        if let Some(running) = found {
            return Ok(running);
        }
        if !wanted(core, entry) {
            return Ok(false);
        }
        match tokio::time::timeout_at(deadline, adapter.prompt(&entry.to, entry.message.clone(), core.receiving(&entry.to))).await.map_err(late)? {
            Ok(()) => return Ok(true),
            Err(error) if uncertain(&error) => continue,
            Err(error) => return Err(error),
        }
    }
}

/// Whether the delivery still stands: neither thread archived, nor a report's assignment closed.
fn wanted(core: &Core, entry: &Queued) -> bool {
    let Sender::Thread(from) = &entry.from else { return core.store.summary(&entry.to).is_some() };
    let closed = matches!(entry.kind, Delivery::Report(_)) && matches!(core.store.assignment(from), (Some(by), true) if by == entry.to);
    core.store.summary(&entry.to).is_some() && core.store.summary(from).is_some() && !closed
}

/// The turn after `after` that the marked message `text` opened, if any: whether it still runs.
fn opened(history: History, after: Option<&TurnId>, text: &str) -> Option<bool> {
    let turns = match history {
        History::Turns(turns) | History::Fenced { turns, .. } => shaped(turns),
        History::Unkept { .. } => Vec::new(),
    };
    let (from, said) = mark::parse(text)?;
    let start = after.and_then(|after| turns.iter().position(|t| &t.id == after)).map_or(0, |at| at + 1);
    // The turn's first message, as it was sent: from the same thread, of the same kind, in the same words.
    let opens = |turn: &Turn| {
        turn.items.iter().find_map(|item| match &item.body {
            ItemBody::UserMessage { from: Some(sender), text, .. } => Some(sender.thread == from.thread && sender.report == from.report && text == said),
            ItemBody::UserMessage { .. } => Some(false),
            _ => None,
        })
    };
    turns[start..].iter().find(|turn| opens(turn) == Some(true)).map(|turn| turn.state == TurnState::Running)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(id: &str, text: &str, state: TurnState) -> Turn {
        let body = ItemBody::UserMessage { text: text.into(), attachments: vec![], workflow: None, threads: vec![], from: None };
        Turn { id: TurnId(id.into()), items: vec![Item { id: ItemId(format!("{id}-0")), body, done: true }], state }
    }

    #[test]
    fn a_turn_after_the_last_known_one_opened_by_the_message_is_its_delivery() {
        let from = MessageFrom { thread: ThreadId("a".into()), title: None, report: None };
        let sent = mark::marked(&from, "Go.");
        let history = |turns: Vec<Turn>| History::Turns(turns);
        let earlier = turn("t1", &sent, TurnState::Completed);
        assert_eq!(opened(history(vec![earlier.clone()]), Some(&TurnId("t1".into())), &sent), None, "the same words before it are another delivery");
        assert_eq!(opened(history(vec![earlier.clone(), turn("t2", &sent, TurnState::Running)]), Some(&TurnId("t1".into())), &sent), Some(true));
        assert_eq!(opened(history(vec![turn("t2", &sent, TurnState::Completed)]), None, &sent), Some(false), "delivered, and already over");
        assert_eq!(opened(history(vec![turn("t2", "Go.", TurnState::Running)]), None, &sent), None, "the person's own words are not it");
        let other = mark::marked(&MessageFrom { thread: ThreadId("b".into()), title: None, report: None }, "Go.");
        assert_eq!(opened(history(vec![turn("t2", &other, TurnState::Running)]), None, &sent), None, "another sender's are not it");
        assert_eq!(opened(History::Unkept { since: None }, None, &sent), None);
    }

    #[test]
    fn a_report_in_the_same_words_is_not_the_message_and_a_later_item_opens_no_turn() {
        let sender = MessageFrom { thread: ThreadId("a".into()), title: None, report: None };
        let message = mark::marked(&sender, "Done.");
        let report = mark::marked(&MessageFrom { report: Some(TurnEnd::Completed), ..sender.clone() }, "Done.");
        let seen = History::Turns(vec![turn("old", "Other.", TurnState::Completed), turn("new", &report, TurnState::Completed)]);
        assert_eq!(opened(seen, Some(&TurnId("old".into())), &message), None, "a report did not deliver this message");
        let seen = History::Turns(vec![turn("new", &report, TurnState::Running)]);
        assert_eq!(opened(seen, None, &report), Some(true), "the report itself is found");
        let mut persons = turn("new", "The person's first message.", TurnState::Completed);
        persons.items.extend(turn("later", &message, TurnState::Completed).items);
        assert_eq!(opened(History::Turns(vec![persons]), None, &message), None, "a later item did not open this turn");
    }
}
