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
use crate::mcp::{Attribution, Bridge};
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
    let (session, cli, store, _) = observed().await;
    (session, cli, store)
}

/// [`opened`], with the core its store tells, which knows the thread.
async fn observed() -> (Arc<dyn NativeSession>, StandIn, Arc<NativeStore>, chirality_engine_core::Observed) {
    let (frames, mut cli) = stand_in();
    let opening = tokio::spawn(claude::over(frames, SESSION.into(), Vec::new(), false, None, &[], ToolPolicy::default()));
    let request = cli.next().await.unwrap();
    cli.say(&initialized(&request));
    let (core, store) = chirality_engine_adapters::harness::native_store::detached();
    store.publish_native(ThreadSummary {
        harness: Harness::ClaudeCode,
        id: thread(),
        project: ProjectId("p".into()),
        title: None,
        status: ThreadStatus::Idle,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: 0,
        settings: None,
    });
    (opening.await.unwrap().unwrap(), cli, store, core)
}

fn thread() -> ThreadId {
    ThreadId(format!("claudeCode:{SESSION}"))
}

/// A turn of the thread begun, and the session told it runs for the thread.
fn turn(session: &Arc<dyn NativeSession>, store: &Arc<NativeStore>, replies: &Arc<Replies>) -> TurnOutput {
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    next_turn(session, store, replies, &live)
}

/// A turn of the thread begun in its view `live`, and the session told it runs for the thread.
fn next_turn(session: &Arc<dyn NativeSession>, store: &Arc<NativeStore>, replies: &Arc<Replies>, live: &Arc<Mutex<Live>>) -> TurnOutput {
    let message = Message { text: "go".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let out = TurnOutput::begin(store.clone(), live.clone(), replies.clone(), thread(), message).unwrap();
    session.hosted(NativeThread { host: out.host(), tools: None, project: ProjectId("p".into()) }, out.turn_id()).unwrap();
    out
}

/// The engine's turn `out` sent, Claude Code's echo of its message begun: its frames from now on are the turn's.
async fn sent(session: &Arc<dyn NativeSession>, cli: &mut StandIn, out: TurnOutput) -> tokio::task::JoinHandle<Result<TurnState>> {
    let running = tokio::spawn({
        let session = session.clone();
        async move { session.prompt("go".into(), Selections::new(), out).await }
    });
    let user = cli.next().await.unwrap();
    assert_eq!(user["type"], "user");
    cli.say(&json!({"type":"user","uuid":user["uuid"],"message":{"role":"user","content":"go"}}));
    running
}

fn said(text: &str) -> Value {
    json!({"type":"assistant","message":{"id":text,"role":"assistant","content":[{"type":"text","text":text}]}})
}

fn ended(subtype: &str) -> Value {
    json!({"type":"result","subtype":subtype,"is_error":subtype != "success","errors":["It broke."]})
}

fn settled() -> TurnSettings {
    TurnSettings { access: Access::Unknown, values: Default::default() }
}

/// A request one of Claude Code's subagents asks.
fn subagent_asked(id: &str) -> Value {
    json!({"type":"control_request","request_id":id,"request":{"subtype":"can_use_tool","tool_name":"Bash","agent_id":"a1","input":{"command":"touch made"}}})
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
    tokio::time::timeout(Duration::from_secs(5), session.exited()).await.expect("and its process with it");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!session.alive());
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
    cli.say(&asked("b4"));
    waiting(&replies, true).await;
    drop(session);
    waiting(&replies, false).await;
}

/// A subagent's request asked before its parent's turn ends stays the
/// person's to answer after it, its thread waiting on them, and the answer reaches Claude Code.
#[tokio::test]
async fn a_subagents_request_outlasts_its_parents_turn_and_its_thread_waits_on_it() {
    let (session, mut cli, store, core) = observed().await;
    let replies = Arc::new(Replies::default());
    let out = turn(&session, &store, &replies);
    let running = sent(&session, &mut cli, out.clone()).await;
    cli.say(&subagent_asked("s1"));
    let request = waiting(&replies, true).await.unwrap();
    cli.say(&ended("success"));
    assert_eq!(running.await.unwrap(), Ok(TurnState::Completed));
    out.finish(TurnState::Completed, settled());
    assert_eq!(replies.pending(), Some(request.clone()), "still the person's to answer");
    assert_eq!(core.summary(&thread()).unwrap().status, ThreadStatus::NeedsApproval, "its thread waits on it");
    replies.answer(&request, Answer::Choice { id: "allow".into() }).unwrap();
    let allowed = cli.next().await.unwrap();
    assert_eq!((&allowed["response"]["request_id"], &allowed["response"]["response"]["behavior"]), (&json!("s1"), &json!("allow")));
    waiting(&replies, false).await;
    assert_eq!(core.summary(&thread()).unwrap().status, ThreadStatus::Idle);
}

/// A request asked between turns that Claude Code withdraws while a later turn runs leaves.
#[tokio::test]
async fn a_request_asked_between_turns_is_withdrawn_in_the_turn_after() {
    let (session, mut cli, store, core) = observed().await;
    let replies = Arc::new(Replies::default());
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let first = next_turn(&session, &store, &replies, &live);
    let running = sent(&session, &mut cli, first.clone()).await;
    cli.say(&ended("success"));
    running.await.unwrap().unwrap();
    first.finish(TurnState::Completed, settled());
    cli.say(&asked("b1"));
    waiting(&replies, true).await;
    let second = next_turn(&session, &store, &replies, &live);
    let running = sent(&session, &mut cli, second.clone()).await;
    cli.say(&withdrawn("b1"));
    waiting(&replies, false).await;
    cli.say(&ended("success"));
    running.await.unwrap().unwrap();
    second.finish(TurnState::Completed, settled());
    assert_eq!(core.summary(&thread()).unwrap().status, ThreadStatus::Idle, "nothing waits on the person");
}

/// A turn Claude Code begins by itself after the person stopped one fails as it says, not as stopped.
#[tokio::test]
async fn a_turn_of_claude_codes_own_after_a_stopped_one_fails_as_it_says() {
    let (session, mut cli, store) = opened().await;
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let first = next_turn(&session, &store, &Arc::default(), &live);
    let running = sent(&session, &mut cli, first.clone()).await;
    let stop = tokio::spawn({
        let session = session.clone();
        async move { session.interrupt().await }
    });
    let asked = cli.next().await.unwrap();
    cli.say(&json!({"type":"control_response","response":{"subtype":"success","request_id":asked["request_id"],"response":{}}}));
    stop.await.unwrap().unwrap();
    cli.say(&ended("error_during_execution"));
    assert_eq!(running.await.unwrap(), Ok(TurnState::Interrupted));
    first.finish(TurnState::Interrupted, settled());
    cli.say(&json!({"type":"system","subtype":"init"}));
    cli.say(&ended("error_during_execution"));
    let state = async {
        loop {
            if let Some(turn) = live.lock().unwrap().turns.get(1).filter(|t| t.state != TurnState::Running) {
                return turn.state.clone();
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
    };
    let state = tokio::time::timeout(Duration::from_secs(5), state).await.expect("its own turn ended");
    assert_eq!(state, TurnState::Failed { message: "It broke.".into() });
}

/// A turn Claude Code begins by itself as the engine's message begins its
/// own is a turn of its own beside the engine's, which Claude Code runs after it.
#[tokio::test]
async fn a_turn_claude_code_begins_as_the_engines_begins_is_its_own_beside_it() {
    let (session, mut cli, store) = opened().await;
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let first = next_turn(&session, &store, &Arc::default(), &live);
    let running = sent(&session, &mut cli, first.clone()).await;
    cli.say(&ended("success"));
    running.await.unwrap().unwrap();
    first.finish(TurnState::Completed, settled());
    let mine = next_turn(&session, &store, &Arc::default(), &live);
    cli.say(&json!({"type":"system","subtype":"init"}));
    cli.taken().await;
    let running = tokio::spawn({
        let session = session.clone();
        let mine = mine.clone();
        async move { session.prompt("go".into(), Selections::new(), mine).await }
    });
    let user = cli.next().await.unwrap();
    cli.say(&said("Its own."));
    cli.say(&ended("success"));
    cli.say(&json!({"type":"user","uuid":user["uuid"],"message":{"role":"user","content":"go"}}));
    cli.say(&said("Mine."));
    cli.say(&ended("success"));
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), running).await.expect("the engine's turn ended").unwrap(), Ok(TurnState::Completed));
    mine.finish(TurnState::Completed, settled());
    let view = live.lock().unwrap();
    let texts = |n: usize| -> Vec<&str> { view.turns[n].items.iter().filter_map(|i| if let ItemBody::AgentMessage { text, .. } = &i.body { Some(text.as_str()) } else { None }).collect() };
    assert_eq!((view.turns.len(), texts(1), texts(2)), (3, vec!["Mine."], vec!["Its own."]), "each its own, and nothing lost");
}

/// The person's message sent while Claude Code runs the second of two turns
/// of its own begins its turn once that one ends, and reaches Claude Code.
#[tokio::test]
async fn a_message_sent_while_claude_code_runs_turns_of_its_own_reaches_it_after_them() {
    use chirality_engine_core::ports::HarnessAdapter;
    let natives = crate::testkit::ceiling::Natives::new();
    let (frames, mut cli) = stand_in();
    natives.given.frames.lock().unwrap().push_back(frames);
    let adapter = natives.adapter(Harness::ClaudeCode);
    let mut events = natives.events.subscribe();
    let message = |text: &str| Message { text: text.into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let settings = TurnSettings { access: Access::Unknown, values: Default::default() };
    let opening = tokio::spawn({
        let (adapter, project) = (natives.adapter(Harness::ClaudeCode), natives.project.id.clone());
        let (message, settings) = (message("first"), settings.clone());
        async move { adapter.open(&project, message, settings).await }
    });
    let request = cli.next().await.unwrap();
    cli.say(&initialized(&request));
    let user = cli.next().await.unwrap();
    let thread = opening.await.unwrap().unwrap();
    cli.say(&json!({"type":"user","uuid":user["uuid"],"message":{"role":"user","content":"first"}}));
    cli.say(&ended("success"));
    let mut started = 0;
    let mut turn_ended = 0;
    let mut next = async || events.recv().await.unwrap().event;
    while turn_ended < 1 {
        turn_ended += usize::from(matches!(next().await, Event::TurnEnded { .. }));
    }
    for own in ["One.", "Two."] {
        cli.say(&json!({"type":"system","subtype":"init"}));
        cli.say(&said(own));
        if own == "One." {
            cli.say(&ended("success"));
        }
    }
    while started < 2 {
        started += usize::from(matches!(next().await, Event::TurnStarted { .. }));
    }
    let sending = tokio::spawn({
        let (thread, message) = (thread.clone(), message("queued"));
        async move { adapter.prompt(&thread, message, settings).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!sending.is_finished(), "it waits for Claude Code's own turn");
    cli.say(&ended("success"));
    let queued = cli.next().await.unwrap();
    assert_eq!((&queued["type"], &queued["message"]["content"]), (&json!("user"), &json!("queued")), "Claude Code is sent the message");
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), sending).await.expect("sent").unwrap(), Ok(()));
}

/// A request Claude Code asks between turns and withdraws as the next turn
/// begins leaves nothing waiting on the person, however the two cross.
#[tokio::test]
async fn review_cancel_at_next_turn_start_leaves_no_request() {
    let (session, mut cli, store, core) = observed().await;
    let replies = Arc::new(Replies::default());
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let first = next_turn(&session, &store, &replies, &live);
    let running = sent(&session, &mut cli, first.clone()).await;
    cli.say(&ended("success"));
    cli.say(&subagent_asked("between-at-handoff"));
    assert_eq!(running.await.unwrap(), Ok(TurnState::Completed));
    cli.taken().await;
    first.finish(TurnState::Completed, settled());
    let next = next_turn(&session, &store, &replies, &live);
    let running = sent(&session, &mut cli, next.clone()).await;
    cli.say(&withdrawn("between-at-handoff"));
    cli.say(&ended("success"));
    assert_eq!(running.await.unwrap(), Ok(TurnState::Completed));
    next.finish(TurnState::Completed, settled());
    cli.taken().await;
    assert!(core.snapshot().pending.is_empty(), "nothing waits on the person");
    assert_eq!(core.summary(&thread()).unwrap().status, ThreadStatus::Idle);
}

/// A turn Claude Code began by itself as the engine's began is told as its
/// own, failing as it says, before the engine's turn it ran first.
#[tokio::test]
async fn review_racing_supplier_failure_is_told_before_successful_person_turn() {
    let (session, mut cli, store, core) = observed().await;
    let mut events = core.subscribe();
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let first = next_turn(&session, &store, &Arc::default(), &live);
    let running = sent(&session, &mut cli, first.clone()).await;
    cli.say(&ended("success"));
    running.await.unwrap().unwrap();
    first.finish(TurnState::Completed, settled());
    let mine = next_turn(&session, &store, &Arc::default(), &live);
    cli.say(&json!({"type":"system","subtype":"init"}));
    cli.taken().await;
    let running = tokio::spawn({
        let (session, mine) = (session.clone(), mine.clone());
        async move { session.prompt("go".into(), Selections::new(), mine).await }
    });
    let user = cli.next().await.unwrap();
    cli.say(&said("supplier-only"));
    cli.say(&ended("error_during_execution"));
    cli.say(&json!({"type":"user","uuid":user["uuid"],"message":{"role":"user","content":"go"}}));
    cli.say(&said("person-only"));
    cli.say(&ended("success"));
    let result = tokio::time::timeout(Duration::from_secs(5), running).await.unwrap().unwrap().unwrap();
    mine.finish(result, settled());
    let states: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).filter_map(|n| match n.event {
        Event::TurnEnded { state, .. } => Some(state),
        _ => None,
    }).collect();
    assert_eq!(states, [TurnState::Completed, TurnState::Failed { message: "It broke.".into() }, TurnState::Completed]);
    assert_eq!(core.summary(&thread()).unwrap().status, ThreadStatus::Idle);
}

/// A turn that ends while its question is open leaves its thread waiting on the answer until it closes.
#[tokio::test]
async fn review_finish_with_open_question_keeps_needs_answer_until_closed() {
    let (session, _cli, store, core) = observed().await;
    let replies = Arc::new(Replies::default());
    let out = turn(&session, &store, &replies);
    let asked = tokio::spawn({
        let host = out.host();
        async move { host.ask(Request::Form { title: "Question".into(), fields: vec![] }).await }
    });
    waiting(&replies, true).await;
    out.finish(TurnState::Completed, settled());
    assert_eq!(core.summary(&thread()).unwrap().status, ThreadStatus::NeedsAnswer);
    asked.abort();
    let _ = asked.await;
    assert!(core.snapshot().pending.is_empty());
}

/// The person's message sent as Claude Code begins a turn of its own, after
/// the message was looked at and before its turn began, waits for that turn and reaches Claude Code.
#[tokio::test]
async fn a_message_sent_as_claude_code_begins_a_turn_of_its_own_waits_for_it() {
    use chirality_engine_core::ports::HarnessAdapter;
    let natives = crate::testkit::ceiling::Natives::new();
    let (frames, mut cli) = stand_in();
    natives.given.frames.lock().unwrap().push_back(frames);
    let adapter = natives.adapter(Harness::ClaudeCode);
    let mut events = natives.events.subscribe();
    let message = |text: &str| Message { text: text.into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let settings = TurnSettings { access: Access::Unknown, values: Default::default() };
    let opening = tokio::spawn({
        let (adapter, project) = (natives.adapter(Harness::ClaudeCode), natives.project.id.clone());
        let (message, settings) = (message("first"), settings.clone());
        async move { adapter.open(&project, message, settings).await }
    });
    let request = cli.next().await.unwrap();
    cli.say(&initialized(&request));
    let user = cli.next().await.unwrap();
    let thread = opening.await.unwrap().unwrap();
    cli.say(&json!({"type":"user","uuid":user["uuid"],"message":{"role":"user","content":"first"}}));
    cli.say(&ended("success"));
    let mut next = async || events.recv().await.unwrap().event;
    while !matches!(next().await, Event::TurnEnded { .. }) {}
    let accepting = TurnSettings { access: Access::Unknown, values: [("permissionMode".to_string(), "acceptEdits".to_string())].into() };
    let sending = tokio::spawn({
        let thread = thread.clone();
        async move { adapter.prompt(&thread, message("second"), accepting).await }
    });
    let asked = cli.next().await.unwrap();
    assert_eq!(asked["request"]["subtype"], "set_permission_mode");
    cli.say(&json!({"type":"system","subtype":"init"}));
    while !matches!(next().await, Event::TurnStarted { .. }) {}
    cli.say(&json!({"type":"control_response","response":{"subtype":"success","request_id":asked["request_id"],"response":{"mode":"acceptEdits"}}}));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!sending.is_finished(), "it waits for Claude Code's own turn");
    cli.say(&said("Its own."));
    cli.say(&ended("success"));
    let sent = cli.next().await.unwrap();
    assert_eq!((&sent["type"], &sent["message"]["content"]), (&json!("user"), &json!("second")), "Claude Code is sent the message");
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), sending).await.expect("sent").unwrap(), Ok(()));
}

/// A request Claude Code asks as a turn ends reaches the person while the
/// next turn runs, not once that one has ended too.
#[tokio::test]
async fn a_request_asked_as_a_turn_ends_reaches_the_person_while_the_next_runs() {
    let (session, mut cli, store, _core) = observed().await;
    let replies = Arc::new(Replies::default());
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let first = next_turn(&session, &store, &replies, &live);
    let running = sent(&session, &mut cli, first.clone()).await;
    cli.say(&ended("success"));
    assert_eq!(running.await.unwrap(), Ok(TurnState::Completed));
    let next = {
        cli.say(&subagent_asked("asked-at-the-end"));
        cli.taken().await;
        first.finish(TurnState::Completed, settled());
        next_turn(&session, &store, &replies, &live)
    };
    let running = sent(&session, &mut cli, next.clone()).await;
    let asked = waiting(&replies, true).await.expect("asked while the next turn runs");
    replies.answer(&asked, Answer::Choice { id: "allow".into() }).unwrap();
    assert_eq!(cli.next().await.unwrap()["response"]["request_id"], "asked-at-the-end");
    cli.say(&ended("success"));
    assert_eq!(running.await.unwrap(), Ok(TurnState::Completed));
    next.finish(TurnState::Completed, settled());
}

/// A request Claude Code withdraws before it is taken in is never asked.
#[tokio::test]
async fn a_request_withdrawn_before_it_is_taken_in_is_never_asked() {
    let (session, mut cli, store, core) = observed().await;
    let replies = Arc::new(Replies::default());
    let first = turn(&session, &store, &replies);
    let running = sent(&session, &mut cli, first.clone()).await;
    cli.say(&withdrawn("late"));
    cli.say(&ended("success"));
    assert_eq!(running.await.unwrap(), Ok(TurnState::Completed));
    first.finish(TurnState::Completed, settled());
    cli.say(&subagent_asked("late"));
    cli.say(&asked("after"));
    let after = waiting(&replies, true).await.unwrap();
    assert_eq!(core.snapshot().pending.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), [after], "only the request still asked");
}

async fn offered(session: &dyn NativeSession, store: Arc<NativeStore>, replies: Arc<Replies>) -> (TurnOutput, Arc<Bridge>, ProjectId) {
    let tools = Arc::new(Bridge::serve(&crate::assignment::Binding::new().served(None), Attribution::SessionBound).await.unwrap());
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let out = TurnOutput::begin(store, live, replies, thread(), crate::testkit::harness::text("go")).unwrap();
    let project = ProjectId("p".into());
    let caller = NativeThread { host: out.host(), project: project.clone(), tools: Some(tools.clone()) };
    assert!(session.hosted(caller, out.turn_id()).unwrap().is_none());
    (out, tools, project)
}

async fn supplier_turn(events: &mut tokio::sync::broadcast::Receiver<Numbered>, command: &TurnId) -> TurnId {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Event::TurnStarted { turn, .. } = events.recv().await.unwrap().event && &turn != command {
                return turn;
            }
        }
    }).await.expect("the supplier turn is visible")
}

/// Hold the user command between local admission and the first write.
/// Withdraw session access on either side of the supplier's init.
#[tokio::test]
async fn an_init_received_before_the_prompt_is_written_cannot_borrow_its_lease() {
    for (before, after) in [(false, false), (false, true), (true, false)] {
        let (session, mut cli, store, core) = observed().await;
        let (out, tools, project) = offered(session.as_ref(), store, Arc::default()).await;
        let mut events = core.subscribe();
        if before {
            session.withdraw_tools(None);
        }
        cli.say(&json!({"type":"system","subtype":"init","session_id":SESSION}));
        cli.taken().await;
        assert!(!tools.active(&thread(), out.turn_id(), &project));
        if after {
            session.withdraw_tools(None);
        }
        let running = tokio::spawn({
            let (session, out) = (session.clone(), out.clone());
            async move { session.prompt("go".into(), Selections::new(), out).await }
        });
        let prompt = cli.next().await.unwrap();
        let own = supplier_turn(&mut events, out.turn_id()).await;
        cli.taken().await;
        assert_eq!(tools.active(&thread(), &own, &project), !before && !after);
        assert!(!tools.active(&thread(), out.turn_id(), &project));
        cli.say(&ended("success"));
        cli.say(&json!({"type":"command_lifecycle","state":"started","session_id":SESSION,"command_uuid":prompt["uuid"]}));
        cli.taken().await;
        assert!(!tools.active(&thread(), &own, &project));
        assert_eq!(tools.active(&thread(), out.turn_id(), &project), !before && !after);
        cli.say(&ended("success"));
        let result = tokio::time::timeout(Duration::from_secs(3), running).await.unwrap().unwrap().unwrap();
        assert_eq!(result, TurnState::Completed);
        assert!(!tools.active(&thread(), out.turn_id(), &project));
        out.finish(result, settled());
        tools.close().await;
    }
}

#[tokio::test]
async fn a_supplier_turn_that_fails_without_a_result_withdraws_tools_before_its_end() {
    let (session, cli, store, core) = observed().await;
    let replies = Arc::new(Replies::default());
    let (out, tools, project) = offered(session.as_ref(), store, replies.clone()).await;
    session.withdraw_tools(Some(out.turn_id()));
    out.finish(TurnState::Completed, settled());
    let mut events = core.subscribe();
    cli.say(&json!({"type":"system","subtype":"init","session_id":SESSION}));
    let own = supplier_turn(&mut events, out.turn_id()).await;
    cli.say(&subagent_asked("repeated"));
    waiting(&replies, true).await;
    assert!(tools.active(&thread(), &own, &project));
    cli.say(&subagent_asked("repeated"));
    loop {
        let event = tokio::time::timeout(Duration::from_secs(3), events.recv()).await.unwrap().unwrap().event;
        if let Event::TurnEnded { turn, state, .. } = event {
            assert_eq!(turn, own);
            assert_eq!(state, TurnState::Failed { message: "Claude Code reused a pending request ID.".into() });
            break;
        }
    }
    assert!(!tools.active(&thread(), &own, &project));
    tools.close().await;
}
