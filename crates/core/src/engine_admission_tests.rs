//! Deliberately separate the public status, the delivery queue and the
//! adapter's reply. An idle summary alone identifies none of those states.

use super::queue_tests::{Turns, WITHOUT_STEER, engine_over, given, message, summary};
use super::tests::{Idle, any_settings};
use super::*;
use crate::sink::Update;
use TurnAdmission::{Accepted, NeedsPreparation, NotIdle};
use std::time::Duration;

fn project() -> ProjectId {
    ProjectId("p".into())
}
fn id() -> ThreadId {
    ThreadId("claudeCode:target".into())
}
fn submit(engine: &Engine, text: &str) -> tokio::task::JoinHandle<Result<TurnAdmission>> {
    let (e, input) = (engine.clone(), message(text));
    tokio::spawn(async move { e.try_start_turn(&project(), &id(), input, any_settings()).await })
}

async fn attempt(engine: &Engine, text: &str) -> Result<TurnAdmission> {
    tokio::time::timeout(Duration::from_secs(3), submit(engine, text)).await.expect("waited behind a delivery").unwrap()
}

fn expect_idle(engine: &Engine) {
    assert_eq!(engine.snapshot().threads.into_iter().find(|t| t.id == id()).unwrap().status, ThreadStatus::Idle);
}

async fn setup(name: &str) -> (Engine, Arc<Turns>, PathBuf) {
    let (e, calls, root) = engine_over(name, WITHOUT_STEER.to_vec());
    calls.sink.commit(vec![Update::Thread(summary(&id(), ThreadStatus::Idle))]).unwrap();
    e.core().gate.flush().await;
    expect_idle(&e);
    (e, calls, root)
}

async fn finish(e: Engine, root: PathBuf) {
    e.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_conditional_request_needs_the_live_project_thread_pair_and_an_independent_thread() {
    let (e, turns, root) = setup("conditional-destinations").await;
    let missing = ProjectId("absent".into());
    let send = async |p: &ProjectId, t: &ThreadId| e.try_start_turn(p, t, message("check"), any_settings()).await;
    assert!(matches!(send(&missing, &id()).await, Err(EngineError::NotFound { .. })));
    assert!(matches!(send(&project(), &ThreadId("absent".into())).await, Err(EngineError::NotFound { .. })));
    let mut projects = e.core().store.projects();
    let other = Project { id: ProjectId("q".into()), name: "other".into(), path: root.join("q") };
    projects.push(other.clone());
    e.core().store.set_projects(projects.clone());
    assert!(matches!(send(&other.id, &id()).await, Err(EngineError::NotFound { .. })));
    e.core().store.set_projects(vec![other]);
    assert!(matches!(attempt(&e, "removed project").await, Err(EngineError::NotFound { .. })));
    e.core().store.set_projects(projects);
    let mut child = summary(&id(), ThreadStatus::Idle);
    child.subagent = Some(Subagent { parent: ThreadId("parent".into()), path: "/root/child".into(), nickname: None });
    turns.sink.commit(vec![Update::Thread(child)]).unwrap();
    assert!(matches!(attempt(&e, "subagent").await, Err(EngineError::Invalid { .. })));
    turns.sink.commit(vec![Update::ThreadRemoved(id())]).unwrap();
    assert!(matches!(attempt(&e, "archived").await, Err(EngineError::NotFound { .. })));
    assert!(turns.calls().is_empty());
    assert!(e.snapshot().queued.is_none());
    let valid = ThreadId("claudeCode:valid".into());
    turns.sink.commit(vec![Update::Thread(summary(&valid, ThreadStatus::Idle))]).unwrap();
    assert_eq!(send(&project(), &valid).await, Ok(Accepted { turn: TurnId("check".into()) }));
    assert_eq!(turns.calls(), ["conditional check"]);
    e.core().store.stop_deliveries();
    assert!(matches!(send(&project(), &valid).await, Err(EngineError::Invalid { .. })));
    finish(e, root).await;
}

#[tokio::test]
async fn unsupported_inputs_and_pending_requests_never_reach_the_adapter() {
    let (e, turns, root) = setup("conditional-inputs").await;
    let mut attachment = message("file");
    attachment.attachments.push(Attachment::File { path: "note.txt".into() });
    let mut mention = message("thread");
    mention.threads.push(ThreadRef { thread: id(), title: None });
    for (input, expected) in [(attachment, HarnessAction::Attach), (mention, HarnessAction::Mention)] {
        assert!(matches!(e.try_start_turn(&project(), &id(), input, any_settings()).await,
            Err(EngineError::Unsupported { action, .. }) if action == expected));
    }
    for status in
        [ThreadStatus::Working, ThreadStatus::NeedsAnswer, ThreadStatus::NeedsApproval, ThreadStatus::Failed { message: "lost".into() }]
    {
        turns.sink.commit(vec![Update::Thread(summary(&id(), status))]).unwrap();
        assert_eq!(attempt(&e, "held").await, Ok(NotIdle));
    }
    let request = RequestId("between".into());
    let pending = PendingRequest { id: request.clone(), thread: id(), request: Request::Permissions { reason: None } };
    turns.sink.commit(vec![Update::Thread(summary(&id(), ThreadStatus::Idle)), Update::Pending(pending)]).unwrap();
    assert_eq!(attempt(&e, "held").await, Ok(NotIdle));
    assert!(turns.calls().is_empty());
    turns.sink.commit(vec![Update::Resolved(request)]).unwrap();
    assert_eq!(attempt(&e, "valid").await, Ok(Accepted { turn: TurnId("valid".into()) }));
    assert_eq!(turns.calls(), ["conditional valid"]);
    assert!(e.snapshot().queued.is_none());
    let other = Idle(Harness::Codex);
    assert_eq!(other.try_start_turn(&project(), &id(), message("test"), any_settings()).await, Err(crate::ports::unavailable()));
    finish(e, root).await;
}

#[tokio::test]
async fn a_caller_leaving_does_not_relinquish_an_unconfirmed_start() {
    let (e, turns, root) = setup("conditional-owner").await;
    assert_eq!(attempt(&e, "unprepared").await, Ok(NeedsPreparation));
    assert_eq!(attempt(&e, "withheld").await, Ok(NotIdle));
    assert!(matches!(attempt(&e, "lost task").await, Err(EngineError::Invalid { .. })));
    let first = submit(&e, "held");
    given(&turns, &["conditional unprepared", "conditional withheld", "conditional lost task", "conditional held"]).await;
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    expect_idle(&e);
    assert_eq!(attempt(&e, "racing").await, Ok(NotIdle));
    assert_eq!(attempt(&e, "again").await, Ok(NotIdle));
    turns.release.notify_one();
    turns.begin(&id(), "held");
    turns.end(&id(), "held");
    assert_eq!(attempt(&e, "before notification").await, Ok(Accepted { turn: TurnId("before notification".into()) }));
    expect_idle(&e);
    assert_eq!(attempt(&e, "early retry").await, Ok(NotIdle));
    turns.begin(&id(), "before notification");
    turns.end(&id(), "before notification");
    assert_eq!(attempt(&e, "new").await, Ok(Accepted { turn: TurnId("new".into()) }));
    assert!(e.snapshot().queued.is_none());
    finish(e, root).await;
}

#[tokio::test]
async fn a_late_failure_cannot_free_another_attempts_reservation() {
    let (e, turns, root) = setup("conditional-older").await;
    let old = submit(&e, "late error");
    given(&turns, &["conditional late error"]).await;
    turns.begin(&id(), "old");
    turns.end(&id(), "old");
    let now = attempt(&e, "before notification").await.unwrap();
    assert_eq!(now, Accepted { turn: TurnId("before notification".into()) });
    turns.release.notify_one();
    assert!(old.await.unwrap().is_err());
    expect_idle(&e);
    assert_eq!(attempt(&e, "loser").await, Ok(NotIdle));
    assert!(e.snapshot().queued.is_none());
    turns.begin(&id(), "before notification");
    turns.end(&id(), "before notification");
    assert!(matches!(attempt(&e, "fresh").await, Ok(Accepted { .. })));
    finish(e, root).await;
}

#[tokio::test]
async fn a_due_or_claimed_message_and_report_keep_their_order_with_an_idle_summary() {
    let (e, turns, root) = setup("conditional-delivery").await;
    // Take the real delivery stream and hold each notification just before claim.
    let mut due = e.core().store.turns().deliveries().unwrap();
    turns.begin(&id(), "old");
    e.core().gate.flush().await;
    e.send(&id(), message("personal"), any_settings()).await.unwrap();
    let peer = ThreadId("claudeCode:peer".into());
    for (report, text) in [(None, "note"), (Some(TurnEnd::Completed), "report")] {
        let from = MessageFrom { thread: peer.clone(), title: None, report };
        let kind = report.map_or(Delivery::Message, Delivery::Report);
        assert_eq!(e.deliver(&id(), from, kind, text).await.unwrap(), Posted::Later);
    }
    turns.end(&id(), "old");
    e.core().gate.flush().await;
    for expected in ["personal", "note", "report"] {
        assert_eq!(tokio::time::timeout(Duration::from_secs(3), due.recv()).await.unwrap(), Some(id()));
        expect_idle(&e);
        let before = e.snapshot().queued;
        assert_eq!(attempt(&e, "jump").await, Ok(NotIdle));
        assert_eq!(e.snapshot().queued, before);
        let (entry, token) = e.core().store.turns().claim(&id()).expect("due");
        assert!(entry.message.text.ends_with(expected), "{}", entry.message.text);
        assert_eq!(attempt(&e, "after claim").await, Ok(NotIdle));
        assert_eq!(e.snapshot().queued, before);
        turns.prompt(&id(), entry.message.clone(), entry.settings).await.unwrap();
        turns.end(&id(), &entry.message.text);
        e.core().gate.flush().await;
        e.core().store.delivered(&id(), token, true);
    }
    assert!(matches!(attempt(&e, "fresh").await, Ok(Accepted { .. })));
    assert!(e.snapshot().queued.is_none());
    finish(e, root).await;
}

#[tokio::test]
async fn only_the_confirmed_turns_end_releases_a_start_without_a_start_notification() {
    let (e, turns, root) = setup("conditional-before-start").await;
    let job = submit(&e, "held");
    given(&turns, &["conditional held"]).await;
    turns.end(&id(), "held");
    assert_eq!(attempt(&e, "competing").await, Ok(NotIdle), "the start still awaits its reply");
    turns.release.notify_one();
    assert_eq!(job.await.unwrap(), Ok(Accepted { turn: TurnId("held".into()) }));
    let second = attempt(&e, "before notification").await.unwrap();
    assert_eq!(second, Accepted { turn: TurnId("before notification".into()) });
    turns.end(&id(), "unrelated");
    assert_eq!(attempt(&e, "too early").await, Ok(NotIdle));
    turns.end(&id(), "before notification");
    assert!(matches!(attempt(&e, "fresh").await, Ok(Accepted { .. })));
    finish(e, root).await;
}

#[tokio::test]
async fn an_unrelated_end_cannot_hide_the_admitted_turns_early_end() {
    for ends in [["held", "unrelated"], ["unrelated", "held"]] {
        let (e, turns, root) = setup("conditional-ends").await;
        let job = submit(&e, "held");
        given(&turns, &["conditional held"]).await;
        for turn in ends {
            turns.end(&id(), turn);
        }
        assert_eq!(attempt(&e, "early").await, Ok(NotIdle));
        turns.release.notify_one();
        assert_eq!(job.await.unwrap(), Ok(Accepted { turn: TurnId("held".into()) }));
        expect_idle(&e);
        assert_eq!(e.core().store.turns().last_turn(&id()), Some(TurnId("held".into())));
        assert_eq!(attempt(&e, "next").await, Ok(Accepted { turn: TurnId("next".into()) }));
        finish(e, root).await;
    }
}

#[tokio::test]
async fn a_request_after_a_confirmed_turn_without_a_start_event_is_between_turns() {
    let (e, turns, root) = setup("conditional-between").await;
    let first = "before notification";
    assert_eq!(attempt(&e, first).await, Ok(Accepted { turn: TurnId(first.into()) }));
    turns.end(&id(), first);
    let req = RequestId("between".into());
    let pending = PendingRequest { id: req.clone(), thread: id(), request: Request::Permissions { reason: None } };
    turns.sink.commit(vec![Update::Pending(pending), Update::Thread(summary(&id(), ThreadStatus::NeedsApproval))]).unwrap();
    assert_eq!(attempt(&e, "too soon").await, Ok(NotIdle));
    assert!(!e.core().working(&id()));
    e.send(&id(), message("ordinary"), any_settings()).await.unwrap();
    assert_eq!(turns.calls(), ["conditional before notification", "prompt ordinary"]);
    assert!(e.snapshot().queued.is_none());
    turns.sink.commit(vec![Update::Resolved(req), Update::Thread(summary(&id(), ThreadStatus::Idle))]).unwrap();
    // Resolving the request does not end the ordinary turn it overlapped.
    assert_eq!(attempt(&e, "still running").await, Ok(NotIdle));
    expect_idle(&e);
    turns.end(&id(), "ordinary");
    assert_eq!(attempt(&e, "next").await, Ok(Accepted { turn: TurnId("next".into()) }));
    finish(e, root).await;
}

#[tokio::test]
async fn a_late_success_does_not_claim_a_newer_attempts_token() {
    let (e, turns, root) = setup("conditional-older-success").await;
    let old = submit(&e, "held");
    given(&turns, &["conditional held"]).await;
    turns.begin(&id(), "held");
    turns.end(&id(), "held");
    let newer = submit(&e, "late error");
    given(&turns, &["conditional held", "conditional late error"]).await;
    turns.release.notify_one();
    assert_eq!(old.await.unwrap(), Ok(Accepted { turn: TurnId("held".into()) }));
    turns.release.notify_one();
    assert!(newer.await.unwrap().is_err());
    assert!(matches!(attempt(&e, "fresh").await, Ok(Accepted { .. })));
    finish(e, root).await;
}

#[tokio::test]
async fn a_late_steer_reply_cannot_recreate_an_ended_personal_turn() {
    let (e, turns, root) = engine_over("conditional-late-steer", vec![HarnessAction::Send, HarnessAction::Steer]);
    turns.sink.commit(vec![Update::Thread(summary(&id(), ThreadStatus::Idle))]).unwrap();
    let first = submit(&e, "held");
    given(&turns, &["conditional held"]).await;
    let person = tokio::spawn({
        let e = e.clone();
        async move { e.send(&id(), message("late steer"), any_settings()).await }
    });
    given(&turns, &["conditional held", "prompt late steer"]).await;
    turns.begin(&id(), "held");
    turns.release.notify_one();
    assert_eq!(first.await.unwrap(), Ok(Accepted { turn: TurnId("held".into()) }));
    turns.end(&id(), "held");
    e.core().gate.flush().await;
    assert_eq!(attempt(&e, "too early").await, Ok(NotIdle));
    turns.release.notify_one();
    person.await.unwrap().unwrap();
    assert!(matches!(attempt(&e, "following").await, Ok(Accepted { .. })));
    finish(e, root).await;
}

#[tokio::test]
async fn an_early_steer_reply_keeps_the_conditional_turn_identity_for_later_deliveries() {
    let (e, turns, root) = engine_over("conditional-early-steer", vec![HarnessAction::Send, HarnessAction::Steer]);
    turns.sink.commit(vec![Update::Thread(summary(&id(), ThreadStatus::Idle))]).unwrap();
    let first = submit(&e, "held");
    given(&turns, &["conditional held"]).await;
    // The adapter publishes working without a start event and accepts a
    // steer into this turn before the first caller receives the turn ID.
    e.send(&id(), message("joined before confirmation"), any_settings()).await.unwrap();
    assert!(!first.is_finished());
    turns.release.notify_one();
    let turn = TurnId("held".into());
    assert_eq!(first.await.unwrap(), Ok(Accepted { turn: turn.clone() }));
    turns.end(&id(), "held");
    let req = RequestId("later".into());
    let pending = PendingRequest { id: req.clone(), thread: id(), request: Request::Permissions { reason: None } };
    turns.sink.commit(vec![Update::Pending(pending), Update::Thread(summary(&id(), ThreadStatus::NeedsApproval))]).unwrap();
    assert_eq!(attempt(&e, "blocked").await, Ok(NotIdle));
    let peer = MessageFrom { thread: ThreadId("claudeCode:peer".into()), title: None, report: None };
    let sent = e.deliver(&id(), peer, Delivery::Message, "next").await.unwrap();
    turns.sink.commit(vec![Update::Resolved(req)]).unwrap();
    e.core().gate.flush().await;
    assert_eq!(sent, Posted::Now, "the completed turn cannot trap a later peer message");
    assert!(e.core().store.turns().waiting(&id()).is_empty());
    assert!(turns.calls().last().unwrap().ends_with("next"));
    finish(e, root).await;
}
