//! The person's waiting messages, as a subscriber and a fresh read see them.

use std::time::Duration;

use super::queue_tests::{WITHOUT_STEER, engine_over, given, message, send};
use super::tests::any_settings;
use super::*;
use crate::sink::StreamEvent;

async fn open(engine: &Engine, text: &str) -> ThreadId {
    engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message(text), any_settings()).await.unwrap()
}

fn drain(events: &mut broadcast::Receiver<Numbered>) -> Vec<Event> {
    std::iter::from_fn(|| events.try_recv().ok().map(|n| n.event)).collect()
}

fn removed(events: &[Event]) -> Vec<u64> {
    events.iter().filter_map(|e| match e {
        Event::Dequeued { id } => Some(*id),
        _ => None,
    }).collect()
}

#[tokio::test]
async fn a_snapshot_after_a_gap_recovers_each_personal_send_in_order_and_only_those_sends() {
    let (engine, _, root) = engine_over("queued-gap", vec![HarnessAction::Send, HarnessAction::Archive, HarnessAction::Mention]);
    let (a, b) = (open(&engine, "one").await, open(&engine, "two").await);
    let from = |report| MessageFrom { thread: b.clone(), title: None, report };
    let mut events = engine.subscribe();
    let before = engine.snapshot().seq;
    send(&engine, &a, "same").await;
    engine.deliver(&a, from(None), Delivery::Message, "another thread").await.unwrap();
    engine.deliver(&a, from(Some(TurnEnd::Completed)), Delivery::Report(TurnEnd::Completed), "a report").await.unwrap();
    let mut other = message("elsewhere");
    other.workflow = Some(WorkflowId("plan".into()));
    other.threads.push(ThreadRef { thread: a.clone(), title: None });
    engine.send(&b, other.clone(), any_settings()).await.unwrap();
    send(&engine, &a, "same").await;

    let mut after_gap = engine.subscribe();
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.seq, before + 3);
    let queued = snapshot.queued.unwrap();
    assert_eq!(queued.len(), 3);
    assert!(queued[0].id < queued[1].id && queued[1].id < queued[2].id);
    for (i, (thread, message)) in [(&a, message("same")), (&b, other), (&a, message("same"))].into_iter().enumerate() {
        assert_eq!((&queued[i].thread, &queued[i].message), (thread, &message));
        assert_eq!(events.try_recv().unwrap(), Numbered { seq: before + i as u64 + 1, event: Event::Queued { queued: queued[i].clone() } });
    }
    assert_eq!(engine.read_thread(&a).await.unwrap().turns.len(), 1);
    assert_eq!(engine.snapshot().queued.as_ref(), Some(&queued));

    engine.archive(&a).await.unwrap();
    let left = engine.snapshot();
    assert_eq!(left.queued, Some(vec![queued[1].clone()]));
    let lost = drain(&mut after_gap);
    assert_eq!(lost, [Event::Dequeued { id: queued[0].id }, Event::Dequeued { id: queued[2].id }, Event::ThreadRemoved { thread: a }]);
    assert_eq!(left.seq, snapshot.seq + lost.len() as u64);
    engine.receiver_closed(&b);
    assert_eq!(after_gap.try_recv().unwrap(), Numbered { seq: left.seq + 1, event: Event::Dequeued { id: queued[1].id } });
    assert_eq!(engine.snapshot().queued, None);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_claim_waits_through_a_supplier_turn_until_its_own_start_and_a_late_result_cannot_retire_the_next() {
    let (engine, turns, root) = engine_over("queued-handoff", WITHOUT_STEER.to_vec());
    let thread = open(&engine, "first").await;
    send(&engine, &thread, "one pends").await;
    send(&engine, &thread, "two pends").await;
    let queued = engine.snapshot().queued.unwrap();
    let mut events = engine.subscribe();
    turns.end(&thread, "first");
    given(&turns, &["open first", "prompt one pends"]).await;
    assert_eq!(engine.snapshot().queued.as_ref(), Some(&queued), "claim keeps both messages visible");
    let beside = StreamEvent::SupplierTurnStarted { thread: thread.clone(), turn: TurnId("beside".into()) };
    turns.sink.commit(vec![Update::Stream(beside)]).unwrap();
    turns.end(&thread, "beside");
    turns.end(&thread, "first");
    assert_eq!(engine.snapshot().queued.as_ref(), Some(&queued));
    assert!(removed(&drain(&mut events)).is_empty());

    turns.begin(&thread, "one pends");
    let started = drain(&mut events);
    assert_eq!(removed(&started), [queued[0].id]);
    assert!(matches!(started.as_slice(), [Event::Thread { .. }, Event::Dequeued { .. }, Event::TurnStarted { .. }, Event::Item { item, .. }]
        if matches!(&item.body, ItemBody::UserMessage { text, from: None, .. } if text == "one pends")));
    turns.end(&thread, "one pends");
    given(&turns, &["open first", "prompt one pends", "prompt two pends"]).await;
    engine.core().store.delivered(&thread, queued[0].id, true);
    assert_eq!(engine.snapshot().queued, Some(vec![queued[1].clone()]));
    assert!(removed(&drain(&mut events)).is_empty());

    let task = engine.core().deliverer.lock().unwrap().take().unwrap();
    task.abort();
    tokio::time::timeout(Duration::from_secs(3), async {
        while engine.snapshot().queued.is_some() {
            tokio::task::yield_now().await;
        }
    }).await.expect("dropping the pending delivery retires it");
    assert_eq!(drain(&mut events), [Event::Dequeued { id: queued[1].id }]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn fast_refusal_and_delivery_each_retire_one_entry_and_only_delivery_has_a_user_item() {
    let (engine, turns, root) = engine_over("queued-fast", WITHOUT_STEER.to_vec());
    let thread = open(&engine, "first").await;
    send(&engine, &thread, "refused").await;
    send(&engine, &thread, "sent").await;
    let queued = engine.snapshot().queued.unwrap();
    let mut events = engine.subscribe();
    turns.end(&thread, "first");
    given(&turns, &["open first", "prompt refused", "prompt sent"]).await;
    let seen = drain(&mut events);
    assert_eq!(removed(&seen), [queued[0].id, queued[1].id]);
    let users: Vec<_> = seen.iter().filter_map(|e| match e {
        Event::Item { item: Item { body: ItemBody::UserMessage { text, .. }, .. }, .. } => Some(text.as_str()),
        _ => None,
    }).collect();
    assert_eq!(users, ["sent"]);
    assert_eq!(engine.snapshot().queued, None);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn removal_and_shutdown_each_retire_claimed_and_waiting_messages_once() {
    for archive in [false, true] {
        let (engine, turns, root) = engine_over(&format!("queued-stop-{archive}"), vec![HarnessAction::Send, HarnessAction::Archive]);
        let thread = open(&engine, "first").await;
        send(&engine, &thread, "pends").await;
        send(&engine, &thread, "waiting").await;
        let queued = engine.snapshot().queued.unwrap();
        turns.end(&thread, "first");
        given(&turns, &["open first", "prompt pends"]).await;
        let mut events = engine.subscribe();
        if archive {
            engine.archive(&thread).await.unwrap();
            assert_eq!(engine.snapshot().queued, None);
        }
        engine.shutdown().await;
        if !archive {
            assert!(matches!(engine.send(&thread, message("late"), any_settings()).await, Err(EngineError::Invalid { .. })));
        }
        engine.shutdown().await;
        assert_eq!(engine.snapshot().queued, None);
        assert_eq!(removed(&drain(&mut events)), [queued[0].id, queued[1].id]);
        let _ = std::fs::remove_dir_all(root);
    }
}

#[tokio::test]
async fn held_events_keep_the_same_ids_and_send_order_as_the_snapshot() {
    let (engine, _, root) = engine_over("queued-held", WITHOUT_STEER.to_vec());
    let first = open(&engine, "first").await;
    let mut events = engine.subscribe();
    let held = engine.core().store.opening(Harness::ClaudeCode);
    let second = open(&engine, "second").await;
    send(&engine, &second, "held").await;
    send(&engine, &first, "visible").await;
    let queued = engine.snapshot().queued.unwrap();
    assert_eq!((&queued[0].thread, &queued[1].thread), (&second, &first));
    assert_eq!(drain(&mut events), [Event::Queued { queued: queued[1].clone() }]);
    engine.receiver_closed(&second);
    assert!(drain(&mut events).is_empty());
    drop(held);
    let changes: Vec<_> = drain(&mut events).into_iter().filter(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. })).collect();
    assert_eq!(changes, [Event::Queued { queued: queued[0].clone() }, Event::Dequeued { id: queued[0].id }]);
    assert_eq!(engine.snapshot().queued, Some(vec![queued[1].clone()]));
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_first_send_after_shutdown_starts_no_deliverer_and_queues_nothing() {
    let (engine, turns, root) = engine_over("queued-after-shutdown", WITHOUT_STEER.to_vec());
    let thread = open(&engine, "first").await;
    assert!(engine.core().deliverer.lock().unwrap().is_none());
    engine.shutdown().await;
    let mut events = engine.subscribe();
    assert!(matches!(engine.send(&thread, message("late"), any_settings()).await, Err(EngineError::Invalid { .. })));
    assert!(engine.core().deliverer.lock().unwrap().is_none());
    assert_eq!(turns.calls(), ["open first"]);
    assert!(drain(&mut events).is_empty());
    assert_eq!(engine.snapshot().queued, None);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn archiving_a_sender_drops_its_delivery_without_retiring_the_persons_message() {
    let (engine, _, root) = engine_over("queued-sender", WITHOUT_STEER.to_vec());
    let (to, from) = (open(&engine, "receiver").await, open(&engine, "sender").await);
    engine.send_from(&to, from.clone(), None, message("from sender")).await.unwrap();
    send(&engine, &to, "from person").await;
    let waiting = engine.snapshot().queued.unwrap();
    let mut events = engine.subscribe();
    assert_eq!(engine.waiting(Some(&to)), 2);
    engine.sender_archived(&from);
    assert_eq!(engine.waiting(Some(&to)), 1);
    assert_eq!(engine.snapshot().queued, Some(waiting));
    assert!(drain(&mut events).is_empty());
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn the_observed_delivery_reserves_an_idle_thread_once_and_uses_distinct_tokens() {
    let (engine, _, root) = engine_over("queued-observed", WITHOUT_STEER.to_vec());
    let observed = engine.gate().observed();
    let first = ThreadId("claudeCode:first".into());
    let second = ThreadId("claudeCode:second".into());
    let token = observed.delivering(&first).unwrap();
    assert_ne!(observed.delivering(&second).unwrap(), token);
    assert!(observed.stands(&first).starts_with("Delivering"));
    assert_eq!(observed.delivering(&first), None);
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
