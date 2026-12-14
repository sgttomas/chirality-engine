//! Two questions about drafts while a conversation is busy. The observer
//! keeps the person's intent independently of the host and supplier.

pub(super) mod driver;
pub(super) mod host;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::{Event, Harness, ItemBody, ProjectId, ThreadId, TurnId};
use View::{Estimate, Schedule};
use driver::{Answer, Driver, Prompt};
use host::{Cells, Host, Reading, Reference, Refusal, Reply, Sheet, View, Workbook};

pub(super) fn workbook(offset: i32) -> Workbook {
    let sheet = |saved: Cells, draft: Cells| Sheet { saved, drafts: vec![Some(draft)], highlights: vec![] };
    let views = BTreeMap::from([
        (Estimate, sheet([(1, 1), (2, 2), (3, 3), (4, 4)].into(), [(1, 11 + offset), (2, 12 + offset), (3, 13 + offset), (4, -14)].into())),
        (Schedule, sheet([(7, 7), (8, 8)].into(), [(7, 27 + offset), (8, 28 + offset)].into())),
    ]);
    Workbook { views, reads: vec![] }
}

pub(super) async fn open(instance: u32, harness: Harness, offset: i32) -> Driver {
    let host = Host::new(instance, Arc::new(Mutex::new(workbook(offset))), (ThreadId("other".into()), Schedule));
    Driver::open(host, harness).await
}

fn choose(driver: &Driver, view: View, question: &str) -> Reference {
    let mut host = driver.host.lock().unwrap();
    {
        let sheet = &host.book().views[&view];
        assert_ne!(sheet.drafts.last().unwrap().as_ref().unwrap(), &sheet.saved);
    }
    host.focus = (driver.target.clone(), view);
    host.choose(&driver.engine, question).unwrap()
}

const FIRST: &str = "Which costs were selected?";
const SECOND: &str = "Which dates were selected?";

fn original(view: View) -> Reading {
    let rows = match view {
        Estimate => [(1, 11), (2, 12), (3, 13)].into(),
        Schedule => [(7, 27), (8, 28)].into(),
    };
    Reading { view, revision: 0, rows }
}

// The observer takes the chosen row IDs from the scenario, independently of
// the workbook's filter and the host's marks.
fn before(driver: &Driver, view: View, ids: &[u16]) -> Reading {
    let host = driver.host.lock().unwrap();
    let sheet = &host.book().views[&view];
    let draft = sheet.drafts.last().unwrap().as_ref().unwrap();
    let rows = ids
        .iter()
        .map(|id| {
            assert_ne!(sheet.saved[id], draft[id]);
            (*id, draft[id])
        })
        .collect();
    Reading { view, revision: sheet.drafts.len() - 1, rows }
}

fn move_away(driver: &Driver) {
    let mut host = driver.host.lock().unwrap();
    host.focus = (driver.other.clone(), Schedule);
    let views = &mut host.book().views;
    views.get_mut(&Estimate).unwrap().drafts.push(Some([(1, -91), (2, 92), (3, 93), (4, 94)].into()));
    views.get_mut(&Schedule).unwrap().drafts.push(Some([(7, 77), (8, 78)].into()));
}

fn matches_choice(reply: &Reply, key: &Reference, expected: &Reading) -> bool {
    !reply.read.rows.is_empty() && &reply.reference == key && &reply.read == expected
}

fn check(driver: &Driver, answer: &Answer, key: &Reference, expected: &Reading) {
    assert!(!answer.failed, "{}", answer.text);
    let reply = serde_json::from_str::<Reply>(&answer.text).unwrap();
    assert!(matches_choice(&reply, key, expected), "{reply:?} vs {expected:?}");
    let host = driver.host.lock().unwrap();
    assert_eq!(host.book().reads.last(), Some(expected));
    assert_eq!(host.book().views[&expected.view].highlights.last(), Some(&(expected.revision, expected.rows.keys().copied().collect())));
}

async fn faithfully(driver: &mut Driver, prompt: &Prompt, expected: &Reading) -> Answer {
    let answer = driver.inspect(Some(&prompt.reference), &prompt.turn).await;
    check(driver, &answer, &prompt.reference, expected);
    driver.return_answer(&answer).await;
    answer
}

async fn first(driver: &mut Driver) -> Prompt {
    let key = choose(driver, Estimate, FIRST);
    let prompt = driver.send(&key).await;
    assert_eq!((&prompt.reference, prompt.question.as_str()), (&key, FIRST));
    prompt
}

fn replies(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Item { item, .. } if item.done => match &item.body {
                ItemBody::AgentMessage { text, .. } => Some(text.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn steered_questions_point_back_to_both_drafts_in_reverse_order() {
    let mut driver = open(1, Harness::Codex, 0).await;
    let costs = before(&driver, Estimate, &[1, 2, 3]);
    let a = first(&mut driver).await;
    let dates = before(&driver, Schedule, &[7, 8]);
    let key = choose(&driver, Schedule, SECOND);
    let b = driver.send(&key).await;
    assert_eq!((&b.reference, b.question.as_str()), (&key, SECOND));
    assert_ne!(a.reference, b.reference);
    assert_eq!(a.turn, b.turn);
    move_away(&driver);
    let y = faithfully(&mut driver, &b, &dates).await;
    let x = faithfully(&mut driver, &a, &costs).await;
    assert_ne!(x.call.item, y.call.item);
    trace(&driver, &[dates.clone(), costs.clone()]);

    let current = before(&driver, Estimate, &[2, 3, 4]);
    let follow = driver.host.lock().unwrap().follow(&a.reference, "Reapply the selection").unwrap();
    let c = driver.send(&follow).await;
    assert_eq!(c.reference, follow);
    assert_ne!(follow, a.reference);
    assert_eq!(c.question, "Reapply the selection");
    assert_eq!(current.rows.len(), costs.rows.len());
    assert_ne!(current.rows.keys().collect::<Vec<_>>(), costs.rows.keys().collect::<Vec<_>>());
    let z = faithfully(&mut driver, &c, &current).await;
    trace(&driver, &[dates, costs, current]);
    let events = complete(driver, &[&a, &b, &c]).await;
    assert_eq!(replies(&events), [y.text, x.text, z.text]);
}

#[tokio::test]
async fn queued_questions_each_reach_the_supplier_in_their_own_turn() {
    let mut driver = open(1, Harness::ClaudeCode, 0).await;
    let costs = before(&driver, Estimate, &[1, 2, 3]);
    let a = first(&mut driver).await;
    let dates = before(&driver, Schedule, &[7, 8]);
    let key = choose(&driver, Schedule, SECOND);
    let waiting = driver.enqueue(&key).await;
    assert_ne!(a.reference, key);
    move_away(&driver);
    let x = faithfully(&mut driver, &a, &costs).await;
    driver.finish(&a.turn).await;
    let b = driver.receive().await;
    assert_eq!(waiting, format!("{SECOND}\nReference {}", key.0));
    assert_eq!((&b.reference, b.question.as_str()), (&key, SECOND));
    assert_ne!(a.turn, b.turn);
    let y = faithfully(&mut driver, &b, &dates).await;
    trace(&driver, &[costs, dates]);
    let events = complete(driver, &[&a, &b]).await;
    assert_eq!(replies(&events), [x.text, y.text]);
    let queue: Vec<_> = events.iter().filter(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. })).collect();
    assert!(matches!(queue.as_slice(), [Event::Queued { queued }, Event::Dequeued { id }] if *id == queued.id));
}

fn trace(driver: &Driver, reads: &[Reading]) {
    let host = driver.host.lock().unwrap();
    assert_eq!(host.book().reads, reads);
    for (&view, sheet) in &host.book().views {
        let points: Vec<_> = reads.iter().filter(|r| r.view == view).map(|r| (r.revision, r.rows.keys().copied().collect())).collect();
        assert_eq!(sheet.highlights, points);
    }
}

async fn complete(mut driver: Driver, prompts: &[&Prompt]) -> Vec<Event> {
    driver.finish(&prompts.last().unwrap().turn).await;
    let events = driver.close().await;
    let mut starts = vec![];
    let mut active = None;
    let mut inputs = vec![];
    for event in &events {
        match event {
            Event::TurnStarted { turn, .. } => {
                assert!(active.replace(turn).is_none());
                starts.push(turn);
            }
            Event::TurnEnded { turn, .. } => assert_eq!(active.take(), Some(turn)),
            Event::Item { turn, item, .. } if item.done => {
                assert_eq!(active, Some(turn));
                if let ItemBody::UserMessage { text, .. } = &item.body {
                    inputs.push((turn, text.clone()));
                }
            }
            _ => {}
        }
    }
    let mut turns: Vec<_> = prompts.iter().map(|p| &p.turn).collect();
    turns.dedup();
    assert_eq!(starts, turns);
    assert!(active.is_none());
    let expected: Vec<_> = prompts.iter().map(|p| (&p.turn, format!("{}\nReference {}", p.question, p.reference.0))).collect();
    assert_eq!(inputs, expected);
    events
}

async fn refused(driver: &mut Driver, key: Option<&Reference>, turn: &TurnId, reason: Refusal) {
    let before = driver.host.lock().unwrap().book().clone();
    let reply = driver.inspect(key, turn).await;
    assert!(reply.failed);
    assert_eq!(serde_json::from_str::<Refusal>(&reply.text).unwrap(), reason);
    assert_eq!(*driver.host.lock().unwrap().book(), before);
}

#[tokio::test]
async fn the_same_turn_cannot_tell_which_question_a_valid_reference_was_meant_to_answer() {
    let mut driver = open(1, Harness::Codex, 0).await;
    let a = first(&mut driver).await;
    let second = choose(&driver, Schedule, SECOND);
    let b = driver.send(&second).await;
    assert_eq!(b.turn, a.turn);
    assert_eq!(b.reference, second);
    move_away(&driver);
    let mut returns = vec![];
    for (question, intended, supplied, actual) in [(&a, Estimate, &b, Schedule), (&b, Schedule, &a, Estimate)] {
        let answer = driver.inspect(Some(&supplied.reference), &question.turn).await;
        check(&driver, &answer, &supplied.reference, &original(actual));
        let reply: Reply = serde_json::from_str(&answer.text).unwrap();
        assert!(!matches_choice(&reply, &question.reference, &original(intended)));
        driver.return_answer(&answer).await;
        returns.push(answer.text);
    }
    trace(&driver, &[original(Schedule), original(Estimate)]);
    let events = complete(driver, &[&a, &b]).await;
    assert_eq!(replies(&events), returns);
}

#[test]
fn no_rows_and_equal_counts_with_wrong_identities_both_miss_the_selection() {
    let reference = Reference("sample".into());
    let expected = original(Estimate);
    let mut reply = Reply { reference: reference.clone(), read: expected.clone() };
    assert!(matches_choice(&reply, &reference, &expected));
    reply.read.rows.clear();
    assert!(!matches_choice(&reply, &reference, &expected));
    reply.read.rows = [(2, 11), (3, 12), (4, 13)].into();
    assert_eq!(reply.read.rows.len(), expected.rows.len());
    assert!(!matches_choice(&reply, &reference, &expected));
}

#[tokio::test]
async fn a_queued_turn_can_be_checked_against_its_own_delivered_message() {
    let mut driver = open(1, Harness::ClaudeCode, 0).await;
    let a = first(&mut driver).await;
    let second = choose(&driver, Schedule, SECOND);
    driver.enqueue(&second).await;
    move_away(&driver);
    let x = faithfully(&mut driver, &a, &original(Estimate)).await;
    driver.finish(&a.turn).await;
    let b = driver.receive().await;
    assert_ne!(a.turn, b.turn);
    assert_eq!(b.reference, second);

    refused(&mut driver, Some(&a.reference), &b.turn, Refusal::WrongTurn).await;
    driver.host.lock().unwrap().book().views.get_mut(&Estimate).unwrap().drafts[0] = None;
    refused(&mut driver, Some(&a.reference), &b.turn, Refusal::Reselect).await;
    let y = faithfully(&mut driver, &b, &original(Schedule)).await;
    trace(&driver, &[original(Estimate), original(Schedule)]);
    let events = complete(driver, &[&a, &b]).await;
    assert_eq!(replies(&events), [x.text, y.text]);
}

#[tokio::test]
async fn a_real_lease_does_not_authorize_a_foreign_binding_or_an_invented_reference() {
    let mut driver = open(1, Harness::Codex, 0).await;
    let a = first(&mut driver).await;
    let unsent = choose(&driver, Schedule, SECOND);
    move_away(&driver);
    refused(&mut driver, Some(&unsent), &a.turn, Refusal::WrongTurn).await;
    refused(&mut driver, None, &a.turn, Refusal::Reselect).await;
    let invented = Reference(uuid::Uuid::new_v4().to_string());
    refused(&mut driver, Some(&invented), &a.turn, Refusal::Reselect).await;

    let host = driver.host.clone();
    let to = host.lock().unwrap().choices[&a.reference].destination.clone();
    let alter = |new| host.lock().unwrap().choices.get_mut(&a.reference).unwrap().destination = new;
    for different in [
        host::Destination { instance: 2, ..to.clone() },
        host::Destination { project: ProjectId("another".into()), ..to.clone() },
        host::Destination { thread: driver.other.clone(), ..to.clone() },
    ] {
        let wrong_project = different.project != driver.project;
        alter(different);
        if wrong_project {
            driver.no_dispatch(&a.reference, Refusal::Reselect).await;
        }
        refused(&mut driver, Some(&a.reference), &a.turn, Refusal::Denied).await;
    }
    alter(to);
    trace(&driver, &[]);
    let x = faithfully(&mut driver, &a, &original(Estimate)).await;
    {
        let mut h = host.lock().unwrap();
        h.allowed = false;
        assert_eq!(h.choose(&driver.engine, SECOND), Err(Refusal::Denied));
        assert_eq!(h.follow(&a.reference, FIRST), Err(Refusal::Denied));
    }
    driver.no_dispatch(&a.reference, Refusal::Denied).await;
    refused(&mut driver, Some(&a.reference), &a.turn, Refusal::Denied).await;
    host.lock().unwrap().allowed = true;
    let expected = before(&driver, Schedule, &[7, 8]);
    let fresh = choose(&driver, Schedule, SECOND);
    assert_ne!(fresh, a.reference);
    let b = driver.send(&fresh).await;
    assert_eq!(b.reference, fresh);
    let y = faithfully(&mut driver, &b, &expected).await;
    trace(&driver, &[original(Estimate), expected]);
    let events = complete(driver, &[&a, &b]).await;
    assert_eq!(replies(&events), [x.text, y.text]);
}

#[tokio::test]
async fn expiring_the_host_association_or_work_requires_a_fresh_choice_in_the_running_turn() {
    for conversation in [true, false] {
        let mut driver = open(1, Harness::Codex, 0).await;
        let a = first(&mut driver).await;
        move_away(&driver);
        {
            let mut host = driver.host.lock().unwrap();
            let alternative = host.choose(&driver.engine, "Use the other dates").unwrap();
            assert_eq!(host.choices[&alternative].destination.thread, driver.other);
            if conversation {
                host.expire(&driver.target);
            } else {
                host.book().views.get_mut(&Estimate).unwrap().drafts[0] = None;
            }
            assert_eq!(host.follow(&a.reference, "Follow"), Err(Refusal::Reselect));
        }
        driver.no_dispatch(&a.reference, Refusal::Reselect).await;
        refused(&mut driver, Some(&a.reference), &a.turn, Refusal::Reselect).await;
        trace(&driver, &[]);

        let fresh = choose(&driver, Estimate, "Read this draft");
        assert_ne!(fresh, a.reference);
        let b = driver.send(&fresh).await;
        assert_eq!(b.reference, fresh);
        let current = Reading { view: Estimate, revision: 1, rows: [(2, 92), (3, 93), (4, 94)].into() };
        let y = faithfully(&mut driver, &b, &current).await;
        trace(&driver, &[current]);
        let events = complete(driver, &[&a, &b]).await;
        assert_eq!(replies(&events), [y.text]);
    }
}

#[tokio::test]
async fn the_same_local_conversation_and_row_ids_can_belong_to_two_hosts() {
    let (mut one, mut two) = tokio::join!(open(1, Harness::Codex, 0), open(2, Harness::Codex, 100));
    let (a, b) = tokio::join!(first(&mut one), first(&mut two));
    assert_eq!(one.target, two.target);
    assert_eq!(a.turn, b.turn);
    assert_ne!(a.reference, b.reference);
    let other_before = two.host.lock().unwrap().book().clone();
    move_away(&one);
    refused(&mut one, Some(&b.reference), &a.turn, Refusal::Reselect).await;
    refused(&mut two, Some(&a.reference), &b.turn, Refusal::Reselect).await;

    let x = faithfully(&mut one, &a, &original(Estimate)).await;
    assert_eq!(*two.host.lock().unwrap().book(), other_before);
    let other = Reading { view: Estimate, revision: 0, rows: [(1, 111), (2, 112), (3, 113)].into() };
    let y = faithfully(&mut two, &b, &other).await;
    trace(&one, &[original(Estimate)]);
    trace(&two, &[other]);
    let left = complete(one, &[&a]).await;
    let right = complete(two, &[&b]).await;
    assert_eq!(replies(&left), [x.text]);
    assert_eq!(replies(&right), [y.text]);
}

#[tokio::test]
async fn archiving_the_running_conversation_expires_the_reference_and_its_lease() {
    let mut driver = open(1, Harness::Codex, 0).await;
    let a = first(&mut driver).await;
    move_away(&driver);
    let host = driver.host.clone();
    let alternative = host.lock().unwrap().choose(&driver.engine, "Other dates").unwrap();
    assert_eq!(host.lock().unwrap().choices[&alternative].destination.thread, driver.other);

    // A live lease, followed by the same caller on the same endpoint after removal.
    refused(&mut driver, None, &a.turn, Refusal::Reselect).await;
    driver.archive(&a.reference).await;
    {
        let mut h = host.lock().unwrap();
        assert_eq!(h.follow(&a.reference, "Try again"), Err(Refusal::Reselect));
        assert!(!h.choices.contains_key(&a.reference));
        assert!(h.choices.contains_key(&alternative));
        h.focus = (driver.target.clone(), Estimate);
        assert_eq!(h.choose(&driver.engine, FIRST), Err(Refusal::Reselect));
        h.focus = (driver.other.clone(), Schedule);
    }
    driver.no_dispatch(&a.reference, Refusal::Reselect).await;
    trace(&driver, &[]);
    let prior = driver.select_other();
    assert_eq!(prior.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
    assert!(!prior.iter().any(|e| matches!(e, Event::Queued { .. })));
    assert!(replies(&prior).is_empty());

    let expected = before(&driver, Estimate, &[2, 3, 4]);
    let fresh = choose(&driver, Estimate, "Check the revised costs");
    let b = driver.send(&fresh).await;
    assert_eq!(b.reference, fresh);
    assert_ne!(b.turn, a.turn);
    refused(&mut driver, Some(&a.reference), &b.turn, Refusal::Reselect).await;
    trace(&driver, &[]);
    let answer = faithfully(&mut driver, &b, &expected).await;
    trace(&driver, &[expected]);
    let events = complete(driver, &[&b]).await;
    assert_eq!(replies(&events), [answer.text]);
}

#[tokio::test]
async fn each_active_caller_can_only_resolve_its_own_indication() {
    let mut driver = open(1, Harness::Codex, 0).await;
    let a = first(&mut driver).await;
    let left = driver.select_other();
    assert!(replies(&left).is_empty());
    let key = choose(&driver, Schedule, SECOND);
    let b = driver.send(&key).await;
    assert_eq!(b.reference, key);
    assert_ne!(b.turn, a.turn);

    refused(&mut driver, Some(&a.reference), &b.turn, Refusal::Denied).await;
    let y = faithfully(&mut driver, &b, &original(Schedule)).await;
    let right = driver.select_other();
    assert_eq!(replies(&right), [y.text]);
    refused(&mut driver, Some(&b.reference), &a.turn, Refusal::Denied).await;
    let x = faithfully(&mut driver, &a, &original(Estimate)).await;
    driver.finish(&a.turn).await;
    let left = driver.select_other();
    assert_eq!(replies(&left), [x.text]);
    driver.finish(&b.turn).await;
    trace(&driver, &[original(Schedule), original(Estimate)]);
    assert!(replies(&driver.close().await).is_empty());
}
