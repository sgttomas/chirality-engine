//! What the engine produces from recorded transcripts, written as JSON for the
//! interface package's tests (`packages/ui`): the snapshot before, every event, the snapshot
//! after, each thread view the scenario read with the number of events
//! before it, the workflows the engine finds in the scenario's project, and each one's
//! instructions as the engine reads them. Claude Code's and Antigravity's come from
//! their recorded interface flows (`conformance::interface`), and Antigravity's
//! subagent and Claude Code's from their recorded frames (`native_subagents`,
//! `claude_subagents`). `interface_data` checks
//! the committed files still match, for every harness; `CHIRALITY_EXPORT=1` writes them again.

mod patches;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::api::{Event, ThreadId, ThreadSummary, ThreadView};

use super::harness::{Tape, replayed};
use super::scenarios;

fn out_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/ui/src/testing/engine-data")
}

/// Times the engine stamped during this run (not recorded ones) become one fixed time.
pub(super) fn fix_times(value: &mut Value, since: i64) {
    match value {
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if key == "updatedAt" && v.as_i64().is_some_and(|t| t >= since) {
                    *v = json!(1_795_000_000);
                } else {
                    fix_times(v, since);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| fix_times(v, since)),
        _ => {}
    }
}

/// A clock tick alone can make the store announce a summary again, even
/// with another thread's item in between. Both times become one in the export.
fn clock_only_update(event: &Event, latest: &mut HashMap<ThreadId, ThreadSummary>, since: i64) -> bool {
    if let Event::ThreadRemoved { thread } = event {
        latest.remove(thread);
    }
    let Event::Thread { thread } = event else { return false };
    let Some(mut previous) = latest.insert(thread.id.clone(), thread.clone()) else { return false };
    let prior_time = previous.updated_at;
    previous.updated_at = thread.updated_at;
    prior_time != thread.updated_at && prior_time >= since && thread.updated_at >= since && previous == *thread
}

/// Consecutive summaries of one thread with no read between them become the
/// last. Each replaces the one before it whole, and whether the engine sends
/// one or two for a turn's start depends only on whether Codex's answer or its
/// notification is handled first.
pub(super) fn collapse(events: Vec<Event>, reads: Vec<(usize, ThreadView)>, since: i64) -> (Vec<Event>, Vec<(usize, ThreadView)>) {
    let mut kept: Vec<Event> = Vec::new();
    let mut latest = HashMap::new();
    let mut last_read = 0;
    // kept.len() after the first i events.
    let mut count = vec![0];
    for (i, event) in events.into_iter().enumerate() {
        if reads.iter().any(|(at, _)| *at == i) {
            last_read = kept.len();
        }
        if !clock_only_update(&event, &mut latest, since) {
            let same_thread = matches!((kept[last_read..].last(), &event), (Some(Event::Thread { thread: a }), Event::Thread { thread: b }) if a.id == b.id);
            if same_thread {
                *kept.last_mut().unwrap() = event;
            } else {
                kept.push(event);
            }
        }
        count.push(kept.len());
    }
    let reads = reads.into_iter().map(|(at, view)| (count[at], view)).collect();
    (kept, reads)
}

/// Consecutive removals with no read between them are put in thread order: a
/// thread archived with its subagents is removed once Codex answers, and each
/// subagent when Codex's notice of it is handled, in either order.
fn order_removals(events: &mut [Event], reads: &[(usize, ThreadView)]) {
    let removed = |e: &Event| matches!(e, Event::ThreadRemoved { .. });
    let mut start = 0;
    while start < events.len() {
        let mut end = start;
        while end < events.len() && removed(&events[end]) && (end == start || !reads.iter().any(|(at, _)| *at == end)) {
            end += 1;
        }
        events[start..end].sort_by_key(|e| match e {
            Event::ThreadRemoved { thread } => thread.0.clone(),
            _ => String::new(),
        });
        start = end.max(start + 1);
    }
}

/// The data's own numbering: the snapshot before is 0, each event one more,
/// the snapshot after the last, a read the events before it. The engine's own
/// numbers count the start-up events too and skip what `collapse` merged.
pub(super) fn number(value: &mut Value) {
    let count = value["events"].as_array().map_or(0, Vec::len);
    value["before"]["seq"] = json!(0);
    value["after"]["seq"] = json!(count);
    for read in value["reads"].as_array_mut().into_iter().flatten() {
        read["view"]["seq"] = read["afterEvents"].clone();
    }
}

async fn capture(name: &str) -> Value {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 - 5;
    let (data, root, projects) = replayed(name, async |ctx| {
        let before = ctx.engine.snapshot();
        ctx.tape = Some(Mutex::new(Tape { rx: ctx.engine.subscribe(), events: Vec::new(), reads: Vec::new() }));
        match name {
            "text_turn" => scenarios::text_turn(ctx).await,
            "workflow_turn" => scenarios::workflow_turn(ctx).await,
            "command_approved" => scenarios::command_approved(ctx).await,
            "file_change" => scenarios::file_change(ctx).await,
            "patch_operations" => scenarios::patch_operations(ctx).await,
            "question" => scenarios::question(ctx).await,
            "interrupt" => scenarios::interrupt(ctx).await,
            "fork" => scenarios::fork(ctx).await,
            "app_tool" => scenarios::app_tool(ctx).await,
            "subagent" => scenarios::subagent(ctx).await,
            "assignment" => scenarios::assignment(ctx).await,
            "thread_refs" => scenarios::thread_refs(ctx).await,
            "assignment_read" => scenarios::assignment_read(ctx).await,
            other => panic!("no scenario {other}"),
        }
        let after = ctx.engine.snapshot();
        let mut tape = ctx.tape.take().unwrap().into_inner().unwrap();
        tape.drain();
        let (mut events, reads) = collapse(tape.events, tape.reads, since);
        order_removals(&mut events, &reads);
        let reads: Vec<Value> = reads.iter().map(|(at, view)| json!({ "afterEvents": at, "view": view })).collect();
        let root = ctx.run.root.display().to_string();
        // Project ids are derived from the run's folder; name them by position instead.
        let projects: Vec<String> = after.projects.iter().map(|p| p.id.0.clone()).collect();
        let mut workflows = Vec::new();
        let mut instructions = serde_json::Map::new();
        for project in &after.projects {
            // The project's own, not a Library edition a run may name.
            for workflow in ctx.engine.workflows(&project.id).await.unwrap().into_iter().filter(|w| w.source == "project") {
                // The listed workflow and the text are what one read returns, so the interface's replay
                // builds each `WorkflowDocument` from them.
                let doc = ctx.engine.read_workflow(&project.id, &workflow.id).await.unwrap();
                assert_eq!(doc.workflow, workflow);
                instructions.insert(workflow.id.0.clone(), json!(doc.body));
                workflows.push(workflow);
            }
        }
        let data = json!({ "before": before, "events": events, "after": after, "reads": reads, "workflows": workflows, "instructions": instructions });
        (data, root, projects)
    })
    .await;
    // The run's temporary folder becomes a fixed one, so the files are stable.
    let mut text = serde_json::to_string(&data).unwrap().replace(&root, "/work/run");
    for (i, id) in projects.iter().enumerate() {
        text = text.replace(&format!("\"{id}\""), &format!("\"project-{}\"", i + 1));
    }
    let mut value: Value = serde_json::from_str(&text).unwrap();
    fix_times(&mut value, since);
    // In the engine's order again, now that the times are fixed: which second a thread's last change
    // fell in is not the scenario's.
    for snapshot in ["before", "after"] {
        if let Some(Value::Array(threads)) = value.get_mut(snapshot).and_then(|s| s.get_mut("threads")) {
            threads.sort_by(|a, b| b["updatedAt"].as_i64().cmp(&a["updatedAt"].as_i64()).then_with(|| a["id"].as_str().cmp(&b["id"].as_str())));
        }
    }
    number(&mut value);
    value
}

const SCENARIOS: [&str; 13] = ["text_turn", "workflow_turn", "command_approved", "file_change", "patch_operations", "question", "interrupt", "fork", "app_tool", "subagent", "assignment", "thread_refs", "assignment_read"];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interface_data() {
    let write = std::env::var_os("CHIRALITY_EXPORT").is_some();
    std::fs::create_dir_all(out_dir()).unwrap();
    for name in SCENARIOS {
        let data = serde_json::to_string_pretty(&capture(name).await).unwrap() + "\n";
        let path = out_dir().join(format!("{name}.json"));
        if write {
            std::fs::write(&path, data).unwrap();
        } else {
            same_as_committed(&path, &data);
        }
    }
    // Claude Code's and Antigravity's flows, and each harness's recorded subagents.
    #[cfg(unix)]
    {
        use super::conformance::interface;
        let mut written = Vec::new();
        for harness in [crate::api::Harness::ClaudeCode, crate::api::Harness::Antigravity] {
            for flow in interface::exports(harness) {
                written.push((interface::data(harness, &flow).await, interface::data_path(&flow)));
            }
        }
        for harness in crate::Harness::ALL {
            for (name, data) in super::conformance::lifecycle::data(harness).await {
                written.push((data, out_dir().join(format!("{name}.json"))));
            }
        }
        written.push((super::conformance::pairs::assignment_data().await, out_dir().join("assignment_cross_harness.json")));
        written.push((super::native_subagents::interface_data().await, out_dir().join("antigravity_subagent.json")));
        for name in super::claude_subagents::interface_names() {
            written.push((super::claude_subagents::interface_data(&name).await, out_dir().join(format!("{name}.json"))));
        }
        for (data, path) in written {
            if write {
                std::fs::write(&path, data).unwrap();
            } else {
                same_as_committed(&path, &data);
            }
        }
    }
}

/// Fails unless `data` is the committed file at `path`, naming the first place
/// they differ; what was produced is left in the temporary folder under the file's name.
fn same_as_committed(path: &std::path::Path, data: &str) {
    let committed = std::fs::read_to_string(path).unwrap_or_default();
    if committed == data {
        return;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let produced = std::env::temp_dir().join(format!("interface-data-{name}"));
    let _ = std::fs::write(&produced, data);
    let parse = |text: &str| serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
    let (at, was, now) = first_difference(&parse(&committed), &parse(data), String::new()).unwrap_or_else(|| ("(the text, not its JSON)".into(), String::new(), String::new()));
    panic!("{name} is out of date at {at}: committed {was}, produced {now} (written to {}): CHIRALITY_EXPORT=1 cargo test -p chirality-engine interface_data", produced.display());
}

/// The first place `a` and `b` differ, as a JSON path, with each one's value there, cut short.
fn first_difference(a: &Value, b: &Value, at: String) -> Option<(String, String, String)> {
    let short = |v: Option<&Value>| {
        let text = v.map_or_else(|| "nothing".to_string(), Value::to_string);
        if text.chars().count() > 120 { format!("{}…", text.chars().take(120).collect::<String>()) } else { text }
    };
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            keys.into_iter().find_map(|k| {
                let at = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => first_difference(p, q, at),
                    (p, q) => Some((at, short(p), short(q))),
                }
            })
        }
        (Value::Array(x), Value::Array(y)) => (0..x.len().max(y.len())).find_map(|i| match (x.get(i), y.get(i)) {
            (Some(p), Some(q)) => first_difference(p, q, format!("{at}[{i}]")),
            (p, q) => Some((format!("{at}[{i}]"), short(p), short(q))),
        }),
        _ if a == b => None,
        _ => Some((if at.is_empty() { "the whole".into() } else { at }, short(Some(a)), short(Some(b)))),
    }
}

#[test]
fn a_difference_is_named_by_its_path_and_both_values() {
    let committed = json!({"events": [{"thread": {"assignedBy": "a"}}, {"x": 1}], "after": {}});
    let produced = json!({"events": [{"thread": {"assignedBy": null}}, {"x": 1}], "after": {}});
    assert_eq!(first_difference(&committed, &produced, String::new()), Some(("events[0].thread.assignedBy".into(), "\"a\"".into(), "null".into())));
    let longer = json!({"events": [1, 2]});
    assert_eq!(first_difference(&json!({"events": [1]}), &longer, String::new()), Some(("events[1]".into(), "nothing".into(), "2".into())));
    assert_eq!(first_difference(&longer, &longer, String::new()), None);
    let long = json!("x".repeat(500));
    assert!(first_difference(&long, &json!(1), String::new()).unwrap().1.ends_with('…'));
}

#[test]
fn clock_tick_during_message_delivery_keeps_the_item_and_read_position() {
    use crate::api::{Harness, Item, ItemBody, ItemId, ProjectId, ThreadStatus, ThreadTool, ToolCallStatus, TurnId};

    let worker = ThreadSummary {
        id: ThreadId("worker".into()), project: ProjectId("site".into()), title: Some("Piles".into()),
        status: ThreadStatus::Working, unread: true, updated_at: 100,
        assigned_by: Some(ThreadId("lead".into())), forked_from: None, subagent: None,
        settings: None, harness: Harness::Codex,
    };
    let working = Event::Thread { thread: worker.clone() };
    let message = ItemBody::ThreadTool { tool: ThreadTool::Message, thread: Some(worker.id.clone()), text: Some("One more look.".into()), status: ToolCallStatus::Completed };
    let item = Event::Item {
        thread: ThreadId("lead".into()), turn: TurnId("turn".into()),
        item: Item { id: ItemId("message".into()), body: message, done: true },
    };
    let tick = Event::Thread { thread: ThreadSummary { updated_at: 101, ..worker.clone() } };
    let idle = Event::Thread { thread: ThreadSummary { status: ThreadStatus::Idle, updated_at: 102, ..worker.clone() } };
    let read = ThreadView { summary: worker, turns: vec![], seq: 3 };
    let (events, reads) = collapse(vec![working.clone(), item.clone(), tick, idle.clone()], vec![(3, read.clone())], 100);
    assert_eq!(events, [working, item, idle]);
    assert_eq!(reads, [(2, read)]);
}
