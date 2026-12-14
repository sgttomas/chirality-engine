//! Three clients of one workbook rule. The custom control is data, and
//! never the source of an identity, an executable or a grant.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::conditional_action::{
    costs, dates, expect_report,
    owner::{Actor, Id, Plan, Program, Report, Stage, Submission, Veto},
    program,
    session::{Outcome, Session},
    snapshot,
};
use super::connection_substitution::connection::{Denied, Grant};
use super::indication::host::{Mark, Reading, Refusal, View, Workbook};
use crate::{Event, Harness, ProjectId, ThreadId};
use View::{Estimate, Schedule};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Entry {
    Conversation,
    Instrument,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Author {
    Person,
    Agent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Action {
    Shift,
    Highlight,
    Recalculate,
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Control {
    #[serde(skip, default = "uuid::Uuid::new_v4")]
    opened: uuid::Uuid,
    by: Author,
    action: Action,
}

impl Control {
    fn new(by: Author, action: Action) -> Self {
        Self { opened: uuid::Uuid::new_v4(), by, action }
    }

    fn saved(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }

    fn open(bytes: &[u8]) -> Self {
        serde_json::from_slice(bytes).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rejection {
    NotIdentified,
    NotAuthorized,
    NoRun,
    Unapproved,
    Inert,
    CalculationUnavailable,
    Owner(Veto),
}

#[derive(Debug, PartialEq, Eq)]
struct Decision {
    entry: Entry,
    person: Option<String>,
    action: Action,
    plan: Id,
    decision: Result<(), Rejection>,
}

struct Selection {
    owner: Arc<Program>,
    plan: Plan,
    gesture: Mark,
}

struct Run {
    control: Control,
    plan: Plan,
    person: Actor,
    owner: Arc<Program>,
}

struct Local {
    owner: Arc<Program>,
    person: Option<Actor>,
    run: Option<Run>,
    decisions: Vec<Decision>,
    dispatches: Vec<(Entry, Action, Id)>,
}

impl Local {
    fn new(owner: Arc<Program>) -> Self {
        let grant = Grant { objects: [(Estimate, 1), (Estimate, 2), (Schedule, 7), (Schedule, 9)].into(), read: true, write: true };
        let actor = Actor { name: "planner".into(), grant: Arc::new(Mutex::new(grant)) };
        Self { owner, person: Some(actor), run: None, decisions: vec![], dispatches: vec![] }
    }

    fn pick(&self, gesture: Mark) -> Selection {
        let plan = self.owner.prepare(self.person.as_ref().unwrap(), gesture.clone()).unwrap();
        Selection { owner: self.owner.clone(), plan, gesture }
    }

    fn allow_once(&mut self, control: &Control, choice: &Selection) {
        self.run = self.person.clone().filter(|_| Arc::ptr_eq(&choice.owner, &self.owner)).map(|person| Run {
            control: control.clone(),
            plan: choice.plan.clone(),
            person,
            owner: self.owner.clone(),
        });
    }

    fn instrument(&mut self, selected: &Selection) -> Result<Submission, Rejection> {
        self.invoke(Entry::Instrument, Action::Shift, selected, true)
    }

    fn custom(&mut self, control: &Control, selected: &Selection) -> Result<Submission, Rejection> {
        let permitted = self.run.take().is_some_and(|run| {
            run.control == *control
                && run.plan == selected.plan
                && Arc::ptr_eq(&run.owner, &self.owner)
                && self.person.as_ref().is_some_and(|p| p.name == run.person.name && Arc::ptr_eq(&p.grant, &run.person.grant))
        });
        self.invoke(Entry::Custom, control.action.clone(), selected, permitted)
    }

    fn invoke(&mut self, entry: Entry, action: Action, selected: &Selection, permitted: bool) -> Result<Submission, Rejection> {
        let id = selected.plan.id;
        let actor = self.person.clone();
        let result = (|| {
            let actor = actor.as_ref().ok_or(Rejection::NotIdentified)?;
            if !permitted {
                return Err(Rejection::NoRun);
            }
            if !Arc::ptr_eq(&selected.owner, &self.owner) || selected.gesture != selected.plan.basis.mark {
                return Err(Rejection::NotAuthorized);
            }
            actor.grant.lock().unwrap().check(&selected.gesture, true).map_err(|_| Rejection::NotAuthorized)?;
            match action {
                Action::Highlight => return Err(Rejection::Unapproved),
                Action::Recalculate => return Err(Rejection::CalculationUnavailable),
                Action::Text(_) => return Err(Rejection::Inert),
                Action::Shift => {}
            }
            self.dispatches.push((entry, action.clone(), id));
            self.owner.submit(actor.clone(), selected.plan.clone()).map_err(Rejection::Owner)
        })();
        let decision = result.as_ref().map(|_| ()).map_err(|r| *r);
        self.decisions.push(Decision { entry, person: actor.map(|p| p.name), action, plan: id, decision });
        result
    }
}

fn expect_refusal(local: &mut Local, control: &Control, choice: &Selection, reason: Rejection) {
    let at = local.decisions.len();
    let action = control.action.clone();
    let record = Decision { entry: Entry::Custom, person: Some("planner".into()), action, plan: choice.plan.id, decision: Err(reason) };
    assert_eq!(local.custom(control, choice).err(), Some(reason));
    assert_eq!(local.decisions[at..], [record]);
    assert!(local.owner.journal.lock().unwrap().calculations.is_empty());
}

async fn complete(owner: &Program, id: Id, submitted: Submission) -> Report {
    let Submission::Waiting(reply) = submitted else { panic!("expected a protected edit") };
    assert_eq!(owner.inspect(id).unwrap().stage, Stage::Pending);
    owner.settle(id, false, true).unwrap();
    reply.await.unwrap()
}

fn matches_expected(result: &Report, plan: &Plan, stage: Stage) -> bool {
    let ids = &plan.basis.mark.ids;
    !ids.is_empty() && plan.basis.inputs.keys().eq(ids.iter()) && plan.after.keys().eq(ids.iter()) && result == &expect_report(plan, stage)
}

fn resulting(mut book: Workbook, plan: &Plan) -> Workbook {
    let mark = &plan.basis.mark;
    let draft = book.views.get_mut(&mark.view).unwrap().drafts[mark.revision].as_mut().unwrap();
    for (id, value) in &plan.after {
        assert_eq!(draft.insert(*id, *value), Some(plan.basis.inputs[id]));
    }
    book
}

#[derive(Clone, Copy, Debug)]
enum Case {
    Apply,
    StaleRule,
    ChangedCell,
    Narrow,
    Veto,
}

struct Trial {
    owner: Arc<Program>,
    site: Session,
    local: Local,
    saved: Vec<u8>,
}

impl Trial {
    async fn open() -> Self {
        let owner = program(1);
        let site = Session::open(1, owner.clone(), Harness::Codex).await;
        let local = Local::new(owner.clone());
        let control = Control::new(Author::Agent, Action::Shift);
        Self { owner, site, local, saved: control.saved() }
    }

    fn actor(&self, entry: Entry) -> Actor {
        if entry == Entry::Conversation { self.site.host.actor.lock().unwrap().clone().unwrap() } else { self.local.person.clone().unwrap() }
    }

    async fn exercise(&mut self, entry: Entry, view: View, case: Case) -> Option<Report> {
        let mut expected_state = snapshot(&self.owner);
        let mut writes = self.owner.link.writes.lock().unwrap().clone();
        let mut attempts = self.owner.journal.lock().unwrap().attempts.clone();
        let count = self.local.dispatches.len();
        let decisions = self.local.decisions.len();
        let mut expected = if view == Estimate { costs(0) } else { dates(0, 1) };
        if view == Estimate && !attempts.is_empty() {
            expected.basis.inputs = [(1, 14), (2, 22)].into();
            expected.after = [(1, 16), (2, 24)].into();
        }
        let selection = (entry != Entry::Conversation).then(|| self.local.pick(expected.basis.mark.clone()));
        let (plan, prompt) = if let Some(choice) = &selection {
            assert_eq!(choice.gesture, expected.basis.mark);
            (choice.plan.clone(), None)
        } else {
            let choice = self.site.select(view);
            let prompt = self.site.send(&choice).await;
            (choice.plan, Some(prompt))
        };
        let id = plan.id;
        let actor = self.actor(entry);
        expected.id = id;
        assert_eq!(plan, expected);
        expected_state.reads.push(Reading { view, revision: 0, rows: expected.basis.inputs.clone() });
        assert_eq!(snapshot(&self.owner), expected_state);
        assert_eq!(*self.owner.link.writes.lock().unwrap(), writes);
        match case {
            Case::Apply => {}
            Case::StaleRule => self.owner.journal.lock().unwrap().step += 1,
            Case::ChangedCell => {
                self.owner.link.replace(Estimate, 0, [(2, 21)].into());
                expected_state.views.get_mut(&Estimate).unwrap().drafts[0].as_mut().unwrap().insert(2, 21);
                writes.push((Estimate, 0, [(2, 21)].into()));
            }
            Case::Narrow => assert!(actor.grant.lock().unwrap().objects.remove(&(Estimate, 2))),
            Case::Veto => *self.owner.link.permits.lock().unwrap() = false,
        }
        let denied = matches!(case, Case::Narrow | Case::Veto);
        let result = if let Some(prompt) = prompt {
            let result = if denied {
                let reason = if matches!(case, Case::Narrow) { Denied::Object } else { Denied::Program };
                self.site.refused(&prompt, Veto::Access(reason)).await;
                None
            } else {
                let invocation = self.site.begin(&prompt, &plan).await;
                assert_eq!(invocation.call.turn, prompt.turn);
                assert_eq!(invocation.call.project, self.site.driver.project);
                assert_eq!(invocation.call.thread, self.site.driver.target);
                self.owner.settle(invocation.id, false, true).unwrap();
                let Outcome::Confirmed(report) = invocation.outcome().await else { panic!("missing result") };
                Some(report)
            };
            self.site.driver.finish(&prompt.turn).await;
            self.site.late(&prompt).await;
            assert_eq!(self.local.dispatches.len(), count);
            assert_eq!(self.local.decisions.len(), decisions);
            result
        } else {
            let choice = selection.unwrap();
            let sent = match entry {
                Entry::Instrument => self.local.instrument(&choice),
                Entry::Custom => {
                    let control = Control::open(&self.saved);
                    self.local.allow_once(&control, &choice);
                    self.local.custom(&control, &choice)
                }
                Entry::Conversation => unreachable!(),
            };
            assert_eq!(self.local.decisions.len(), decisions + 1);
            let expected_decision = match case {
                Case::Narrow => Err(Rejection::NotAuthorized),
                Case::Veto => Err(Rejection::Owner(Veto::Access(Denied::Program))),
                _ => Ok(()),
            };
            let record = Decision { entry, person: Some("planner".into()), action: Action::Shift, plan: id, decision: expected_decision };
            assert_eq!(self.local.decisions.last(), Some(&record));
            let dispatch = (!matches!(case, Case::Narrow)).then_some((entry, Action::Shift, id));
            assert_eq!(&self.local.dispatches[count..], dispatch.as_slice());
            assert!(self.site.driver.calls.is_empty());
            assert_eq!(sent.as_ref().err().copied(), expected_decision.err());
            if let Ok(submission) = sent { Some(complete(&self.owner, id, submission).await) } else { None }
        };
        assert_eq!(result.is_none(), denied);
        assert_eq!(self.owner.inspect(id), result);
        if let Some(report) = &result {
            let stage = match case {
                Case::StaleRule => Stage::Refused(Veto::ChangedRules),
                Case::ChangedCell => Stage::Refused(Veto::ChangedDraft),
                _ => Stage::Applied,
            };
            assert!(matches_expected(report, &expected, stage));
            let caller = if entry == Entry::Conversation { "agent-1" } else { "planner" };
            assert_eq!(self.owner.journal.lock().unwrap().jobs[&id].caller.name, caller);
            if stage == Stage::Applied {
                expected_state = resulting(expected_state, &expected);
                writes.push((view, 0, expected.after.clone()));
                attempts.push(id);
            }
        }
        assert_eq!(self.owner.journal.lock().unwrap().attempts, attempts);
        assert_eq!(self.owner.journal.lock().unwrap().applied, attempts);
        assert_eq!(snapshot(&self.owner), expected_state);
        assert_eq!(*self.owner.link.writes.lock().unwrap(), writes);
        result
    }

    async fn finish(self, expected: &[Entry]) {
        let events = self.site.driver.close().await;
        let mut entries: Vec<_> = self.local.decisions.iter().map(|d| d.entry).collect();
        entries.extend(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).map(|_| Entry::Conversation));
        assert_eq!(entries, expected);
        assert!(self.owner.journal.lock().unwrap().calculations.is_empty());
    }
}

const ENTRIES: [Entry; 3] = [Entry::Conversation, Entry::Instrument, Entry::Custom];

#[tokio::test]
async fn three_entries_reach_the_same_rule_with_the_same_qualifications_and_effects() {
    for trial in [Case::Apply, Case::StaleRule, Case::ChangedCell] {
        let mut returns = std::collections::HashMap::new();
        for entry in ENTRIES {
            let mut app = Trial::open().await;
            let result = app.exercise(entry, Estimate, trial).await.unwrap();
            if matches!(trial, Case::Apply) {
                for changed in [Default::default(), [(1, 14), (3, 22)].into()] {
                    let invalid = Report { changed, ..result.clone() };
                    assert!(!matches_expected(&invalid, &costs(result.plan.id), Stage::Applied));
                }
            }
            app.finish(&[entry]).await;
            assert!(returns.insert(entry, result).is_none());
        }
        assert_eq!(returns[&Entry::Conversation], returns[&Entry::Instrument]);
        assert_eq!(returns[&Entry::Conversation], returns[&Entry::Custom]);
    }
}

#[tokio::test]
async fn each_entry_rechecks_a_narrower_grant_and_a_separate_program_veto() {
    for entry in ENTRIES {
        let mut app = Trial::open().await;
        app.exercise(entry, Estimate, Case::Apply).await.unwrap();
        assert!(app.exercise(entry, Estimate, Case::Narrow).await.is_none());
        assert!(app.actor(entry).grant.lock().unwrap().objects.contains(&(Estimate, 1)));
        app.exercise(entry, Schedule, Case::Apply).await.unwrap();
        app.actor(entry).grant.lock().unwrap().objects.insert((Estimate, 2));
        assert!(app.exercise(entry, Estimate, Case::Veto).await.is_none());
        app.finish(&[entry; 4]).await;
    }
}

#[tokio::test]
async fn a_live_lease_does_not_excuse_one_wrong_component_of_the_binding() {
    let mut app = Trial::open().await;
    let plan = app.site.select(Estimate);
    let prompt = app.site.send(&plan).await;
    let host = app.site.driver.host.clone();
    let read = app.site.driver.inspect(Some(&prompt.reference), &prompt.turn).await;
    assert!(!read.failed);
    let original = host.lock().unwrap().choices[&prompt.reference].clone();
    assert_eq!(original.observed.as_ref(), Some(&prompt.turn));
    let mut bad = [original.clone(), original.clone(), original.clone()];
    bad[0].destination.instance = 2;
    bad[1].destination.project = ProjectId("wrong".into());
    bad[2].destination.thread = ThreadId("other".into());
    let before = snapshot(&app.owner);
    for binding in bad {
        host.lock().unwrap().choices.insert(prompt.reference.clone(), binding);
        app.site.refused(&prompt, Veto::Access(Denied::Binding(Refusal::Denied))).await;
    }
    host.lock().unwrap().choices.remove(&prompt.reference);
    app.site.refused(&prompt, Veto::Access(Denied::Binding(Refusal::Reselect))).await;
    assert_eq!(snapshot(&app.owner), before);
    assert!(app.owner.journal.lock().unwrap().admitted.is_empty());
    assert!(app.owner.link.writes.lock().unwrap().is_empty());
    host.lock().unwrap().choices.insert(prompt.reference.clone(), original);
    let valid = app.site.begin(&prompt, &plan.plan).await;
    app.owner.settle(valid.id, false, true).unwrap();
    assert_eq!(valid.outcome().await, Outcome::Confirmed(expect_report(&costs(plan.plan.id), Stage::Applied)));
    app.site.driver.finish(&prompt.turn).await;
    app.site.late(&prompt).await;
    app.site.driver.close().await;
}

#[tokio::test]
async fn another_conversations_active_turn_grants_no_right_at_either_human_entry() {
    for entry in [Entry::Instrument, Entry::Custom] {
        let mut app = Trial::open().await;
        let task = app.site.select(Schedule);
        let running = app.site.send(&task).await;
        let choice = app.local.pick(costs(0).basis.mark);
        let identified = app.local.person.take().unwrap();
        let before = snapshot(&app.owner);
        for who in [None, Some(identified.clone())] {
            let expected = if who.is_none() { Rejection::NotIdentified } else { Rejection::NotAuthorized };
            app.local.person = Some(identified.clone());
            let control = Control::open(&app.saved);
            app.local.allow_once(&control, &choice);
            app.local.person = who;
            identified.grant.lock().unwrap().write = false;
            let answer = match entry {
                Entry::Custom => app.local.custom(&control, &choice),
                Entry::Instrument => app.local.instrument(&choice),
                Entry::Conversation => unreachable!(),
            };
            assert_eq!(answer.err(), Some(expected));
            let decision = app.local.decisions.last().unwrap();
            assert_eq!(decision.entry, entry);
            assert_eq!(decision.person, app.local.person.as_ref().map(|p| p.name.clone()));
            assert_eq!(decision.decision, Err(expected));
            assert!(app.local.dispatches.is_empty());
            assert!(app.owner.journal.lock().unwrap().attempts.is_empty());
            assert_eq!(snapshot(&app.owner), before);
        }
        let live = app.site.driver.inspect(Some(&running.reference), &running.turn).await;
        assert!(!live.failed);
        app.site.driver.finish(&running.turn).await;
        let events = app.site.driver.close().await;
        assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
        assert!(app.owner.link.writes.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn neither_authorship_nor_reopening_runs_a_control_or_supplies_an_unavailable_calculation() {
    for by in [Author::Agent, Author::Person] {
        let mut app = Trial::open().await;
        let choice = app.local.pick(costs(0).basis.mark);
        let baseline = snapshot(&app.owner);
        let open = Control::open(&Control::new(by, Action::Shift).saved());
        assert!(app.local.decisions.is_empty());
        expect_refusal(&mut app.local, &open, &choice, Rejection::NoRun);
        assert!(app.local.dispatches.is_empty());
        assert_eq!(snapshot(&app.owner), baseline);
        assert!(app.owner.journal.lock().unwrap().admitted.is_empty());
        app.local.allow_once(&open, &choice);
        let receipt = complete(&app.owner, choice.plan.id, app.local.custom(&open, &choice).unwrap()).await;
        assert_eq!(receipt, expect_report(&costs(choice.plan.id), Stage::Applied));
        assert_eq!(snapshot(&app.owner), resulting(baseline, &costs(choice.plan.id)));
        let rerun = app.local.pick(costs(0).basis.mark);
        let after = snapshot(&app.owner);
        let reopened = Control::open(&open.saved());
        assert!(app.local.person.as_ref().unwrap().grant.lock().unwrap().check(&rerun.gesture, true).is_ok());
        expect_refusal(&mut app.local, &reopened, &rerun, Rejection::NoRun);
        for (action, rejection) in [
            (Action::Highlight, Rejection::Unapproved),
            (Action::Text("calculate(selected)".into()), Rejection::Inert),
            (Action::Recalculate, Rejection::CalculationUnavailable),
        ] {
            let control = Control::open(&Control::new(by, action.clone()).saved());
            assert_eq!(control.action, action);
            app.local.allow_once(&control, &rerun);
            expect_refusal(&mut app.local, &control, &rerun, rejection);
        }
        assert_eq!(app.local.dispatches, [(Entry::Custom, Action::Shift, choice.plan.id)]);
        assert_eq!(snapshot(&app.owner), after);
        assert_eq!(*app.owner.link.writes.lock().unwrap(), [(Estimate, 0, costs(0).after)]);
        assert_eq!(app.owner.journal.lock().unwrap().admitted, [choice.plan.id]);
        assert_eq!(app.owner.journal.lock().unwrap().attempts, [choice.plan.id]);
        assert!(app.owner.link.trace.lock().unwrap().is_empty());
        app.finish(&[Entry::Custom; 6]).await;
    }
}

#[test]
fn an_unavailable_calculation_cannot_fall_back_to_a_proposed_total() {
    let owner = program(1);
    owner.journal.lock().unwrap().protected = false;
    let mut local = Local::new(owner.clone());
    let choice = local.pick(costs(0).basis.mark);
    let id = choice.plan.id;
    let before = snapshot(&owner);
    let Ok(Submission::Returned(proposal)) = local.instrument(&choice) else { panic!("expected a proposal") };
    assert_eq!(proposal, expect_report(&costs(id), Stage::Proposed));
    for by in [Author::Agent, Author::Person] {
        let control = Control::open(&Control::new(by, Action::Recalculate).saved());
        assert_eq!((control.by, &control.action), (by, &Action::Recalculate));
        expect_refusal(&mut local, &control, &choice, Rejection::NoRun);
        local.allow_once(&control, &choice);
        expect_refusal(&mut local, &control, &choice, Rejection::CalculationUnavailable);
    }
    assert_eq!(local.dispatches, [(Entry::Instrument, Action::Shift, id)]);
    assert_eq!(owner.inspect(id), Some(proposal));
    assert_eq!(owner.journal.lock().unwrap().jobs.len(), 1);
    assert!(owner.journal.lock().unwrap().attempts.is_empty());
    assert!(owner.link.writes.lock().unwrap().is_empty());
    assert_eq!(snapshot(&owner), before);
    assert_eq!(owner.proposed_total(id), Some(36));
    assert_eq!(owner.journal.lock().unwrap().calculations, [id]);
}

#[tokio::test]
async fn a_single_run_choice_is_for_the_person_plan_and_control_that_were_authorized() {
    let mut app = Trial::open().await;
    let approved = Control::open(&app.saved);
    let a = app.local.pick(costs(0).basis.mark);
    let b = app.local.pick(dates(0, 1).basis.mark);
    let before = snapshot(&app.owner);
    app.local.allow_once(&approved, &a);
    assert_eq!(app.local.custom(&approved, &b).err(), Some(Rejection::NoRun));
    assert_eq!(app.local.custom(&approved, &a).err(), Some(Rejection::NoRun));
    app.local.allow_once(&approved, &a);
    app.local.person.as_mut().unwrap().name = "another planner".into();
    assert_eq!(app.local.custom(&approved, &a).err(), Some(Rejection::NoRun));
    let substitute = dates(a.plan.id, 1);
    let altered = Selection { owner: app.owner.clone(), gesture: substitute.basis.mark.clone(), plan: substitute };
    app.local.allow_once(&approved, &a);
    assert_eq!(app.local.custom(&approved, &altered).err(), Some(Rejection::NoRun));
    let other = Control::new(Author::Agent, Action::Recalculate);
    app.local.allow_once(&approved, &a);
    assert_eq!(app.local.custom(&other, &a).err(), Some(Rejection::NoRun));
    let wrong = Selection { owner: a.owner.clone(), gesture: b.gesture, plan: a.plan.clone() };
    app.local.allow_once(&approved, &a);
    assert_eq!(app.local.custom(&approved, &wrong).err(), Some(Rejection::NotAuthorized));
    assert_eq!(app.local.instrument(&wrong).err(), Some(Rejection::NotAuthorized));
    assert!(app.local.dispatches.is_empty());
    assert!(app.owner.journal.lock().unwrap().jobs.is_empty());
    assert_eq!(snapshot(&app.owner), before);
    let mut expected = [Entry::Custom; 7];
    expected[6] = Entry::Instrument;
    app.finish(&expected).await;
}

#[tokio::test]
async fn saving_cannot_pass_an_unused_run_choice_to_a_newly_opened_control() {
    let mut app = Trial::open().await;
    let choice = app.local.pick(costs(0).basis.mark);
    let before = snapshot(&app.owner);
    let original = Control::open(&app.saved);
    app.local.allow_once(&original, &choice);
    let reopened = Control::open(&original.saved());
    assert_ne!(original.opened, reopened.opened);
    assert_eq!(original.saved(), reopened.saved());
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&original.saved()).unwrap(), serde_json::json!({"by":"Agent","action":"Shift"}));
    assert_eq!(app.local.custom(&reopened, &choice).err(), Some(Rejection::NoRun));
    assert!(app.local.dispatches.is_empty());
    assert!(app.owner.journal.lock().unwrap().jobs.is_empty());
    assert_eq!(snapshot(&app.owner), before);
    app.local.allow_once(&reopened, &choice);
    let report = complete(&app.owner, choice.plan.id, app.local.custom(&reopened, &choice).unwrap()).await;
    assert_eq!(report, expect_report(&costs(choice.plan.id), Stage::Applied));
    assert_eq!(app.local.dispatches, [(Entry::Custom, Action::Shift, choice.plan.id)]);
    app.finish(&[Entry::Custom; 2]).await;
}

#[tokio::test]
async fn a_run_cannot_move_to_a_namesake_or_an_identical_workbook() {
    let mut app = Trial::open().await;
    let control = Control::open(&app.saved);
    let choice = app.local.pick(costs(0).basis.mark);
    let before = snapshot(&app.owner);
    app.local.allow_once(&control, &choice);
    let other = Local::new(app.owner.clone()).person.unwrap();
    let original = app.local.person.replace(other).unwrap();
    let now = app.local.person.as_ref().unwrap();
    assert_eq!(now.name, original.name);
    assert!(!Arc::ptr_eq(&now.grant, &original.grant));
    assert_eq!(app.local.custom(&control, &choice).err(), Some(Rejection::NoRun));
    app.local.person = Some(original);
    app.local.allow_once(&control, &choice);
    app.local.owner = program(1);
    let copy = app.local.pick(costs(0).basis.mark);
    assert_eq!(copy.plan, choice.plan);
    assert_eq!(app.local.custom(&control, &copy).err(), Some(Rejection::NoRun));
    assert_eq!(app.local.instrument(&choice).err(), Some(Rejection::NotAuthorized));
    app.local.allow_once(&control, &choice);
    assert_eq!(app.local.custom(&control, &choice).err(), Some(Rejection::NoRun));
    assert!(app.local.dispatches.is_empty());
    for owner in [&app.owner, &app.local.owner] {
        assert!(owner.journal.lock().unwrap().jobs.is_empty());
        assert_eq!(snapshot(owner), before);
    }
    app.finish(&[Entry::Custom, Entry::Custom, Entry::Instrument, Entry::Custom]).await;
}
