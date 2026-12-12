//! Claude Code's own subagents, each one item in the turn whose `Agent` call
//! started it. `system/task_started` makes that call's item the subagent's;
//! the subagent's own messages (marked `parent_tool_use_id`) and the task's
//! later frames change it as they arrive, after its turn has ended as well.

use std::collections::HashMap;

use serde_json::Value;

use super::projection::{finish_tool, message_items, tool_item};
use super::wire::Frame;
use crate::harness::TurnOutput;
use crate::{Item, ItemBody, NativeSubagentStatus, keep_subagent_item};

/// Claude Code's tools that start one of its subagents.
pub const AGENT_TOOLS: [&str; 2] = ["Agent", "Task"];

/// One subagent's item, and the turn it is told in.
struct Tracked {
    out: TurnOutput,
    item: Item,
}

/// The subagents of a session's turns, by the tool call that started each.
#[derive(Default)]
pub struct Subagents {
    by_call: HashMap<String, Tracked>,
    /// Each started task's call.
    by_task: HashMap<String, String>,
}

impl Subagents {
    /// The `Agent` call `item` in the turn `out`, which may start a subagent.
    pub fn called(&mut self, call: &str, out: &TurnOutput, item: Item) {
        self.by_call.insert(call.to_owned(), Tracked { out: out.clone(), item });
    }

    /// Takes in what `frame` tells of a subagent, telling its item again;
    /// false for a frame that is not a subagent's.
    pub fn frame(&mut self, frame: &Frame) -> bool {
        let system = frame.kind == "system";
        let task = frame.task_id.as_ref().filter(|_| system).and_then(|task| self.by_task.get(task));
        let call = frame.parent_tool_use_id.as_ref().or(frame.tool_use_id.as_ref().filter(|_| system)).or(task).cloned();
        if let (Some(call), Some(task), Some("task_started")) = (&call, &frame.task_id, frame.subtype.as_deref())
            && self.by_call.contains_key(call)
        {
            self.by_task.insert(task.clone(), call.clone());
        }
        let Some(tracked) = call.and_then(|call| self.by_call.get_mut(&call)) else {
            return frame.parent_tool_use_id.is_some();
        };
        let changed = match (frame.kind.as_str(), frame.subtype.as_deref()) {
            ("system", Some("task_started")) => started(tracked, frame),
            ("system", Some("task_updated")) => ended(tracked, frame.patch["status"].as_str(), None),
            ("system", Some("task_notification")) => {
                let report = frame.summary.as_str().filter(|_| frame.summary_is_report == true);
                ended(tracked, frame.status.as_str(), report)
            }
            ("assistant", _) => said(tracked, &frame.message),
            ("user", _) => results(tracked, &frame.message),
            _ => false,
        };
        if changed {
            tracked.out.revise(tracked.item.clone());
        }
        true
    }

    /// The `Agent` call `call`'s result: a subagent's own report when it ran
    /// in the foreground, or its failure; false when `call` started no subagent.
    pub fn result(&mut self, call: &str, block: &Value, given: &Value) -> bool {
        let Some(tracked) = self.by_call.get_mut(call) else { return false };
        let changed = match &mut tracked.item.body {
            ItemBody::NativeSubagent { status, result, .. } if given["status"] == "completed" => {
                (*status, *result) = (NativeSubagentStatus::Completed, texts(&given["content"]));
                true
            }
            // An end its supplier told first stands; one launched in the background goes on.
            ItemBody::NativeSubagent { status: status @ NativeSubagentStatus::Running, result, .. } if block["is_error"] == true => {
                (*status, *result) = (NativeSubagentStatus::Failed, texts(&block["content"]).or_else(|| block["content"].as_str().map(String::from)));
                true
            }
            ItemBody::NativeSubagent { .. } => false,
            _ => {
                finish_tool(&mut tracked.item, block);
                true
            }
        };
        if changed {
            tracked.item.done = true;
            tracked.out.revise(tracked.item.clone());
        }
        true
    }

    pub fn any_running(&self) -> bool {
        self.by_call.values().any(|t| matches!(&t.item.body, ItemBody::NativeSubagent { status: NativeSubagentStatus::Running, .. }))
    }

    /// The task `task`'s subagent, if it is running.
    pub fn running(&self, task: &str) -> bool {
        self.by_call.values().any(|t| matches!(&t.item.body, ItemBody::NativeSubagent { id, status: NativeSubagentStatus::Running, .. } if id == task))
    }
}

fn started(tracked: &mut Tracked, frame: &Frame) -> bool {
    let Some(task) = &frame.task_id else { return false };
    let task_text = frame.prompt.as_str().or(frame.summary.as_str()).unwrap_or_default();
    tracked.item.body = ItemBody::NativeSubagent { id: task.clone(), task: task_text.into(), status: NativeSubagentStatus::Running, items: Vec::new(), omitted: 0, result: None };
    tracked.item.done = false;
    true
}

/// Its end as the supplier tells it, and its report where one is given.
fn ended(tracked: &mut Tracked, told: Option<&str>, report: Option<&str>) -> bool {
    let ItemBody::NativeSubagent { status, result, .. } = &mut tracked.item.body else { return false };
    let Some(now) = told.and_then(status_of) else { return false };
    *status = now;
    if let Some(report) = report {
        *result = Some(report.to_owned());
    }
    tracked.item.done = true;
    true
}

fn status_of(told: &str) -> Option<NativeSubagentStatus> {
    match told {
        "completed" => Some(NativeSubagentStatus::Completed),
        "failed" => Some(NativeSubagentStatus::Failed),
        "killed" | "stopped" => Some(NativeSubagentStatus::Stopped),
        _ => None,
    }
}

/// Its message's blocks, each an item of its own.
fn said(tracked: &mut Tracked, message: &Value) -> bool {
    let ItemBody::NativeSubagent { items, omitted, .. } = &mut tracked.item.body else { return false };
    for item in message_items(message) {
        keep_subagent_item(items, omitted, item);
    }
    true
}

/// Its tool calls' results.
fn results(tracked: &mut Tracked, message: &Value) -> bool {
    let ItemBody::NativeSubagent { items, omitted, .. } = &mut tracked.item.body else { return false };
    let mut changed = false;
    for block in message["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result") {
        let Some(call) = block["tool_use_id"].as_str() else { continue };
        let Some(mut item) = items.iter().find(|i| i.id.0 == format!("claude-tool-{call}")).cloned() else { continue };
        finish_tool(&mut item, block);
        keep_subagent_item(items, omitted, item);
        changed = true;
    }
    changed
}

fn texts(content: &Value) -> Option<String> {
    let parts: Vec<&str> = content.as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// A subagent's item as history keeps it: its `Agent` call `block`, its
/// task's id, its own messages' items, and how it ended.
pub fn from_history(block: &Value, task: &str, own: Vec<Item>, status: NativeSubagentStatus, result: Option<String>) -> Option<Item> {
    let mut item = tool_item(block)?;
    let (mut items, mut omitted) = (Vec::new(), 0);
    for each in own {
        keep_subagent_item(&mut items, &mut omitted, each);
    }
    let task_text = block["input"]["prompt"].as_str().unwrap_or_default().into();
    item.body = ItemBody::NativeSubagent { id: task.to_owned(), task: task_text, status, items, omitted, result };
    item.done = true;
    Some(item)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;
    use crate::harness::output::Live;
    use crate::{Message, ThreadId, ToolCallStatus};

    fn frame(value: Value) -> Frame {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_call_that_starts_no_subagent_stays_a_tool_call_and_a_subagent_ends_as_its_supplier_says() {
        let (_core, store) = crate::harness::native_store::detached();
        let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store, live.clone(), Arc::default(), ThreadId("claudeCode:t".into()), message).unwrap();
        let shown = |n: usize| live.lock().unwrap().turns[0].items[n].clone();
        let mut subagents = Subagents::default();
        let call = |id: &str| json!({"type":"tool_use","id":id,"name":"Agent","input":{"prompt":"Do it"}});

        subagents.called("toolu_refused", &out, tool_item(&call("toolu_refused")).unwrap());
        let refused = json!({"tool_use_id":"toolu_refused","content":"Not now.","is_error":true});
        assert!(subagents.result("toolu_refused", &refused, &Value::Null));
        assert!(matches!(shown(1).body, ItemBody::ToolCall { status: ToolCallStatus::Failed, .. }), "a refused call is the call it was");
        assert!(!subagents.result("toolu_unknown", &refused, &Value::Null));

        subagents.called("toolu_failing", &out, tool_item(&call("toolu_failing")).unwrap());
        assert!(subagents.frame(&frame(json!({"type":"system","subtype":"task_started","task_id":"t1","tool_use_id":"toolu_failing","prompt":"Do it"}))));
        assert!(subagents.running("t1"));
        assert!(subagents.frame(&frame(json!({"type":"system","subtype":"task_notification","task_id":"t1","status":"pending"}))), "a task frame is the subagent's");
        assert!(subagents.running("t1"), "an end it does not know is no end");
        assert!(subagents.frame(&frame(json!({"type":"system","subtype":"task_updated","task_id":"t1","patch":{"status":"failed"}}))));
        assert!(!subagents.running("t1"));
        assert!(matches!(shown(2).body, ItemBody::NativeSubagent { status: NativeSubagentStatus::Failed, .. }) && shown(2).done);

        assert!(subagents.frame(&frame(json!({"type":"assistant","parent_tool_use_id":"toolu_elsewhere","message":{}}))), "an unknown subagent's message is still not the turn's");
        assert!(!subagents.frame(&frame(json!({"type":"assistant","message":{}}))));
    }

    #[test]
    fn a_foreground_subagent_that_fails_says_so_an_end_told_first_stands_and_a_launch_changes_nothing() {
        let (core, store) = crate::harness::native_store::detached();
        let mut events = core.subscribe();
        let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store, live.clone(), Arc::default(), ThreadId("claudeCode:t".into()), message).unwrap();
        let shown = |n: usize| live.lock().unwrap().turns[0].items[n].clone();
        let mut subagents = Subagents::default();
        for (n, call) in ["toolu_bg", "toolu_fails", "toolu_stopped"].into_iter().enumerate() {
            subagents.called(call, &out, tool_item(&json!({"type":"tool_use","id":call,"name":"Agent","input":{"prompt":"Do it"}})).unwrap());
            subagents.frame(&frame(json!({"type":"system","subtype":"task_started","task_id":format!("t{n}"),"tool_use_id":call})));
        }
        subagents.frame(&frame(json!({"type":"system","subtype":"task_updated","task_id":"t2","patch":{"status":"killed"}})));
        while events.try_recv().is_ok() {}
        assert!(subagents.result("toolu_bg", &json!({"tool_use_id":"toolu_bg","content":[{"type":"text","text":"Launched."}]}), &json!({"status":"async_launched"})));
        assert!(events.try_recv().is_err(), "a subagent launched in the background is told again only when it changes");
        assert!(matches!(shown(1).body, ItemBody::NativeSubagent { status: NativeSubagentStatus::Running, .. }) && !shown(1).done);
        let failed = json!({"tool_use_id":"toolu_fails","content":"It broke.","is_error":true});
        assert!(subagents.result("toolu_fails", &failed, &Value::Null));
        assert!(matches!(shown(2).body, ItemBody::NativeSubagent { status: NativeSubagentStatus::Failed, result: Some(ref r), .. } if r == "It broke.") && shown(2).done);
        let interrupted = json!({"tool_use_id":"toolu_stopped","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}],"is_error":true});
        assert!(subagents.result("toolu_stopped", &interrupted, &Value::Null));
        assert!(matches!(shown(3).body, ItemBody::NativeSubagent { status: NativeSubagentStatus::Stopped, .. }), "stopped as its supplier told first");
    }
}
