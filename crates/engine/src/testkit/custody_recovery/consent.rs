//! Consent records a decision. Acting on it requires a separate current caller,
//! the stored target and the original proposal's complete conditions.

use super::*;
use crate::testkit::indication::{
    driver::Prompt,
    host::{Destination, Reference, Refusal},
};
use crate::{ProjectId, ThreadId};

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Awaiting,
    Declined,
    Accepted,
    Spent,
}

struct Offer {
    original: Report,
    destination: Destination,
    reference: Reference,
    decision: Decision,
}

impl Offer {
    fn decide(&mut self, owner: &Program, accept: bool) -> Result<(), Veto> {
        if self.decision != Decision::Awaiting {
            return Err(Veto::Spent);
        }
        assert_eq!(owner.inspect(self.original.plan.id), Some(self.original.clone()));
        self.decision = if accept { Decision::Accepted } else { Decision::Declined };
        if !accept {
            assert!(owner.decline(self.original.plan.id));
        }
        Ok(())
    }

    fn prepare(&self, site: &Session, reader: Option<&Actor>) -> Result<Plan, Veto> {
        let reader = reader.ok_or(Veto::Unverified)?;
        site.host.owner.prepare(reader, self.original.plan.basis.mark.clone())
    }

    fn validate(&self, site: &Session, plan: &Plan) -> Result<(), Veto> {
        if self.decision == Decision::Spent {
            return Err(Veto::Spent);
        }
        if self.decision != Decision::Accepted || site.host.owner.inspect(self.original.plan.id).as_ref() != Some(&self.original) {
            return Err(Veto::NotRequested);
        }
        let prior = &self.original.plan;
        if plan.basis != prior.basis || plan.after != prior.after || plan.id == prior.id {
            return Err(Veto::NotRequested);
        }
        let host = site.driver.host.lock().unwrap();
        let choice = host.choices.get(&self.reference).ok_or(Veto::Access(Denied::Binding(Refusal::Reselect)))?;
        if !host.allowed
            || choice.destination != self.destination
            || self.destination.thread != site.driver.target
            || self.destination.project != site.driver.project
            || self.destination.instance != host.instance
            || choice.mark != plan.basis.mark
            || !site
                .driver
                .engine
                .snapshot()
                .threads
                .iter()
                .any(|t| t.id == choice.destination.thread && t.project == choice.destination.project)
        {
            return Err(Veto::Access(Denied::Binding(Refusal::Denied)));
        }
        Ok(())
    }

    fn agent(&mut self, site: &Session, plan: &Plan) -> Result<crate::testkit::conditional_action::session::Selection, Veto> {
        self.validate(site, plan)?;
        let mark = &plan.basis.mark;
        let mut host = site.driver.host.lock().unwrap();
        let key = host
            .capture(self.destination.clone(), mark.view, "Shift these entries.", Some(mark.revision))
            .map_err(|reason| Veto::Access(Denied::Binding(reason)))?;
        if host.choices[&key].mark != *mark {
            host.choices.remove(&key);
            return Err(Veto::Access(Denied::Binding(Refusal::Reselect)));
        }
        drop(host);
        self.decision = Decision::Spent;
        Ok(site.bind(key, plan.clone()))
    }

    fn human(&mut self, site: &Session, actor: Option<&Actor>, plan: &Plan) -> Result<Submission, Veto> {
        let actor = actor.ok_or(Veto::Unverified)?;
        self.validate(site, plan)?;
        let result = site.host.owner.submit(actor.clone(), plan.clone())?;
        self.decision = Decision::Spent;
        Ok(result)
    }
}

async fn propose(site: &mut Session) -> (Offer, Prompt) {
    let owner = site.host.owner.clone();
    owner.journal.lock().unwrap().protected = false;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let original = site.proposal(&prompt).await;
    assert_eq!(original, expect_report(&costs(choice.plan.id), Stage::Proposed));
    site.driver.finish(&prompt.turn).await;
    site.late(&prompt).await;
    assert!(owner.journal.lock().unwrap().admitted.is_empty());
    let destination = site.driver.host.lock().unwrap().choices[&choice.reference].destination.clone();
    assert_eq!(destination, Destination { instance: 1, project: site.driver.project.clone(), thread: site.driver.target.clone() });
    let offer = Offer { original, destination, reference: choice.reference, decision: Decision::Awaiting };
    (offer, prompt)
}

#[derive(Clone, Copy, Debug)]
enum Path {
    Person,
    Agent,
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    ProposerGone,
    Host,
    Project,
    Thread,
    Expired,
    Unknown,
    Forbidden,
    Change(Interference),
}

fn invalid(fault: Fault) -> Option<Veto> {
    match fault {
        Fault::Host | Fault::Project | Fault::Thread => Some(Veto::Access(Denied::Binding(Refusal::Denied))),
        Fault::Expired => Some(Veto::Access(Denied::Binding(Refusal::Reselect))),
        Fault::Unknown => Some(Veto::Unverified),
        Fault::Forbidden => Some(Veto::Access(Denied::Object)),
        Fault::Change(Interference::Host) => Some(Veto::Access(Denied::Host)),
        Fault::Change(Interference::Program) => Some(Veto::Access(Denied::Program)),
        _ => None,
    }
}

fn disturb(site: &Session, key: &Reference, later: &Actor, fault: Fault) {
    let mut host = site.driver.host.lock().unwrap();
    let binding = &mut host.choices.get_mut(key).unwrap().destination;
    match fault {
        Fault::Host => binding.instance = 2,
        Fault::Project => binding.project = ProjectId("other-project".into()),
        Fault::Thread => binding.thread = ThreadId("other".into()),
        Fault::Expired => {
            host.choices.remove(key);
        }
        Fault::Unknown | Fault::ProposerGone => {}
        Fault::Forbidden => {
            later.grant.lock().unwrap().objects.remove(&(Estimate, 2));
        }
        Fault::Change(which) => {
            intervene(&site.host.owner, later, which);
        }
    }
}

async fn exercise(path: Path, fault: Fault) {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let proposer = site.host.actor.lock().unwrap().clone().unwrap();
    let (mut offer, prior) = propose(&mut site).await;
    let later = person(match path {
        Path::Person => "buyer",
        Path::Agent => "later-agent",
    });
    assert_ne!(proposer.name, later.name);
    assert!(!Arc::ptr_eq(&proposer.grant, &later.grant));
    if matches!(fault, Fault::ProposerGone) {
        let mut grant = proposer.grant.lock().unwrap();
        grant.read = false;
        grant.write = false;
        grant.objects.clear();
    }
    let unread = snapshot(&owner);
    assert_eq!(offer.prepare(&site, None), Err(Veto::Unverified));
    verify(&owner, unread, &[]);
    let plan = offer.prepare(&site, Some(&later)).unwrap();
    assert_eq!(plan, costs(plan.id));
    let before = snapshot(&owner);
    assert_eq!(offer.agent(&site, &plan).err(), Some(Veto::NotRequested));
    assert_eq!(offer.human(&site, Some(&later), &plan).err(), Some(Veto::NotRequested));
    offer.decide(&owner, true).unwrap();
    site.late(&prior).await;
    verify(&owner, before, &[]);
    assert!(owner.journal.lock().unwrap().admitted.is_empty());
    owner.journal.lock().unwrap().protected = true;
    let prompt = if matches!(path, Path::Agent) {
        let fresh = offer.agent(&site, &plan).unwrap();
        *site.host.actor.lock().unwrap() = Some(later.clone());
        let active = site.send(&fresh).await;
        assert_ne!(active.turn, prior.turn);
        assert_ne!(active.reference, prior.reference);
        Some(active)
    } else {
        None
    };
    // Identification at the read does not replace identification at the action.
    let caller = (!matches!(fault, Fault::Unknown)).then_some(later.clone());
    if prompt.is_some() && caller.is_none() {
        *site.host.actor.lock().unwrap() = None;
    }
    let key = prompt.as_ref().map(|p| &p.reference).unwrap_or(&offer.reference);
    disturb(&site, key, &later, fault);
    let prior_grant = proposer.grant.lock().unwrap().clone();
    if matches!(fault, Fault::ProposerGone) {
        assert!(!prior_grant.read && !prior_grant.write && prior_grant.objects.is_empty());
    } else {
        assert!(prior_grant.check(&plan.basis.mark, true).is_ok());
    }
    let baseline = snapshot(&owner);
    let writes = if matches!(fault, Fault::Change(Interference::Draft)) { vec![(Estimate, 0, [(2, 21)].into())] } else { vec![] };
    assert_eq!(*owner.link.writes.lock().unwrap(), writes);
    let expected = match fault {
        Fault::Change(Interference::Rule) => Stage::Refused(Veto::ChangedRules),
        Fault::Change(Interference::Draft) => Stage::Refused(Veto::ChangedDraft),
        _ => Stage::Applied,
    };
    let receipt = expect_report(&costs(plan.id), expected);
    match (prompt.as_ref(), invalid(fault)) {
        (Some(actual), Some(reason)) => site.refused(actual, reason).await,
        (Some(actual), None) => {
            let job = site.begin(actual, &plan).await;
            assert_eq!(job.call.turn, actual.turn);
            owner.settle(job.id, false, true).unwrap();
            assert_eq!(job.outcome().await, Outcome::Confirmed(receipt.clone()));
        }
        (None, Some(reason)) => assert_eq!(offer.human(&site, caller.as_ref(), &plan).err(), Some(reason)),
        (None, None) => {
            let Submission::Waiting(confirmation) = offer.human(&site, caller.as_ref(), &plan).unwrap() else {
                panic!("new human action must be admitted")
            };
            owner.settle(plan.id, false, true).unwrap();
            assert_eq!(confirmation.await.unwrap(), receipt);
        }
    }
    if let Some(turn) = prompt {
        site.driver.finish(&turn.turn).await;
    } else {
        assert!(site.driver.calls.is_empty());
        site.late(&prior).await;
    }
    let events = site.driver.close().await;
    let starts: Vec<_> = events.iter().filter_map(|e| if let Event::TurnStarted { turn, .. } = e { Some(turn) } else { None }).collect();
    assert_eq!(starts.len(), if matches!(path, Path::Person) { 1 } else { 2 });
    assert_eq!(starts[0], &prior.turn);
    assert_eq!(owner.inspect(offer.original.plan.id), Some(offer.original));
    if invalid(fault).is_none() {
        assert_eq!(owner.inspect(plan.id), Some(receipt));
        let journal = owner.journal.lock().unwrap();
        assert_eq!(journal.jobs[&plan.id].caller.name, later.name);
        assert_eq!(journal.admitted, [plan.id]);
    } else {
        assert!(owner.inspect(plan.id).is_none());
        assert!(owner.journal.lock().unwrap().admitted.is_empty());
    }
    if invalid(fault).is_none() && expected == Stage::Applied {
        verify(&owner, baseline, &[costs(plan.id)]);
        assert_eq!(owner.journal.lock().unwrap().attempts, [plan.id]);
    } else {
        assert_eq!(snapshot(&owner), baseline);
        assert_eq!(*owner.link.writes.lock().unwrap(), writes);
        assert!(owner.journal.lock().unwrap().attempts.is_empty());
    }
}

#[tokio::test]
async fn consent_never_revives_a_turn_and_either_fresh_route_can_act_once() {
    for path in [Path::Person, Path::Agent] {
        exercise(path, Fault::Change(Interference::None)).await;
    }
}

#[tokio::test]
async fn the_later_person_and_agent_can_read_and_act_after_the_proposers_grant_ends() {
    for path in [Path::Person, Path::Agent] {
        exercise(path, Fault::ProposerGone).await;
    }
}

#[tokio::test]
async fn later_callers_must_establish_their_own_authority_target_and_conditions() {
    for path in [Path::Person, Path::Agent] {
        for fault in [
            Fault::Host,
            Fault::Project,
            Fault::Thread,
            Fault::Expired,
            Fault::Unknown,
            Fault::Forbidden,
            Fault::Change(Interference::Host),
            Fault::Change(Interference::Program),
            Fault::Change(Interference::Draft),
            Fault::Change(Interference::Rule),
        ] {
            exercise(path, fault).await;
        }
    }
}

#[tokio::test]
async fn declining_after_a_manual_edit_starts_neither_a_job_nor_a_turn() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let (mut offer, prior) = propose(&mut site).await;
    let actor = person("buyer");
    let fresh = offer.prepare(&site, Some(&actor)).unwrap();
    let mut before = snapshot(&owner);
    owner.link.replace(Estimate, 0, [(1, 17)].into());
    before.views.get_mut(&Estimate).unwrap().drafts[0].as_mut().unwrap().insert(1, 17);
    offer.decide(&owner, false).unwrap();
    assert_eq!(offer.human(&site, Some(&actor), &fresh).err(), Some(Veto::NotRequested));
    assert_eq!(offer.agent(&site, &fresh).err(), Some(Veto::NotRequested));
    site.late(&prior).await;
    let events = site.driver.close().await;
    assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
    assert!(!events.iter().any(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. })));
    assert_eq!(snapshot(&owner), before);
    assert_eq!(*owner.link.writes.lock().unwrap(), [(Estimate, 0, [(1, 17)].into())]);
    let log = owner.journal.lock().unwrap();
    assert_eq!(log.declined, [offer.original.plan.id]);
    assert!(log.admitted.is_empty() && log.attempts.is_empty() && log.calculations.is_empty());
}

#[tokio::test]
async fn an_intervening_change_cannot_be_adopted_as_the_proposals_original_basis() {
    for change in [Interference::Draft, Interference::Rule] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let (mut offer, prior) = propose(&mut site).await;
        let buyer = person("buyer");
        intervene(&owner, &buyer, change);
        offer.decide(&owner, true).unwrap();
        let changed = offer.prepare(&site, Some(&buyer)).unwrap();
        assert_ne!(changed.basis, offer.original.plan.basis);
        let before = snapshot(&owner);
        assert_eq!(offer.agent(&site, &changed).err(), Some(Veto::NotRequested));
        assert_eq!(offer.human(&site, Some(&buyer), &changed).err(), Some(Veto::NotRequested));
        site.late(&prior).await;
        let events = site.driver.close().await;
        assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
        assert_eq!(snapshot(&owner), before);
        assert!(owner.journal.lock().unwrap().admitted.is_empty());
        assert!(owner.journal.lock().unwrap().attempts.is_empty());
    }
}

#[tokio::test]
async fn a_later_action_must_still_have_access_to_the_original_indication() {
    for path in [Path::Person, Path::Agent] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let (mut offer, prior) = propose(&mut site).await;
        let buyer = person("buyer");
        let second = offer.prepare(&site, Some(&buyer)).unwrap();
        let before = snapshot(&owner);
        offer.decide(&owner, true).unwrap();
        owner.journal.lock().unwrap().protected = true;
        site.driver.host.lock().unwrap().allowed = false;
        let denied = match path {
            Path::Person => offer.human(&site, Some(&buyer), &second).err(),
            Path::Agent => offer.agent(&site, &second).err(),
        };
        assert_eq!(denied, Some(Veto::Access(Denied::Binding(Refusal::Denied))));
        site.late(&prior).await;
        site.driver.close().await;
        verify(&owner, before, &[]);
        assert!(owner.journal.lock().unwrap().admitted.is_empty());
    }
}

#[tokio::test]
async fn a_new_request_must_stay_in_the_original_conversation() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let (mut offer, prior) = propose(&mut site).await;
    let buyer = person("buyer");
    let second = offer.prepare(&site, Some(&buyer)).unwrap();
    let before = snapshot(&owner);
    offer.decide(&owner, true).unwrap();
    owner.journal.lock().unwrap().protected = true;
    site.late(&prior).await;
    let original = site.driver.target.clone();
    site.driver.target = site.driver.other.clone();
    assert_eq!(offer.agent(&site, &second).err(), Some(Veto::Access(Denied::Binding(Refusal::Denied))));
    site.driver.target = original;
    let events = site.driver.close().await;
    assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
    verify(&owner, before, &[]);
    assert!(owner.journal.lock().unwrap().admitted.is_empty());
}

#[tokio::test]
async fn a_single_decision_cannot_dispatch_both_later_routes() {
    for path in [Path::Person, Path::Agent] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let (mut offer, prior) = propose(&mut site).await;
        let buyer = person("buyer");
        let later = person("later-agent");
        let reader = if matches!(path, Path::Person) { &buyer } else { &later };
        let one = offer.prepare(&site, Some(reader)).unwrap();
        let two = offer.prepare(&site, Some(reader)).unwrap();
        let before = snapshot(&owner);
        offer.decide(&owner, true).unwrap();
        owner.journal.lock().unwrap().protected = true;
        site.late(&prior).await;
        match path {
            Path::Person => {
                let Submission::Waiting(reply) = offer.human(&site, Some(&buyer), &one).unwrap() else {
                    panic!("expected the chosen human action")
                };
                assert_eq!(offer.agent(&site, &two).err(), Some(Veto::Spent));
                owner.settle(one.id, false, true).unwrap();
                assert_eq!(reply.await.unwrap(), expect_report(&costs(one.id), Stage::Applied));
            }
            Path::Agent => {
                let choice = offer.agent(&site, &one).unwrap();
                *site.host.actor.lock().unwrap() = Some(later);
                let active = site.send(&choice).await;
                assert_eq!(offer.decide(&owner, false), Err(Veto::Spent));
                assert_eq!(owner.inspect(offer.original.plan.id).as_ref(), Some(&offer.original));
                let job = site.begin(&active, &one).await;
                assert_eq!(offer.human(&site, Some(&buyer), &two).err(), Some(Veto::Spent));
                owner.settle(one.id, false, true).unwrap();
                assert_eq!(job.outcome().await, Outcome::Confirmed(expect_report(&costs(one.id), Stage::Applied)));
                site.driver.finish(&active.turn).await;
            }
        }
        assert_eq!(offer.human(&site, Some(&buyer), &two).err(), Some(Veto::Spent));
        assert_eq!(offer.agent(&site, &two).err(), Some(Veto::Spent));
        assert_eq!(offer.decide(&owner, true), Err(Veto::Spent));
        site.driver.close().await;
        verify(&owner, before, &[costs(one.id)]);
        let journal = owner.journal.lock().unwrap();
        assert_eq!(journal.admitted, [one.id]);
        let actor = if matches!(path, Path::Person) { "buyer" } else { "later-agent" };
        assert_eq!(journal.jobs[&one.id].caller.name, actor);
    }
}

#[tokio::test]
async fn a_fresh_indication_cannot_substitute_different_rows_or_another_draft() {
    for new_revision in [false, true] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let (mut offer, prior) = propose(&mut site).await;
        let plan = offer.prepare(&site, Some(&person("later-agent"))).unwrap();
        offer.decide(&owner, true).unwrap();
        if new_revision {
            let mut book = owner.link.work.lock().unwrap();
            let drafts = &mut book.views.get_mut(&Estimate).unwrap().drafts;
            drafts.push(drafts[0].clone());
        } else {
            owner.link.replace(Estimate, 0, [(2, -1), (3, 20)].into());
        }
        let before = snapshot(&owner);
        let writes = owner.link.writes.lock().unwrap().clone();
        assert_eq!(offer.agent(&site, &plan).err(), Some(Veto::Access(Denied::Binding(Refusal::Reselect))));
        assert!(site.driver.host.lock().unwrap().choices.keys().eq([&prior.reference]));
        site.late(&prior).await;
        let events = site.driver.close().await;
        assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
        assert_eq!(snapshot(&owner), before);
        assert_eq!(*owner.link.writes.lock().unwrap(), writes);
        assert!(owner.journal.lock().unwrap().admitted.is_empty());
    }
}

#[tokio::test]
async fn when_protection_remains_unavailable_either_route_can_only_propose() {
    for path in [Path::Person, Path::Agent] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let (mut offer, prior) = propose(&mut site).await;
        let later = person(match path {
            Path::Person => "buyer",
            Path::Agent => "later-agent",
        });
        offer.decide(&owner, true).unwrap();
        site.late(&prior).await;
        let plan = offer.prepare(&site, Some(&later)).unwrap();
        let before = snapshot(&owner);
        let reported = match path {
            Path::Person => {
                let Submission::Returned(proposal) = offer.human(&site, Some(&later), &plan).unwrap() else {
                    panic!("an unprotected edit was admitted")
                };
                proposal
            }
            Path::Agent => {
                let choice = offer.agent(&site, &plan).unwrap();
                *site.host.actor.lock().unwrap() = Some(later.clone());
                let prompt = site.send(&choice).await;
                assert_ne!(prompt.turn, prior.turn);
                let proposal = site.proposal(&prompt).await;
                site.driver.finish(&prompt.turn).await;
                proposal
            }
        };
        assert_eq!(reported, expect_report(&costs(plan.id), Stage::Proposed));
        assert_ne!(plan.id, offer.original.plan.id);
        assert_eq!(owner.inspect(plan.id), Some(reported));
        site.driver.close().await;
        verify(&owner, before, &[]);
        let journal = owner.journal.lock().unwrap();
        assert!(journal.admitted.is_empty() && journal.attempts.is_empty());
        assert_eq!(journal.jobs[&plan.id].caller.name, later.name);
    }
}

/// A later decision can request an idle turn. Its receipt identifies the
/// requesting turn without replacing the owner's current authority check.
#[tokio::test]
async fn a_conditionally_admitted_later_turn_still_needs_the_later_callers_grant() {
    use crate::testkit::harness::{settings, text};
    use crate::{Access, TurnAdmission};

    for revoked in [false, true] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let (mut offer, old) = propose(&mut site).await;
        let later = person("later-agent");
        let plan = offer.prepare(&site, Some(&later)).unwrap();
        assert_eq!(offer.agent(&site, &plan).err(), Some(Veto::NotRequested));
        offer.decide(&owner, true).unwrap();
        site.late(&old).await;
        owner.journal.lock().unwrap().protected = true;
        let fresh = offer.agent(&site, &plan).unwrap();
        *site.host.actor.lock().unwrap() = Some(later.clone());
        let chosen = site.driver.host.lock().unwrap().choices[&fresh.reference].clone();
        let engine = site.driver.engine.clone();
        let start = engine.try_start_turn(
            &chosen.destination.project, &chosen.destination.thread, text(&chosen.question), settings(Access::Ask),
        );
        let (answer, prompt) = tokio::join!(start, site.driver.receive());
        assert_eq!(answer.unwrap(), TurnAdmission::Accepted { turn: prompt.turn.clone() });
        assert_ne!(prompt.turn, old.turn);
        assert_eq!(prompt.reference, fresh.reference);
        assert_eq!(offer.agent(&site, &plan).err(), Some(Veto::Spent));
        let before = snapshot(&owner);
        if revoked {
            later.grant.lock().unwrap().objects.remove(&(Estimate, 2));
            site.refused(&prompt, Veto::Access(Denied::Object)).await;
            assert!(owner.journal.lock().unwrap().admitted.is_empty());
            verify(&owner, before, &[]);
        } else {
            let job = site.begin(&prompt, &plan).await;
            assert_eq!(job.call.turn, prompt.turn);
            owner.settle(job.id, false, true).unwrap();
            assert_eq!(job.outcome().await, Outcome::Confirmed(expect_report(&costs(plan.id), Stage::Applied)));
            assert_eq!(owner.journal.lock().unwrap().jobs[&plan.id].caller.name, later.name);
            verify(&owner, before, &[costs(plan.id)]);
        }
        site.driver.finish(&prompt.turn).await;
        let events = site.driver.close().await;
        assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 2);
        assert!(!events.iter().any(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. })));
    }
}
