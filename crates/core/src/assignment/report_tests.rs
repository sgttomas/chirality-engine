//! Reports on every harness: in the order their turns ended, said in the
//! turn where one owed cannot be made, dropped with what they report from,
//! and kept across a restart by the routing index alone.

use serde_json::json;

use super::fake::*;
use super::tests::marked;
use super::*;
use crate::api::Harness;
use crate::ports::HarnessAdapter;

async fn assigned(world: &World, lead: &ThreadId, to: Harness, title: &str) -> ThreadId {
    let made = world.answer(lead, "assign", json!({"title": title, "brief": "BRIEF-SENTINEL Go.", "harness": to})).await;
    ThreadId(made["thread"].as_str().unwrap().into())
}

/// The routing index's bytes: they hold each title an assignment gave, and nothing any thread said.
fn index_holds_titles_alone(root: &std::path::Path, titles: &[&str], when: &str) {
    let index = std::fs::read(root.join("state/routing.json")).unwrap();
    let has = |word: &[u8]| index.windows(word.len()).any(|w| w == word);
    assert!(!has(b"SENTINEL"), "{when}: {}", String::from_utf8_lossy(&index));
    for title in titles {
        assert!(has(format!("\"title\": \"{title}\"").as_bytes()), "{when}: {title} in {}", String::from_utf8_lossy(&index));
    }
}

#[tokio::test]
async fn reports_to_one_thread_come_in_the_order_their_turns_ended_and_wait_for_its_turn() {
    for (from, to) in pairs().into_iter().filter(|(_, to)| *to != Harness::Antigravity) {
        let world = World::new(&root(&format!("order-{from:?}-{to:?}")));
        let lead = world.thread(from, Access::Ask).await;
        let (a, b) = (assigned(&world, &lead, to, "A").await, assigned(&world, &lead, Harness::Codex, "B").await);
        world.engine.send(&lead, message("Wait."), at(Access::Ask)).await.unwrap();
        world.end(&b, "B first.").await;
        world.end(&a, "A second.").await;
        world.settled().await;
        assert_eq!(world.fake(from).sent(&lead).len(), 2, "both wait for the lead's running turn");
        world.end(&lead, "Waited.").await;
        world.until("B's report", || world.fake(from).sent(&lead).len() == 3).await;
        world.end(&lead, "Heard B.").await;
        world.until("A's report", || world.fake(from).sent(&lead).len() == 4).await;
        let sent = world.fake(from).sent(&lead);
        assert_eq!(sent[2..], [marked(&b, Some("B"), Some(TurnEnd::Completed), "B first."), marked(&a, Some("A"), Some(TurnEnd::Completed), "A second.")], "{from:?} to {to:?}");
    }
}

#[tokio::test]
async fn a_report_owed_and_not_made_is_said_in_its_turn_and_one_not_owed_says_nothing() {
    for harness in Harness::ALL {
        let world = World::new(&root(&format!("unmade-{harness:?}")));
        let (lead, other) = (world.thread(Harness::Codex, Access::Ask).await, world.thread(harness, Access::Ask).await);
        let mut events = world.engine.subscribe();
        world.answer(&lead, "message", json!({"thread": other.0, "text": "Look."})).await;
        world.fake(harness).unreadable.store(true, std::sync::atomic::Ordering::SeqCst);
        world.end(&other, "Looked.").await;
        world.settled().await;
        let said: Vec<String> = std::iter::from_fn(|| events.try_recv().ok()).filter_map(|n| match n.event {
            Event::Item { thread, item: Item { body: ItemBody::Error { message }, .. }, .. } if thread == other => Some(message),
            _ => None,
        }).collect();
        assert_eq!(said, [format!("This turn's reply was not reported back: {}.", EngineError::Supplier { harness, message: "unreadable".into() })]);
        assert_eq!(world.summary(&other).status, ThreadStatus::Idle, "the thread is as it was");
        assert_eq!(world.fake(Harness::Codex).sent(&lead).len(), 1, "no report");
        let mut events = world.engine.subscribe();
        let worker = assigned(&world, &lead, Harness::Codex, "W").await;
        world.fake(Harness::Codex).unreadable.store(true, std::sync::atomic::Ordering::SeqCst);
        world.engine.send(&worker, message("From the person."), at(Access::Ask)).await.unwrap();
        world.end(&worker, "x").await;
        world.until("the person's message", || world.fake(Harness::Codex).sent(&worker).len() == 2).await;
        world.end(&worker, "y").await;
        world.settled().await;
        assert!(std::iter::from_fn(|| events.try_recv().ok()).all(|n| !matches!(n.event, Event::Item { item: Item { body: ItemBody::Error { .. }, .. }, .. })), "a turn that owed none says nothing");
    }
}

#[tokio::test]
async fn only_the_read_of_history_has_a_deadline() {
    let world = World::new(&root("deadline"));
    let (lead, other) = (world.thread(Harness::ClaudeCode, Access::Ask).await, world.thread(Harness::Antigravity, Access::Ask).await);
    world.answer(&lead, "message", json!({"thread": other.0, "text": "Look."})).await;
    world.fake(Harness::Antigravity).hangs.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut events = world.engine.subscribe();
    world.end(&other, "Looked.").await;
    let said = tokio::time::timeout(report::REPORT_LIMIT * 3, async {
        loop {
            if let Ok(Numbered { event: Event::Item { item: Item { body: ItemBody::Error { message }, .. }, .. }, .. }) = events.recv().await {
                return message;
            }
        }
    });
    assert_eq!(said.await.unwrap(), "This turn's reply was not reported back: its supplier did not answer in time.");
}

#[tokio::test]
async fn archiving_either_thread_drops_its_waiting_report_and_a_refused_one_is_told() {
    let world = World::new(&root("archived"));
    let lead = world.thread(Harness::Antigravity, Access::FullAccess).await;
    let (a, b) = (assigned(&world, &lead, Harness::ClaudeCode, "A").await, assigned(&world, &lead, Harness::Codex, "B").await);
    world.engine.send(&lead, message("Wait."), at(Access::Ask)).await.unwrap();
    world.end(&a, "From A.").await;
    world.end(&b, "From B.").await;
    world.settled().await;
    world.fake(Harness::ClaudeCode).close(&a).await.unwrap();
    world.engine.core().gate.flush().await;
    world.fake(Harness::Antigravity).refuses.lock().unwrap().push("From B.".into());
    world.end(&lead, "Waited.").await;
    world.until("the refusal to be told", || matches!(world.summary(&lead).status, ThreadStatus::Failed { .. })).await;
    assert_eq!(world.fake(Harness::Antigravity).sent(&lead).len(), 2, "neither report started a turn");
    let ThreadStatus::Failed { message: told } = world.summary(&lead).status else { unreachable!() };
    assert_eq!(told, "A message from another thread was not delivered: refused");
}

#[tokio::test]
async fn closing_an_assignment_drops_its_waiting_report_and_no_other() {
    let world = World::new(&root("close-drops"));
    let lead = world.thread(Harness::Codex, Access::Ask).await;
    let (a, b) = (assigned(&world, &lead, Harness::ClaudeCode, "A").await, assigned(&world, &lead, Harness::Codex, "B").await);
    world.engine.send(&lead, message("Wait."), at(Access::Ask)).await.unwrap();
    world.end(&a, "From A.").await;
    world.end(&b, "From B.").await;
    world.settled().await;
    assert_eq!(world.answer(&lead, "close", json!({"thread": a.0})).await, json!({"thread": a.0, "closed": true}));
    world.end(&lead, "Waited.").await;
    world.until("B's report", || world.fake(Harness::Codex).sent(&lead).len() == 3).await;
    world.end(&lead, "Heard B.").await;
    world.settled().await;
    let sent = world.fake(Harness::Codex).sent(&lead);
    assert_eq!(sent[2..], [marked(&b, Some("B"), Some(TurnEnd::Completed), "From B.")], "A's report, waiting when A was closed, is not delivered");
}

#[tokio::test]
async fn a_report_on_an_assignment_closed_as_it_is_queued_is_withdrawn() {
    for busy in [false, true] {
        let world = World::new(&root(&format!("closed-queued-{busy}")));
        let lead = world.thread(Harness::Codex, Access::Ask).await;
        let worker = assigned(&world, &lead, Harness::ClaudeCode, "W").await;
        world.end(&worker, "Done.").await;
        world.until("the report", || world.fake(Harness::Codex).sent(&lead).len() == 2).await;
        world.end(&lead, "Heard.").await;
        if busy {
            world.engine.send(&lead, message("Wait."), at(Access::Ask)).await.unwrap();
        }
        world.answer(&lead, "close", json!({"thread": worker.0})).await;
        let sent = world.fake(Harness::Codex).sent(&lead).len();
        let from = MessageFrom { thread: worker.clone(), title: Some("W".into()), report: Some(TurnEnd::Completed) };
        let posted = world.engine.deliver(&lead, from, crate::queue::Delivery::Report(TurnEnd::Completed), "Late.").await;
        assert!(matches!(posted, Ok(crate::engine::Posted::Later)), "{posted:?}");
        if busy {
            world.end(&lead, "Waited.").await;
        }
        world.settled().await;
        assert_eq!(world.fake(Harness::Codex).sent(&lead).len(), sent, "busy: {busy}: nothing more was sent");
        assert!(world.engine.core().store.turns().waiting(&lead).is_empty(), "busy: {busy}: nothing waits");
    }
}

#[tokio::test]
async fn a_report_is_the_turns_final_answer_not_commentary_after_it() {
    let world = World::new(&root("final-answer"));
    let lead = world.thread(Harness::Codex, Access::Ask).await;
    let worker = assigned(&world, &lead, Harness::Codex, "W").await;
    world.fake(Harness::Codex).end_saying(&worker, vec![("Fine.", Some(MessagePhase::FinalAnswer)), ("Noted.", Some(MessagePhase::Commentary))], TurnState::Completed);
    world.engine.core().gate.flush().await;
    world.until("the report", || world.fake(Harness::Codex).sent(&lead).len() == 2).await;
    assert_eq!(world.fake(Harness::Codex).sent(&lead)[1], marked(&worker, Some("W"), Some(TurnEnd::Completed), "Fine."));
}

#[tokio::test]
async fn after_a_restart_an_open_assignment_reports_a_closed_one_does_not_and_the_index_holds_no_word_of_either() {
    for (from, to) in pairs() {
        let root = root(&format!("restart-{from:?}-{to:?}"));
        let first = World::new(&root);
        let lead = first.thread(from, Access::FullAccess).await;
        let (open, closed) = (assigned(&first, &lead, to, "Open").await, assigned(&first, &lead, to, "Closed").await);
        index_holds_titles_alone(&root, &["Open", "Closed"], "as they are made");
        first.end(&open, "OPEN-REPLY-SENTINEL").await;
        first.end(&closed, "CLOSED-REPLY-SENTINEL").await;
        first.settled().await;
        first.answer(&lead, "close", json!({"thread": closed.0})).await;
        index_holds_titles_alone(&root, &["Open", "Closed"], "after the close");
        first.engine.shutdown().await;

        let again = World::again(&root);
        assert_eq!((again.summary(&open).assigned_by, again.summary(&closed).assigned_by), (Some(lead.clone()), Some(lead.clone())));
        for (thread, text) in [(&open, "OPEN-MESSAGE-SENTINEL"), (&closed, "CLOSED-MESSAGE-SENTINEL")] {
            again.answer(&lead, "message", json!({"thread": thread.0, "text": text})).await;
            again.end(thread, "AFTER-SENTINEL").await;
        }
        // A turn its assigner's message opened that the engine did not see start.
        started_unseen(&again, &open, &marked(&lead, None, None, "UNSEEN-SENTINEL")).await;
        again.end(&open, "UNSEEN-REPLY-SENTINEL").await;
        started_unseen(&again, &closed, &marked(&lead, None, None, "UNSEEN-SENTINEL")).await;
        again.end(&closed, "UNSEEN-REPLY-SENTINEL").await;
        again.settled().await;
        let reports: Vec<String> = again.fake(from).sent(&lead).into_iter().filter_map(|text| mark::parse(&text).map(|(from, text)| format!("{}: {text}", from.thread.0))).collect();
        assert_eq!(reports, [format!("{}: AFTER-SENTINEL", open.0)], "{from:?} to {to:?}: the open one's report waits for the lead's turn");
        again.end(&lead, "Heard.").await;
        again.until("the unseen turn's report", || again.fake(from).sent(&lead).len() == 2).await;
        assert_eq!(again.fake(from).sent(&lead)[1], marked(&open, Some("Open"), Some(TurnEnd::Completed), "UNSEEN-REPLY-SENTINEL"));
        assert_eq!((again.summary(&open).title.as_deref(), again.summary(&closed).title.as_deref()), (Some("Open"), Some("Closed")), "{from:?} to {to:?}");
        index_holds_titles_alone(&root, &["Open", "Closed"], "after the restart");
        again.settled().await;
        drop(first);
    }
}

#[tokio::test]
async fn a_stopped_or_failed_turn_reports_how_it_ended_and_one_not_ended_reports_nothing() {
    let world = World::new(&root("ends"));
    let lead = world.thread(Harness::Codex, Access::FullAccess).await;
    let worker = assigned(&world, &lead, Harness::ClaudeCode, "W").await;
    let fake = world.fake(Harness::ClaudeCode);
    let heard = async |state: TurnState, reply: &str, end: TurnEnd| {
        fake.end(&worker, reply, state);
        world.engine.core().gate.flush().await;
        world.settled().await;
        assert_eq!(world.fake(Harness::Codex).sent(&lead).last(), Some(&marked(&worker, Some("W"), Some(end), reply)));
        world.end(&lead, "Heard.").await;
        world.settled().await;
    };
    heard(TurnState::Interrupted, "Stopped here.", TurnEnd::Stopped).await;
    world.answer(&lead, "message", json!({"thread": worker.0, "text": "Again."})).await;
    heard(TurnState::Failed { message: "boom".into() }, "Broke.", TurnEnd::Failed).await;
    // A read says how the thread's latest turn failed.
    assert_eq!(world.answer(&lead, "read", json!({"thread": worker.0})).await["error"], "boom");
    world.answer(&lead, "message", json!({"thread": worker.0, "text": "Once more."})).await;
    let heard = world.fake(Harness::Codex).sent(&lead).len();
    fake.end(&worker, "Still going.", TurnState::Running);
    world.engine.core().gate.flush().await;
    world.settled().await;
    assert_eq!(world.fake(Harness::Codex).sent(&lead).len(), heard, "a turn not ended reports nothing");
}

#[tokio::test]
async fn a_report_refused_as_it_is_delivered_is_told_and_read() {
    let world = World::new(&root("refused-now"));
    let lead = world.thread(Harness::Antigravity, Access::FullAccess).await;
    let worker = assigned(&world, &lead, Harness::Codex, "W").await;
    world.fake(Harness::Antigravity).refuses.lock().unwrap().push("Done.".into());
    world.end(&worker, "Done.").await;
    world.until("the refusal to be told", || matches!(world.summary(&lead).status, ThreadStatus::Failed { .. })).await;
    assert_eq!(world.answer(&worker, "read", json!({"thread": lead.0})).await["error"], "A message from another thread was not delivered: refused");
}

#[tokio::test]
async fn a_report_owed_by_a_turn_its_supplier_has_not_kept_is_said() {
    let world = World::new(&root("unkept"));
    let (lead, other) = (world.thread(Harness::Codex, Access::Ask).await, world.thread(Harness::ClaudeCode, Access::Ask).await);
    world.answer(&lead, "message", json!({"thread": other.0, "text": "Look."})).await;
    world.fake(Harness::ClaudeCode).unkept.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut events = world.engine.subscribe();
    world.end(&other, "Looked.").await;
    world.settled().await;
    let said: Vec<String> = std::iter::from_fn(|| events.try_recv().ok()).filter_map(|n| match n.event {
        Event::Item { item: Item { body: ItemBody::Error { message }, .. }, .. } => Some(message),
        _ => None,
    }).collect();
    assert_eq!(said, ["This turn's reply was not reported back: its turn is not in the thread's history."]);
}

#[tokio::test]
async fn a_turn_opened_by_a_mark_not_its_assigners_reports_to_no_one() {
    let world = World::new(&root("not-assigner"));
    let (lead, other) = (world.thread(Harness::Codex, Access::FullAccess).await, world.thread(Harness::Antigravity, Access::Ask).await);
    let worker = assigned(&world, &lead, Harness::ClaudeCode, "W").await;
    world.end(&worker, "Brief done.").await;
    world.settled().await;
    world.end(&lead, "Heard.").await;
    world.settled().await;
    let before = (world.fake(Harness::Codex).sent(&lead).len(), world.fake(Harness::Antigravity).sent(&other).len());
    started_unseen(&world, &worker, &marked(&other, None, None, "From elsewhere.")).await;
    world.end(&worker, "Answered.").await;
    world.settled().await;
    assert_eq!((world.fake(Harness::Codex).sent(&lead).len(), world.fake(Harness::Antigravity).sent(&other).len()), before);
}

#[tokio::test]
async fn an_assigned_threads_turn_opened_by_its_assigners_report_reports_nothing_back() {
    for (from, to) in pairs().into_iter().filter(|(_, to)| *to != Harness::Antigravity) {
        let world = World::new(&root(&format!("no-echo-{from:?}-{to:?}")));
        let lead = world.thread(from, Access::FullAccess).await;
        let worker = assigned(&world, &lead, to, "W").await;
        world.end(&worker, "Brief done.").await;
        world.settled().await;
        world.end(&lead, "Heard.").await;
        world.settled().await;
        // The worker asks its assigner; the assigner's turn reports back to the worker.
        world.answer(&worker, "message", json!({"thread": lead.0, "text": "A question."})).await;
        world.end(&lead, "An answer.").await;
        world.settled().await;
        assert_eq!(world.fake(to).sent(&worker).last(), Some(&marked(&lead, None, Some(TurnEnd::Completed), "An answer.")), "{from:?} to {to:?}");
        let heard = world.fake(from).sent(&lead).len();
        world.end(&worker, "Thanks.").await;
        world.settled().await;
        assert_eq!(world.fake(from).sent(&lead).len(), heard, "{from:?} to {to:?}: a report's turn reports nothing, to its assigner neither");
    }
}

#[tokio::test]
async fn a_look_with_no_answer_holds_no_other_threads_reports() {
    let world = World::new(&root("apart"));
    let (held, other) = (world.thread(Harness::Codex, Access::FullAccess).await, world.thread(Harness::ClaudeCode, Access::Ask).await);
    let (slow, quick) = (assigned(&world, &held, Harness::Antigravity, "Slow").await, assigned(&world, &other, Harness::Codex, "Quick").await);
    world.fake(Harness::Antigravity).hangs.store(true, std::sync::atomic::Ordering::SeqCst);
    world.end(&slow, "Slow done.").await;
    world.end(&quick, "Quick done.").await;
    world.until("the other assigner's report", || world.fake(Harness::ClaudeCode).sent(&other).len() == 2).await;
    assert_eq!(world.fake(Harness::ClaudeCode).sent(&other)[1], marked(&quick, Some("Quick"), Some(TurnEnd::Completed), "Quick done."));
    assert_eq!(world.fake(Harness::Codex).sent(&held).len(), 1, "the look at the slow turn has no answer yet");
}

#[tokio::test]
async fn a_turn_owing_no_one_that_ends_while_an_assignment_opens_is_looked_at_and_reports_nothing() {
    let world = World::new(&root("opening"));
    let (lead, other) = (world.thread(Harness::Codex, Access::FullAccess).await, world.thread(Harness::ClaudeCode, Access::Ask).await);
    world.settled().await;
    // As while the lead's `assign` waits for its thread to open.
    let opening = world.engine.core().assignments.opening(&lead);
    world.engine.send(&other, message("Go on."), at(Access::Ask)).await.unwrap();
    world.end(&other, "Went on.").await;
    world.settled().await;
    drop(opening);
    assert_eq!(world.fake(Harness::Codex).sent(&lead).len(), 1, "the person's turn reports to no one");
}

#[tokio::test]
async fn a_turn_with_only_commentary_reports_its_last_message() {
    let world = World::new(&root("commentary-only"));
    let lead = world.thread(Harness::Codex, Access::Ask).await;
    let worker = assigned(&world, &lead, Harness::Codex, "W").await;
    let fake = world.fake(Harness::Codex);
    fake.end_saying(&worker, vec![("First.", Some(MessagePhase::Commentary)), ("Last.", Some(MessagePhase::Commentary))], TurnState::Completed);
    world.engine.core().gate.flush().await;
    world.until("the report", || fake.sent(&lead).len() == 2).await;
    assert_eq!(fake.sent(&lead)[1], marked(&worker, Some("W"), Some(TurnEnd::Completed), "Last."));
}

#[tokio::test]
async fn closing_an_assignment_does_not_cancel_a_report_to_another_sender() {
    let world = World::new(&root("other-sender"));
    let lead = world.thread(Harness::Codex, Access::Ask).await;
    let other = world.thread(Harness::Codex, Access::Ask).await;
    let worker = assigned(&world, &lead, Harness::Codex, "W").await;
    world.answer(&lead, "close", json!({"thread": worker.0})).await;
    world.end(&worker, "Brief done.").await;
    world.settled().await;
    world.answer(&other, "message", json!({"thread": worker.0, "text": "A question."})).await;
    world.end(&worker, "An answer.").await;
    world.settled().await;
    assert_eq!(world.fake_of(&lead).sent(&lead).len(), 1);
    assert_eq!(world.fake_of(&other).sent(&other)[1], marked(&worker, Some("W"), Some(TurnEnd::Completed), "An answer."));
}
