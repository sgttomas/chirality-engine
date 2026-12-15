//! A message from another thread on the paths a real Codex cannot be made to
//! take on demand, against the scripted Codex: a Stop Codex never settles,
//! access lowered while a message waits, access not known after a restart, a
//! fork and a project added back, and Codex stopping as a message is sent.

mod admission;

use std::time::Duration;

use serde_json::{Value, json};

use super::fake::{Wire, add_listing, start_engine, thread, turn};
use super::harness::{settings, text};
use crate::Engine;
use crate::api::*;

fn id(s: &str) -> ThreadId {
    ThreadId(s.into())
}

fn note(method: &str, thread: &str, turn_id: &str, status: &str) -> Value {
    json!({"method": method, "params": {"threadId": thread, "turn": turn(turn_id, status, json!([]))}})
}

/// The engine with one project listing threads `a` and `b`.
async fn engine_with(name: &str) -> (Engine, tokio::sync::mpsc::UnboundedReceiver<Wire>, Wire, String) {
    let (engine, wires, mut wire, codex, folder) = start_engine(name, None).await;
    codex.hold("thread/list");
    add_listing(&engine, &mut wire, &folder, listed("")).await;
    (engine, wires, wire, folder.display().to_string())
}

fn listed(cwd: &str) -> Vec<Value> {
    vec![thread("a", cwd, "lead"), thread("b", cwd, "worker")]
}

/// A turn the person sends, as the engine sends it: resumed first when not loaded.
async fn person_turn(engine: &Engine, wire: &mut Wire, thread: &str, turn_id: &str, access: Access, resumed: Option<Value>) {
    let sending = tokio::spawn({
        let (engine, thread) = (engine.clone(), id(thread));
        async move { engine.send(&thread, text("go"), settings(access)).await }
    });
    if let Some(sandbox) = resumed {
        wire.answer("thread/resume", json!({"thread": {"id": thread, "status": {"type": "idle"}, "cwd": "/"}, "sandbox": sandbox})).await;
    }
    wire.answer("turn/start", json!({"turn": turn(turn_id, "inProgress", json!([]))})).await;
    sending.await.unwrap().expect("the turn starts");
    wire.send(note("turn/started", thread, turn_id, "inProgress"));
    until(engine, thread, |s| *s == ThreadStatus::Working).await;
}

/// Returns once `thread`'s status is as `holds` wants.
async fn until(engine: &Engine, thread: &str, holds: impl Fn(&ThreadStatus) -> bool) {
    let status = || engine.snapshot().threads.into_iter().find(|t| t.id.0 == thread).map(|t| t.status);
    let waited = tokio::time::timeout(Duration::from_secs(5), async {
        while !status().as_ref().is_some_and(&holds) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert!(waited.await.is_ok(), "{thread} stood {:?}", status());
}

/// Thread `a`'s message `text` to `to`.
fn from_a(engine: &Engine, to: &str, text: &str) -> tokio::task::JoinHandle<Result<()>> {
    let (engine, to, text) = (engine.clone(), id(to), text.to_string());
    tokio::spawn(async move { engine.send_from(&to, id("a"), None, super::harness::text(&text)).await })
}

/// Answers what the engine asks before a message's turn starts (a resume, at
/// `sandbox`; a read of the thread's turns, of which it has none), then the
/// `turn/start`, as `turn_id`.
async fn delivered(wire: &mut Wire, turn_id: &str, sandbox: &str) -> Value {
    loop {
        let frame = wire.next().await;
        let answer = |result: Value| json!({"id": frame["id"], "result": result});
        match frame["method"].as_str() {
            Some("thread/resume") => wire.send(answer(json!({"thread": {"id": frame["params"]["threadId"], "status": {"type": "idle"}, "cwd": "/"}, "sandbox": {"type": sandbox}}))),
            Some("thread/read") => wire.send(answer(json!({"thread": {"id": frame["params"]["threadId"], "status": {"type": "idle"}, "cwd": "/"}}))),
            Some("thread/turns/list") => wire.send(answer(json!({"data": [], "nextCursor": null}))),
            Some("turn/start") => {
                wire.send(answer(json!({"turn": turn(turn_id, "inProgress", json!([]))})));
                return frame;
            }
            _ => panic!("unexpected {frame}"),
        }
    }
}

async fn quiet_for(wire: &mut Wire, times: usize) {
    for _ in 0..times {
        wire.quiet().await;
    }
}

/// Answers a restarted Codex's listings and reads of `b`'s turns (`kept`) for
/// `limit`; the first other request it sends, if any, and whether `b`'s turns were read.
async fn restarted(wire: &mut Wire, cwd: &str, kept: &Value, limit: Duration) -> (Option<Value>, bool) {
    let end = tokio::time::Instant::now() + limit;
    let mut looked = false;
    while tokio::time::Instant::now() < end {
        let Ok(frame) = tokio::time::timeout(Duration::from_millis(600), wire.next()).await else { continue };
        let answer = |result: Value| json!({"id": frame["id"], "result": result});
        match frame["method"].as_str() {
            Some("thread/list") => {
                let threads = if frame["params"]["ancestorThreadId"].is_string() { vec![] } else { listed(cwd) };
                wire.send(answer(json!({"data": threads, "nextCursor": null})));
            }
            Some("thread/read") => wire.send(answer(json!({"thread": {"id": frame["params"]["threadId"], "status": {"type": "idle"}, "cwd": cwd}}))),
            Some("thread/turns/list") => {
                looked |= frame["params"]["threadId"] == "b";
                wire.send(answer(json!({"data": [kept.clone()], "nextCursor": null})));
            }
            _ => return (Some(frame), looked),
        }
    }
    (None, looked)
}

/// Whether `b` was told, among `events` so far, that a message was not delivered to it.
fn told(events: &mut tokio::sync::broadcast::Receiver<Numbered>) -> bool {
    std::iter::from_fn(|| events.try_recv().ok()).any(|n| matches!(n.event, Event::Thread { thread } if thread.id.0 == "b" && matches!(&thread.status, ThreadStatus::Failed { message } if message.starts_with("A message from another thread was not delivered"))))
}

fn marked_by_a(frame: &Value, text: &str) -> bool {
    let sent = frame["params"]["input"][0]["text"].as_str().unwrap_or_default();
    crate::assignment::mark::parse(sent).is_some_and(|(from, said)| from.thread == id("a") && said == text)
}

/// A Stop Codex never settles leaves the turn running: a waiting message is
/// not delivered (it would steer the turn) until Codex ends it, and access
/// the person lowered while it waited is the access its turn runs with.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_waits_out_an_unsettled_stop_and_takes_the_access_lowered_meanwhile() {
    let (engine, _wires, mut wire, _) = engine_with("deliver-stop").await;
    person_turn(&engine, &mut wire, "b", "t1", Access::FullAccess, Some(json!({"type": "dangerFullAccess"}))).await;
    from_a(&engine, "b", "And this.").await.unwrap().expect("taken to wait");
    assert_eq!(engine.waiting(Some(&id("b"))), 1);
    let state = engine.delivery_state(&id("b"));
    // The turn's id is known once Codex tells of its start, which may come later.
    let settled = r#"Some((Person, Message))), 0 older turns running, waiting [(Thread(ThreadId("a")), Message)], working true; turn ends looked at for a report 0 of 0; assigns opening from []; events held of []: 0"#;
    assert!(state.starts_with("queue Running(") && state.ends_with(settled), "{state}");

    // Stop is sent, answered, and the turn never ends.
    let stopping = tokio::spawn({
        let engine = engine.clone();
        async move { engine.interrupt(&id("b")).await }
    });
    wire.answer("turn/interrupt", json!({})).await;
    assert!(stopping.await.unwrap().is_err(), "the Stop is reported as not taken");
    quiet_for(&mut wire, 4).await;

    // The person sends with less access: a start (the turn may have ended unannounced), which Codex takes as a new turn.
    person_turn(&engine, &mut wire, "b", "t2", Access::ReadOnly, None).await;
    wire.send(note("turn/completed", "b", "t1", "interrupted"));
    quiet_for(&mut wire, 2).await;
    wire.send(note("turn/completed", "b", "t2", "completed"));
    let frame = delivered(&mut wire, "t3", "readOnly").await;
    assert_eq!(frame["params"]["sandboxPolicy"]["type"], "readOnly", "{frame}");
    assert!(marked_by_a(&frame, "And this."), "{frame}");
    engine.shutdown().await;
}

/// After a restart nothing is known of a thread's access: a message's turn runs read only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_to_a_thread_whose_access_is_not_known_runs_read_only() {
    let (engine, _wires, mut wire, _) = engine_with("deliver-unknown").await;
    let summary = engine.snapshot().threads.into_iter().find(|t| t.id.0 == "b").unwrap();
    assert_eq!(summary.settings, None, "a listing without a model says nothing of settings");
    let posting = from_a(&engine, "b", "Go.");
    let frame = delivered(&mut wire, "t1", "workspaceWrite").await;
    posting.await.unwrap().expect("delivered");
    assert_eq!(frame["params"]["sandboxPolicy"]["type"], "readOnly", "{frame}");
    engine.shutdown().await;
}

/// A thread forked after a restart, and the thread it was forked from, are
/// loaded at the access Codex gives each: a message from a thread with more
/// access does not raise a read-only one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_after_a_restart_keeps_the_access_codex_loaded_it_with() {
    let (engine, _wires, mut wire, cwd) = engine_with("deliver-fork").await;
    let forking = tokio::spawn({
        let engine = engine.clone();
        async move { engine.fork(&id("b"), &TurnId("t0".into())).await }
    });
    wire.answer("thread/resume", json!({"thread": {"id": "b", "status": {"type": "idle"}, "cwd": cwd}, "sandbox": {"type": "readOnly"}})).await;
    wire.answer("thread/fork", json!({"thread": {"id": "c", "status": {"type": "idle"}, "cwd": cwd, "preview": "worker"}, "sandbox": {"type": "readOnly"}})).await;
    assert_eq!(forking.await.unwrap().expect("the thread is forked"), id("c"));
    for (thread, turn_id) in [("b", "t1"), ("c", "t2")] {
        let posting = from_a(&engine, thread, "Go.");
        let frame = delivered(&mut wire, turn_id, "workspaceWrite").await;
        posting.await.unwrap().expect("delivered");
        assert_eq!((frame["params"]["threadId"].as_str(), frame["params"]["sandboxPolicy"]["type"].as_str()), (Some(thread), Some("readOnly")), "{frame}");
    }
    engine.shutdown().await;
}

/// A fork of a thread whose access was confirmed higher runs at the access
/// Codex reports for the fork: its ceiling, and its first delivery's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_runs_at_the_access_codex_reports_for_it_not_its_parents() {
    let (engine, _wires, mut wire, cwd) = engine_with("deliver-fork-own").await;
    person_turn(&engine, &mut wire, "b", "t1", Access::Ask, Some(json!({"type": "workspaceWrite"}))).await;
    wire.send(note("turn/completed", "b", "t1", "completed"));
    until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
    assert_eq!(engine.harness_adapter(Harness::Codex).access_ceiling(&id("b")), Some(Access::Ask), "the parent's, confirmed");
    let forking = tokio::spawn({
        let engine = engine.clone();
        async move { engine.fork(&id("b"), &TurnId("t1".into())).await }
    });
    wire.answer("thread/fork", json!({"thread": {"id": "c", "status": {"type": "idle"}, "cwd": cwd, "preview": "worker"}, "sandbox": {"type": "readOnly"}})).await;
    assert_eq!(forking.await.unwrap().expect("the thread is forked"), id("c"));
    assert_eq!(engine.harness_adapter(Harness::Codex).access_ceiling(&id("c")), Some(Access::ReadOnly));
    let posting = from_a(&engine, "c", "Go.");
    let frame = delivered(&mut wire, "t2", "workspaceWrite").await;
    posting.await.unwrap().expect("delivered");
    assert_eq!(frame["params"]["sandboxPolicy"]["type"].as_str(), Some("readOnly"), "{frame}");
    engine.shutdown().await;
    // A parent whose saved access Codex has not confirmed: the fork's is confirmed by Codex's report.
    let (engine, _wires, mut wire, cwd) = recorded_with("deliver-fork-saved", Some(settings(Access::Ask)), false).await;
    let forking = tokio::spawn({
        let engine = engine.clone();
        async move { engine.fork(&id("b"), &TurnId("t0".into())).await }
    });
    wire.answer("thread/resume", json!({"thread": {"id": "b", "status": {"type": "idle"}, "cwd": cwd}, "sandbox": {"type": "workspaceWrite"}})).await;
    wire.answer("thread/fork", json!({"thread": {"id": "c", "status": {"type": "idle"}, "cwd": cwd, "preview": "worker"}, "sandbox": {"type": "workspaceWrite"}})).await;
    assert_eq!(forking.await.unwrap().expect("the thread is forked"), id("c"));
    assert_eq!(engine.harness_adapter(Harness::Codex).access_ceiling(&id("c")), Some(Access::Ask));
    engine.shutdown().await;
}

/// A turn found running in history and a newer one told to start: whichever
/// ends first, a waiting message is delivered once, after the last ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_waits_for_both_a_turn_found_in_history_and_a_newer_one_in_either_end_order() {
    for (first, last) in [("existing", "newer"), ("newer", "existing")] {
        let (engine, _wires, mut wire, _) = engine_with(&format!("deliver-history-{first}")).await;
        let reading = tokio::spawn({
            let engine = engine.clone();
            async move { engine.read_thread(&id("b")).await }
        });
        wire.answer("thread/read", json!({"thread": thread("b", "/", "worker")})).await;
        wire.answer("thread/turns/list", json!({"data": [turn("existing", "inProgress", json!([]))], "nextCursor": null})).await;
        reading.await.unwrap().unwrap();
        until(&engine, "b", |s| *s == ThreadStatus::Working).await;
        let posting = from_a(&engine, "b", "Hold.");
        tokio::select! {
            sent = posting => {
                sent.unwrap().expect("taken to wait");
                assert_eq!(engine.waiting(Some(&id("b"))), 1);
            }
            request = wire.next() => panic!("sent while the found turn runs: {request}"),
        }
        wire.send(note("turn/started", "b", "newer", "inProgress"));
        wire.send(note("turn/completed", "b", first, "completed"));
        let early = tokio::time::timeout(Duration::from_millis(400), wire.next()).await;
        assert!(early.is_err(), "delivered after {first} ended while {last} ran: {:?}", early.ok().map(|f| f["method"].clone()));
        wire.send(note("turn/completed", "b", last, "completed"));
        let frame = delivered(&mut wire, "after", "readOnly").await;
        assert!(marked_by_a(&frame, "Hold."), "{frame}");
        engine.shutdown().await;
    }
}

/// A project removed and added back is taken in afresh: its threads are
/// resumed again, and a message does not raise a read-only one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_added_back_loads_its_threads_afresh() {
    let (engine, _wires, mut wire, cwd) = engine_with("deliver-readd").await;
    person_turn(&engine, &mut wire, "b", "t1", Access::ReadOnly, Some(json!({"type": "readOnly"}))).await;
    wire.send(note("turn/completed", "b", "t1", "completed"));
    let idle = || engine.snapshot().threads.iter().any(|t| t.id.0 == "b" && t.status == ThreadStatus::Idle);
    tokio::time::timeout(Duration::from_secs(5), async { while !idle() { tokio::time::sleep(Duration::from_millis(20)).await } }).await.expect("the turn ends");
    let project = engine.snapshot().projects[0].id.clone();
    engine.remove_project(&project).await.unwrap();
    add_listing(&engine, &mut wire, std::path::Path::new(&cwd), listed("")).await;
    let posting = from_a(&engine, "b", "Go.");
    let frame = delivered(&mut wire, "t2", "readOnly").await;
    posting.await.unwrap().expect("delivered");
    assert_eq!(frame["params"]["sandboxPolicy"]["type"], "readOnly", "{frame}");
    engine.shutdown().await;
}

/// Codex stops after a message's start is sent and before it answers: once
/// back, the thread's history shows the turn began, so it is not sent again,
/// and nothing says it was not delivered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_whose_answer_was_lost_is_not_sent_again_when_history_has_it() {
    let (engine, mut wires, mut wire, cwd) = engine_with("deliver-lost").await;
    let mut events = engine.subscribe();
    person_turn(&engine, &mut wire, "b", "t1", Access::Ask, Some(json!({"type": "workspaceWrite"}))).await;
    from_a(&engine, "b", "Go.").await.unwrap().expect("taken to wait");
    wire.send(note("turn/completed", "b", "t1", "completed"));
    let frame = wire.next().await;
    assert_eq!(frame["method"], "turn/start", "{frame}");
    wire.kill();
    let mut wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.unwrap().expect("Codex is started again");
    let kept = kept("t2", "Go.", "Done.");
    assert_eq!(restarted(&mut wire, &cwd, &kept, Duration::from_secs(3)).await, (None, true), "its history read, and not sent again");
    assert_eq!(engine.waiting(Some(&id("b"))), 0);
    assert!(!told(&mut events), "it was delivered");
    engine.shutdown().await;
}

/// Codex stops before a message's start is sent, as the engine resumes the
/// thread for it: it is sent once Codex is back, though an earlier turn
/// opened with the same words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_never_sent_is_sent_when_codex_is_back_though_its_text_repeats() {
    let (engine, mut wires, mut wire, cwd) = engine_with("deliver-unsent").await;
    let posting = from_a(&engine, "b", "Go.");
    delivered(&mut wire, "t1", "workspaceWrite").await;
    posting.await.unwrap().expect("delivered");
    wire.send(note("turn/started", "b", "t1", "inProgress"));
    wire.send(note("turn/completed", "b", "t1", "completed"));
    // Codex unloads the thread: the next message resumes it first, and Codex stops then.
    wire.send(json!({"method": "thread/closed", "params": {"threadId": "b"}}));
    until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
    let posting = from_a(&engine, "b", "Go.");
    let first = kept("t1", "Go.", "Done.");
    loop {
        let frame = wire.next().await;
        let answer = |result: Value| json!({"id": frame["id"], "result": result});
        match (frame["method"].as_str(), frame["params"]["threadId"].as_str()) {
            // The turn's look for its report to `a`.
            (Some("thread/read"), Some(t)) => wire.send(answer(json!({"thread": thread(t, &cwd, "")}))),
            (Some("thread/turns/list"), _) => wire.send(answer(json!({"data": [first.clone()], "nextCursor": null}))),
            (Some("thread/resume"), Some("a")) => wire.send(answer(json!({"thread": {"id": "a", "status": {"type": "idle"}, "cwd": cwd}, "sandbox": {"type": "workspaceWrite"}}))),
            (Some("turn/start"), Some("a")) => wire.send(answer(json!({"turn": turn("r1", "inProgress", json!([]))}))),
            (Some("thread/resume"), Some("b")) => break,
            _ => panic!("unexpected {frame}"),
        }
    }
    wire.kill();
    posting.await.unwrap().expect("taken to be sent once Codex is back");
    let mut wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.unwrap().expect("Codex is started again");
    let end = tokio::time::Instant::now() + Duration::from_secs(8);
    let started = loop {
        assert!(tokio::time::Instant::now() < end, "the message was not sent");
        let Ok(frame) = tokio::time::timeout(Duration::from_millis(600), wire.next()).await else { continue };
        let answer = |result: Value| json!({"id": frame["id"], "result": result});
        match (frame["method"].as_str(), frame["params"]["threadId"].as_str()) {
            (Some("thread/list"), _) => {
                let threads = if frame["params"]["ancestorThreadId"].is_string() { vec![] } else { listed(&cwd) };
                wire.send(answer(json!({"data": threads, "nextCursor": null})));
            }
            (Some("thread/read"), Some(t)) => wire.send(answer(json!({"thread": thread(t, &cwd, "")}))),
            (Some("thread/turns/list"), _) => wire.send(answer(json!({"data": [first.clone()], "nextCursor": null}))),
            (Some("thread/resume"), Some(t)) => wire.send(answer(json!({"thread": {"id": t, "status": {"type": "idle"}, "cwd": cwd}, "sandbox": {"type": "workspaceWrite"}}))),
            (Some("turn/start"), Some("b")) => {
                wire.send(answer(json!({"turn": turn("t2", "inProgress", json!([]))})));
                break frame;
            }
            // The first turn's report, cut off too, is delivered to `a` once Codex is back.
            (Some("turn/start"), Some("a")) => wire.send(answer(json!({"turn": turn("r1", "inProgress", json!([]))}))),
            _ => panic!("unexpected {frame}"),
        }
    };
    assert!(marked_by_a(&started, "Go."), "{started}");
    let taken = tokio::time::timeout(Duration::from_secs(5), async { while engine.waiting(Some(&id("b"))) > 0 { tokio::time::sleep(Duration::from_millis(20)).await } });
    assert!(taken.await.is_ok());
    engine.shutdown().await;
}

/// `b`'s turn `turn_id` as Codex keeps it: opened by `a`'s message `text`, ending with `reply`.
fn kept(turn_id: &str, text: &str, reply: &str) -> Value {
    let from = crate::assignment::mark::marked(&MessageFrom { thread: id("a"), title: None, report: None }, text);
    let items = json!([{"type": "userMessage", "id": "u", "content": [{"type": "text", "text": from}]}, {"type": "agentMessage", "id": "m", "text": reply}]);
    turn(turn_id, "completed", items)
}

/// A message waiting behind a delivered turn starts as that turn's end is
/// told, and the ended turn still reports to `a`, its own message's sender.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_started_behind_a_delivered_one_leaves_its_report() {
    let (engine, _wires, mut wire, cwd) = engine_with("deliver-overlap").await;
    let posting = from_a(&engine, "b", "First.");
    delivered(&mut wire, "t1", "workspaceWrite").await;
    posting.await.unwrap().expect("delivered");
    wire.send(note("turn/started", "b", "t1", "inProgress"));
    until(&engine, "b", |s| *s == ThreadStatus::Working).await;
    from_a(&engine, "b", "Next.").await.unwrap().expect("taken to wait");
    assert_eq!(engine.waiting(Some(&id("b"))), 1);
    wire.send(note("turn/completed", "b", "t1", "completed"));
    let (mut next, mut report) = (None, None);
    while next.is_none() || report.is_none() {
        let frame = wire.next().await;
        let answer = |result: Value| json!({"id": frame["id"], "result": result});
        match (frame["method"].as_str(), frame["params"]["threadId"].as_str()) {
            (Some("thread/read"), Some(t)) => wire.send(answer(json!({"thread": thread(t, &cwd, "")}))),
            (Some("thread/turns/list"), Some("b")) => wire.send(answer(json!({"data": [kept("t1", "First.", "First done.")], "nextCursor": null}))),
            (Some("thread/turns/list"), _) => wire.send(answer(json!({"data": [], "nextCursor": null}))),
            (Some("thread/resume"), Some(t)) => wire.send(answer(json!({"thread": {"id": t, "status": {"type": "idle"}, "cwd": cwd}, "sandbox": {"type": "workspaceWrite"}}))),
            (Some("turn/start"), Some("b")) => {
                wire.send(answer(json!({"turn": turn("t2", "inProgress", json!([]))})));
                next = Some(frame);
            }
            (Some("turn/start"), Some("a")) => {
                wire.send(answer(json!({"turn": turn("r1", "inProgress", json!([]))})));
                report = Some(frame);
            }
            _ => panic!("unexpected {frame}"),
        }
    }
    assert!(marked_by_a(next.as_ref().unwrap(), "Next."), "{next:?}");
    let report = report.unwrap();
    let sent = report["params"]["input"][0]["text"].as_str().unwrap_or_default();
    let (from, said) = crate::assignment::mark::parse(sent).expect("a report");
    assert_eq!((&from.thread, from.report, said), (&id("b"), Some(TurnEnd::Completed), "First done."), "{report}");
    engine.shutdown().await;
}

/// A report whose look began before its threads' project was removed is not
/// made: the threads it was between went with the project.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_looked_at_across_a_removal_is_not_made() {
    let (engine, _wires, mut wire, cwd) = engine_with("deliver-removed").await;
    let posting = from_a(&engine, "b", "Go.");
    delivered(&mut wire, "t1", "workspaceWrite").await;
    posting.await.unwrap().expect("delivered");
    wire.send(note("turn/started", "b", "t1", "inProgress"));
    wire.send(note("turn/completed", "b", "t1", "completed"));
    wire.answer("thread/read", json!({"thread": thread("b", &cwd, "worker")})).await;
    let look = wire.next().await;
    assert_eq!((look["method"].as_str(), look["params"]["threadId"].as_str()), (Some("thread/turns/list"), Some("b")), "{look}");
    let project = engine.snapshot().projects[0].id.clone();
    engine.remove_project(&project).await.unwrap();
    wire.send(json!({"id": look["id"], "result": {"data": [kept("t1", "Go.", "Done.")], "nextCursor": null}}));
    if let Ok(frame) = tokio::time::timeout(Duration::from_secs(1), wire.next()).await {
        panic!("the report was made: {frame}");
    }
    assert!(engine.reports_settled(), "the look is over");
    engine.shutdown().await;
}

/// A turn the engine learned of only by reading the thread's history still
/// runs: a message waits for it and steers nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_waits_for_a_turn_found_in_history() {
    let (engine, _wires, mut wire, _) = engine_with("deliver-discovered").await;
    let reading = tokio::spawn({
        let engine = engine.clone();
        async move { engine.read_thread(&id("b")).await }
    });
    wire.answer("thread/read", json!({"thread": thread("b", "/", "worker")})).await;
    wire.answer("thread/turns/list", json!({"data": [turn("existing", "inProgress", json!([]))], "nextCursor": null})).await;
    assert!(reading.await.unwrap().is_ok());
    until(&engine, "b", |s| *s == ThreadStatus::Working).await;
    let posting = from_a(&engine, "b", "Check the deck.");
    tokio::select! {
        sent = posting => {
            sent.unwrap().expect("taken to wait");
            assert_eq!(engine.waiting(Some(&id("b"))), 1);
        }
        request = wire.next() => panic!("sent while the found turn runs: {request}"),
    }
    wire.send(note("turn/completed", "b", "existing", "completed"));
    let frame = delivered(&mut wire, "t1", "workspaceWrite").await;
    assert!(marked_by_a(&frame, "Check the deck."), "{frame}");
    engine.shutdown().await;
}

/// The engine with threads `a` and `b` recorded as an earlier run left them:
/// `b` with `settings` and, where `assigned`, assigned by `a`.
async fn recorded_with(name: &str, settings: Option<TurnSettings>, assigned: bool) -> (Engine, tokio::sync::mpsc::UnboundedReceiver<Wire>, Wire, String) {
    let (engine, wires, mut wire, codex, folder) = start_engine(name, None).await;
    codex.hold("thread/list");
    let cwd = folder.display().to_string();
    let project = crate::projects::project_for(&folder).unwrap().id;
    for (named, settings) in [("a", None), ("b", settings)] {
        engine.record_route(Harness::Codex, ThreadSummary { id: id(named), harness: Harness::Codex, project: project.clone(), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 1, settings });
    }
    if assigned {
        engine.record_assignment(&id("b"), &id("a"));
    }
    let mut adding = tokio::spawn({
        let (engine, folder) = (engine.clone(), folder.clone());
        async move { engine.add_project(folder).await }
    });
    wire.answer("thread/list", json!({"data": listed(&cwd), "nextCursor": null})).await;
    loop {
        tokio::select! {
            added = &mut adding => break added.unwrap().expect("the project is added"),
            // A thread's subagents, which these have none of.
            frame = wire.next() => match frame["method"].as_str() {
                Some("thread/list") => wire.send(json!({"id": frame["id"], "result": {"data": [], "nextCursor": null}})),
                _ => panic!("unexpected {frame}"),
            },
        }
    };
    (engine, wires, wire, cwd)
}

/// An assigned thread keeps to the policy its first turn was bounded at,
/// whoever's message starts a later turn and after a restart, and a saved
/// access higher than Codex resumed the thread at is not used.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assigned_threads_later_turns_keep_its_bounded_policy_and_a_saved_access_runs_no_higher_than_codex_resumed_it() {
    let ask = || Some(TurnSettings { access: Access::Ask, values: [("model".to_string(), "gpt-6.2-sol".to_string())].into() });
    for (assigned, resumed, expected) in [
        (true, "workspaceWrite", json!({"excludeSlashTmp": true, "excludeTmpdirEnvVar": true, "networkAccess": false, "type": "workspaceWrite", "writableRoots": []})),
        (false, "workspaceWrite", json!({"excludeSlashTmp": false, "excludeTmpdirEnvVar": false, "networkAccess": false, "type": "workspaceWrite", "writableRoots": []})),
        (false, "readOnly", json!({"networkAccess": false, "type": "readOnly"})),
    ] {
        let (engine, _wires, mut wire, _) = recorded_with(&format!("deliver-bounded-{assigned}-{resumed}"), ask(), assigned).await;
        let posting = from_a(&engine, "b", "Go.");
        let frame = delivered(&mut wire, "t1", resumed).await;
        posting.await.unwrap().expect("delivered");
        assert_eq!(frame["params"]["sandboxPolicy"], expected, "assigned {assigned}, resumed at {resumed}");
        engine.shutdown().await;
    }
}

/// An assignment made before the routing index kept them is read from the
/// thread's first message, once Codex says the thread is no fork, and held in
/// memory until its close is read; a fork of it stays its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assignment_made_before_the_index_kept_them_is_recovered_and_its_fork_is_not() {
    let (engine, _wires, mut wire, codex, folder) = start_engine("deliver-legacy", None).await;
    codex.hold("thread/list");
    // As the engine before this one marked a brief: no line break after the mark.
    let brief = r#"<thread-message from="a"/>Check the piles."#;
    let mut fork = thread("c", "", brief);
    fork["forkedFromId"] = json!("b");
    add_listing(&engine, &mut wire, &folder, vec![thread("a", "", "lead"), thread("b", "", brief), fork]).await;
    let relation = |t: &str| engine.snapshot().threads.into_iter().find(|s| s.id.0 == t).and_then(|s| s.assigned_by);
    assert_eq!((relation("b"), relation("c")), (Some(id("a")), None));
    let index = std::fs::read_to_string(folder.parent().unwrap().join("state/routing.json")).unwrap();
    assert!(!index.contains("assignedBy") && !index.contains("closed") && !index.contains("unconfirmed"), "kept in memory until its close is read: {index}");
    engine.shutdown().await;
}

/// An assignment made before the routing index kept them, which its assigner
/// closed then, as its history says: it reports nothing, and is kept closed.
/// An open one beside it reports; a fork of the closed one is its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assignment_closed_before_the_index_kept_them_reports_nothing_and_an_open_one_reports() {
    let (engine, _wires, mut wire, codex, folder) = start_engine("deliver-legacy-closed", None).await;
    codex.hold("thread/list");
    let cwd = folder.display().to_string();
    let brief = r#"<thread-message from="a"/>Check the piles."#;
    let mut fork = thread("d", "", brief);
    fork["forkedFromId"] = json!("b");
    add_listing(&engine, &mut wire, &folder, vec![thread("a", "", "lead"), thread("b", "", brief), thread("c", "", brief), fork]).await;
    let relation = |t: &str| engine.snapshot().threads.into_iter().find(|s| s.id.0 == t).and_then(|s| s.assigned_by);
    assert_eq!((relation("b"), relation("c"), relation("d")), (Some(id("a")), Some(id("a")), None));
    // The assigner's own calls, as the engine before this one recorded them: one closed b; one to close c failed.
    let closed = json!({"id": "tclose", "status": "completed", "error": null, "items": [{"type": "dynamicToolCall", "id": "call_close", "namespace": "chirality", "tool": "close", "arguments": {"thread": "b"}, "status": "completed", "success": true, "contentItems": [{"type": "inputText", "text": "{\"closed\":true,\"thread\":\"b\"}"}]}, {"type": "dynamicToolCall", "id": "call_refused", "namespace": "chirality", "tool": "close", "arguments": {"thread": "c"}, "status": "failed", "success": false, "contentItems": [{"type": "inputText", "text": "This thread did not assign that thread."}]}]});
    let answer_until_start = async |wire: &mut Wire, limit: Duration| -> Option<Value> {
        let end = tokio::time::Instant::now() + limit;
        while tokio::time::Instant::now() < end {
            let Ok(frame) = tokio::time::timeout(Duration::from_millis(300), wire.next()).await else { continue };
            let who = frame["params"]["threadId"].as_str().unwrap_or_default().to_string();
            let result = match frame["method"].as_str() {
                Some("thread/read") => json!({"thread": thread(&who, &cwd, if who == "a" { "lead" } else { brief })}),
                Some("thread/turns/list") if who == "a" => json!({"data": [closed.clone()], "nextCursor": null}),
                Some("thread/turns/list") => json!({"data": [kept(if who == "b" { "t2" } else { "t3" }, "A message.", "Finished.")], "nextCursor": null}),
                Some("thread/resume") => json!({"thread": thread(&who, &cwd, "lead"), "sandbox": {"type": "readOnly"}}),
                Some("turn/start") => return Some(frame),
                _ => panic!("unexpected {frame}"),
            };
            wire.send(json!({"id": frame["id"], "result": result}));
        }
        None
    };
    wire.send(note("turn/started", "b", "t2", "inProgress"));
    wire.send(note("turn/completed", "b", "t2", "completed"));
    assert_eq!(answer_until_start(&mut wire, Duration::from_secs(3)).await, None, "the closed assignment reported");
    let index = std::fs::read_to_string(folder.parent().unwrap().join("state/routing.json")).unwrap();
    let route = |t: &str| serde_json::from_str::<Value>(&index).unwrap()["threads"].as_array().unwrap().iter().find(|r| r["native"] == t).cloned().unwrap();
    assert_eq!((route("b")["closed"].clone(), route("b").get("unconfirmed").cloned()), (json!(true), None), "kept closed: {index}");
    wire.send(note("turn/started", "c", "t3", "inProgress"));
    wire.send(note("turn/completed", "c", "t3", "completed"));
    let report = answer_until_start(&mut wire, Duration::from_secs(5)).await.expect("the open assignment reports");
    let sent = report["params"]["input"][0]["text"].as_str().unwrap_or_default();
    let (from, said) = crate::assignment::mark::parse(sent).expect("a marked report");
    assert_eq!((report["params"]["threadId"].as_str(), from.thread, from.report, said), (Some("a"), id("c"), Some(TurnEnd::Completed), "Finished."));
    let index = std::fs::read_to_string(folder.parent().unwrap().join("state/routing.json")).unwrap();
    let c = serde_json::from_str::<Value>(&index).unwrap()["threads"].as_array().unwrap().iter().find(|r| r["native"] == "c").cloned().unwrap();
    assert_eq!((c.get("closed"), c.get("unconfirmed")), (None, None), "read once, open: {index}");
    engine.shutdown().await;
}
