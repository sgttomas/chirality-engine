//! Exercise an application-supplied tool through the installed Antigravity CLI.
use std::sync::Arc;

use super::*;
use tokio::sync::{mpsc, oneshot};

struct Invocation {
    call: ToolCall,
    pending: oneshot::Receiver<()>,
}

fn measurement_tools(reading: String) -> (AppTools, mpsc::UnboundedReceiver<Invocation>) {
    let (seen, calls) = mpsc::unbounded_channel();
    let tools = AppTools {
        namespaces: vec![ToolNamespace {
            name: "domain".into(),
            description: "Project measurements.".into(),
            tools: vec![AppTool {
                name: "measure".into(),
                description: "Read a test measurement.".into(),
                input_schema: json!({"type":"object","properties":{"location":{"type":"string"}},"required":["location"]}),
                approval: ToolApproval::Ask,
            }],
        }],
        handler: Arc::new(move |call: ToolCall| {
            let seen = seen.clone();
            let reading = reading.clone();
            async move {
                let wait = call.arguments_json().unwrap()["location"] == "wait";
                let (active, pending) = oneshot::channel();
                seen.send(Invocation { call, pending }).unwrap();
                if wait {
                    std::future::pending::<()>().await;
                }
                drop(active);
                ToolOutput::text(reading)
            }
        }),
    };
    (tools, calls)
}

async fn permission(engine: &Engine, events: &mut broadcast::Receiver<Numbered>, thread: &ThreadId, answer: &str) -> TurnId {
    let Event::TurnStarted { thread: started, turn } = until(events, |event| matches!(event, Event::TurnStarted { .. })).await else {
        unreachable!()
    };
    assert_eq!(&started, thread);
    let Event::Pending { request } = until(events, |event| matches!(event, Event::Pending { .. })).await else {
        unreachable!()
    };
    assert_eq!(&request.thread, thread);
    let Request::Choice { options, .. } = &request.request else {
        panic!("expected a native permission request")
    };
    assert!(options.iter().any(|o| o.id == answer));
    engine.answer(&request.id, Answer::Choice { id: answer.into() }).await.unwrap();
    turn
}

async fn entered(
    calls: &mut mpsc::UnboundedReceiver<Invocation>,
    project: &ProjectId,
    thread: &ThreadId,
    turn: &TurnId,
    location: &str,
) -> Invocation {
    let invoked = timeout(Duration::from_secs(10), calls.recv()).await.unwrap().unwrap();
    assert_eq!(&invoked.call.project, project);
    assert_eq!(&invoked.call.thread, thread);
    assert_eq!(&invoked.call.turn, turn);
    assert_eq!(invoked.call.namespace.as_deref(), Some("domain"));
    assert_eq!(invoked.call.tool, "measure");
    assert_eq!(
        invoked.call.arguments_json().unwrap(),
        json!({"location":location}),
        "agy strips its own toolSummary"
    );
    invoked
}

fn has_tool_card(view: &ThreadView, location: &str, reading: Option<&str>) -> bool {
    view.turns.iter().flat_map(|turn| &turn.items).any(|item| matches!(&item.body,
        ItemBody::ToolCall {server:Some(ns), tool, arguments, status:ToolCallStatus::Completed, result, ..}
        if ns == "domain" && tool == "measure" && serde_json::from_str::<serde_json::Value>(arguments).unwrap() == json!({"location":location}) && result.as_deref() == reading
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only inside the live_antigravity_app_tools scratch launcher"]
async fn isolated_app_tools() {
    let Some(root) = std::env::var_os("CHIRALITY_AGY_TEST_ROOT").map(PathBuf::from) else {
        return;
    };
    // agy 1.5.13 omits eager MCP tool output from both its live updates and its replay.
    // The actual model response below must still prove receipt on either runtime.
    let agy = PathBuf::from(std::env::var_os("CHIRALITY_TEST_AGY").unwrap());
    let version = chirality_engine_anchor::probe(&agy, None, &[std::ffi::OsStr::new("--version")]).await.unwrap().version;
    let reports_output = version != "1.5.13";
    let first_value = format!("measurement-{}", uuid::Uuid::new_v4());
    let (tools, mut calls) = measurement_tools(first_value.clone());
    let engine = engine_with(&root, Some(tools), None);
    let project = engine.add_project(root.join("project")).await.unwrap();
    let mut events = engine.subscribe();
    let thread = engine
        .start_thread(
            &project.id,
            Harness::Antigravity,
            message("Measure application west", None),
            unset(),
        )
        .await
        .unwrap();
    permission(&engine, &mut events, &thread, "deny").await;
    let end = until(&mut events, |event| matches!(event, Event::TurnEnded { .. })).await;
    assert!(matches!(
        end,
        Event::TurnEnded {
            state: TurnState::Completed,
            ..
        }
    ));
    assert!(calls.try_recv().is_err());

    engine
        .send(&thread, message("Measure application west", None), unset())
        .await
        .unwrap();
    let turn = permission(&engine, &mut events, &thread, "allow").await;
    entered(&mut calls, &project.id, &thread, &turn, "west").await;
    text_and_end(&mut events, &first_value).await;
    assert!(has_tool_card(
        &engine.read_thread(&thread).await.unwrap(),
        "west",
        reports_output.then_some(first_value.as_str())
    ));
    engine.shutdown().await;
    drop(engine);

    // session/load gets a new endpoint and handler for this same thread.
    let second_value = format!("measurement-{}", uuid::Uuid::new_v4());
    let (tools, mut calls) = measurement_tools(second_value.clone());
    let reopened = engine_with(&root, Some(tools), None);
    let old = reopened.read_thread(&thread).await.unwrap();
    assert!(has_tool_card(&old, "west", reports_output.then_some(first_value.as_str())));
    assert!(
        old.turns
            .iter()
            .flat_map(|t| &t.items)
            .any(|i| matches!(&i.body, ItemBody::AgentMessage { text, .. } if text.contains(&first_value)))
    );
    let mut events = reopened.subscribe();
    reopened
        .send(&thread, message("Measure application east", None), unset())
        .await
        .unwrap();
    let turn = permission(&reopened, &mut events, &thread, "allow").await;
    entered(&mut calls, &project.id, &thread, &turn, "east").await;
    text_and_end(&mut events, &second_value).await;
    reopened
        .send(&thread, message("Measure application wait", None), unset())
        .await
        .unwrap();
    let turn = permission(&reopened, &mut events, &thread, "allow").await;
    let blocked = entered(&mut calls, &project.id, &thread, &turn, "wait").await;
    reopened.interrupt(&thread).await.unwrap();
    assert!(
        timeout(Duration::from_secs(5), blocked.pending).await.unwrap().is_err(),
        "Stop drops the live tool call"
    );
    let end = until(&mut events, |e| matches!(e, Event::TurnEnded { .. })).await;
    assert!(matches!(
        end,
        Event::TurnEnded {
            state: TurnState::Interrupted,
            ..
        }
    ));
    // A native subagent's call is admitted under the session's thread and its running turn.
    reopened
        .send(&thread, message("Delegate the measurement", None), unset())
        .await
        .unwrap();
    // The subagent's call asks the person on its session's thread, as the parent's do.
    let turn = permission(&reopened, &mut events, &thread, "allow").await;
    entered(&mut calls, &project.id, &thread, &turn, "delegated").await;
    // Antigravity tells the parent, in the same turn, once its subagent is idle.
    let end = until(&mut events, |event| matches!(event, Event::TurnEnded { .. })).await;
    assert!(matches!(end, Event::TurnEnded { state: TurnState::Completed, .. }), "{end:?}");
    reopened.shutdown().await;

    named_agent(&root, &project.id).await;
}

async fn named_agent(root: &Path, project: &ProjectId) {
    let reading = format!("measurement-{}", uuid::Uuid::new_v4());
    let (tools, mut calls) = measurement_tools(reading.clone());
    let app = engine_with(
        root,
        Some(tools),
        Some("measurements"),
    );
    let refused = app.harness_options(project, Harness::Antigravity, None, None).await;
    assert!(refused.is_err(), "do not launch agy with a missing agent definition");
    let defs = root.join("project/.agents/agents");
    std::fs::create_dir_all(&defs).unwrap();
    std::fs::write(defs.join("measurements.md"), "---\nname: measurements\ndescription: Domain measurements.\nmainAgent: true\nsubagent: false\ntools: []\nmcpServers:\n  - name: domain\n---\nUse the measurement tool.\n").unwrap();
    let mut events = app.subscribe();
    let thread = app
        .start_thread(
            project,
            Harness::Antigravity,
            message("Measure application named", None),
            unset(),
        )
        .await
        .unwrap();
    let turn = permission(&app, &mut events, &thread, "allow").await;
    entered(&mut calls, project, &thread, &turn, "named").await;
    text_and_end(&mut events, &reading).await;
    assert!(has_tool_card(
        &app.read_thread(&thread).await.unwrap(),
        "named",
        Some(reading.as_str())
    ));
    app.shutdown().await;
}
