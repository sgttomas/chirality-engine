//! Supplier acknowledgement, delivery through the public event stream,
//! and a host decision are three separate points in the exchange.

use std::time::Duration;

use serde_json::json;

use super::*;
use crate::testkit::{
    harness,
    indication::{driver::Prompt, host::Host},
};
use crate::{Access, Event, ItemBody};

#[tokio::test]
async fn accepting_a_steer_before_echoing_it_cannot_hide_an_unanswered_write() {
    for id in 1..=2 {
        before_echo(id, false).await;
    }
}

#[tokio::test]
async fn a_previous_turns_observation_cannot_clear_an_unanswered_write_sent_again() {
    for id in 1..=2 {
        before_echo(id, true).await;
    }
}

async fn before_echo(id: u32, repeated: bool) {
    let owner = program(id);
    let mut site = Session::open(id, owner.clone(), Harness::Codex).await;
    let b = site.select(Schedule);
    let earlier = if repeated {
        let sent = site.send(&b).await;
        site.driver.finish(&sent.turn).await;
        Some(sent.turn)
    } else {
        None
    };
    let a = site.select(Estimate);
    let first = site.send(&a).await;
    assert_ne!(earlier.as_ref(), Some(&first.turn));
    let engine = site.driver.engine.clone();
    let mut events = engine.subscribe();
    let host = site.driver.host.clone();
    let thread = site.driver.target.clone();
    let before = snapshot(&owner);
    let steer = {
        let wire = &mut site.driver.codex;
        let (sent, frame) = tokio::join!(Host::ask(&host, &engine, &b.reference, harness::settings(Access::Ask)), async {
            let frame = wire.next().await;
            assert_eq!(frame["method"], "turn/steer");
            assert_eq!(frame["params"]["threadId"], thread.0);
            assert_eq!(frame["params"]["expectedTurnId"], first.turn.0);
            wire.send(json!({"id":frame["id"],"result":{}}));
            frame
        });
        sent.unwrap();
        frame
    };
    let accepted = steer["params"]["input"][0]["text"].as_str().unwrap();
    assert_eq!(accepted, host.lock().unwrap().choices[&b.reference].question);
    assert!(engine.snapshot().queued.is_none());
    site.refused(&first, Veto::Ambiguous).await;
    assert_eq!(host.lock().unwrap().choices[&b.reference].observed, earlier);
    verify(&owner, before.clone(), &[]);
    let item = json!({"type":"userMessage","id":"second","content":steer["params"]["input"]});
    site.driver.codex.send(json!({"method":"item/completed","params":{"threadId":thread.0,"turnId":first.turn.0,"item":item}}));
    let turn = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Event::Item { thread: target, turn, item } = events.recv().await.unwrap().event
                && matches!(item.body,ItemBody::UserMessage {ref text,..} if text==accepted)
            {
                assert_eq!(target, thread);
                return turn;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(turn, first.turn);
    let second = Prompt { question: accepted.into(), reference: b.reference.clone(), turn };
    site.refused(&second, Veto::Ambiguous).await;
    assert!(owner.journal.lock().unwrap().admitted.is_empty());
    verify(&owner, before, &[]);
    site.driver.finish(&first.turn).await;
    site.driver.close().await;
}

#[tokio::test]
async fn expiring_one_reference_does_not_assign_the_other_to_its_question() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let a = site.select(Estimate);
    let first = site.send(&a).await;
    let b = site.select(Schedule);
    let second = site.send(&b).await;
    assert_eq!(first.turn, second.turn);
    let before = snapshot(&owner);
    site.refused(&second, Veto::Ambiguous).await;
    site.driver.host.lock().unwrap().choices.remove(&first.reference);
    site.refused(&first, Veto::Access(Denied::Binding(Refusal::Reselect))).await;
    site.refused(&second, Veto::Ambiguous).await;
    verify(&owner, before, &[]);
    assert!(owner.journal.lock().unwrap().jobs.is_empty());
    site.driver.finish(&first.turn).await;
    site.driver.close().await;
}

#[tokio::test]
async fn trading_two_contributing_values_without_changing_the_total_still_invalidates_the_edit() {
    for id in 1..=2 {
        let owner = program(id);
        let mut site = Session::open(id, owner.clone(), Harness::Codex).await;
        let a = site.select(Estimate);
        let prompt = site.send(&a).await;
        let job = site.begin(&prompt, &a.plan).await;
        let different: Cells = [(1, 13), (2, 19)].into();
        assert_eq!(a.plan.basis.inputs.values().sum::<i32>(), different.values().sum::<i32>());
        assert_ne!(a.plan.basis.inputs, different);
        let mut current = snapshot(&owner);
        current.views.get_mut(&Estimate).unwrap().drafts[0].as_mut().unwrap().extend(&different);
        owner.link.replace(Estimate, 0, different.clone());
        let refused = expect_report(&costs(job.id), Stage::Refused(Veto::ChangedDraft));
        assert_eq!(owner.settle(job.id, false, true), Ok(refused.clone()));
        assert_eq!(job.outcome().await, Outcome::Confirmed(refused));
        site.driver.finish(&prompt.turn).await;
        site.driver.close().await;
        assert_eq!(snapshot(&owner), current);
        assert_eq!(*owner.link.writes.lock().unwrap(), [(Estimate, 0, different)]);
        let log = owner.journal.lock().unwrap();
        assert_eq!(log.admitted, [a.plan.id]);
        assert!(log.attempts.is_empty() && log.applied.is_empty());
    }
}

#[tokio::test]
async fn an_independent_choice_can_release_only_the_exact_confirmed_plan_once() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let a = site.select(Estimate);
    let first = site.send(&a).await;
    let b = site.select(Schedule);
    let second = site.send(&b).await;
    let before = snapshot(&owner);
    site.refused(&first, Veto::Ambiguous).await;
    let mismatch = session::Selection { reference: b.reference.clone(), plan: a.plan.clone() };
    assert_eq!(site.host.confirm(&mismatch), Err(Veto::NotRequested));
    site.refused(&second, Veto::Ambiguous).await;
    site.host.confirm(&a).unwrap();
    site.refused(&second, Veto::Ambiguous).await;
    site.host.actor.lock().unwrap().as_mut().unwrap().name = "different caller".into();
    site.refused(&first, Veto::Ambiguous).await;
    site.host.actor.lock().unwrap().as_mut().unwrap().name = "agent-1".into();
    site.refused(&first, Veto::Ambiguous).await;
    site.host.confirm(&a).unwrap();
    site.host.client.grant.lock().unwrap().write = false;
    site.refused(&first, Veto::Access(Denied::Host)).await;
    site.host.client.grant.lock().unwrap().write = true;
    site.refused(&first, Veto::NotRequested).await;
    assert_eq!(site.host.confirm(&a), Err(Veto::NotRequested));
    site.refused(&second, Veto::Ambiguous).await;
    assert!(owner.journal.lock().unwrap().jobs.is_empty());
    verify(&owner, before.clone(), &[]);
    site.host.confirm(&b).unwrap();
    let job = site.begin(&second, &b.plan).await;
    let expected = expect_report(&dates(job.id, 1), Stage::Applied);
    owner.settle(job.id, false, true).unwrap();
    assert_eq!(job.outcome().await, Outcome::Confirmed(expected));
    site.refused(&first, Veto::NotRequested).await;
    site.refused(&second, Veto::NotRequested).await;
    site.driver.finish(&first.turn).await;
    site.driver.close().await;
    verify(&owner, before, &[dates(b.plan.id, 1)]);
}

#[tokio::test]
async fn a_refused_plan_is_spent_and_does_not_block_a_fresh_permitted_turn() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let a = site.select(Estimate);
    let first = site.send(&a).await;
    site.host.client.grant.lock().unwrap().objects.remove(&(Estimate, 2));
    site.refused(&first, Veto::Access(Denied::Object)).await;
    site.driver.finish(&first.turn).await;
    let b = site.select(Schedule);
    let second = site.send(&b).await;
    assert_ne!(first.turn, second.turn);
    let before = snapshot(&owner);
    let job = site.begin(&second, &b.plan).await;
    let expected = expect_report(&dates(job.id, 1), Stage::Applied);
    owner.settle(job.id, false, true).unwrap();
    assert_eq!(job.outcome().await, Outcome::Confirmed(expected));
    site.driver.finish(&second.turn).await;
    site.driver.close().await;
    assert_eq!(owner.journal.lock().unwrap().admitted, [b.plan.id]);
    verify(&owner, before, &[dates(b.plan.id, 1)]);
}

#[tokio::test]
async fn a_read_followed_by_one_change_does_not_mask_its_target() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let read = site.choose(Schedule, "Inspect these rows.");
    let first = site.driver.send(&read).await;
    let write = site.select(Estimate);
    let next = site.send(&write).await;
    assert_eq!(first.turn, next.turn);
    site.refused(&first, Veto::NotRequested).await;
    let before = snapshot(&owner);
    let job = site.begin(&next, &write.plan).await;
    let expected = expect_report(&costs(job.id), Stage::Applied);
    owner.settle(job.id, false, true).unwrap();
    assert_eq!(job.outcome().await, Outcome::Confirmed(expected));
    site.driver.finish(&next.turn).await;
    site.driver.close().await;
    verify(&owner, before, &[costs(write.plan.id)]);
}
