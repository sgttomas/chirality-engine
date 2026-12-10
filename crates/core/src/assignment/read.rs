//! `read`: another thread as its agent can take it in, from its supplier's
//! turns through the harness port a page at a time, newest first, until the
//! answer is full, without waking that thread or queuing anything there;
//! nothing is kept.
//!
//! The answer starts with the thread's title, project, status and last error;
//! then its items newest first. Every text in it is cut to a size, and the
//! whole to about 16 KB: the first item of an answer is cut further until it
//! fits, so every answer shows something or ends. `before` (a cursor an answer
//! gives) goes on from where that answer stopped: from a turn and an item in
//! it, found however many turns have come since.

use std::future::Future;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::NAMESPACE;
use super::tools::status_word;
use crate::Engine;
use crate::api::*;
use crate::ports::TurnsPage;

/// The most an answer holds, in bytes of JSON.
pub const ANSWER_LIMIT: usize = 16 * 1024;
const DEFAULT_ITEMS: usize = 20;
const MOST_ITEMS: usize = 100;
/// The longest `before` taken: longer than any a read gives.
const MOST_CURSOR: usize = 1024;
/// How many of the supplier's pages one read looks through at most, from
/// the turn its cursor names: those before it, read to find it, are not
/// counted, so every answer that says there is more goes further.
const MOST_PAGES: usize = 20;

/// How much of each kind of text an item keeps, in characters, and how many files a change lists.
#[derive(Clone, Copy, PartialEq)]
struct Limits {
    text: usize,
    output: usize,
    name: usize,
    paths: usize,
}

const FULL: Limits = Limits { text: 2000, output: 600, name: 200, paths: 20 };
const LEAST: Limits = Limits { text: 16, output: 16, name: 16, paths: 1 };

impl Limits {
    fn halved(self) -> Limits {
        let half = |n: usize, least: usize| (n / 2).max(least);
        Limits { text: half(self.text, LEAST.text), output: half(self.output, LEAST.output), name: half(self.name, LEAST.name), paths: half(self.paths, LEAST.paths) }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) enum View {
    /// Messages in, and the agent's final replies.
    #[default]
    Messages,
    /// The work as well: commands, file changes and tool calls.
    Activity,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadArgs {
    pub thread: String,
    #[serde(default)]
    pub view: View,
    /// The cursor an earlier answer gave.
    pub before: Option<String>,
    /// How many items at most.
    pub limit: Option<usize>,
}

/// Where an answer stopped: the items of `turn` before `item` (the whole turn
/// when none), then the older turns, reading the supplier's pages from `page`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    page: Option<String>,
    turn: Option<String>,
    item: usize,
}

/// What the answer starts with.
pub(super) struct Header {
    pub thread: ThreadId,
    pub title: Option<String>,
    pub project: Option<String>,
    pub status: ThreadStatus,
    pub error: Option<String>,
}

/// Another thread, as `caller`'s agent reads it.
pub(super) async fn read(engine: &Engine, caller: &ThreadId, args: ReadArgs) -> std::result::Result<Value, String> {
    let target = ThreadId(args.thread.clone());
    if &target == caller {
        return Err("That is this thread.".into());
    }
    let summary = engine.core().store.summary(&target).ok_or_else(|| EngineError::NotFound { what: format!("thread {}", target.0) }.to_string())?;
    let adapter = engine.adapter(summary.harness);
    let pages = |page: Option<String>| {
        let (adapter, target) = (adapter.clone(), target.clone());
        async move { adapter.turns(&target, page).await.map_err(|e| e.to_string()) }
    };
    // The newest page, read once: the latest turn's failure is in it.
    let mut newest = Some(pages(None).await?);
    let project = engine.core().store.projects().into_iter().find(|p| p.id == summary.project).map(|p| p.name);
    // The failure the engine saw, or else the latest turn's, if it failed.
    let error = match &summary.status {
        ThreadStatus::Failed { message } => Some(message.clone()),
        _ => newest.as_ref().and_then(|p| p.turns.first()).and_then(|t| match &t.state {
            TurnState::Failed { message } => Some(message.clone()),
            _ => None,
        }),
    };
    let header = Header { thread: target.clone(), title: summary.title, project, status: summary.status, error };
    let fetch = |page: Option<String>| {
        let had = if page.is_none() { newest.take() } else { None };
        async move {
            match had {
                Some(newest) => Ok(newest),
                None => pages(page).await,
            }
        }
    };
    answer(header, &args, fetch).await
}

/// `text`, cut to `limit` characters, with the cut said.
fn cut(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_string();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{kept}… [cut: {} more characters]", count - limit)
}

fn turn_word(state: &TurnState) -> &'static str {
    match state {
        TurnState::Running => "running",
        TurnState::Completed => "completed",
        TurnState::Interrupted => "stopped",
        TurnState::Failed { .. } => "failed",
    }
}

fn tool_status(status: ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Running => "inProgress",
        ToolCallStatus::Completed => "completed",
        ToolCallStatus::Failed => "failed",
    }
}

fn work_word(status: WorkStatus) -> &'static str {
    match status {
        WorkStatus::Running => "inProgress",
        WorkStatus::Completed => "completed",
        WorkStatus::Failed => "failed",
        WorkStatus::Declined => "declined",
    }
}

/// A turn's items as the reader gets them, each built when asked for, by its place in the turn (a
/// failed turn's failure after its last item).
struct TurnItems<'a> {
    turn: &'a Turn,
    view: View,
    /// A completed turn's final reply: its last message that is not commentary.
    reply: Option<usize>,
    /// Its latest message.
    latest: Option<usize>,
}

impl<'a> TurnItems<'a> {
    fn new(turn: &'a Turn, view: View) -> Self {
        let latest = turn.items.iter().rposition(|item| matches!(item.body, ItemBody::AgentMessage { .. }));
        let not_commentary = |item: &Item| matches!(item.body, ItemBody::AgentMessage { phase, .. } if phase != Some(MessagePhase::Commentary));
        let reply = if turn.state == TurnState::Completed { turn.items.iter().rposition(not_commentary) } else { None };
        TurnItems { turn, view, reply, latest }
    }

    /// The places, newest first.
    fn places(&self) -> impl Iterator<Item = usize> + use<> {
        (0..=self.turn.items.len()).rev()
    }

    fn entry(&self, i: usize, at: Limits) -> Option<Value> {
        let activity = self.view == View::Activity;
        let Some(item) = self.turn.items.get(i) else {
            return match &self.turn.state {
                TurnState::Failed { message } => Some(json!({ "kind": "turnFailed", "text": cut(message, at.output) })),
                _ => None,
            };
        };
        Some(match &item.body {
            ItemBody::AgentMessage { text, .. } if Some(i) == self.reply => json!({ "kind": "reply", "text": cut(text, at.text) }),
            // The latest word of a turn with no final reply: how that turn stands says what it is.
            ItemBody::AgentMessage { text, phase } if self.reply.is_none() && Some(i) == self.latest => {
                json!({ "kind": "update", "turn": turn_word(&self.turn.state), "phase": phase, "text": cut(text, at.text) })
            }
            ItemBody::AgentMessage { text, phase } if activity => json!({ "kind": "message", "phase": phase, "text": cut(text, at.text) }),
            ItemBody::Command { command, output, exit_code, status, .. } if activity => json!({
                "kind": "command",
                "command": cut(command, at.output),
                "status": status.map(work_word),
                "exitCode": exit_code,
                "output": cut(output, at.output),
            }),
            ItemBody::FileChange { files, status } if activity => {
                let shown: Vec<String> = files.iter().take(at.paths).map(|f| cut(&f.path.display().to_string(), at.name)).collect();
                json!({ "kind": "fileChange", "status": status.map(work_word), "files": shown, "moreFiles": files.len() - shown.len() })
            }
            body => other(body, activity, at)?,
        })
    }
}

/// Any other item, from its body: messages in always, the work in the activity view.
fn other(body: &ItemBody, activity: bool, at: Limits) -> Option<Value> {
    Some(match body {
        ItemBody::UserMessage { text, from: Some(from), .. } => {
            let kind = if from.report.is_some() { "report" } else { "message" };
            json!({ "kind": kind, "from": { "thread": cut(&from.thread.0, at.name), "title": from.title.as_deref().map(|t| cut(t, at.name)) }, "text": cut(text, at.text) })
        }
        ItemBody::UserMessage { text, .. } => json!({ "kind": "person", "text": cut(text, at.text) }),
        _ if !activity => return None,
        ItemBody::ToolCall { server, tool, arguments, status, result, .. } => {
            let name = server.as_ref().map_or_else(|| tool.clone(), |s| format!("{s}.{tool}"));
            json!({
                "kind": "tool",
                "name": cut(&name, at.name),
                "arguments": cut(arguments, at.output),
                "status": tool_status(*status),
                "result": result.as_deref().map(|r| cut(r, at.output)),
            })
        }
        ItemBody::ThreadTool { tool, thread, text, status } => json!({
            "kind": "tool",
            "name": format!("{NAMESPACE}.{}", serde_json::to_value(tool).ok()?.as_str()?),
            "thread": thread.as_ref().map(|t| cut(&t.0, at.name)),
            "text": text.as_deref().map(|t| cut(t, at.text)),
            "status": tool_status(*status),
        }),
        ItemBody::SubagentTool { tool, status, .. } => json!({ "kind": "tool", "name": serde_json::to_value(tool).ok()?, "status": tool_status(*status) }),
        ItemBody::Subagent { thread, path, activity } => json!({ "kind": "subagent", "thread": cut(&thread.0, at.name), "path": cut(path, at.name), "activity": serde_json::to_value(activity).ok()? }),
        ItemBody::WebSearch { query } => json!({ "kind": "webSearch", "query": cut(query, at.output) }),
        ItemBody::Error { message } => json!({ "kind": "error", "text": cut(message, at.output) }),
        _ => return None,
    })
}

fn size(value: &Value) -> usize {
    value.to_string().len() + 1
}

/// The first item of an answer, cut further until it fits in `room` (or, if it cannot, said to be too large).
fn fit(items: &TurnItems, at: usize, mut value: Value, room: usize) -> Value {
    let mut limits = FULL;
    while size(&value) > room && limits != LEAST {
        limits = limits.halved();
        value = items.entry(at, limits).unwrap_or(value);
    }
    if size(&value) > room { json!({ "kind": value["kind"].clone(), "text": "[too large to show]" }) } else { value }
}

/// The answer to a read: `header`, then items from the pages `fetch` gives
/// (the supplier's turns newest first, and the page after).
pub(super) async fn answer<F, Fut>(header: Header, args: &ReadArgs, mut fetch: F) -> std::result::Result<Value, String>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = std::result::Result<TurnsPage, String>>,
{
    let refused = || "`before` is not one a read gave.".to_string();
    let start: Cursor = match &args.before {
        Some(text) if text.len() <= MOST_CURSOR => serde_json::from_str(text).map_err(|_| refused())?,
        Some(_) => return Err(refused()),
        None => Cursor::default(),
    };
    let answer = json!({
        "thread": cut(&header.thread.0, FULL.name),
        "title": header.title.as_deref().map(|t| cut(t, FULL.name)),
        "project": header.project.as_deref().map(|t| cut(t, FULL.name)),
        "status": status_word(&header.status),
        "error": header.error.as_deref().map(|e| cut(e, FULL.output)),
        "items": [],
        "more": false,
    });
    let limit = args.limit.unwrap_or(DEFAULT_ITEMS).clamp(1, MOST_ITEMS);
    // Room for the cursor, escaped.
    let mut used = size(&answer) + 2 * MOST_CURSOR;
    let mut shown: Vec<Value> = Vec::new();
    let finish = |mut answer: Value, shown: Vec<Value>, cursor: Option<Cursor>| {
        if let Some(mut cursor) = cursor {
            // The supplier's own page too long to give back: the turn named is found from the newest.
            if serde_json::to_string(&cursor).unwrap_or_default().len() > MOST_CURSOR {
                cursor.page = None;
            }
            // A turn id too long to give back ends the answer where it stops.
            let cursor = serde_json::to_string(&cursor).unwrap_or_default();
            if cursor.len() <= MOST_CURSOR {
                answer["more"] = json!(true);
                answer["before"] = json!(cursor);
            }
        }
        answer["items"] = Value::Array(shown);
        answer
    };
    // Going on from a cursor: the turns newer than its own were shown already (however many came
    // since, on however many pages), and of its own, the items before its place.
    let mut page = start.page;
    let mut anchor = start.turn.map(|turn| (turn, start.item));
    // The last turn read whole, and the page it is on.
    let mut last: Option<(Option<String>, String)> = None;
    let mut counted = 0;
    while counted < MOST_PAGES {
        let TurnsPage { turns, next } = fetch(page.clone()).await?;
        let empty = turns.is_empty();
        for turn in super::shaped(turns) {
            let before = match &anchor {
                Some((t, item)) if *t == turn.id.0 => {
                    let item = *item;
                    if item > turn.items.len() + 1 {
                        return Err(refused());
                    }
                    anchor = None;
                    Some(item)
                }
                Some(_) => continue,
                None => None,
            };
            let items = TurnItems::new(&turn, args.view);
            for at in items.places().filter(|at| before.is_none_or(|b| *at < b)) {
                let Some(value) = items.entry(at, FULL) else { continue };
                if shown.len() == limit || !shown.is_empty() && used + size(&value) > ANSWER_LIMIT {
                    let cursor = Cursor { page: page.clone(), turn: Some(turn.id.0.clone()), item: at + 1 };
                    return Ok(finish(answer, shown, Some(cursor)));
                }
                // The first item is cut until it fits, so every answer shows something or ends.
                let value = if shown.is_empty() { fit(&items, at, value, ANSWER_LIMIT.saturating_sub(used)) } else { value };
                used += size(&value);
                shown.push(value);
            }
            last = Some((page.clone(), turn.id.0.clone()));
        }
        counted += usize::from(anchor.is_none());
        match next {
            Some(next) if !empty => page = Some(next),
            _ if anchor.is_some() => return Err("The turn `before` names is no longer in the thread.".into()),
            _ => return Ok(finish(answer, shown, None)),
        }
    }
    // As many pages as one read looks through after the cursor's turn: the next goes on after the last turn read.
    let cursor = last.map(|(page, turn)| Cursor { page, turn: Some(turn), item: 0 });
    Ok(finish(answer, shown, cursor))
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
