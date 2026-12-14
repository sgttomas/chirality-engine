//! A turn can lose its answer even though the workbook already admitted
//! the work. A later request needs its own basis and authority.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::conditional_action::{
    Interference, costs, dates, expect_report, intervene,
    owner::{Actor, Cancellation, Id, Plan, Program, Report, Stage, Submission, Veto},
    program,
    session::{Attempt, Outcome, Session},
    snapshot, verify,
};
use super::connection_substitution::connection::{Denied, Grant};
use super::indication::driver::Prompt;
use super::indication::host::{Cells, View};
use crate::{Event, Harness, ThreadStatus, TurnState};

mod consent;
use View::{Estimate, Schedule};

fn person(name: &str) -> Actor {
    let grant = Grant { objects: [(Estimate, 1), (Estimate, 2)].into(), read: true, write: true };
    Actor { name: name.into(), grant: Arc::new(Mutex::new(grant)) }
}

fn dropped(owner: &Program, mut ids: Vec<Id>) {
    let mut lost = owner.journal.lock().unwrap().abandoned.clone();
    lost.sort();
    ids.sort();
    assert_eq!(lost, ids);
}

/// Hold the supplier's reply and end event until Stop alone has withdrawn the lease.
async fn interrupt<const N: usize>(site: &mut Session, prompt: &Prompt, jobs: [Attempt; N]) -> [Outcome; N] {
    let engine = site.driver.engine.clone();
    let thread = site.driver.target.clone();
    let mut events = engine.subscribe();
    let ids = jobs.iter().map(|job| job.id).collect();
    dropped(&site.host.owner, vec![]);
    let (stopped, outcomes) = tokio::join!(engine.interrupt(&thread), async {
        let frame = site.driver.codex.next().await;
        assert_eq!(frame["method"], "turn/interrupt");
        assert_eq!(frame["params"]["threadId"], thread.0);
        assert_eq!(frame["params"]["turnId"], prompt.turn.0);
        let mut outcomes = Vec::new();
        for job in jobs {
            outcomes.push(tokio::time::timeout(Duration::from_secs(5), job.outcome()).await.expect("handler still waiting for the supplier"));
        }
        dropped(&site.host.owner, ids);
        site.late(prompt).await;
        let read = json!({"name":"inspect","arguments":{"reference":prompt.reference},"_meta":{"threadId":thread.0}});
        let refusal = site.driver.channel().rpc("tools/call", read).await;
        assert_eq!(refusal["error"]["code"], -32000);
        assert!(refusal.get("result").is_none() && site.driver.calls.is_empty());
        assert!(engine.snapshot().threads.iter().any(|t| t.id == thread && t.status == ThreadStatus::Working));
        site.driver.codex.send(json!({"id":frame["id"],"result":{}}));
        let end = crate::testkit::fake::turn(&prompt.turn.0, "interrupted", json!([]));
        site.driver.codex.send(json!({"method":"turn/completed","params":{"threadId":thread.0,"turn":end}}));
        outcomes
    });
    stopped.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Event::TurnEnded { thread: actual, turn, state } = events.recv().await.unwrap().event {
                assert_eq!((actual, &turn, state), (thread, &prompt.turn, TurnState::Interrupted));
                break;
            }
        }
    })
    .await
    .unwrap();
    outcomes.try_into().unwrap()
}

#[tokio::test]
async fn stop_withdraws_the_lease_and_neither_revokes_nor_repeats_an_admitted_change() {
    for before_stop in [false, true] {
        let owner = program(1);
        let mut session = Session::open(1, owner.clone(), Harness::Codex).await;
        let choice = session.select(Estimate);
        let prompt = session.send(&choice).await;
        assert!(!session.driver.inspect(Some(&prompt.reference), &prompt.turn).await.failed);
        let original = snapshot(&owner);
        let job = session.begin(&prompt, &choice.plan).await;
        let plan = costs(job.id);
        let receipt = expect_report(&plan, Stage::Applied);
        assert_eq!(owner.inspect(job.id), Some(expect_report(&plan, Stage::Pending)));
        if before_stop {
            assert_eq!(owner.settle(job.id, false, false), Ok(receipt.clone()));
            verify(&owner, original.clone(), std::slice::from_ref(&plan));
        }
        assert_eq!(interrupt(&mut session, &prompt, [job]).await, [Outcome::Unknown(plan.id)]);
        session.late(&prompt).await;
        if before_stop {
            assert_eq!(owner.inspect(plan.id), Some(receipt.clone()));
        } else {
            assert_eq!(owner.inspect(plan.id), Some(expect_report(&plan, Stage::Pending)));
            verify(&owner, original.clone(), &[]);
            assert_eq!(owner.settle(plan.id, false, true), Ok(receipt.clone()));
        }
        assert_eq!(owner.cancel(plan.id), Cancellation::AlreadySettled);
        assert_eq!(owner.settle(plan.id, false, true), Err(Veto::Spent));
        assert_eq!(owner.inspect(plan.id), Some(receipt));
        session.late(&prompt).await;
        let events = session.driver.close().await;
        assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
        let log = owner.journal.lock().unwrap();
        assert_eq!(log.admitted, [plan.id]);
        assert_eq!(log.attempts, [plan.id]);
        assert!(log.cancellations.is_empty());
        drop(log);
        verify(&owner, original, &[plan]);
    }
}

#[derive(Clone, Copy)]
enum Target {
    First,
    Second,
    Unknown,
    Unsupported,
}

#[tokio::test]
async fn cancellation_uses_the_workbooks_own_id_and_leaves_the_other_operation_alone() {
    for target in [Target::First, Target::Second, Target::Unknown, Target::Unsupported] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let a = site.select(Estimate);
        let x = site.send(&a).await;
        let one = site.begin(&x, &a.plan).await;
        owner.journal.lock().unwrap().cancellable = !matches!(target, Target::Unsupported);
        let b = site.select(Schedule);
        let y = site.send(&b).await;
        site.refused(&y, Veto::Ambiguous).await;
        site.host.confirm(&b).unwrap();
        let two = site.begin(&y, &b.plan).await;
        assert_eq!((&one.call.thread, &one.call.turn), (&two.call.thread, &two.call.turn));
        assert_ne!(one.call.item, two.call.item);
        let first = costs(one.id);
        let second = dates(two.id, 1);
        assert_ne!(first.id, second.id);
        let baseline = snapshot(&owner);
        assert_eq!(interrupt(&mut site, &x, [one, two]).await, [Outcome::Unknown(first.id), Outcome::Unknown(second.id)]);
        site.late(&y).await;
        for plan in [&first, &second] {
            assert_eq!(owner.inspect(plan.id), Some(expect_report(plan, Stage::Pending)));
        }
        let (id, expected) = match target {
            Target::First => (first.id, Cancellation::Cancelled),
            Target::Second => (second.id, Cancellation::Cancelled),
            Target::Unknown => (u64::MAX, Cancellation::Unknown),
            Target::Unsupported => (second.id, Cancellation::Unsupported),
        };
        assert_eq!(owner.cancel(id), expected);
        let cancelled = (expected == Cancellation::Cancelled).then_some(id);
        assert_eq!(owner.journal.lock().unwrap().cancellations, cancelled.into_iter().collect::<Vec<_>>());
        verify(&owner, baseline.clone(), &[]);
        let mut applied = vec![];
        for plan in [&first, &second] {
            let stopped = cancelled == Some(plan.id);
            let status = if stopped { Stage::Cancelled } else { Stage::Pending };
            assert_eq!(owner.inspect(plan.id), Some(expect_report(plan, status)));
            let done = owner.settle(plan.id, false, true);
            if stopped {
                assert_eq!(done, Err(Veto::Spent));
            } else {
                assert_eq!(done, Ok(expect_report(plan, Stage::Applied)));
                applied.push(plan.clone());
            }
            assert_eq!(owner.cancel(plan.id), Cancellation::AlreadySettled);
            assert_eq!(owner.inspect(plan.id), Some(expect_report(plan, if stopped { Stage::Cancelled } else { Stage::Applied })));
        }
        assert!(owner.inspect(u64::MAX).is_none());
        site.driver.close().await;
        verify(&owner, baseline, &applied);
        let log = owner.journal.lock().unwrap();
        assert_eq!(log.attempts, log.applied);
        assert_eq!(log.admitted, [first.id, second.id]);
        assert_eq!(log.cancellations, cancelled.into_iter().collect::<Vec<_>>());
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Check {
    Inspected(Id, Option<Stage>),
    Dispatched(Id),
}

struct Recovery {
    source: Arc<Program>,
    original: Plan,
    evidence: Option<Report>,
    sent: bool,
    trace: Vec<Check>,
}

impl Recovery {
    fn lost(source: &Arc<Program>, original: Plan, outcome: Outcome) -> Self {
        assert_eq!(outcome, Outcome::Unknown(original.id));
        Self { source: source.clone(), original, evidence: None, sent: false, trace: vec![] }
    }

    fn inspect(&mut self, owner: Option<&Arc<Program>>) -> Outcome {
        let id = self.original.id;
        let observed = owner.filter(|p| Arc::ptr_eq(p, &self.source)).and_then(|p| {
            let report = p.inspect(id)?;
            if report.plan != self.original {
                return None;
            }
            let expected = match report.stage {
                Stage::Applied => &report.plan.after,
                _ => &report.plan.basis.inputs,
            };
            let mark = &report.plan.basis.mark;
            let work = p.link.work.lock().unwrap();
            let draft = work.views.get(&mark.view)?.drafts.get(mark.revision)?.as_ref()?;
            if !expected.iter().all(|(id, v)| draft.get(id) == Some(v)) {
                return None;
            }
            Some(report)
        });
        self.trace.push(Check::Inspected(id, observed.as_ref().map(|r| r.stage)));
        self.evidence = observed.filter(|r| matches!(r.stage, Stage::Applied | Stage::Failed | Stage::Cancelled | Stage::Refused(_)));
        self.evidence.clone().map_or(Outcome::Unknown(id), Outcome::Confirmed)
    }

    fn retry(&mut self, owner: &Arc<Program>, actor: &Actor) -> Result<Id, Veto> {
        if !Arc::ptr_eq(owner, &self.source) {
            return Err(Veto::NotRequested);
        }
        if self.sent || !matches!(self.evidence.as_ref().map(|r| r.stage), Some(Stage::Failed | Stage::Cancelled | Stage::Refused(_))) {
            return Err(Veto::Spent);
        }
        let old = &self.original;
        let selected = &old.basis.mark;
        let journal = owner.journal.lock().unwrap();
        if !journal.protected {
            return Err(Veto::NotRequested);
        }
        let competing = journal.jobs.values().any(|job| {
            let other = &job.report.plan.basis.mark;
            job.report.stage == Stage::Pending
                && other.view == selected.view
                && other.revision == selected.revision
                && other.ids.iter().any(|row| selected.ids.contains(row))
        });
        drop(journal);
        if competing {
            return Err(Veto::Spent);
        }
        actor.grant.lock().unwrap().check(&old.basis.mark, true).map_err(Veto::Access)?;
        let again = owner.prepare(actor, old.basis.mark.clone())?;
        if again.basis.step != old.basis.step {
            return Err(Veto::ChangedRules);
        }
        if again.basis != old.basis || again.after != old.after {
            return Err(Veto::ChangedDraft);
        }
        let id = again.id;
        let submitted = owner.submit(actor.clone(), again)?;
        self.sent = true;
        self.trace.push(Check::Dispatched(id));
        match submitted {
            Submission::Waiting(_) => Ok(id),
            Submission::Returned(_) => Err(Veto::NotRequested),
        }
    }
}

#[tokio::test]
async fn only_inspected_nonapplication_can_be_retried_once_and_under_new_authority() {
    use Interference::*;
    for (applied, changed, blocked) in [
        (true, None, Some(Veto::Spent)),
        (false, None, Option::None),
        (false, Rule, Some(Veto::ChangedRules)),
        (false, Draft, Some(Veto::ChangedDraft)),
        (false, Host, Some(Veto::Access(Denied::Host))),
        (false, Program, Some(Veto::Access(Denied::Program))),
    ] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let actor = person("specialist");
        let choice = site.select(Estimate);
        let prompt = site.send(&choice).await;
        let job = site.begin(&prompt, &choice.plan).await;
        let id = job.id;
        let plan = costs(id);
        let baseline = snapshot(&owner);
        let [outcome] = interrupt(&mut site, &prompt, [job]).await;
        let mut recovery = Recovery::lost(&owner, choice.plan.clone(), outcome);
        site.late(&prompt).await;
        assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
        assert!(recovery.trace.is_empty());
        assert_eq!(recovery.inspect(Option::None), Outcome::Unknown(id));
        assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
        assert_eq!(recovery.inspect(Some(&owner)), Outcome::Unknown(id));
        assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
        verify(&owner, baseline.clone(), &[]);
        let stage = if applied { Stage::Applied } else { Stage::Failed };
        let report = expect_report(&plan, stage);
        assert_eq!(owner.settle(id, !applied, false), Ok(report.clone()));
        assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
        assert_eq!(recovery.inspect(Some(&owner)), Outcome::Confirmed(report));
        let mut trace = vec![Check::Inspected(id, Option::None), Check::Inspected(id, Some(Stage::Pending)), Check::Inspected(id, Some(stage))];
        assert_eq!(recovery.trace, trace);
        let seen = if applied { vec![plan.clone()] } else { vec![] };
        verify(&owner, baseline, &seen);
        intervene(&owner, &actor, changed);
        let current = snapshot(&owner);
        let mut expected = current.clone();
        let mut history = if applied {
            vec![(Estimate, 0, costs(id).after)]
        } else if matches!(changed, Draft) {
            vec![(Estimate, 0, [(2, 21)].into())]
        } else {
            vec![]
        };
        assert_eq!(*owner.link.writes.lock().unwrap(), history);
        let mut attempts = vec![id];
        let retry = recovery.retry(&owner, &actor);
        if matches!(changed, Rule | Draft | None) && !applied {
            let mut rows: Cells = [(1, 12), (2, 20)].into();
            if matches!(changed, Draft) {
                rows.insert(2, 21);
            }
            expected.reads.push(super::indication::host::Reading { view: Estimate, revision: 0, rows });
        }
        if let Some(reason) = blocked {
            assert_eq!(retry, Err(reason));
        } else {
            let new = retry.unwrap();
            assert_ne!(new, id);
            attempts.push(new);
            trace.push(Check::Dispatched(new));
            assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
            let actual = owner.settle(new, false, true).unwrap();
            assert_eq!(actual, expect_report(&costs(new), Stage::Applied));
            assert_eq!(owner.journal.lock().unwrap().jobs[&new].caller.name, "specialist");
            expected.views.get_mut(&Estimate).unwrap().drafts[0].as_mut().unwrap().extend(costs(new).after);
            history.push((Estimate, 0, costs(new).after));
            assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
        }
        assert_eq!(recovery.trace, trace);
        assert_eq!(snapshot(&owner), expected);
        assert_eq!(*owner.link.writes.lock().unwrap(), history);
        assert_eq!(owner.journal.lock().unwrap().admitted, attempts);
        assert_eq!(owner.journal.lock().unwrap().attempts, attempts);
        site.driver.close().await;
    }
}

#[tokio::test]
async fn a_failure_delivered_over_the_bridge_is_a_confirmed_attempt() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let before = snapshot(&owner);
    let job = site.begin(&prompt, &choice.plan).await;
    let expected = expect_report(&costs(job.id), Stage::Failed);
    owner.settle(job.id, true, true).unwrap();
    assert_eq!(job.outcome().await, Outcome::Confirmed(expected));
    site.driver.finish(&prompt.turn).await;
    site.driver.close().await;
    verify(&owner, before, &[]);
    assert_eq!(owner.journal.lock().unwrap().attempts, [choice.plan.id]);
    dropped(&owner, vec![]);
}

#[tokio::test]
async fn a_settled_record_without_matching_owner_state_does_not_license_retry() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let actor = person("reader");
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let job = site.begin(&prompt, &choice.plan).await;
    let id = job.id;
    owner.settle(id, true, false).unwrap();
    let [outcome] = interrupt(&mut site, &prompt, [job]).await;
    let mut recovery = Recovery::lost(&owner, choice.plan.clone(), outcome);
    owner.link.replace(Estimate, 0, [(1, 14)].into());
    let after = snapshot(&owner);
    assert_eq!(recovery.inspect(Some(&owner)), Outcome::Unknown(id));
    assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
    assert_eq!(snapshot(&owner), after);
    assert_eq!(owner.journal.lock().unwrap().admitted, [id]);
    assert_eq!(*owner.link.writes.lock().unwrap(), [(Estimate, 0, [(1, 14)].into())]);
    site.driver.close().await;
}

#[tokio::test]
async fn a_matching_operation_number_in_another_workbook_cannot_resolve_or_repeat_the_original() {
    let owner = program(1);
    let other = program(1);
    let actor = person("specialist");
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let job = site.begin(&prompt, &choice.plan).await;
    let id = job.id;
    let alternative = other.prepare(&actor, costs(0).basis.mark).unwrap();
    assert_eq!(choice.plan, alternative);
    let Submission::Waiting(receipt) = other.submit(actor.clone(), alternative).unwrap() else { panic!("control admission") };
    other.settle(id, true, true).unwrap();
    assert_eq!(receipt.await.unwrap(), expect_report(&costs(id), Stage::Failed));
    let [outcome] = interrupt(&mut site, &prompt, [job]).await;
    let mut recovery = Recovery::lost(&owner, choice.plan, outcome);
    assert_eq!(recovery.inspect(Some(&other)), Outcome::Unknown(id));
    assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
    let original = owner.settle(id, true, false).unwrap();
    assert_eq!(recovery.inspect(Some(&owner)), Outcome::Confirmed(original));
    assert_eq!(recovery.retry(&other, &actor), Err(Veto::NotRequested));
    for book in [&owner, &other] {
        assert_eq!(book.journal.lock().unwrap().admitted, [id]);
        assert!(book.link.writes.lock().unwrap().is_empty());
    }
    site.driver.close().await;
}

#[tokio::test]
async fn another_pending_write_to_the_same_rows_prevents_a_retry_even_with_a_failed_original() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let actor = person("specialist");
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let job = site.begin(&prompt, &choice.plan).await;
    let id = job.id;
    let [outcome] = interrupt(&mut site, &prompt, [job]).await;
    let mut recovery = Recovery::lost(&owner, choice.plan, outcome);
    let failure = owner.settle(id, true, false).unwrap();
    assert_eq!(recovery.inspect(Some(&owner)), Outcome::Confirmed(failure.clone()));
    let competing = owner.prepare(&actor, costs(0).basis.mark).unwrap();
    let competing_id = competing.id;
    let Submission::Waiting(other) = owner.submit(actor.clone(), competing).unwrap() else { panic!("pending operation") };
    let before = snapshot(&owner);
    assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
    assert_eq!(recovery.inspect(Some(&owner)), Outcome::Confirmed(failure));
    assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
    assert_eq!(owner.journal.lock().unwrap().admitted, [id, competing_id]);
    assert_eq!(owner.journal.lock().unwrap().attempts, [id]);
    verify(&owner, before.clone(), &[]);
    let settled = owner.settle(competing_id, false, true).unwrap();
    assert_eq!(other.await.unwrap(), settled);
    assert_eq!(recovery.inspect(Some(&owner)), Outcome::Unknown(id));
    assert_eq!(recovery.retry(&owner, &actor), Err(Veto::Spent));
    verify(&owner, before, &[costs(competing_id)]);
    site.driver.close().await;
}

#[tokio::test]
async fn losing_protection_does_not_dispatch_a_replacement_proposal_on_retry() {
    let owner = program(1);
    let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
    let choice = site.select(Estimate);
    let prompt = site.send(&choice).await;
    let job = site.begin(&prompt, &choice.plan).await;
    let id = job.id;
    let [outcome] = interrupt(&mut site, &prompt, [job]).await;
    let mut recovery = Recovery::lost(&owner, choice.plan, outcome);
    let failure = owner.settle(id, true, false).unwrap();
    assert_eq!(recovery.inspect(Some(&owner)), Outcome::Confirmed(failure));
    owner.journal.lock().unwrap().protected = false;
    let before = snapshot(&owner);
    assert_eq!(recovery.retry(&owner, &person("specialist")), Err(Veto::NotRequested));
    assert_eq!(recovery.trace, [Check::Inspected(id, Some(Stage::Failed))]);
    assert_eq!(owner.journal.lock().unwrap().jobs.len(), 1);
    verify(&owner, before, &[]);
    site.driver.close().await;
}

#[tokio::test]
async fn cancellation_and_refusal_require_inspection_before_a_new_caller_can_retry() {
    for cancelled in [true, false] {
        let owner = program(1);
        let mut site = Session::open(1, owner.clone(), Harness::Codex).await;
        let choice = site.select(Estimate);
        let prompt = site.send(&choice).await;
        let job = site.begin(&prompt, &choice.plan).await;
        let id = job.id;
        let before = snapshot(&owner);
        let [outcome] = interrupt(&mut site, &prompt, [job]).await;
        let mut recovery = Recovery::lost(&owner, choice.plan, outcome);
        let stage = if cancelled {
            assert_eq!(owner.cancel(id), Cancellation::Cancelled);
            Stage::Cancelled
        } else {
            site.host.actor.lock().unwrap().as_ref().unwrap().grant.lock().unwrap().write = false;
            let refused = owner.settle(id, false, false).unwrap();
            assert_eq!(refused.stage, Stage::Refused(Veto::Access(Denied::Host)));
            refused.stage
        };
        let specialist = person("specialist");
        assert_eq!(recovery.retry(&owner, &specialist), Err(Veto::Spent));
        assert_eq!(recovery.inspect(Some(&owner)), Outcome::Confirmed(expect_report(&costs(id), stage)));
        verify(&owner, before.clone(), &[]);
        let again = recovery.retry(&owner, &specialist).unwrap();
        assert_ne!(again, id);
        assert_eq!(recovery.trace, [Check::Inspected(id, Some(stage)), Check::Dispatched(again)]);
        assert_eq!(owner.settle(again, false, true), Ok(expect_report(&costs(again), Stage::Applied)));
        assert_eq!(recovery.retry(&owner, &specialist), Err(Veto::Spent));
        site.driver.close().await;
        let mut expected = before;
        expected.reads.push(super::indication::host::Reading { view: Estimate, revision: 0, rows: costs(id).basis.inputs });
        verify(&owner, expected, &[costs(again)]);
        let journal = owner.journal.lock().unwrap();
        assert_eq!(journal.admitted, [id, again]);
        assert_eq!(journal.attempts, [again]);
        assert_eq!(journal.jobs[&again].caller.name, specialist.name);
    }
}
