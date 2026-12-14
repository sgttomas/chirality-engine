//! The reader can consume a complete supplier turn in a single read, before
//! the task that publishes the turn has seen even its init.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chirality_engine_anchor::SupervisedChild;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::api::*;
use crate::frames::piped;
use crate::harness::{NativeThread, TurnOutput, completion::Completion, native_store, output::Live};
use crate::mcp::{Attribution, Bridge};

#[tokio::test]
async fn a_buffered_supplier_result_precedes_the_command_and_does_not_grant_it_tools() {
    for order in [Order::Held, Order::Buffered, Order::Abandoned] {
        tokio::time::timeout(Duration::from_secs(4), burst(order)).await.expect("the supplier turn must not wait for the user command");
    }
}

enum Order {
    Held,
    Buffered,
    Abandoned,
}

async fn burst(order: Order) {
    let (process, mut cli) = SupervisedChild::double().unwrap();
    let frames = piped(process, None, super::wire::MAX_FRAME);
    let mut requests = BufReader::new(&mut cli.stdin).lines();
    let opening = super::over(frames, "session".into(), vec![], false, None, &[], ToolPolicy::Standard);
    let (opened, ()) = tokio::join!(opening, async {
        let asked: Value = serde_json::from_str(&requests.next_line().await.unwrap().unwrap()).unwrap();
        let reply = json!({"type":"control_response","response":{"request_id":asked["request_id"],"subtype":"success",
            "response":{"current_permission_mode":"default","models":[{"value":"default","displayName":"Default"}]}}});
        cli.stdout.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
    });
    let session = opened.unwrap();
    let (core, store) = native_store::detached();
    let thread = ThreadId("claudeCode:session".into());
    let project = ProjectId("project".into());
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let message = Message { text: "ask".into(), attachments: vec![], threads: vec![], workflow: None };
    let out = TurnOutput::begin(store, live, Arc::default(), thread.clone(), message).unwrap();
    let command = out.turn_id().clone();
    let catalog = chirality_engine_core::assignment::Binding::new().served(None);
    let tools = Arc::new(Bridge::serve(&catalog, Attribution::SessionBound).await.unwrap());
    let owner = NativeThread { host: out.host(), tools: Some(tools.clone()), project: project.clone() };
    let mut completion = Completion::new(out.clone(), session.clone());
    completion.hosted(owner, &command).unwrap();
    let mut events = core.subscribe();
    let run = tokio::spawn({
        let session = session.clone();
        async move { completion.end(session.prompt("ask".into(), Default::default(), out).await) }
    });
    let user: Value = serde_json::from_str(&requests.next_line().await.unwrap().unwrap()).unwrap();
    assert!(!tools.active(&thread, &command, &project));
    let init = json!({"type":"system","subtype":"init","session_id":"session","permissionMode":"default"});
    let end = json!({"type":"result","subtype":"success","is_error":false});
    let start = json!({"type":"command_lifecycle","state":"started","command_uuid":user["uuid"],"session_id":"session"});
    let mut batch = format!("{init}\n{end}\n");
    if matches!(order, Order::Buffered) {
        batch.push_str(&format!("{start}\n{init}\n{end}\n"));
    }
    cli.stdout.write_all(batch.as_bytes()).await.unwrap();
    let mut ended = async || loop {
        if let Event::TurnEnded { turn, state, .. } = events.recv().await.unwrap().event {
            assert_eq!(state, TurnState::Completed);
            break turn;
        }
    };
    let own = ended().await;
    assert_ne!(own, command, "the supplier's result came first");
    assert!(!tools.active(&thread, &own, &project));
    if !matches!(order, Order::Buffered) {
        assert!(!run.is_finished());
        assert!(!tools.active(&thread, &command, &project));
        cli.stdout.write_all(format!("{start}\n{init}\n").as_bytes()).await.unwrap();
        while !tools.active(&thread, &command, &project) {
            tokio::task::yield_now().await;
        }
        assert!(!session.full_access(&thread, &command, &project));
        // A worker for another turn cannot retire the current lease.
        session.withdraw_tools(Some(&own));
        assert!(tools.active(&thread, &command, &project));
        if matches!(order, Order::Abandoned) {
            run.abort();
            assert!(run.await.unwrap_err().is_cancelled());
            assert!(!tools.active(&thread, &command, &project));
            let ask = json!({"type":"control_request","request_id":"closed","request":{"subtype":"can_use_tool"}});
            cli.stdout.write_all(format!("{ask}\n").as_bytes()).await.unwrap();
            let response: Value = serde_json::from_str(&requests.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(response["response"]["request_id"], "closed");
            assert_eq!(response["response"]["error"], "No active Claude Code turn.");
            tools.close().await;
            cli.exit(0);
            return;
        }
        session.withdraw_tools(None);
        assert!(!tools.active(&thread, &command, &project));
        cli.stdout.write_all(format!("{end}\n").as_bytes()).await.unwrap();
    }
    assert_eq!(ended().await, command);
    run.await.unwrap();
    assert!(!tools.active(&thread, &command, &project));
    tools.close().await;
    cli.exit(0);
}
