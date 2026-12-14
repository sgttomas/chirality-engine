//! A local source with two possible recipients. Caller verification, access
//! and opening or closing a host window are inputs to this simulation.

use std::sync::mpsc;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

use super::indication::{
    driver::{Driver, Prompt},
    host::{Destination, Host, Reading, Reference, Reply, Sheet, View, Workbook},
};
use crate::{Engine, Event, Harness, ItemBody, Numbered, ProjectId, ThreadId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Book {
    Pier,
    Deck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Caller {
    Person,
    Macro,
    OtherProcess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Allowed,
    Absent,
    Withdrawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Choose,
    Unverified,
    Source,
    Destination,
    Closed,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    to: Destination,
    generation: u32,
}

#[derive(Clone, Debug)]
enum Choice {
    None,
    Names(String, String),
    Bare(ThreadId),
    Focus,
    Explicit(Route),
    Prior(Route),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Selection {
    book: Book,
    view: View,
    revision: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    caller: Caller,
    question: String,
    selection: Selection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Transfer {
    route: Route,
    request: Request,
}

#[derive(Clone, Copy)]
struct Policy {
    book: Book,
    source: Access,
    destination: Access,
    host_open: bool,
    thread_open: bool,
    view_open: bool,
    generation: u32,
}

impl Policy {
    fn check(&self, route: &Route, request: &Request) -> Result<(), Refusal> {
        if request.caller != Caller::Person {
            return Err(Refusal::Unverified);
        }
        if self.source != Access::Allowed || request.selection.book != self.book {
            return Err(Refusal::Source);
        }
        if self.destination != Access::Allowed {
            return Err(Refusal::Destination);
        }
        if !(self.host_open && self.thread_open && self.view_open) {
            return Err(Refusal::Closed);
        }
        if route.generation != self.generation {
            return Err(Refusal::Expired);
        }
        Ok(())
    }
}

struct Listing {
    project: String,
    title: String,
    route: Route,
    known: Policy,
    available: Vec<Selection>,
}

// The only exit from the source carries both the question and selection.
fn release(directory: &[Listing], choice: &Choice, request: &Request, out: mpsc::Sender<Transfer>) -> Result<(), Refusal> {
    let route = match choice {
        Choice::Explicit(route) | Choice::Prior(route) => route,
        Choice::Names(project, title) => {
            return Err(if directory.iter().any(|l| &l.project == project && &l.title == title) { Refusal::Choose } else { Refusal::Expired });
        }
        Choice::Bare(id) => {
            if directory.iter().any(|l| l.route.to.thread == *id) {
                return Err(Refusal::Choose);
            }
            return Err(Refusal::Expired);
        }
        Choice::Focus | Choice::None => return Err(Refusal::Choose),
    };
    let current = directory.iter().find(|l| l.route.to == route.to).ok_or(Refusal::Expired)?;
    current.known.check(route, request)?;
    if !current.available.contains(&request.selection) {
        return Err(Refusal::Expired);
    }
    out.send(Transfer { route: route.clone(), request: request.clone() }).unwrap();
    Ok(())
}

fn observe_source(directory: &[Listing], choice: Choice, request: &Request) -> (Result<(), Refusal>, Vec<Transfer>) {
    let (tx, rx) = mpsc::channel();
    let result = release(directory, &choice, request, tx);
    // Source completion drops the only sender, so this sees every transfer.
    (result, rx.into_iter().collect())
}

struct Site {
    driver: Driver,
    policy: Policy,
    ingress: Vec<Transfer>,
    submitted: Vec<Reference>,
    events: Receiver<Numbered>,
}

impl Site {
    async fn open(instance: u32, book: Book) -> Self {
        let sheet = |row: u16, value: i32| Sheet {
            saved: [(row, 10)].into(),
            drafts: vec![Some([(row, value + instance as i32)].into())],
            highlights: vec![],
        };
        let views = [(View::Estimate, sheet(8, 80)), (View::Schedule, sheet(3, 30))].into();
        let work = Workbook { views, reads: vec![] };
        let host = Host::new(instance, work, (ThreadId("other".into()), View::Schedule));
        let driver = Driver::open(host, Harness::Codex).await;
        let events = driver.engine.subscribe();
        let policy = Policy {
            book,
            source: Access::Allowed,
            destination: Access::Allowed,
            host_open: true,
            thread_open: true,
            view_open: true,
            generation: 1,
        };
        Self { driver, policy, ingress: vec![], submitted: vec![], events }
    }

    fn listings(&self) -> Vec<Listing> {
        let snapshot = self.driver.engine.snapshot();
        let host = self.driver.host.lock().unwrap();
        let instance = host.instance;
        snapshot
            .threads
            .into_iter()
            .map(|t| Listing {
                project: snapshot.projects.iter().find(|p| p.id == t.project).unwrap().name.clone(),
                title: t.title.unwrap(),
                route: Route { to: Destination { instance, project: t.project, thread: t.id }, generation: self.policy.generation },
                known: self.policy,
                available: host
                    .workbook
                    .views
                    .iter()
                    .filter_map(|(&view, sheet)| {
                        sheet.drafts.last()?.as_ref()?;
                        Some(Selection { book: self.policy.book, view, revision: sheet.drafts.len() - 1 })
                    })
                    .collect(),
            })
            .collect()
    }

    fn admit(&mut self, incoming: Transfer) -> Result<Reference, Refusal> {
        self.ingress.push(incoming.clone());
        let Transfer { route, request } = incoming;
        self.policy.check(&route, &request)?;
        let mut host = self.driver.host.lock().unwrap();
        let to = route.to;
        if to.instance != host.instance || !present(&self.driver.engine, &to.project, &to.thread) {
            return Err(Refusal::Expired);
        }
        let Selection { view, revision, .. } = request.selection;
        let sheet = host.workbook.views.get(&view).ok_or(Refusal::Expired)?;
        if sheet.drafts.len().checked_sub(1) != Some(revision) || sheet.drafts[revision].is_none() {
            return Err(Refusal::Expired);
        }
        let saved = std::mem::replace(&mut host.focus, (to.thread, view));
        let binding = host.choose(&self.driver.engine, &request.question);
        host.focus = saved;
        binding.map_err(|_| Refusal::Destination)
    }

    async fn receive(&mut self, incoming: Transfer) -> Result<(Reference, Prompt), Refusal> {
        let key = self.admit(incoming)?;
        self.submitted.push(key.clone());
        let prompt = self.driver.send(&key).await;
        Ok((key, prompt))
    }

    fn drain(&mut self) -> Vec<Event> {
        let mut observed = vec![];
        loop {
            match self.events.try_recv() {
                Ok(numbered) => observed.push(numbered.event),
                Err(TryRecvError::Empty) => return observed,
                Err(error) => panic!("missing observations: {error}"),
            }
        }
    }

    fn unchanged(&mut self, counts: (usize, usize, usize)) {
        assert_eq!(self.counts(), counts);
        assert!(self.driver.engine.snapshot().queued.is_none());
        assert!(!self.drain().iter().any(|e| matches!(
            e,
            Event::TurnStarted { .. }
                | Event::Item { .. }
                | Event::Queued { .. }
                | Event::Dequeued { .. }
                | Event::ItemDelta { .. }
                | Event::TurnEnded { .. }
                | Event::Pending { .. }
        )));
    }

    fn counts(&self) -> (usize, usize, usize) {
        let host = self.driver.host.lock().unwrap();
        let book = &host.workbook;
        (self.submitted.len(), book.reads.len(), book.views.values().map(|v| v.highlights.len()).sum())
    }
}

fn present(engine: &Engine, project: &ProjectId, thread: &ThreadId) -> bool {
    engine.snapshot().threads.iter().any(|t| &t.project == project && &t.id == thread)
}

struct Pair {
    sites: [Site; 2],
    focused: usize,
}

impl Pair {
    async fn open() -> Self {
        let (a, b) = tokio::join!(Site::open(1, Book::Pier), Site::open(2, Book::Deck));
        let pair = Self { sites: [a, b], focused: 1 };
        let entries = pair.directory();
        assert_eq!(entries.len(), 4);
        let target = pair.route(0);
        let duplicate = pair.route(1);
        assert_eq!(target.to.thread, duplicate.to.thread);
        assert_ne!(target.to.instance, duplicate.to.instance);
        let named = |to: &Destination| {
            let entry = entries.iter().find(|l| &l.route.to == to).unwrap();
            (entry.project.clone(), entry.title.clone())
        };
        assert_eq!(named(&target.to), named(&duplicate.to));
        pair
    }

    fn directory(&self) -> Vec<Listing> {
        self.sites.iter().flat_map(Site::listings).collect()
    }

    fn route(&self, index: usize) -> Route {
        let site = &self.sites[index];
        site.listings().into_iter().find(|l| l.route.to.thread == site.driver.target).unwrap().route
    }

    async fn denied(&mut self, index: usize, route: &Route, request: &Request, reason: Refusal) {
        let expected = self.sites.each_ref().map(Site::counts);
        let arrivals = self.sites.each_ref().map(|s| s.ingress.len());
        let (result, out) = observe_source(&self.directory(), Choice::Prior(route.clone()), request);
        assert_eq!(result, Err(reason));
        assert!(out.is_empty());
        assert_eq!(self.sites.each_ref().map(|s| s.ingress.len()), arrivals);

        // Drive the receiving check independently of the source filter.
        let directed = Transfer { route: route.clone(), request: request.clone() };
        let site = &mut self.sites[index];
        assert_eq!(site.receive(directed.clone()).await.err(), Some(reason));
        assert_eq!(site.ingress.last(), Some(&directed));
        assert_eq!(site.ingress.len(), arrivals[index] + 1);
        for (s, counts) in self.sites.iter_mut().zip(expected) {
            s.unchanged(counts);
        }
    }

    async fn exchange(&mut self, index: usize, choice: Choice, request: Request) -> Destination {
        let original = self.route(index);
        let (status, out) = observe_source(&self.directory(), choice, &request);
        status.unwrap();
        assert_eq!(out, [Transfer { route: original.clone(), request: request.clone() }]);
        self.deliver(index, out.into_iter().next().unwrap()).await
    }

    async fn deliver(&mut self, index: usize, parcel: Transfer) -> Destination {
        self.focused = index;
        let original = self.route(index);
        let request = &parcel.request;
        let expected = self.sites.each_ref().map(Site::counts);
        let arrivals = self.sites.each_ref().map(|s| s.ingress.len());
        let receiver = self.sites.iter_mut().find(|s| s.driver.host.lock().unwrap().instance == parcel.route.to.instance).unwrap();
        let before = receiver.driver.host.lock().unwrap().focus.clone();
        let (key, prompt) = receiver.receive(parcel.clone()).await.unwrap();
        assert_eq!(receiver.driver.host.lock().unwrap().focus, before);
        assert_eq!(receiver.ingress.last(), Some(&parcel));
        assert_eq!(receiver.ingress.len(), arrivals[index] + 1);
        let driver = &mut receiver.driver;
        assert_eq!((&prompt.reference, &prompt.question), (&key, &request.question));

        self.focused = 1 - self.focused;
        let Selection { view, revision, .. } = request.selection;
        let (row, value, other) = match view {
            View::Estimate => (8, 80, View::Schedule),
            View::Schedule => (3, 30, View::Estimate),
        };
        let expected_read = Reading { view, revision, rows: [(row, value + original.to.instance as i32)].into() };
        {
            let mut host = driver.host.lock().unwrap();
            host.focus = (driver.other.clone(), other);
            host.workbook.views.get_mut(&view).unwrap().drafts.push(Some([(row, 999)].into()));
        }
        let answer = driver.inspect(Some(&prompt.reference), &prompt.turn).await;
        assert!(!answer.failed);
        assert_eq!((&answer.call.thread, &answer.call.project), (&original.to.thread, &original.to.project));
        assert_eq!(serde_json::from_str::<Reply>(&answer.text).unwrap(), Reply { reference: key, read: expected_read.clone() });
        driver.return_answer(&answer).await;
        driver.finish(&prompt.turn).await;
        {
            let host = driver.host.lock().unwrap();
            assert_eq!(host.workbook.reads.last(), Some(&expected_read));
            assert_eq!(host.workbook.views[&view].highlights.last(), Some(&(revision, vec![row])));
        }
        let log = receiver.drain();
        let mut starts = 0;
        let mut inputs = vec![];
        let mut replies = vec![];
        for event in &log {
            match event {
                Event::TurnStarted { thread, turn } => {
                    starts += 1;
                    assert_eq!((thread, turn), (&original.to.thread, &prompt.turn));
                }
                Event::Queued { .. } => panic!("an idle conversation queued a question"),
                Event::Item { thread, turn, item } if item.done => {
                    assert_eq!((thread, turn), (&original.to.thread, &prompt.turn));
                    match &item.body {
                        ItemBody::UserMessage { text, .. } => inputs.push(text.clone()),
                        ItemBody::AgentMessage { text, .. } => replies.push(text.clone()),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        assert_eq!(starts, 1);
        assert_eq!(inputs, [format!("{}\nReference {}", request.question, prompt.reference.0)]);
        assert_eq!(replies, [answer.text]);
        let (sent, reads, points) = expected[index];
        assert_eq!(receiver.counts(), (sent + 1, reads + 1, points + 1));
        let other = &mut self.sites[self.focused];
        assert_eq!(other.ingress.len(), arrivals[self.focused]);
        other.unchanged(expected[self.focused]);
        original.to
    }

    async fn finish(self) {
        for site in self.sites {
            let expected = site.submitted.len();
            let events = site.driver.close().await;
            assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), expected);
            assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnEnded { .. })).count(), expected);
            assert_eq!(events.iter().filter(|e| matches!(e, Event::Item { .. })).count(), 2 * expected);
            assert!(!events.iter().any(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. } | Event::ItemDelta { .. })));
        }
    }
}

fn request(book: Book, view: View) -> Request {
    Request {
        caller: Caller::Person,
        question: format!("Which quantities did I indicate? ({})", uuid::Uuid::new_v4()),
        selection: Selection { book, view, revision: 0 },
    }
}

#[tokio::test]
async fn labels_thread_ids_and_focus_release_nothing_until_a_destination_is_chosen() {
    let mut pair = Pair::open().await;
    let directory = pair.directory();
    let first = pair.route(0);
    let entry = directory.iter().find(|e| e.route == first).unwrap();
    for hint in [Choice::None, Choice::Names(entry.project.clone(), entry.title.clone()), Choice::Bare(first.to.thread.clone()), Choice::Focus] {
        let (result, out) = observe_source(&directory, hint, &request(Book::Pier, View::Estimate));
        assert_eq!(result, Err(Refusal::Choose));
        assert!(out.is_empty());
        for site in &mut pair.sites {
            assert!(site.ingress.is_empty());
            site.unchanged((0, 0, 0));
        }
    }
    for (index, book) in [Book::Pier, Book::Deck].into_iter().enumerate() {
        let route = pair.route(index);
        let accepted = pair.exchange(index, Choice::Explicit(route.clone()), request(book, View::Estimate)).await;
        assert_eq!(accepted, route.to);
        pair.exchange(index, Choice::Prior(route), request(book, View::Schedule)).await;
    }
    pair.finish().await;
}

#[tokio::test]
async fn a_prior_destination_does_not_grant_access_to_a_new_question() {
    let mut pair = Pair::open().await;
    let prior = pair.route(0);
    pair.exchange(0, Choice::Explicit(prior.clone()), request(Book::Pier, View::Estimate)).await;
    let permitted = pair.sites[0].policy;
    let question = request(Book::Pier, View::Schedule);
    let other = pair.route(1);
    for wrong in [
        Destination { instance: other.to.instance, ..prior.to.clone() },
        Destination { project: other.to.project, ..prior.to.clone() },
        Destination { thread: ThreadId("missing".into()), ..prior.to.clone() },
    ] {
        let crossed = Route { to: wrong, generation: prior.generation };
        pair.denied(0, &crossed, &question, Refusal::Expired).await;
    }
    let wrong_book = Request { selection: Selection { book: Book::Deck, ..question.selection.clone() }, ..question.clone() };
    pair.denied(0, &prior, &wrong_book, Refusal::Source).await;
    let stale = Request { selection: Selection { revision: 1, ..question.selection.clone() }, ..question.clone() };
    pair.denied(0, &prior, &stale, Refusal::Expired).await;
    for caller in [Caller::Macro, Caller::OtherProcess] {
        let asked = Request { caller, ..question.clone() };
        pair.denied(0, &prior, &asked, Refusal::Unverified).await;
    }
    for access in [Access::Absent, Access::Withdrawn] {
        pair.sites[0].policy = Policy { source: access, ..permitted };
        pair.denied(0, &prior, &question, Refusal::Source).await;
        pair.sites[0].policy = Policy { destination: access, ..permitted };
        pair.denied(0, &prior, &question, Refusal::Destination).await;
    }
    pair.sites[0].policy = permitted;
    let host = pair.sites[0].driver.host.clone();
    let cells = host.lock().unwrap().workbook.views.get_mut(&View::Schedule).unwrap().drafts[0].take();
    pair.denied(0, &prior, &question, Refusal::Expired).await;
    host.lock().unwrap().workbook.views.get_mut(&View::Schedule).unwrap().drafts[0] = cells;
    pair.sites[0].policy.generation += 1;
    pair.denied(0, &prior, &question, Refusal::Expired).await;
    let fresh = pair.route(0);
    pair.exchange(0, Choice::Explicit(fresh), question).await;
    pair.finish().await;
}

#[tokio::test]
async fn closing_and_reopening_a_destination_does_not_revive_or_forward_a_waiting_question() {
    for closed in ["host", "thread", "view"] {
        let mut pair = Pair::open().await;
        let prior = pair.route(1);
        pair.exchange(1, Choice::Explicit(prior.clone()), request(Book::Deck, View::Estimate)).await;
        let live = pair.sites[1].policy;
        let question = request(Book::Deck, View::Schedule);
        pair.sites[1].policy = Policy { host_open: closed != "host", thread_open: closed != "thread", view_open: closed != "view", ..live };
        pair.denied(1, &prior, &question, Refusal::Closed).await;
        pair.sites[1].policy = Policy { generation: live.generation + 1, ..live };
        pair.denied(1, &prior, &question, Refusal::Expired).await;
        let fresh = pair.route(1);
        let mut new = question;
        new.question = format!("Asked afresh after reopening the {closed}");
        pair.exchange(1, Choice::Explicit(fresh), new).await;
        pair.finish().await;
    }
}

#[tokio::test]
async fn removal_from_engine_invalidates_a_prior_route_even_if_the_host_stays_open() {
    let mut pair = Pair::open().await;
    let prior = pair.route(0);
    pair.exchange(0, Choice::Explicit(prior.clone()), request(Book::Pier, View::Estimate)).await;
    let site = &mut pair.sites[0];
    site.driver.archive(&site.submitted[0]).await;
    assert!(!present(&site.driver.engine, &prior.to.project, &prior.to.thread));
    pair.denied(0, &prior, &request(Book::Pier, View::Schedule), Refusal::Expired).await;
    let other = pair.route(1);
    pair.exchange(1, Choice::Explicit(other), request(Book::Deck, View::Estimate)).await;
    pair.finish().await;
}

#[tokio::test]
async fn a_host_can_recheck_permission_but_cannot_recover_the_persons_choice_from_another_valid_destination() {
    let mut pair = Pair::open().await;
    let selected = pair.route(0);
    let (status, mut offered) = observe_source(&pair.directory(), Choice::Explicit(selected.clone()), &request(Book::Pier, View::Estimate));
    status.unwrap();
    assert_eq!(offered.len(), 1);
    let mut substituted = offered.pop().unwrap();
    assert_eq!(substituted.route, selected);

    // A faulty sender names another authorized conversation on the same host.
    assert!(pair.sites[0].driver.select_other().is_empty());
    substituted.route = pair.route(0);
    let actual = pair.deliver(0, substituted).await;
    assert_eq!(actual.instance, selected.to.instance);
    assert_eq!(actual.project, selected.to.project);
    assert_ne!(actual.thread, selected.to.thread);
    pair.finish().await;
}

#[tokio::test]
async fn consent_can_change_between_release_and_receipt() {
    let mut pair = Pair::open().await;
    let prior = pair.route(0);
    pair.exchange(0, Choice::Explicit(prior.clone()), request(Book::Pier, View::Estimate)).await;
    let confirmed = pair.directory();
    let allowed = pair.sites[0].policy;
    let ask = request(Book::Pier, View::Schedule);
    for (current, reason) in [
        (Policy { source: Access::Withdrawn, ..allowed }, Refusal::Source),
        (Policy { destination: Access::Withdrawn, ..allowed }, Refusal::Destination),
        (Policy { generation: allowed.generation + 1, ..allowed }, Refusal::Expired),
    ] {
        let (released, out) = observe_source(&confirmed, Choice::Prior(prior.clone()), &ask);
        released.unwrap();
        let [in_flight]: [Transfer; 1] = out.try_into().unwrap();
        let site = &mut pair.sites[0];
        let counts = site.counts();
        site.policy = current;
        assert_eq!(site.receive(in_flight.clone()).await.err(), Some(reason));
        assert_eq!(site.ingress.last(), Some(&in_flight));
        site.unchanged(counts);
        pair.sites[1].unchanged((0, 0, 0));
    }
    let again = pair.route(0);
    pair.exchange(0, Choice::Explicit(again), Request { question: "New selection".into(), ..ask }).await;
    pair.finish().await;
}
