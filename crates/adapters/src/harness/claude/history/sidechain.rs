//! A subagent as Claude Code keeps it: its `Agent` call and that call's
//! result in the conversation, the notification of its end when it ran in the
//! background, and its own conversation, `<session>/subagents/agent-<id>.jsonl`,
//! beside `agent-<id>.meta.json`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};

use serde_json::Value;

use crate::harness::claude::projection::{finish_tool, message_items};
use crate::harness::claude::subagents::from_history;
use crate::{Item, NativeSubagentStatus, Turn};

/// What Claude Code keeps of a session's subagents: which call started each,
/// and each one's own files, by its id.
pub struct Kept<'a> {
    pub agent_of: &'a dyn Fn(&str) -> Option<String>,
    /// A subagent's own files, by its id and the call that started it.
    pub read: &'a dyn Fn(&str, &str) -> Option<Sidechain>,
}

/// What a subagent's own files hold: what it said and did, and whether the person stopped it.
pub struct Sidechain {
    pub items: Vec<Item>,
    pub stopped: bool,
}

/// An `Agent` call in the conversation, with what the conversation tells of its subagent.
pub(super) struct Agent {
    /// Its turn and item.
    at: (usize, usize),
    block: Value,
    task: Option<String>,
    status: Option<NativeSubagentStatus>,
    result: Option<String>,
}

impl Agent {
    pub fn new(block: &Value, at: (usize, usize)) -> Agent {
        Agent { at, block: block.clone(), task: None, status: None, result: None }
    }

    /// The call's result `block`, with Claude Code's own account of it, `given`.
    pub fn resulted(&mut self, block: &Value, given: &Value) {
        self.task = given["agentId"].as_str().map(String::from).or(self.task.take());
        if given["status"] == "completed" {
            self.status = Some(NativeSubagentStatus::Completed);
            let parts: Vec<&str> = given["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
            self.result = (!parts.is_empty()).then(|| parts.join("\n"));
        } else if block["is_error"] == true {
            self.status = Some(NativeSubagentStatus::Failed);
        }
    }
}

/// A `<task-notification>` the conversation holds: the call it is of, how its subagent ended, and its report.
pub(super) fn notified(agents: &mut HashMap<String, Agent>, text: &str) {
    let tag = |name: &str| {
        let (open, close) = (format!("<{name}>"), format!("</{name}>"));
        let start = text.find(&open)? + open.len();
        Some(&text[start..start + text[start..].find(&close)?])
    };
    let Some(agent) = tag("tool-use-id").and_then(|call| agents.get_mut(call)) else { return };
    agent.status = match tag("status") {
        Some("completed") => Some(NativeSubagentStatus::Completed),
        Some("killed" | "stopped") => Some(NativeSubagentStatus::Stopped),
        Some("failed") => Some(NativeSubagentStatus::Failed),
        _ => agent.status,
    };
    agent.result = tag("result").map(String::from).or(agent.result.take());
}

/// Each call that started a subagent made its item in `turns`, from what
/// `kept` reads of the subagent by its id.
pub(super) fn place(turns: &mut [Turn], agents: HashMap<String, Agent>, kept: &Kept) {
    for (call, agent) in agents {
        // A stopped subagent's call result names no subagent; its own files name the call.
        let Some(task) = agent.task.clone().or_else(|| (kept.agent_of)(&call)) else { continue };
        let task = &task;
        let own = (kept.read)(task, &call).unwrap_or(Sidechain { items: Vec::new(), stopped: false });
        // Its files say the person stopped it, whatever its call's interrupted result says; with no end kept, it ended with its process.
        let status = if own.stopped { NativeSubagentStatus::Stopped } else { agent.status.unwrap_or(NativeSubagentStatus::Failed) };
        if let Some(item) = from_history(&agent.block, task, own.items, status, agent.result)
            && let Some(slot) = turns.get_mut(agent.at.0).and_then(|t| t.items.get_mut(agent.at.1))
        {
            *slot = item;
        }
    }
}

/// A subagent's conversation rows as items: each message's blocks, each tool call finished by its result.
pub fn items(reader: impl BufRead) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for line in reader.lines().map_while(std::result::Result::ok) {
        let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
        match row["type"].as_str() {
            Some("assistant") => items.extend(message_items(&row["message"])),
            Some("user") => {
                for block in row["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result") {
                    let id = format!("claude-tool-{}", block["tool_use_id"].as_str().unwrap_or_default());
                    if let Some(item) = items.iter_mut().find(|i| i.id.0 == id) {
                        finish_tool(item, block);
                    }
                }
            }
            _ => {}
        }
    }
    items
}

/// The subagent each call started, from the `agent-<id>.meta.json` files `names` lists, which `open` opens.
pub fn calls(names: Vec<String>, open: impl Fn(&str) -> std::io::Result<std::fs::File>) -> HashMap<String, String> {
    let mut calls = HashMap::new();
    for name in names {
        let Some(agent) = name.strip_prefix("agent-").and_then(|n| n.strip_suffix(".meta.json")) else { continue };
        let mut meta = String::new();
        if open(&name).is_ok_and(|mut f| f.read_to_string(&mut meta).is_ok())
            && let Some(call) = serde_json::from_str::<Value>(&meta).ok().and_then(|m| m["toolUseId"].as_str().map(String::from))
        {
            calls.insert(call, agent.to_owned());
        }
    }
    calls
}

/// The call that started the subagent `agent`, as its own files in the folder `open` opens say.
pub fn call_of(agent: &str, open: impl Fn(&str) -> std::io::Result<std::fs::File>) -> Option<String> {
    let mut meta = String::new();
    open(&format!("agent-{agent}.meta.json")).ok()?.read_to_string(&mut meta).ok()?;
    serde_json::from_str::<Value>(&meta).ok()?["toolUseId"].as_str().map(String::from)
}

/// The subagent `agent`'s files in the session's folder, which `open` opens by name.
pub fn read(agent: &str, open: impl Fn(&str) -> std::io::Result<std::fs::File>) -> Option<Sidechain> {
    if agent.is_empty() || !agent.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let said = open(&format!("agent-{agent}.jsonl")).ok().map(|f| items(BufReader::new(f)));
    let mut meta = String::new();
    let stopped = open(&format!("agent-{agent}.meta.json")).is_ok_and(|mut f| f.read_to_string(&mut meta).is_ok())
        && serde_json::from_str::<Value>(&meta).is_ok_and(|m| m["stoppedByUser"] == true);
    // One stopped before it said anything has no conversation of its own yet.
    (said.is_some() || stopped).then(|| Sidechain { items: said.unwrap_or_default(), stopped })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_notification_tells_how_its_subagent_ended_and_an_unknown_end_changes_nothing() {
        let call = json!({"type":"tool_use","id":"toolu_a","name":"Agent","input":{"prompt":"Do it"}});
        let mut agents = HashMap::from([("toolu_a".to_owned(), Agent::new(&call, (0, 1)))]);
        let told = |status: &str| format!("<task-notification>\n<tool-use-id>toolu_a</tool-use-id>\n<status>{status}</status>\n</task-notification>");
        for (status, now) in [("killed", NativeSubagentStatus::Stopped), ("failed", NativeSubagentStatus::Failed), ("pending", NativeSubagentStatus::Failed)] {
            notified(&mut agents, &told(status));
            assert_eq!(agents["toolu_a"].status, Some(now), "{status}");
        }
        notified(&mut agents, "<task-notification><tool-use-id>toolu_other</tool-use-id></task-notification>");
    }

    fn file(text: &str) -> std::io::Result<std::fs::File> {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::write(&path, text)?;
        let opened = std::fs::File::open(&path);
        std::fs::remove_file(path)?;
        opened
    }

    /// A subagent stopped before it said anything, its files say, is stopped;
    /// with neither of its files there is nothing to read.
    #[test]
    fn a_subagent_stopped_before_it_said_anything_is_read_as_stopped() {
        let stopped = read("abc", |name| if name.ends_with(".meta.json") { file(r#"{"stoppedByUser":true}"#) } else { Err(std::io::Error::other("none")) }).unwrap();
        assert!(stopped.stopped && stopped.items.is_empty());
        assert!(read("abc", |_| Err(std::io::Error::other("none"))).is_none());
    }

    /// A result for a call its conversation never made, a meta file that names
    /// no call, and a call whose turn is not there change nothing.
    #[test]
    fn what_names_nothing_its_conversation_holds_changes_nothing() {
        let said = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_none","content":"ok"}]}});
        assert!(items(said.to_string().as_bytes()).is_empty());
        let calls = calls(vec!["agent-abc.meta.json".into(), "agent-def.meta.json".into(), "notes.txt".into()], |name| file(if name.contains("abc") { "not json" } else { "{}" }));
        assert!(calls.is_empty());
        let call = json!({"type":"tool_use","id":"toolu_a","name":"Agent","input":{"prompt":"Do it"}});
        let mut agent = Agent::new(&call, (3, 1));
        agent.task = Some("abc".into());
        let kept = Kept { agent_of: &|_| None, read: &|_, _| None };
        let mut turns: Vec<Turn> = Vec::new();
        place(&mut turns, HashMap::from([("toolu_a".to_owned(), agent)]), &kept);
        assert!(turns.is_empty());
    }

    #[test]
    fn a_subagent_id_that_could_name_another_file_is_not_read() {
        let opened = std::cell::Cell::new(false);
        assert!(read("../a", |_| {
            opened.set(true);
            Err(std::io::Error::other("not opened"))
        })
        .is_none());
        assert!(!opened.get());
    }
}
