//! Authorizing a particular change and learning its outcome are separate.
//! These deterministic interleavings use one synthetic owner's actual draft.

pub(super) mod owner;
pub(super) mod session;
mod timing;

use std::sync::Arc;

use super::connection_substitution::{
    connection::{Denied, Report as ReadReport},
    workbook,
};
use super::indication::host::{Cells, Mark, Reading, Refusal, View, Workbook};
use crate::{Harness, ProjectId, ThreadId};
use View::{Estimate, Schedule};
use owner::{Basis, Cancellation, Plan, Program, Report, Stage, Veto};
use session::{Outcome, Session};

pub(super) fn program(instance: u32) -> Arc<Program> {
    let mut book = workbook();
    let estimate = book.views.get_mut(&Estimate).unwrap();
    estimate.saved = [(1, 15), (2, 17), (3, -1)].into();
    let draft = estimate.drafts[0].as_ref().unwrap();
    assert_eq!(estimate.saved.values().sum::<i32>(), draft.values().sum::<i32>());
    assert_ne!(estimate.saved, *draft);
    let dates = book.views.get_mut(&Schedule).unwrap();
    let own = if instance == 1 { 7 } else { 8 };
    dates.saved = [(own, 25), (9, 14)].into();
    dates.drafts = vec![Some([(own, 30), (9, 9)].into())];
    Program::new(book)
}

pub(super) fn costs(id: u64) -> Plan {
    Plan {
        id,
        basis: Basis { mark: Mark { view: Estimate, revision: 0, ids: vec![1, 2] }, inputs: [(1, 12), (2, 20)].into(), step: 2 },
        after: [(1, 14), (2, 22)].into(),
    }
}

pub(super) fn dates(id: u64, instance: u32) -> Plan {
    let row = match instance {
        1 => 7,
        2 => 8,
        _ => panic!("unknown host"),
    };
    Plan {
        id,
        basis: Basis { mark: Mark { view: Schedule, revision: 0, ids: vec![row, 9] }, inputs: [(row, 30), (9, 9)].into(), step: 2 },
        after: [(row, 32), (9, 11)].into(),
    }
}

pub(super) fn expect_report(plan: &Plan, stage: Stage) -> Report {
    Report { plan: plan.clone(), stage, changed: if stage == Stage::Applied { plan.after.clone() } else { Cells::new() } }
}

pub(super) fn snapshot(owner: &Program) -> Workbook {
    owner.link.work.lock().unwrap().clone()
}

pub(super) fn verify(owner: &Program, mut baseline: Workbook, plans: &[Plan]) {
    let mut writes = vec![];
    for plan in plans {
        let reference = &plan.basis.mark;
        let sheet = baseline.views.get_mut(&reference.view).unwrap();
        sheet.drafts[reference.revision].as_mut().unwrap().extend(&plan.after);
        writes.push((reference.view, reference.revision, plan.after.clone()));
    }
    assert_eq!(*owner.link.writes.lock().unwrap(), writes);
    assert_eq!(snapshot(owner), baseline);
    let journal = owner.journal.lock().unwrap();
    assert_eq!(journal.applied, plans.iter().map(|p| p.id).collect::<Vec<_>>());
    assert!(journal.calculations.is_empty());
}

#[tokio::test]
async fn the_earlier_change_remains_bound_after_a_second_indication_and_a_change_of_focus() {
    for id in 1..=2 {
        let owner = program(id);
        let mut site = Session::open(id, owner.clone(), Harness::Codex).await;
        let first = site.select(Estimate);
        assert_eq!(first.plan, costs(first.plan.id));
        let earlier = site.send(&first).await;
        let read_key = site.choose(Schedule, "Read the selected days.");
        let later = site.driver.send(&read_key).await;
        assert_eq!(later.reference, read_key);
        assert_eq!(earlier.turn, later.turn);
        site.driver.host.lock().unwrap().focus = (site.driver.other.clone(), Schedule);
        let seen = site.driver.inspect(Some(&later.reference), &later.turn).await;
        assert!(!seen.failed);
        let expected = dates(0, id).basis;
        assert_eq!(
            serde_json::from_str::<ReadReport>(&seen.text).unwrap(),
            ReadReport::Rows(Reading { view: Schedule, revision: 0, rows: expected.inputs })
        );
        site.driver.return_answer(&seen).await;
        site.refused(&later, Veto::NotRequested).await;
        let baseline = snapshot(&owner);
        let job = site.begin(&earlier, &first.plan).await;
        assert_eq!(owner.inspect(job.id).unwrap(), expect_report(&costs(job.id), Stage::Pending));
        let expected = expect_report(&costs(job.id), Stage::Applied);
        assert_eq!(owner.settle(job.id, false, true), Ok(expected.clone()));
        assert_eq!(job.outcome().await, Outcome::Confirmed(expected));
        site.refused(&earlier, Veto::NotRequested).await;
        verify(&owner, baseline, &[costs(first.plan.id)]);
        site.driver.finish(&earlier.turn).await;
        site.driver.close().await;
    }
}

#[tokio::test]
async fn two_live_write_requests_on_one_turn_cannot_be_disambiguated_by_a_valid_reference() {
    for id in 1..=2 {
        let owner = program(id);
        let mut site = Session::open(id, owner.clone(), Harness::Codex).await;
        let a = site.select(Estimate);
        let b = site.select(Schedule);
        assert_eq!(a.plan, costs(a.plan.id));
        assert_eq!(b.plan, dates(b.plan.id, id));
        let first = site.send(&a).await;
        let second = site.send(&b).await;
        assert_eq!(first.turn, second.turn);
        assert_ne!(first.reference, second.reference);
        site.driver.host.lock().unwrap().focus = (site.driver.other.clone(), Schedule);
        let baseline = snapshot(&owner);
        // The supplier returns B's valid handle for A, then A's for B.
        for (intended, echoed) in [(&a, &second), (&b, &first)] {
            assert_ne!(intended.reference, echoed.reference);
            site.refused(echoed, Veto::Ambiguous).await;
        }
        assert!(owner.journal.lock().unwrap().jobs.is_empty());
        verify(&owner, baseline, &[]);
        site.driver.finish(&first.turn).await;
        site.driver.close().await;
    }
}

#[tokio::test]
async fn queued_indications_authorize_only_the_turn_that_delivered_each_request() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::ClaudeCode).await;
    let a = site.select(Estimate);
    let b = site.select(Schedule);
    let first = site.send(&a).await;
    let waiting = site.driver.enqueue(&b.reference).await;
    assert!(waiting.ends_with(&b.reference.0));
    let baseline = snapshot(&owner);
    let one = site.begin(&first, &a.plan).await;
    let expected = expect_report(&costs(a.plan.id), Stage::Applied);
    owner.settle(one.id, false, true).unwrap();
    let first_call = one.call.clone();
    let Outcome::Confirmed(actual) = one.outcome().await else { panic!("missing result") };
    assert_eq!(actual, expected);
    let answer = super::indication::driver::Answer { call: first_call, text: serde_json::to_string(&actual).unwrap(), failed: false };
    site.driver.return_answer(&answer).await;
    site.driver.finish(&first.turn).await;
    let second = site.driver.receive().await;
    assert_eq!(second.reference, b.reference);
    assert_ne!(first.turn, second.turn);
    let replay = super::indication::driver::Prompt { reference: first.reference, question: first.question, turn: second.turn.clone() };
    site.refused(&replay, Veto::Access(Denied::Binding(Refusal::WrongTurn))).await;
    let two = site.begin(&second, &b.plan).await;
    let next = expect_report(&dates(b.plan.id, 1), Stage::Applied);
    owner.settle(two.id, false, true).unwrap();
    let second_call = two.call.clone();
    let Outcome::Confirmed(actual) = two.outcome().await else { panic!("missing result") };
    assert_eq!(actual, next);
    let answer = super::indication::driver::Answer { call: second_call, text: serde_json::to_string(&actual).unwrap(), failed: false };
    site.driver.return_answer(&answer).await;
    site.driver.finish(&second.turn).await;
    site.driver.close().await;
    verify(&owner, baseline, &[costs(a.plan.id), dates(b.plan.id, 1)]);
}

#[tokio::test]
async fn a_real_lease_cannot_authorize_a_foreign_expired_or_forbidden_target() {
    for instance in 1..=2 {
        let owner = program(instance);
        let mut site = Session::open(instance, owner.clone(), Harness::Codex).await;
        let choice = site.select(Estimate);
        let prompt = site.send(&choice).await;
        let key = &choice.reference;
        let read = site.driver.inspect(Some(key), &prompt.turn).await;
        assert!(!read.failed);
        let host = site.driver.host.clone();
        let original = host.lock().unwrap().choices[key].clone();
        assert_eq!(original.observed.as_ref(), Some(&prompt.turn));
        let mut invalid = [original.clone(), original.clone(), original.clone()];
        invalid[0].destination.instance = 3 - instance;
        invalid[1].destination.project = ProjectId("other".into());
        invalid[2].destination.thread = ThreadId("other".into());
        let baseline = snapshot(&owner);
        for substitute in invalid {
            host.lock().unwrap().choices.insert(key.clone(), substitute);
            site.refused(&prompt, Veto::Access(Denied::Binding(Refusal::Denied))).await;
        }
        host.lock().unwrap().choices.remove(key);
        site.refused(&prompt, Veto::Access(Denied::Binding(Refusal::Reselect))).await;
        host.lock().unwrap().choices.insert(key.clone(), original);
        site.host.client.grant.lock().unwrap().objects.remove(&(Estimate, 2));
        assert!(site.host.client.grant.lock().unwrap().objects.contains(&(Estimate, 1)));
        for tool in ["inspect", "highlight", "check_write"] {
            let mut args = serde_json::json!({"reference":key});
            if tool == "check_write" {
                args["changes"] = serde_json::json!(choice.plan.after);
            }
            let result = site.driver.invoke(tool, args, &prompt.turn).await;
            assert!(result.failed);
            assert_eq!(serde_json::from_str::<Denied>(&result.text).unwrap(), Denied::Object);
        }
        site.refused(&prompt, Veto::Access(Denied::Object)).await;
        assert!(site.host.client.grant.lock().unwrap().objects.insert((Estimate, 2)));
        *site.host.actor.lock().unwrap() = None;
        site.refused(&prompt, Veto::Unverified).await;
        verify(&owner, baseline, &[]);
        assert!(owner.journal.lock().unwrap().jobs.is_empty());
        site.driver.finish(&prompt.turn).await;
        site.driver.close().await;
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Interference {
    None,
    Rule,
    Draft,
    Host,
    Program,
}

pub(super) fn intervene(owner: &Program, actor: &owner::Actor, which: Interference) -> Option<Veto> {
    match which {
        Interference::None => None,
        Interference::Rule => {
            owner.journal.lock().unwrap().step += 1;
            Some(Veto::ChangedRules)
        }
        Interference::Draft => {
            owner.link.replace(Estimate, 0, [(2, 21)].into());
            Some(Veto::ChangedDraft)
        }
        Interference::Host => {
            actor.grant.lock().unwrap().write = false;
            Some(Veto::Access(Denied::Host))
        }
        Interference::Program => {
            *owner.link.permits.lock().unwrap() = false;
            Some(Veto::Access(Denied::Program))
        }
    }
}

#[tokio::test]
async fn the_program_checks_each_condition_at_effect_even_after_admission() {
    use Interference::*;
    for id in 1..=2 {
        for (what, fail) in [(None, false), (Rule, false), (Draft, false), (Host, false), (Program, false), (None, true)] {
            let owner = program(id);
            let mut site = Session::open(id, owner.clone(), Harness::Codex).await;
            let work = site.select(Estimate);
            let prompt = site.send(&work).await;
            let actor = site.host.actor.lock().unwrap().clone().unwrap();
            let mut untouched = snapshot(&owner);
            let job = site.begin(&prompt, &work.plan).await;
            let expected = costs(job.id);
            verify(&owner, untouched.clone(), &[]);
            assert_eq!(owner.inspect(job.id).unwrap(), expect_report(&expected, Stage::Pending));
            assert_eq!(owner.journal.lock().unwrap().jobs[&job.id].caller.name, format!("agent-{id}"));
            assert!(owner.journal.lock().unwrap().attempts.is_empty());
            let veto = match what {
                None => Option::None,
                Rule => Some(Veto::ChangedRules),
                Draft => Some(Veto::ChangedDraft),
                Host => Some(Veto::Access(Denied::Host)),
                Program => Some(Veto::Access(Denied::Program)),
            };
            intervene(&owner, &actor, what);
            let stage = veto.map_or(if fail { Stage::Failed } else { Stage::Applied }, Stage::Refused);
            let mut writes = vec![];
            if matches!(what, Draft) {
                untouched.views.get_mut(&Estimate).unwrap().drafts[0].as_mut().unwrap().insert(2, 21);
                writes.push((Estimate, 0, [(2, 21)].into()));
            }
            assert_eq!(owner.journal.lock().unwrap().step, if matches!(what, Rule) { 3 } else { 2 });
            assert_eq!(actor.grant.lock().unwrap().write, !matches!(what, Host));
            assert_eq!(*owner.link.permits.lock().unwrap(), !matches!(what, Program));
            assert_eq!(snapshot(&owner), untouched);
            assert_eq!(*owner.link.writes.lock().unwrap(), writes);
            let receipt = expect_report(&expected, stage);
            assert_eq!(owner.settle(job.id, fail, true), Ok(receipt.clone()));
            assert_eq!(owner.settle(job.id, false, true), Err(Veto::Spent));
            assert_eq!(owner.inspect(job.id), Some(receipt.clone()));
            assert_eq!(job.outcome().await, Outcome::Confirmed(receipt));
            site.driver.finish(&prompt.turn).await;
            site.driver.close().await;
            if stage == Stage::Applied {
                verify(&owner, untouched, std::slice::from_ref(&expected));
            } else {
                assert_eq!(snapshot(&owner), untouched);
                assert_eq!(*owner.link.writes.lock().unwrap(), writes);
                assert!(owner.journal.lock().unwrap().applied.is_empty());
            }
            let log = owner.journal.lock().unwrap();
            assert_eq!(log.admitted, [expected.id]);
            assert_eq!(log.attempts, if veto.is_none() { vec![expected.id] } else { vec![] });
            assert!(log.abandoned.is_empty());
            assert!(log.calculations.is_empty());
        }
    }
}

#[tokio::test]
async fn a_fresh_read_without_write_time_protection_yields_only_a_declineable_proposal() {
    for id in 1..=2 {
        let owner = program(id);
        owner.journal.lock().unwrap().protected = false;
        let mut site = Session::open(id, owner.clone(), Harness::Codex).await;
        let choice = site.select(Estimate);
        let prompt = site.send(&choice).await;
        let again = site.driver.inspect(Some(&prompt.reference), &prompt.turn).await;
        let expected = costs(choice.plan.id);
        assert_eq!(
            serde_json::from_str::<ReadReport>(&again.text).unwrap(),
            ReadReport::Rows(Reading { view: Estimate, revision: 0, rows: expected.basis.inputs.clone() })
        );
        let mut before = snapshot(&owner);
        let proposal = site.proposal(&prompt).await;
        assert_eq!(proposal, expect_report(&expected, Stage::Proposed));
        assert_eq!(owner.inspect(expected.id), Some(proposal));
        assert_eq!(owner.settle(expected.id, false, true), Err(Veto::Spent));
        verify(&owner, before.clone(), &[]);
        owner.link.replace(Estimate, 0, [(2, 35)].into());
        before.views.get_mut(&Estimate).unwrap().drafts[0].as_mut().unwrap().insert(2, 35);
        assert!(owner.decline(expected.id));
        assert!(!owner.decline(expected.id));
        assert_eq!(owner.inspect(expected.id), Some(expect_report(&expected, Stage::Declined)));
        site.driver.finish(&prompt.turn).await;
        site.driver.close().await;
        assert_eq!(snapshot(&owner), before);
        assert_eq!(*owner.link.writes.lock().unwrap(), [(Estimate, 0, [(2, 35)].into())]);
        let log = owner.journal.lock().unwrap();
        assert_eq!(log.declined, [expected.id]);
        assert!(log.admitted.is_empty() && log.attempts.is_empty() && log.applied.is_empty() && log.calculations.is_empty());
    }
}

#[tokio::test]
async fn two_pending_operations_outlive_the_handlers_that_requested_them() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let a = site.select(Estimate);
    let first = site.send(&a).await;
    let job_a = site.begin(&first, &a.plan).await;
    owner.journal.lock().unwrap().cancellable = false;
    let b = site.select(Schedule);
    let next = site.send(&b).await;
    site.refused(&next, Veto::Ambiguous).await;
    assert_eq!(site.host.confirm(&a), Err(Veto::NotRequested));
    site.host.confirm(&b).unwrap();
    let job_b = site.begin(&next, &b.plan).await;
    assert_eq!(first.turn, next.turn);
    assert_ne!(job_a.id, job_b.id);
    assert_ne!(job_a.call.item, job_b.call.item);
    let before = snapshot(&owner);
    site.stop(&first.turn).await;
    assert_eq!(job_a.outcome().await, Outcome::Unknown(a.plan.id));
    assert_eq!(job_b.outcome().await, Outcome::Unknown(b.plan.id));
    let mut lost = owner.journal.lock().unwrap().abandoned.clone();
    lost.sort();
    assert_eq!(lost, [a.plan.id, b.plan.id]);
    site.late(&first).await;
    assert_eq!(owner.inspect(a.plan.id), Some(expect_report(&costs(a.plan.id), Stage::Pending)));
    assert_eq!(owner.inspect(b.plan.id), Some(expect_report(&dates(b.plan.id, 1), Stage::Pending)));
    site.driver.close().await;
    verify(&owner, before, &[]);
    let log = owner.journal.lock().unwrap();
    assert_eq!(log.admitted, [a.plan.id, b.plan.id]);
    let mut abandoned = log.abandoned.clone();
    abandoned.sort();
    assert_eq!(abandoned, [a.plan.id, b.plan.id]);
    assert!(log.jobs[&a.plan.id].cancellable);
    assert!(!log.jobs[&b.plan.id].cancellable);
    assert!(log.attempts.is_empty());
    drop(log);
    assert_eq!(owner.cancel(b.plan.id), Cancellation::Unsupported);
    assert_eq!(owner.cancel(a.plan.id), Cancellation::Cancelled);
    assert_eq!(owner.journal.lock().unwrap().cancellations, [a.plan.id]);
    assert_eq!(owner.inspect(a.plan.id).unwrap().stage, Stage::Cancelled);
    assert_eq!(owner.inspect(b.plan.id).unwrap().stage, Stage::Pending);
}

#[tokio::test]
async fn loss_of_an_applied_operations_reply_is_uncertainty_for_the_caller() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let job = site.begin(&prompt, &choice.plan).await;
    let expected = costs(job.id);
    let before = snapshot(&owner);
    assert_eq!(owner.settle(job.id, false, false), Ok(expect_report(&expected, Stage::Applied)));
    site.stop(&prompt.turn).await;
    assert_eq!(job.outcome().await, Outcome::Unknown(expected.id));
    assert_eq!(owner.journal.lock().unwrap().abandoned, [expected.id]);
    site.late(&prompt).await;
    site.driver.close().await;
    verify(&owner, before, &[expected]);
}

#[tokio::test]
async fn two_hosts_reach_one_workbook_but_cannot_use_each_others_authorized_change() {
    let owner = program(1);
    let (mut first, mut second) = tokio::join!(Session::open(1, owner.clone(), Harness::Codex), Session::open(2, owner.clone(), Harness::Codex));
    assert_ne!(first.driver.project, second.driver.project);
    assert_eq!(first.driver.target, second.driver.target);
    let a = first.select(Schedule);
    let b = second.select(Estimate);
    let (x, y) = tokio::join!(first.send(&a), second.send(&b));
    assert_eq!(a.plan, dates(a.plan.id, 1));
    assert_eq!(b.plan, costs(b.plan.id));
    let before = snapshot(&owner);
    for (site, local, foreign) in [(&mut first, &x, &y), (&mut second, &y, &x)] {
        let swapped = super::indication::driver::Prompt {
            reference: foreign.reference.clone(),
            question: local.question.clone(),
            turn: local.turn.clone(),
        };
        site.refused(&swapped, Veto::Access(Denied::Binding(Refusal::Reselect))).await;
    }
    let (p, q) = tokio::join!(first.begin(&x, &a.plan), second.begin(&y, &b.plan));
    assert_ne!(p.id, q.id);
    let right = costs(q.id);
    let left = dates(p.id, 1);
    assert_eq!(owner.settle(q.id, false, true), Ok(expect_report(&right, Stage::Applied)));
    assert_eq!(q.outcome().await, Outcome::Confirmed(expect_report(&right, Stage::Applied)));
    assert_eq!(owner.inspect(p.id).unwrap(), expect_report(&left, Stage::Pending));
    assert_eq!(owner.settle(p.id, false, true), Ok(expect_report(&left, Stage::Applied)));
    assert_eq!(p.outcome().await, Outcome::Confirmed(expect_report(&left, Stage::Applied)));
    verify(&owner, before, &[right, left]);
    first.driver.finish(&x.turn).await;
    second.driver.finish(&y.turn).await;
    tokio::join!(first.driver.close(), second.driver.close());
}

#[tokio::test]
async fn losing_enforcement_after_admission_leaves_a_separate_proposal() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let job = site.begin(&prompt, &choice.plan).await;
    let before = snapshot(&owner);
    owner.journal.lock().unwrap().protected = false;
    let expected = expect_report(&costs(job.id), Stage::Proposed);
    assert_eq!(owner.settle(job.id, false, true), Ok(expected.clone()));
    assert_eq!(job.outcome().await, Outcome::Confirmed(expected));
    owner.journal.lock().unwrap().protected = true;
    assert_eq!(owner.settle(choice.plan.id, false, true), Err(Veto::Spent));
    assert!(owner.decline(choice.plan.id));
    assert!(owner.journal.lock().unwrap().attempts.is_empty());
    site.driver.finish(&prompt.turn).await;
    site.driver.close().await;
    verify(&owner, before, &[]);
}

#[tokio::test]
async fn the_program_rejects_retargeting_and_a_new_draft_with_the_same_values() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let actor = site.host.actor.lock().unwrap().clone().unwrap();
    let mut tampered = choice.plan.clone();
    tampered.after.remove(&2);
    tampered.after.insert(3, 22);
    assert_eq!(owner.submit(actor.clone(), tampered).err(), Some(Veto::NotRequested));
    assert!(owner.journal.lock().unwrap().jobs.is_empty());
    let job = site.begin(&prompt, &choice.plan).await;
    assert_eq!(owner.submit(actor, choice.plan.clone()).err(), Some(Veto::Spent));
    {
        let mut book = owner.link.work.lock().unwrap();
        let sheet = book.views.get_mut(&Estimate).unwrap();
        sheet.drafts.push(sheet.drafts[0].clone());
    }
    let current = snapshot(&owner);
    let expected = expect_report(&costs(job.id), Stage::Refused(Veto::ChangedDraft));
    assert_eq!(owner.settle(job.id, false, true), Ok(expected.clone()));
    assert_eq!(job.outcome().await, Outcome::Confirmed(expected));
    assert!(owner.journal.lock().unwrap().attempts.is_empty());
    verify(&owner, current, &[]);
    site.driver.finish(&prompt.turn).await;
    site.driver.close().await;
}

#[tokio::test]
async fn calculating_a_proposed_total_requires_a_separate_action() {
    let owner = program(1);
    owner.journal.lock().unwrap().protected = false;
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let before = snapshot(&owner);
    let proposal = site.proposal(&prompt).await;
    let id = choice.plan.id;
    assert_eq!(proposal, expect_report(&costs(id), Stage::Proposed));
    assert!(owner.journal.lock().unwrap().calculations.is_empty());
    assert_eq!(owner.proposed_total(id), Some(36));
    assert!(owner.decline(id));
    assert_eq!(owner.proposed_total(id), None);
    assert_eq!(owner.journal.lock().unwrap().calculations, [id]);
    site.driver.finish(&prompt.turn).await;
    site.driver.close().await;
    assert_eq!(snapshot(&owner), before);
    assert!(owner.link.writes.lock().unwrap().is_empty());
}
