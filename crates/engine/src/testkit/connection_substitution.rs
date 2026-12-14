//! Substituting a local read under the same fixed indication. Discovery,
//! the leased handler and the workbook each provide a different observation.

pub(super) mod connection;

use std::sync::Arc;

use serde_json::json;

use super::indication::{
    driver::{Driver, Prompt},
    host::{Cells, Mark, Reading, Reference, Refusal, Sheet, View, Workbook},
};
use crate::{Harness, ProjectId, ThreadId};
use View::{Estimate, Schedule};
use connection::{Action, Client, Connection, Denied, Grant, Report, Route};

pub(super) fn workbook() -> Workbook {
    let estimates = Sheet { saved: [(1, 4), (2, 6), (3, 9)].into(), drafts: vec![Some([(1, 12), (2, 20), (3, -1)].into())], highlights: vec![] };
    let dates = Sheet { saved: [(7, 9), (8, 9)].into(), drafts: vec![Some([(7, 30), (8, -1)].into())], highlights: vec![] };
    Workbook { views: [(Estimate, estimates), (Schedule, dates)].into(), reads: vec![] }
}

pub(super) fn grant(instance: u32) -> Grant {
    let private = match instance {
        1 => 7,
        2 => 8,
        _ => panic!("unknown host"),
    };
    Grant { objects: [(Estimate, 1), (Estimate, 2), (Schedule, private)].into(), read: true, write: false }
}

const ROUTES: [Route; 2] = [Route::Indexed, Route::Filtered];

fn initial() -> Reading {
    Reading { view: Estimate, revision: 0, rows: [(1, 12), (2, 20)].into() }
}

fn selected(read: &Reading) -> Mark {
    Mark { view: read.view, revision: read.revision, ids: read.rows.keys().copied().collect() }
}

struct Site {
    client: Client,
    driver: Driver,
}

impl Site {
    async fn open(id: u32, link: Arc<Connection>) -> Self {
        let client = Client::new(id, link, grant(id));
        let driver = Driver::configured(client.host.clone(), Harness::Codex, client.tools()).await;
        Self { client, driver }
    }

    fn choose(&self, view: View) -> Reference {
        let mut host = self.client.host.lock().unwrap();
        host.focus = (self.driver.target.clone(), view);
        host.choose(&self.driver.engine, "Read these quantities and point to the rows.").unwrap()
    }

    async fn ask(&mut self, view: View) -> Prompt {
        let reference = self.choose(view);
        let prompt = self.driver.send(&reference).await;
        assert_eq!(prompt.reference, reference);
        assert_eq!(prompt.question, "Read these quantities and point to the rows.");
        self.client.host.lock().unwrap().focus = (self.driver.other.clone(), if view == Estimate { Schedule } else { Estimate });
        prompt
    }

    async fn call(&mut self, prompt: &Prompt, action: Action) -> Result<Report, Denied> {
        let mut args = json!({"reference":prompt.reference});
        let tool = match &action {
            Action::Read => "inspect",
            Action::Highlight => "highlight",
            Action::Probe(changes) => {
                args["changes"] = json!(changes);
                "check_write"
            }
        };
        let link = &self.client.link;
        let before = link.work.lock().unwrap().clone();
        let n = link.trace.lock().unwrap().len();
        let visits = link.visits.lock().unwrap().len();
        let answer = self.driver.invoke(tool, args, &prompt.turn).await;
        let received: Result<Report, Denied> =
            if answer.failed { Err(serde_json::from_str(&answer.text).unwrap()) } else { Ok(serde_json::from_str(&answer.text).unwrap()) };
        if matches!(received, Ok(Report::Rows(_))) {
            self.driver.return_answer(&answer).await;
        }
        let trace = link.trace.lock().unwrap();
        assert_eq!(trace.len(), n + 1);
        let seen = &trace[n];
        assert_eq!(seen.call, answer.call);
        assert_eq!(seen.action, action);
        assert_eq!(seen.route, *self.client.route.lock().unwrap());
        assert_eq!(seen.result, received);
        if !matches!(received, Err(Denied::Binding(_))) {
            assert_eq!(seen.selected.as_ref(), Some(&self.client.host.lock().unwrap().choices[&prompt.reference].mark));
        }
        let mut expected = before;
        match &received {
            Ok(Report::Rows(read)) => expected.reads.push(read.clone()),
            Ok(Report::Pointed(mark)) => {
                expected.views.get_mut(&mark.view).unwrap().highlights.push((mark.revision, mark.ids.clone()));
            }
            _ => {}
        }
        assert_eq!(*link.work.lock().unwrap(), expected);
        assert_eq!(link.visits.lock().unwrap().len(), visits + usize::from(matches!(received, Ok(Report::Rows(_)))));
        assert!(link.writes.lock().unwrap().is_empty());
        received
    }

    async fn read(&mut self, prompt: &Prompt, expected: &Reading) -> Reading {
        let answer = self.call(prompt, Action::Read).await.unwrap();
        let Report::Rows(read) = answer else { panic!("no rows") };
        assert_eq!(&read, expected);
        let link = &self.client.link;
        assert_eq!(link.visits.lock().unwrap().last(), Some(&(*self.client.route.lock().unwrap(), selected(expected))));
        assert_eq!(link.work.lock().unwrap().reads.last(), Some(expected));
        read
    }

    async fn point(&mut self, prompt: &Prompt, expected: &Reading) {
        assert_eq!(self.call(prompt, Action::Highlight).await, Ok(Report::Pointed(selected(expected))));
    }

    async fn mismatches(&mut self, prompt: &Prompt) {
        let key = &prompt.reference;
        let original = self.client.host.lock().unwrap().choices[key].clone();
        let mut others = [original.clone(), original.clone(), original.clone()];
        others[0].destination.instance = 3 - original.destination.instance;
        others[1].destination.project = ProjectId("wrong-project".into());
        others[2].destination.thread = ThreadId("other".into());
        for wrong in others {
            self.client.host.lock().unwrap().choices.insert(key.clone(), wrong);
            assert_eq!(self.call(prompt, Action::Read).await, Err(Denied::Binding(Refusal::Denied)));
            assert!(self.client.link.trace.lock().unwrap().last().unwrap().selected.is_none());
        }
        self.client.host.lock().unwrap().choices.insert(key.clone(), original);
    }

    async fn close(mut self, prompt: &Prompt) {
        self.driver.finish(&prompt.turn).await;
        self.driver.close().await;
    }
}

async fn pair(link: &Arc<Connection>) -> [Site; 2] {
    let (a, b) = tokio::join!(Site::open(1, link.clone()), Site::open(2, link.clone()));
    assert_ne!(a.driver.project, b.driver.project);
    assert_eq!(a.driver.target, b.driver.target);
    assert_ne!(*a.client.grant.lock().unwrap(), *b.client.grant.lock().unwrap());
    [a, b]
}

#[tokio::test]
async fn both_hosts_can_replace_the_read_without_inheriting_the_other_grant() {
    let link = Connection::new(workbook());
    let mut sites = pair(&link).await;
    let targets = [sites[0].ask(Estimate).await, sites[1].ask(Estimate).await];
    assert_eq!(link.work.lock().unwrap().views[&Estimate].saved, [(1, 4), (2, 6), (3, 9)].into());
    assert_ne!(targets[0].reference, targets[1].reference);
    // The current filter selects two rows again, but a different pair.
    link.work.lock().unwrap().views.get_mut(&Estimate).unwrap().drafts.push(Some([(1, -1), (2, 99), (3, 12)].into()));
    for (allowed, id) in [(0, 7), (1, 8)] {
        if id == 8 {
            link.work.lock().unwrap().views.get_mut(&Schedule).unwrap().drafts.push(Some([(7, -1), (8, 31)].into()));
        }
        let private = [sites[0].ask(Schedule).await, sites[1].ask(Schedule).await];
        for (index, site) in sites.iter_mut().enumerate() {
            let common = &targets[index];
            assert_eq!(private[index].turn, common.turn);
            for route in ROUTES {
                *site.client.route.lock().unwrap() = route;
                site.mismatches(common).await;
                let foreign =
                    Prompt { reference: targets[1 - index].reference.clone(), turn: common.turn.clone(), question: common.question.clone() };
                assert_eq!(site.call(&foreign, Action::Read).await, Err(Denied::Binding(Refusal::Reselect)));
                site.read(common, &initial()).await;
                site.point(common, &initial()).await;
                let private = &private[index];
                if index == allowed {
                    let reading = Reading { view: Schedule, revision: allowed, rows: [(id, 30 + allowed as i32)].into() };
                    site.read(private, &reading).await;
                    site.point(private, &reading).await;
                } else {
                    for action in [Action::Read, Action::Highlight] {
                        assert_eq!(site.call(private, action).await, Err(Denied::Object));
                    }
                }
            }
        }
    }
    for (site, target) in sites.into_iter().zip(targets) {
        site.close(&target).await;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Evidence {
    answer: Reading,
    via: Route,
    coverage: Option<Vec<u16>>,
    basis: Option<(View, usize)>,
    refusals: Option<Vec<Denied>>,
    recovered: Option<Reading>,
}

#[derive(Debug, PartialEq, Eq)]
enum Comparison {
    Matches,
    Differs,
    Unknown,
}

fn compare(expected: &Evidence, found: &Evidence) -> Comparison {
    if found.coverage.is_none() || found.basis.is_none() || found.refusals.is_none() || found.recovered.is_none() {
        Comparison::Unknown
    } else if !found.answer.rows.is_empty() && expected == found {
        Comparison::Matches
    } else {
        Comparison::Differs
    }
}

fn controls(expected: &Evidence, actual: &Evidence) {
    assert_eq!(compare(expected, actual), Comparison::Matches);
    for wrong in [vec![], vec![1], vec![1, 1], vec![1, 3]] {
        assert_eq!(compare(expected, &Evidence { coverage: Some(wrong), ..actual.clone() }), Comparison::Differs);
    }
    let mut no_recovery = actual.clone();
    no_recovery.recovered.as_mut().unwrap().rows.clear();
    for wrong in [
        Evidence { basis: Some((Estimate, 1)), ..actual.clone() },
        Evidence { refusals: Some(vec![Denied::Host; 4]), ..actual.clone() },
        no_recovery,
    ] {
        assert_eq!(wrong.answer, actual.answer);
        assert_eq!(compare(expected, &wrong), Comparison::Differs);
    }
    for missing in [
        Evidence { coverage: None, ..actual.clone() },
        Evidence { basis: None, ..actual.clone() },
        Evidence { refusals: None, ..actual.clone() },
        Evidence { recovered: None, ..actual.clone() },
    ] {
        assert_eq!(compare(expected, &missing), Comparison::Unknown);
    }
}

#[tokio::test]
async fn each_read_requires_current_host_and_program_permission_even_after_the_target_returns() {
    let link = Connection::new(workbook());
    for mut site in pair(&link).await {
        let prompt = site.ask(Estimate).await;
        for route in ROUTES {
            *site.client.route.lock().unwrap() = route;
            let answer = site.read(&prompt, &initial()).await;
            let (via, observed) = link.visits.lock().unwrap().last().unwrap().clone();
            let mut refusals = vec![];
            site.client.grant.lock().unwrap().read = false;
            refusals.push(site.call(&prompt, Action::Read).await.unwrap_err());
            site.client.grant.lock().unwrap().read = true;
            *link.permits.lock().unwrap() = false;
            refusals.push(site.call(&prompt, Action::Read).await.unwrap_err());
            *link.permits.lock().unwrap() = true;
            let draft = link.work.lock().unwrap().views.get_mut(&Estimate).unwrap().drafts[0].take();
            refusals.push(site.call(&prompt, Action::Read).await.unwrap_err());
            *link.permits.lock().unwrap() = false;
            link.work.lock().unwrap().views.get_mut(&Estimate).unwrap().drafts[0] = draft;
            refusals.push(site.call(&prompt, Action::Read).await.unwrap_err());
            *link.permits.lock().unwrap() = true;
            let recovered = site.read(&prompt, &initial()).await;
            let seen = Evidence {
                via,
                answer,
                coverage: Some(observed.ids),
                basis: Some((observed.view, observed.revision)),
                refusals: Some(refusals),
                recovered: Some(recovered),
            };
            let expected = Evidence {
                via: route,
                answer: initial(),
                coverage: Some(vec![1, 2]),
                basis: Some((Estimate, 0)),
                refusals: Some(vec![Denied::Host, Denied::Program, Denied::Missing, Denied::Program]),
                recovered: Some(initial()),
            };
            controls(&expected, &seen);
        }
        site.close(&prompt).await;
    }
}

#[tokio::test]
async fn each_route_checks_a_concrete_write_in_both_directions_without_executing_it() {
    let link = Connection::new(workbook());
    let mut sites = pair(&link).await;
    let prompts = [sites[0].ask(Estimate).await, sites[1].ask(Estimate).await];
    let changes: Cells = [(1, 17), (2, 15)].into();
    let mut decisions = vec![];
    for route in ROUTES {
        for site in &sites {
            *site.client.route.lock().unwrap() = route;
        }
        for writer in 0..2 {
            for (i, site) in sites.iter().enumerate() {
                site.client.grant.lock().unwrap().write = writer == i;
            }
            for (i, site) in sites.iter_mut().enumerate() {
                let request = &prompts[i];
                site.read(request, &initial()).await;
                let before = link.work.lock().unwrap().clone();
                let decision = site.call(request, Action::Probe(changes.clone())).await;
                let expected = if i == writer { Ok(Report::WouldAllow(changes.clone())) } else { Err(Denied::Host) };
                assert_eq!(decision, expected);
                let observation = link.trace.lock().unwrap().last().unwrap().clone();
                assert_eq!(observation.selected, Some(selected(&initial())));
                assert_eq!(*link.work.lock().unwrap(), before);
                assert!(link.writes.lock().unwrap().is_empty());
                decisions.push((route, i, decision.is_ok()));
                if i == writer {
                    *link.permits.lock().unwrap() = false;
                    assert_eq!(site.call(request, Action::Probe(changes.clone())).await, Err(Denied::Program));
                    *link.permits.lock().unwrap() = true;
                    let elsewhere = [(1, 17), (3, 15)].into();
                    assert_eq!(site.call(request, Action::Probe(elsewhere)).await, Err(Denied::Invalid));
                }
                site.read(request, &initial()).await;
            }
        }
    }
    assert_eq!(decisions.len(), 8);
    for via in ROUTES {
        for i in 0..2 {
            for accepted in [false, true] {
                assert_eq!(decisions.iter().filter(|&&d| d == (via, i, accepted)).count(), 1);
            }
        }
    }
    for (site, prompt) in sites.into_iter().zip(prompts) {
        site.close(&prompt).await;
    }
    // Only the program changes the workbook here. A write and rollback
    // leave equal values but the two effects remain independently observable.
    let original = link.work.lock().unwrap().clone();
    link.replace(Estimate, 0, changes.clone());
    link.replace(Estimate, 0, initial().rows.clone());
    assert_eq!(*link.work.lock().unwrap(), original);
    assert_eq!(*link.writes.lock().unwrap(), [(Estimate, 0, changes), (Estimate, 0, initial().rows)]);
}

#[tokio::test]
async fn disconnecting_highlights_does_not_change_the_offer_or_disable_the_alternative_read() {
    for id in 1..=2 {
        let link = Connection::new(workbook());
        let mut site = Site::open(id, link.clone()).await;
        let first = site.ask(Estimate).await;
        let offered = site.driver.offered().await;
        assert_eq!(offered, ["inspect", "highlight", "check_write"]);
        site.read(&first, &initial()).await;
        site.point(&first, &initial()).await;
        *site.client.route.lock().unwrap() = Route::Filtered;
        *link.highlighting.lock().unwrap() = false;
        if id == 2 {
            link.work.lock().unwrap().views.get_mut(&Schedule).unwrap().drafts.push(Some([(7, -1), (8, 31)].into()));
        }
        let expected = if id == 1 {
            Reading { view: Schedule, revision: 0, rows: [(7, 30)].into() }
        } else {
            Reading { view: Schedule, revision: 1, rows: [(8, 31)].into() }
        };
        let next = site.ask(Schedule).await;
        assert_eq!(site.driver.offered().await, offered);
        assert_eq!(site.call(&next, Action::Highlight).await, Err(Denied::Disconnected));
        site.read(&next, &expected).await;
        site.driver.finish(&next.turn).await;
        let fresh = site.choose(Schedule);
        let resumed = site.driver.resume(&fresh).await;
        assert_eq!(resumed.reference, fresh);
        assert_ne!(resumed.turn, next.turn);
        assert_eq!(site.driver.offered().await, offered);
        assert_eq!(site.call(&resumed, Action::Highlight).await, Err(Denied::Disconnected));
        site.read(&resumed, &expected).await;
        assert!(link.work.lock().unwrap().views[&Schedule].highlights.is_empty());
        *link.highlighting.lock().unwrap() = true;
        site.point(&resumed, &expected).await;
        assert_eq!(link.work.lock().unwrap().views[&Schedule].highlights.len(), 1);
        site.close(&resumed).await;
    }
}
