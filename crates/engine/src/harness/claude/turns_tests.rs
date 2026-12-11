//! A Claude Code session's requests, in a turn and between turns, over a
//! stand-in for the CLI that says what a test tells it to.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use chirality_engine_adapters::harness::adapter::{NativeSession, NativeThread};
use chirality_engine_adapters::harness::claude;
use chirality_engine_adapters::harness::output::{Live, Replies, TurnOutput};
use chirality_engine_adapters::harness::{NativeStore, Selections};
use crate::api::*;
use crate::testkit::frames::{StandIn, stand_in};

const SESSION: &str = "00000000-0000-0000-0000-00000000aaaa";

/// The reply to `initialize` Claude Code 2.1.337 gave in the recorded text turn.
fn initialized(request: &Value) -> Value {
    let recorded = crate::testkit::transcript::fixture_of("claude", "text_turn");
    let line = std::fs::read_to_string(recorded).unwrap().lines().nth(2).unwrap().to_owned();
    let mut reply: Value = serde_json::from_str::<Value>(&line).unwrap()["frame"].clone();
    reply["response"]["request_id"] = request["request_id"].clone();
    reply
}

/// A session over the stand-in, its thread kept by a store of its own.
async fn opened() -> (Arc<dyn NativeSession>, StandIn, Arc<NativeStore>) {
    let (frames, mut cli) = stand_in();
    let opening = tokio::spawn(claude::over(frames, SESSION.into(), Vec::new(), false, None, &[], ToolPolicy::default()));
    let request = cli.next().await.unwrap();
    cli.say(&initialized(&request));
    let (_, store) = chirality_engine_adapters::harness::native_store::detached();
    (opening.await.unwrap().unwrap(), cli, store)
}

fn thread() -> ThreadId {
    ThreadId(format!("claudeCode:{SESSION}"))
}

/// A turn of the thread begun, and the session told it runs for the thread.
fn turn(session: &Arc<dyn NativeSession>, store: &Arc<NativeStore>, replies: &Arc<Replies>) -> TurnOutput {
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let message = Message { text: "go".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let out = TurnOutput::begin(store.clone(), live, replies.clone(), thread(), message).unwrap();
    session.hosted(NativeThread { host: out.host(), tools: None, project: ProjectId("p".into()) });
    out
}

fn asked(id: &str) -> Value {
    json!({"type":"control_request","request_id":id,"request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"touch made"}}})
}

fn withdrawn(id: &str) -> Value {
    json!({"type":"control_cancel_request","request_id":id})
}

/// The request waiting for the person, once there is one; none once it has gone.
async fn waiting(replies: &Replies, there: bool) -> Option<RequestId> {
    for _ in 0..500 {
        let pending = replies.pending();
        if pending.is_some() == there {
            return pending;
        }
        tokio::time::sleep(Duration::from_millis(4)).await;
    }
    panic!("the request was {} in time", if there { "not asked" } else { "not withdrawn" });
}

#[tokio::test]
async fn in_a_turn_an_unknown_request_is_refused_a_withdrawn_one_leaves_and_a_reused_id_ends_the_session() {
    let (session, mut cli, store) = opened().await;
    let replies = Arc::new(Replies::default());
    let out = turn(&session, &store, &replies);
    let running = tokio::spawn({
        let session = session.clone();
        async move { session.prompt("go".into(), Selections::new(), out).await }
    });
    assert_eq!(cli.next().await.unwrap()["type"], "user");
    cli.say(&json!({"type":"control_request","request_id":"r1","request":{"subtype":"mystery"}}));
    let refused = cli.next().await.unwrap();
    assert_eq!((&refused["response"]["subtype"], &refused["response"]["error"]), (&json!("error"), &json!("Unsupported Claude Code control request.")));
    cli.say(&asked("r2"));
    waiting(&replies, true).await;
    cli.say(&withdrawn("r2"));
    waiting(&replies, false).await;
    cli.say(&asked("r3"));
    waiting(&replies, true).await;
    cli.say(&asked("r3"));
    let ended = tokio::time::timeout(Duration::from_secs(5), running).await.expect("the turn ended").unwrap();
    assert_eq!(ended, Err(EngineError::Invalid { message: "Claude Code reused a pending request ID.".into() }));
}

#[tokio::test]
async fn in_a_turn_an_answer_that_cannot_be_written_ends_it() {
    let (session, mut cli, store) = opened().await;
    let out = turn(&session, &store, &Arc::default());
    let running = tokio::spawn({
        let session = session.clone();
        async move { session.prompt("go".into(), Selections::new(), out).await }
    });
    assert_eq!(cli.next().await.unwrap()["type"], "user");
    cli.sent.close();
    cli.say(&json!({"type":"control_request","request_id":"r1","request":{"subtype":"mystery"}}));
    let ended = tokio::time::timeout(Duration::from_secs(5), running).await.expect("the turn ended").unwrap();
    assert!(ended.is_err(), "{ended:?}");
}

#[tokio::test]
async fn between_turns_a_request_reaches_the_person_once_the_session_runs_for_a_thread() {
    let (session, mut cli, store) = opened().await;
    cli.say(&asked("b1"));
    let refused = cli.next().await.unwrap();
    assert_eq!(refused["response"]["error"], "No active Claude Code turn.", "no thread to ask for: {refused}");

    let replies = Arc::new(Replies::default());
    let out = turn(&session, &store, &replies);
    out.finish(TurnState::Completed, TurnSettings { access: Access::Unknown, values: Default::default() });
    cli.say(&asked("b2"));
    let request = waiting(&replies, true).await.unwrap();
    replies.answer(&request, Answer::Choice { id: "allow".into() }).unwrap();
    let allowed = cli.next().await.unwrap();
    assert_eq!((&allowed["response"]["request_id"], &allowed["response"]["response"]["behavior"]), (&json!("b2"), &json!("allow")));
    cli.say(&asked("b3"));
    waiting(&replies, true).await;
    cli.say(&withdrawn("b3"));
    waiting(&replies, false).await;
}
