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

async fn open() -> (Arc<dyn crate::harness::adapter::NativeSession>, chirality_engine_anchor::Double) {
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
    (opened.unwrap(), cli)
}

#[tokio::test]
async fn activity_before_the_first_hosted_command_cannot_leave_a_reservation_behind() {
    tokio::time::timeout(Duration::from_secs(4), async {
        let (session, mut cli) = open().await;
        let init = json!({"type":"system","subtype":"init","session_id":"session"});
        let end = json!({"type":"result","subtype":"success","is_error":false});
        // A reply to the following request establishes that the between-turn
        // reader has finished with the initialization, even without a host.
        let request = json!({"type":"control_request","request_id":"after","request":{"subtype":"can_use_tool"}});
        cli.stdout.write_all(format!("{init}\n{end}\n{request}\n").as_bytes()).await.unwrap();
        let line = BufReader::new(&mut cli.stdin).lines().next_line().await.unwrap().unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["response"]["request_id"], "after");
        assert_eq!(reply["response"]["error"], "No active Claude Code turn.");
        let first = session.clone().reserve(&TurnId("first".into()), "new message".into());
        assert!(first.is_some());
        assert!(session.clone().reserve(&TurnId("second".into()), "competing message".into()).is_none());
        cli.exit(0);
        session.close().await;
    })
    .await
    .expect("an unhosted supplier turn held up the session");
}

async fn burst(order: Order) {
    let (session, mut cli) = open().await;
    let mut requests = BufReader::new(&mut cli.stdin).lines();
    let (core, store) = native_store::detached();
    let thread = ThreadId("claudeCode:session".into());
    let project = ProjectId("project".into());
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let message = Message { text: "ask".into(), attachments: vec![], threads: vec![], workflow: None };
    let out = TurnOutput::begin(store, live, Arc::default(), thread.clone(), message).unwrap();
    let mut ready = out.host().changes();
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
    // In a prepared session Stop can target the command once the prompt
    // is written, before Claude Code starts it or grants its tools.
    ready.wait_for(|written| *written).await.unwrap();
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

#[tokio::test]
async fn a_request_waiting_between_turns_prevents_an_input_reservation_until_withdrawn() {
    tokio::time::timeout(Duration::from_secs(4), async {
        let (session, mut cli) = open().await;
        let (_core, store) = native_store::detached();
        let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
        let replies = Arc::new(crate::harness::output::Replies::default());
        let message = Message { text: "go".into(), attachments: vec![], threads: vec![], workflow: None };
        let out = TurnOutput::begin(store, live, replies.clone(), ThreadId("claudeCode:session".into()), message).unwrap();
        let mut completion = Completion::new(out.clone(), session.clone());
        completion.hosted(NativeThread { host: out.host(), tools: None, project: ProjectId("project".into()) }, out.turn_id()).unwrap();
        completion.end(Ok(TurnState::Completed));

        let request = json!({"type":"control_request","request_id":"pending","request":{
            "subtype":"can_use_tool","tool_name":"Bash","input":{"command":"echo pending"}}});
        cli.stdout.write_all(format!("{request}\n").as_bytes()).await.unwrap();
        while replies.pending().is_none() {
            tokio::task::yield_now().await;
        }
        let reserve = || session.clone().reserve(&TurnId("next".into()), "new request".into());
        assert!(reserve().is_none());
        let cancel = json!({"type":"control_cancel_request","request_id":"pending"});
        cli.stdout.write_all(format!("{cancel}\n").as_bytes()).await.unwrap();
        while replies.pending().is_some() || !session.can_reopen() {
            tokio::task::yield_now().await;
        }
        assert!(reserve().is_some());
        cli.exit(0);
        session.close().await;
    })
    .await
    .expect("the request did not settle");
}
