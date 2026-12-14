//! Scenarios, each run the same way live (recording) and in replay, and each
//! asserting on the engine's snapshot and events.

use serde_json::json;

use super::apptools::{CHECK, NAMESPACE, PLOT, SERVED, WAIT};
use super::harness::{Ctx, library, settings, text};
use super::stub::{calls, hangs, patch_call, question_call, says, shell_call, tool_call};
use crate::Reach;
use crate::api::*;

pub use super::assignments::{assignment, assignment_access, assignment_exchange, assignment_person, assignment_projects, assignment_waits};
pub use super::history::unkept_thread;
pub use super::peers::{assignment_read, assignment_untooled, thread_refs};
pub use super::subagents::{subagent, subagent_message, subagent_stop, subagent_tools};

async fn project(ctx: &Ctx) -> Project {
    ctx.engine.add_project(ctx.run.project()).await.expect("the project is added")
}

async fn turns(ctx: &Ctx, thread: &ThreadId) -> Vec<Turn> {
    ctx.read_thread(thread).await.turns
}

fn agent_text(turn: &Turn) -> String {
    turn.items.iter().filter_map(|i| match &i.body {
        ItemBody::AgentMessage { text, .. } => Some(text.clone()),
        _ => None,
    }).collect::<Vec<_>>().join("\n")
}

fn status(ctx: &Ctx, thread: &ThreadId) -> ThreadSummary {
    ctx.engine.snapshot().threads.into_iter().find(|t| &t.id == thread).expect("the thread is in the snapshot")
}

/// A thread with one finished turn saying `key`'s text.
async fn one_turn(ctx: &mut Ctx, project: &Project, key: &str, reply: &str, access: Access) -> (ThreadId, TurnId) {
    ctx.script(key, says(key, reply));
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text(&format!("STUB[{key}] go")), settings(access)).await.expect("the thread starts");
    let (turn, state) = ctx.turn_ended(&thread).await;
    assert_eq!(state, TurnState::Completed);
    (thread, turn)
}

async fn next_turn(ctx: &mut Ctx, thread: &ThreadId, key: &str, reply: &str) -> TurnId {
    ctx.script(key, says(key, reply));
    ctx.engine.send(thread, text(&format!("STUB[{key}] go")), settings(Access::Ask)).await.expect("the message is sent");
    let (turn, state) = ctx.turn_ended(thread).await;
    assert_eq!(state, TurnState::Completed);
    turn
}

pub async fn start_and_models(ctx: &mut Ctx) {
    let snapshot = ctx.engine.snapshot();
    let codex = super::harness::codex_state(&snapshot);
    assert_eq!((&codex.runtime, codex.running_version.as_deref(), codex.pending_restart), (&HarnessRuntime::Running, Some("0.174.0"), false));
    assert_eq!(codex.account, Account::SignedOut);
    let default = codex.models.iter().find(|m| m.is_default).expect("a default model");
    assert!(!default.efforts.is_empty());
    assert!(default.default_effort.as_ref().is_some_and(|e| default.efforts.contains(e)));
}

pub async fn text_turn(ctx: &mut Ctx) {
    std::fs::write(ctx.run.project().join("notes.md"), "notes\n").unwrap();
    let project = project(ctx).await;
    let (thread, _) = one_turn(ctx, &project, "hello", "Hello from the stub.", Access::Ask).await;
    let turns = turns(ctx, &thread).await;
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].items[0].body, ItemBody::UserMessage { text: "STUB[hello] go".into(), attachments: vec![], workflow: None, threads: vec![], from: None });
    assert_eq!(agent_text(&turns[0]), "Hello from the stub.");
    let summary = status(ctx, &thread);
    assert_eq!((summary.status, summary.unread, summary.project), (ThreadStatus::Idle, true, project.id.clone()));
    assert_eq!(summary.settings, Some(settings(Access::Ask)));
    ctx.engine.mark_read(&thread);
    assert!(!status(ctx, &thread).unread);
    ctx.engine.rename(&thread, "Greeting".into()).await.unwrap();
    assert_eq!(status(ctx, &thread).title.as_deref(), Some("Greeting"));
    assert_eq!(ctx.engine.read_file(&project.id, "notes.md".into()).await.unwrap(), "notes\n");
    assert!(ctx.engine.read_file(&project.id, ctx.run.project().join("../home")).await.is_err());
}

pub async fn workflow_turn(ctx: &mut Ctx) {
    let folder = ctx.run.project().join(".chirality/workflows/estimate");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("WORKFLOW.md"), "---\nname: estimate\ndescription: Estimate the work.\n---\n# Estimate\nList the parts, then cost each.\n").unwrap();
    std::fs::write(ctx.run.project().join("scope.md"), "scope\n").unwrap();
    let project = project(ctx).await;
    let workflows = ctx.engine.workflows(&project.id).await.unwrap();
    let estimate = workflows.iter().find(|w| w.source == "project").expect("the project's workflow").clone();
    assert_eq!((estimate.name.as_str(), estimate.summary.as_str()), ("estimate", "Estimate the work."));
    read_workflow(ctx, &project, &estimate).await;
    ctx.script("flow", says("flow", "Following the workflow."));
    // A 1x1 PNG.
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\xff\xff?\0\x05\xfe\x02\xfe\xa7\x35\x81\x84\0\0\0\0IEND\xaeB`\x82";
    std::fs::write(ctx.run.project().join("sketch.png"), PNG).unwrap();
    let attachments = vec![Attachment::File { path: ctx.run.project().join("scope.md") }, Attachment::Image { path: ctx.run.project().join("sketch.png") }];
    let message = Message { text: "STUB[flow] Estimate this".into(), attachments: attachments.clone(), workflow: Some(estimate.id.clone()), threads: vec![] };
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, message, settings(Access::Ask)).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    let turns = turns(ctx, &thread).await;
    assert_eq!(turns[0].items[0].body, ItemBody::UserMessage { text: "STUB[flow] Estimate this".into(), attachments, workflow: Some(estimate.id), threads: vec![], from: None });
    assert_eq!(status(ctx, &thread).title.as_deref(), Some("STUB[flow] Estimate this"));
}

/// The person reads a workflow's instructions; only one of the project's workflows is read.
async fn read_workflow(ctx: &Ctx, project: &Project, estimate: &Workflow) {
    let body = std::fs::read_to_string(&estimate.path).unwrap();
    let doc = ctx.engine.read_workflow(&project.id, &estimate.id).await.unwrap();
    assert_eq!(doc.workflow, *estimate);
    assert_eq!((doc.workflow.name.as_str(), doc.workflow.summary.as_str(), doc.workflow.source.as_str()), ("estimate", "Estimate the work.", "project"));
    assert_eq!(doc.body, body);
    // Changed on disk since it was listed: the name, summary and text read together.
    let changed = "---\nname: estimate-v2\ndescription: Estimate the work again.\n---\n# Estimate\nCost each part twice.\n";
    std::fs::write(&estimate.path, changed).unwrap();
    let doc = ctx.engine.read_workflow(&project.id, &estimate.id).await.unwrap();
    assert_eq!((doc.workflow.id.clone(), doc.workflow.path.clone()), (estimate.id.clone(), estimate.path.clone()));
    assert_eq!((doc.workflow.name.as_str(), doc.workflow.summary.as_str(), doc.body.as_str()), ("estimate-v2", "Estimate the work again.", changed));
    std::fs::write(&estimate.path, &body).unwrap();
    let elsewhere = ctx.run.project().join("notes/WORKFLOW.md");
    std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    std::fs::write(&elsewhere, "# Not a workflow folder\n").unwrap();
    let refused = [
        ctx.run.project().join("scope.md").display().to_string(),
        elsewhere.display().to_string(),
        ctx.run.project().join(".chirality/workflows/estimate/../estimate/WORKFLOW.md").display().to_string(),
        "/etc/passwd".into(),
        "estimate".into(),
    ];
    for id in refused {
        let err = ctx.engine.read_workflow(&project.id, &WorkflowId(id.clone())).await.unwrap_err();
        assert!(matches!(err, EngineError::NotFound { .. }), "{id}: {err:?}");
    }
    let unknown = ctx.engine.read_workflow(&ProjectId("no-such-project".into()), &estimate.id).await.unwrap_err();
    assert!(matches!(unknown, EngineError::NotFound { .. }), "{unknown:?}");
    std::fs::remove_dir_all(elsewhere.parent().unwrap()).unwrap();
}

async fn command(ctx: &mut Ctx, key: &str, answer: Answer) -> (ThreadId, Turn) {
    let project = project(ctx).await;
    let file = format!("{key}.txt");
    ctx.script(key, calls(key, shell_call(&format!("call_{key}"), &format!("printf ok > {file}"), true), false));
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text(&format!("STUB[{key}] write a file")), settings(Access::Ask)).await.unwrap();
    let pending = ctx.pending(&thread).await;
    match &pending.request {
        Request::Command { command, cwd, .. } => {
            assert!(command.contains(&format!("printf ok > {file}")), "{command}");
            assert_eq!(cwd, &ctx.run.project());
        }
        other => panic!("not a command approval: {other:?}"),
    }
    assert_eq!(status(ctx, &thread).status, ThreadStatus::NeedsApproval);
    ctx.engine.answer(&pending.id, answer).await.unwrap();
    assert!(ctx.engine.snapshot().pending.is_empty());
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    let turn = turns(ctx, &thread).await.remove(0);
    (thread, turn)
}

fn command_item(turn: &Turn) -> (String, Option<i32>) {
    turn.items.iter().find_map(|i| match &i.body {
        ItemBody::Command { output, exit_code, .. } => Some((output.clone(), *exit_code)),
        _ => None,
    }).expect("a command item")
}

pub async fn command_approved(ctx: &mut Ctx) {
    let (_, turn) = command(ctx, "approve", Answer::Allow).await;
    assert_eq!(command_item(&turn).1, Some(0));
    if ctx.is_live() {
        assert_eq!(std::fs::read_to_string(ctx.run.project().join("approve.txt")).unwrap(), "ok");
    }
}

pub async fn command_declined(ctx: &mut Ctx) {
    let (_, turn) = command(ctx, "decline", Answer::Decline).await;
    assert!(turn.items.iter().all(|i| !matches!(i.body, ItemBody::Command { exit_code: Some(_), .. })));
    assert!(!ctx.run.project().join("decline.txt").exists());
    assert_eq!(agent_text(&turn), "Done.");
}

pub async fn file_change(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let patch = "*** Begin Patch\n*** Add File: hello.txt\n+hello\n*** End Patch\n";
    ctx.script("patch", calls("patch", patch_call("call_patch", patch), false));
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[patch] add a file"), settings(Access::ReadOnly)).await.unwrap();
    let pending = ctx.pending(&thread).await;
    let Request::FileChange { files, .. } = &pending.request else { panic!("not a file change: {:?}", pending.request) };
    assert!(files.len() == 1 && files[0].path.ends_with("hello.txt") && files[0].diff.contains("hello"), "{files:?}");
    ctx.engine.answer(&pending.id, Answer::Allow).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    let turn = turns(ctx, &thread).await.remove(0);
    let diff = turn.items.iter().find_map(|i| match &i.body {
        ItemBody::FileChange { files, .. } => Some(files[0].diff.clone()),
        _ => None,
    });
    assert!(diff.is_some_and(|d| d.contains("hello")));
    if ctx.is_live() {
        assert_eq!(std::fs::read_to_string(ctx.run.project().join("hello.txt")).unwrap(), "hello\n");
    }
}

/// The added file is byte-for-byte the patch to the other file.
pub async fn patch_operations(ctx: &mut Ctx) {
    let root = ctx.run.project();
    for (file, text) in [("edit.txt", "-- old\n"), ("remove.txt", "@@ not a hunk\n-- plain\n++ plain\n"), ("move.txt", "before\n")] {
        std::fs::write(root.join(file), text).unwrap();
    }
    let project = project(ctx).await;
    let patch = "*** Begin Patch
*** Add File: patch.txt
+@@ -1 +1 @@
+--- old
++++ new
*** Update File: edit.txt
@@
--- old
+++ new
*** Delete File: remove.txt
*** Update File: move.txt
*** Move to: moved.txt
@@
-before
+after
*** Add File: notes.txt
+@@ title
+first
+second
+3
+4
+5
+6
+7
+8
+9
+10
+last line
*** End Patch\n";
    let mut thread = None;
    for (key, decision, outcome) in [("reject", Answer::Decline, WorkStatus::Declined), ("allow", Answer::Allow, WorkStatus::Completed)] {
        ctx.script(key, calls(key, patch_call(&format!("call_{key}"), patch), false));
        let message = text(&format!("STUB[{key}] propose the file changes"));
        let settings = settings(Access::ReadOnly);
        let id = match &thread {
            Some(id) => {
                ctx.engine.send(id, message, settings).await.unwrap();
                id.clone()
            }
            None => ctx.engine.start_thread(&project.id, Harness::Codex, message, settings).await.unwrap(),
        };
        let pending = ctx.pending(&id).await;
        let Request::FileChange { files, .. } = &pending.request else { panic!("missing proposal") };
        assert_eq!(files.len(), 5);
        let file = |name: &str| files.iter().find(|f| f.path == root.join(name)).unwrap();
        assert_eq!(file("patch.txt").operation, Some(FileOperation::Add));
        assert_eq!(file("edit.txt").operation, Some(FileOperation::Update { move_to: None }));
        assert_eq!(file("patch.txt").diff, "@@ -1 +1 @@\n--- old\n+++ new\n");
        assert_eq!(file("edit.txt").diff, file("patch.txt").diff);
        assert_eq!(file("remove.txt").operation, Some(FileOperation::Delete));
        assert_eq!(file("remove.txt").diff, "@@ not a hunk\n-- plain\n++ plain\n");
        assert_eq!(file("move.txt").operation, Some(FileOperation::Update { move_to: Some(root.join("moved.txt")) }));
        assert_eq!(file("notes.txt").operation, Some(FileOperation::Add));
        ctx.engine.answer(&pending.id, decision).await.unwrap();
        let (turn, state) = ctx.turn_ended(&id).await;
        assert_eq!(state, TurnState::Completed);
        let history = turns(ctx, &id).await;
        let recorded = history.iter().find(|t| t.id == turn).unwrap();
        let changes: Vec<_> = recorded.items.iter().filter_map(|item| match &item.body {
            ItemBody::FileChange { files, status } => Some((item.done, files, *status)),
            _ => None,
        }).collect();
        assert_eq!(changes, [(true, files, Some(outcome))]);
        if ctx.is_live() {
            let completed = outcome == WorkStatus::Completed;
            for name in ["patch.txt", "notes.txt", "moved.txt"] {
                assert_eq!(root.join(name).try_exists().unwrap(), completed);
            }
            for name in ["remove.txt", "move.txt"] {
                assert_ne!(root.join(name).try_exists().unwrap(), completed);
            }
            assert_eq!(std::fs::read_to_string(root.join("edit.txt")).unwrap(), if completed { "++ new\n" } else { "-- old\n" });
            if completed {
                assert_eq!(std::fs::read_to_string(root.join("patch.txt")).unwrap(), file("edit.txt").diff);
                assert_eq!(std::fs::read_to_string(root.join("moved.txt")).unwrap(), "after\n");
            }
        }
        thread = Some(id);
    }

    let id = thread.unwrap();
    let follow = "*** Begin Patch\n*** Update File: moved.txt\n@@\n-after\n+later\n*** Delete File: edit.txt\n*** End Patch\n";
    ctx.script("later", calls("later", patch_call("call_later", follow), false));
    ctx.engine.send(&id, text("STUB[later] revise the moved file and remove the edit"), settings(Access::ReadOnly)).await.unwrap();
    let pending = ctx.pending(&id).await;
    let Request::FileChange { files, .. } = &pending.request else { panic!("missing follow-up") };
    assert_eq!(files.len(), 2);
    assert!(files.iter().any(|f| f.path == root.join("edit.txt") && f.operation == Some(FileOperation::Delete)));
    assert!(files.iter().any(|f| f.path == root.join("moved.txt") && f.operation == Some(FileOperation::Update { move_to: None })));
    ctx.engine.answer(&pending.id, Answer::Allow).await.unwrap();
    assert_eq!(ctx.turn_ended(&id).await.1, TurnState::Completed);
    let history = turns(ctx, &id).await;
    assert!(history.last().unwrap().items.iter().any(|i| {
        matches!(&i.body, ItemBody::FileChange { files: updated, status: Some(WorkStatus::Completed) } if i.done && updated == files)
    }));
    if ctx.is_live() {
        assert_eq!(std::fs::read_to_string(root.join("moved.txt")).unwrap(), "later\n");
        assert!(!root.join("edit.txt").try_exists().unwrap());
    }
}

pub async fn question(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let questions = json!([{"id": "colour", "header": "Colour", "question": "Which colour?", "options": [{"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]}]);
    ctx.script("ask", calls("ask", question_call("call_ask", questions), true));
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[ask] ask me"), settings(Access::Ask)).await.unwrap();
    let pending = ctx.pending(&thread).await;
    let Request::Question { questions } = &pending.request else { panic!("not a question: {:?}", pending.request) };
    assert_eq!(questions[0].text, "Which colour?");
    assert_eq!(questions[0].options, vec!["Red".to_string(), "Blue".to_string()]);
    assert_eq!(status(ctx, &thread).status, ThreadStatus::NeedsAnswer);
    ctx.engine.answer(&pending.id, Answer::Answers { answers: vec![("colour".into(), "Blue".into())] }).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    let turn = turns(ctx, &thread).await.remove(0);
    assert!(agent_text(&turn).contains("Blue"), "{}", agent_text(&turn));
}

pub async fn interrupt(ctx: &mut Ctx) {
    let project = project(ctx).await;
    ctx.script("wait", hangs());
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[wait] take your time"), settings(Access::Ask)).await.unwrap();
    ctx.wait("the turn to start", |e| matches!(e, Event::TurnStarted { thread: t, .. } if t == &thread).then_some(())).await;
    assert_eq!(status(ctx, &thread).status, ThreadStatus::Working);
    ctx.engine.send(&thread, text("STUB[wait] and this"), settings(Access::Ask)).await.expect("a steer");
    ctx.engine.interrupt(&thread).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Interrupted);
    assert_eq!(status(ctx, &thread).status, ThreadStatus::Idle);
    let turns = turns(ctx, &thread).await;
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Interrupted);
}

pub async fn fork(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let (thread, first) = one_turn(ctx, &project, "one", "One.", Access::Ask).await;
    next_turn(ctx, &thread, "two", "Two.").await;
    let fork = ctx.engine.fork(&thread, &first).await.unwrap();
    assert_eq!(status(ctx, &fork).forked_from, Some(thread.clone()));
    let forked = turns(ctx, &fork).await;
    assert_eq!(forked.len(), 1);
    assert_eq!(agent_text(&forked[0]), "One.");
    assert_eq!(turns(ctx, &thread).await.len(), 2);
    ctx.engine.archive(&fork).await.unwrap();
    assert!(ctx.engine.snapshot().threads.iter().all(|t| t.id != fork));
}

pub async fn revert(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let (thread, _) = one_turn(ctx, &project, "one", "One.", Access::Ask).await;
    let second = next_turn(ctx, &thread, "two", "Two.").await;
    ctx.engine.revert(&thread, &second).await.unwrap();
    let left = turns(ctx, &thread).await;
    assert_eq!(left.len(), 1);
    assert_eq!(agent_text(&left[0]), "One.");
}

pub async fn restart(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let (thread, _) = one_turn(ctx, &project, "before", "Before.", Access::Ask).await;
    ctx.kill_codex();
    ctx.wait("Codex to stop", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Starting).then_some(())).await;
    ctx.wait("Codex to be back", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Running).then_some(())).await;
    next_turn(ctx, &thread, "after", "After.").await;
    let all = turns(ctx, &thread).await;
    assert_eq!(all.iter().map(agent_text).collect::<Vec<_>>(), vec!["Before.".to_string(), "After.".to_string()]);
}

/// A turn whose model calls the application's estimate check with `total`.
pub(super) async fn check_turn(ctx: &mut Ctx, thread: Option<&ThreadId>, project: &Project, key: &str, total: i64) -> (ThreadId, Turn) {
    ctx.script(key, calls(key, tool_call(&format!("call_{key}"), SERVED, CHECK, json!({ "total": total })), true));
    let message = text(&format!("STUB[{key}] check the estimate"));
    let thread = match thread {
        Some(thread) => {
            ctx.engine.send(thread, message, settings(Access::Ask)).await.expect("the message is sent");
            thread.clone()
        }
        None => ctx.engine.start_thread(&project.id, Harness::Codex, message, settings(Access::Ask)).await.expect("the thread starts"),
    };
    let (turn, state) = ctx.turn_ended(&thread).await;
    assert_eq!(state, TurnState::Completed);
    let turn = turns(ctx, &thread).await.into_iter().find(|t| t.id == turn).expect("the turn is in the thread");
    (thread, turn)
}

fn tool_item(turn: &Turn) -> &Item {
    turn.items.iter().find(|i| matches!(i.body, ItemBody::ToolCall { .. })).expect("a tool call item")
}

pub async fn app_tool(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let tools = ctx.app_tools();
    let (thread, turn) = check_turn(ctx, None, &project, "check", 120).await;
    let called = tools.called(1).await;
    // Over MCP, the endpoint names each invocation itself.
    assert!(called[0].item.0.starts_with("mcp-"), "{:?}", called[0].item);
    let call = ToolCall {
        thread: thread.clone(),
        project: project.id.clone(),
        turn: turn.id.clone(),
        item: called[0].item.clone(),
        namespace: Some(NAMESPACE.into()),
        tool: CHECK.into(),
        arguments: r#"{"total":120}"#.into(),
    };
    assert_eq!(called, vec![call]);
    let endpoint = ctx.engine.inner().plane.endpoint().expect("the running Codex's endpoint");
    endpoint.wait_for_discovery().await.expect("Codex listed the namespace's tools");
    assert!(ctx.engine.snapshot().pending.is_empty(), "the person is not asked");
    let item = tool_item(&turn);
    let body = ItemBody::ToolCall { server: Some(NAMESPACE.into()), tool: CHECK.into(), arguments: r#"{"total":120}"#.into(),
        status: ToolCallStatus::Completed,
        result: Some("The estimate of 120 checks out.".into()),
        images: vec![],
    };
    assert_eq!((&item.id, &item.body, item.done), (&ItemId("call_check".into()), &body, true));
    assert!(agent_text(&turn).contains("checks out"), "{}", agent_text(&turn));
    // A failure is the application's answer too, and the agent hears it.
    let (_, turn) = check_turn(ctx, Some(&thread), &project, "none", 0).await;
    assert!(matches!(&tool_item(&turn).body, ItemBody::ToolCall { status: ToolCallStatus::Failed, result: Some(r), .. } if r == "The estimate has no total."));
    assert!(agent_text(&turn).contains("no total"), "{}", agent_text(&turn));
}

/// A thread has the tools after it starts, once forked, and once resumed in
/// a Codex started again, each call under the calling thread's own turn.
pub async fn app_tool_kept(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let tools = ctx.app_tools();
    let (thread, first) = check_turn(ctx, None, &project, "first", 1).await;
    assert_eq!((&tools.called(1).await[0].thread, &tools.called(1).await[0].turn), (&thread, &first.id));
    let fork = ctx.engine.fork(&thread, &first.id).await.unwrap();
    let (_, forked) = check_turn(ctx, Some(&fork), &project, "forked", 2).await;
    assert_eq!((&tools.called(2).await[1].thread, &tools.called(2).await[1].turn), (&fork, &forked.id));
    ctx.kill_codex();
    ctx.wait("Codex to stop", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Starting).then_some(())).await;
    ctx.wait("Codex to be back", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Running).then_some(())).await;
    let (_, resumed) = check_turn(ctx, Some(&thread), &project, "resumed", 3).await;
    assert_eq!((&tools.called(3).await[2].thread, &tools.called(3).await[2].turn), (&thread, &resumed.id));
    assert!(agent_text(&resumed).contains("checks out"), "{}", agent_text(&resumed));
}

/// A tool the application has not pre-approved is the person's to approve:
/// Codex asks with every answer it offers, the person's answer reaches Codex
/// as it is, and the call reaches the handler only once allowed. Allowed for
/// the session, Codex does not ask again in that thread; declined, the call
/// fails; cancelled, the turn stops too.
pub async fn app_tool_approval(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let tools = ctx.app_tools();
    for key in ["plot", "again", "decline", "cancel"] {
        ctx.script(key, calls(key, tool_call(&format!("call_{key}"), SERVED, PLOT, json!({})), true));
    }
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[plot] plot the estimate"), settings(Access::Ask)).await.unwrap();
    let asked = ctx.pending(&thread).await;
    let Request::Choice { title, options, .. } = &asked.request else { panic!("{:?}", asked.request) };
    assert_eq!(title, &format!("Allow the {NAMESPACE} MCP server to run tool \"{PLOT}\"?"));
    assert_eq!(options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["accept", "session", "always", "decline"]);
    assert!(tools.calls.lock().unwrap().is_empty(), "nothing runs before the person answers");
    ctx.engine.answer(&asked.id, Answer::Choice { id: "session".into() }).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    assert_eq!(tools.called(1).await[0].tool, PLOT);
    ctx.engine.send(&thread, text("STUB[again] plot it again"), settings(Access::Ask)).await.unwrap();
    let ended = ctx.wait("the turn to end", |e| match e {
        Event::Pending { .. } => Some(None),
        Event::TurnEnded { thread: t, state, .. } if t == &thread => Some(Some(state.clone())),
        _ => None,
    });
    assert_eq!(ended.await, Some(TurnState::Completed), "allowed for the session, Codex does not ask again");
    assert_eq!(tools.called(2).await[1].thread, thread);

    let other = ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[decline] plot it"), settings(Access::Ask)).await.unwrap();
    let asked = ctx.pending(&other).await;
    ctx.engine.answer(&asked.id, Answer::Decline).await.unwrap();
    assert_eq!(ctx.turn_ended(&other).await.1, TurnState::Completed);
    let declined = turns(ctx, &other).await.remove(0);
    assert!(matches!(&tool_item(&declined).body, ItemBody::ToolCall { status: ToolCallStatus::Failed, .. }), "{:?}", declined.items);
    ctx.engine.send(&other, text("STUB[cancel] plot it after all"), settings(Access::Ask)).await.unwrap();
    let asked = ctx.pending(&other).await;
    ctx.engine.answer(&asked.id, Answer::Cancel).await.unwrap();
    assert_eq!(ctx.turn_ended(&other).await.1, TurnState::Interrupted, "Cancel stops the turn");
    assert_eq!(tools.calls.lock().unwrap().len(), 2, "a declined or cancelled call never reaches the handler");
}

/// On Full access (`approvalPolicy="never"`, `dangerFullAccess`), Codex runs a
/// tool the application has not pre-approved with no prompt, by its own policy.
pub async fn app_tool_full_access(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let tools = ctx.app_tools();
    ctx.script("full", calls("full", tool_call("call_full", SERVED, PLOT, json!({})), true));
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[full] plot the estimate"), settings(Access::FullAccess)).await.unwrap();
    let ended = ctx.wait("the turn to end", |e| match e {
        Event::Pending { .. } => Some(None),
        Event::TurnEnded { thread: t, state, .. } if t == &thread => Some(Some(state.clone())),
        _ => None,
    });
    assert_eq!(ended.await, Some(TurnState::Completed), "the person is not asked");
    assert_eq!(tools.called(1).await[0].tool, PLOT);
}

/// Interrupting the turn cancels a call still being answered: the handler's
/// future is dropped and the engine sends no answer.
pub async fn app_tool_cancelled(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let tools = ctx.app_tools();
    ctx.script("wait", calls("wait", tool_call("call_wait", SERVED, WAIT, json!({})), false));
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[wait] build the network"), settings(Access::Ask)).await.unwrap();
    tools.called(1).await;
    assert_eq!(status(ctx, &thread).status, ThreadStatus::Working);
    ctx.engine.interrupt(&thread).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Interrupted);
    for _ in 0..500 {
        if tools.dropped.load(std::sync::atomic::Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(tools.dropped.load(std::sync::atomic::Ordering::SeqCst), 1, "the call's future is dropped");
    // A call after Stop, as Codex would make it, is refused.
    let endpoint = ctx.engine.inner().plane.endpoint().expect("the running Codex's endpoint");
    let late = json!({"jsonrpc": "2.0", "id": 9001, "method": "tools/call", "params": {"name": CHECK, "arguments": {"total": 1}, "_meta": {"threadId": thread.0}}});
    let refused = super::mcp_replay::post(endpoint.servers()[0].url(), endpoint.authorization(), &late.to_string()).await.unwrap();
    assert!(refused["error"].is_object(), "{refused}");
    assert_eq!(tools.calls.lock().unwrap().len(), 1, "it reaches no handler");
    // Codex 0.174.0 keeps no MCP call that Stop cut off.
    let turn = turns(ctx, &thread).await.remove(0);
    assert!(turn.items.iter().all(|i| !matches!(i.body, ItemBody::ToolCall { .. })), "{:?}", turn.items);
}

/// Live only: a library workflow picked into a conversation that runs a command.
pub async fn main_path(ctx: &mut Ctx) {
    let project = project(ctx).await;
    let workflows = ctx.engine.workflows(&project.id).await.unwrap();
    let library = library().expect("a Library edition").display().to_string();
    let review = workflows.iter().find(|w| w.source == library && w.name == "review").expect("the library's review workflow").clone();
    ctx.script("main", calls("main", shell_call("call_main", "printf ok > main.txt", true), false));
    let message = Message { text: "STUB[main] review this".into(), attachments: vec![], workflow: Some(review.id.clone()), threads: vec![] };
    let thread = ctx.engine.start_thread(&project.id, Harness::Codex, message, settings(Access::Ask)).await.unwrap();
    let pending = ctx.pending(&thread).await;
    ctx.engine.answer(&pending.id, Answer::Allow).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    let turn = turns(ctx, &thread).await.remove(0);
    assert!(matches!(&turn.items[0].body, ItemBody::UserMessage { workflow: Some(id), .. } if *id == review.id));
    assert_eq!(command_item(&turn).1, Some(0));
    assert_eq!(agent_text(&turn), "Done.");
}
