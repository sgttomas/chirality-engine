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
/// `sidechain` reads of the subagent by its id. A subagent whose end is not
/// kept ended with the process that ran it, unless the person stopped it.
pub(super) fn place(turns: &mut [Turn], agents: HashMap<String, Agent>, sidechain: &dyn Fn(&str) -> Option<Sidechain>) {
    for agent in agents.into_values() {
        let Some(task) = &agent.task else { continue };
        let own = sidechain(task).unwrap_or(Sidechain { items: Vec::new(), stopped: false });
        let fallback = if own.stopped { NativeSubagentStatus::Stopped } else { NativeSubagentStatus::Failed };
        let status = agent.status.unwrap_or(fallback);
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

/// The subagent `agent`'s files in the session's folder, which `open` opens by name.
pub fn read(agent: &str, open: impl Fn(&str) -> std::io::Result<std::fs::File>) -> Option<Sidechain> {
    if agent.is_empty() || !agent.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let items = items(BufReader::new(open(&format!("agent-{agent}.jsonl")).ok()?));
    let mut meta = String::new();
    let stopped = open(&format!("agent-{agent}.meta.json")).is_ok_and(|mut f| f.read_to_string(&mut meta).is_ok())
        && serde_json::from_str::<Value>(&meta).is_ok_and(|m| m["stoppedByUser"] == true);
    Some(Sidechain { items, stopped })
}
