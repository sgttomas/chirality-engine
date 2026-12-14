//! Consent records a decision. Acting on it requires a separate current caller,
//! the stored target and the original proposal's complete conditions.

use super::*;
use crate::testkit::indication::{
    driver::Prompt,
    host::{Destination, Reference, Refusal},
};
use crate::{ProjectId, ThreadId};

struct Offer {
    original: Report,
    destination: Destination,
    reference: Reference,
    accepted: bool,
}

impl Offer {
    fn decide(&mut self, owner: &Program, accept: bool) {
        assert_eq!(owner.inspect(self.original.plan.id), Some(self.original.clone()));
        self.accepted = accept;
        if !accept {
            assert!(owner.decline(self.original.plan.id));
        }
    }

    fn validate(&self, site: &Session, plan: &Plan) -> Result<(), Veto> {
        if !self.accepted || site.host.owner.inspect(self.original.plan.id).as_ref() != Some(&self.original) {
            return Err(Veto::NotRequested);
        }
        let prior = &self.original.plan;
        if plan.basis != prior.basis || plan.after != prior.after || plan.id == prior.id {
            return Err(Veto::NotRequested);
        }
        let host = site.driver.host.lock().unwrap();
        let choice = host.choices.get(&self.reference).ok_or(Veto::Access(Denied::Binding(Refusal::Reselect)))?;
        if choice.destination != self.destination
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

    fn agent(&self, site: &Session, plan: &Plan) -> Result<crate::testkit::conditional_action::session::Selection, Veto> {
        self.validate(site, plan)?;
        let key = site.choose(plan.basis.mark.view, "Shift these entries.");
        Ok(site.bind(key, plan.clone()))
    }

    fn human(&self, site: &Session, actor: Option<&Actor>, plan: &Plan) -> Result<Submission, Veto> {
        let actor = actor.ok_or(Veto::Unverified)?;
        self.validate(site, plan)?;
        site.host.owner.submit(actor.clone(), plan.clone())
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
    let destination = Destination { instance: 1, project: site.driver.project.clone(), thread: site.driver.target.clone() };
    let offer = Offer { original, destination, reference: choice.reference, accepted: false };
    (offer, prompt)
}

#[derive(Clone, Copy, Debug)]
enum Path {
    Person,
    Agent,
}

#[derive(Clone, Copy, Debug)]
enum Fault {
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
        Fault::Unknown => {}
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
    let plan = owner.prepare(&proposer, offer.original.plan.basis.mark.clone()).unwrap();
    assert_eq!(plan, costs(plan.id));
    let before = snapshot(&owner);
    assert_eq!(offer.agent(&site, &plan).err(), Some(Veto::NotRequested));
    assert_eq!(offer.human(&site, Some(&later), &plan).err(), Some(Veto::NotRequested));
    offer.decide(&owner, true);
    site.late(&prior).await;
    verify(&owner, before, &[]);
    assert!(owner.journal.lock().unwrap().admitted.is_empty());
    owner.journal.lock().unwrap().protected = true;
    let caller = (!matches!(fault, Fault::Unknown)).then_some(later.clone());
    let prompt = if matches!(path, Path::Agent) {
        let fresh = offer.agent(&site, &plan).unwrap();
        *site.host.actor.lock().unwrap() = caller.clone();
        let active = site.send(&fresh).await;
        assert_ne!(active.turn, prior.turn);
        assert_ne!(active.reference, prior.reference);
        Some(active)
    } else {
        None
    };
    let key = prompt.as_ref().map(|p| &p.reference).unwrap_or(&offer.reference);
    disturb(&site, key, &later, fault);
    assert!(proposer.grant.lock().unwrap().write);
    assert!(proposer.grant.lock().unwrap().objects.contains(&(Estimate, 2)));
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
    let fresh = owner.prepare(&actor, offer.original.plan.basis.mark.clone()).unwrap();
    let mut before = snapshot(&owner);
    owner.link.replace(Estimate, 0, [(1, 17)].into());
    before.views.get_mut(&Estimate).unwrap().drafts[0].as_mut().unwrap().insert(1, 17);
    offer.decide(&owner, false);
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
        offer.decide(&owner, true);
        let changed = owner.prepare(&buyer, offer.original.plan.basis.mark.clone()).unwrap();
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
