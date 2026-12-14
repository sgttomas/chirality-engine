//! The source has one observed exit. Even an incomplete packet reaches
//! the receiver and leaves a record, whether admission succeeds or fails.

use std::sync::mpsc;

use super::{Caller, Choice, Listing, Refusal, Request, Route, Selection};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Transfer {
    pub route: Route,
    caller: Caller,
    question: Option<String>,
    selection: Option<Selection>,
}

impl Transfer {
    pub fn new(route: &Route, request: &Request) -> Self {
        Self {
            route: route.clone(),
            caller: request.caller,
            question: Some(request.question.clone()),
            selection: Some(request.selection.clone()),
        }
    }

    pub fn request(&self) -> Result<Request, Refusal> {
        let question = self.question.clone().ok_or(Refusal::Incomplete)?;
        let selection = self.selection.clone().ok_or(Refusal::Incomplete)?;
        Ok(Request { caller: self.caller, question, selection })
    }

    pub fn disclosed(&self, request: &Request) -> (bool, bool) {
        (self.question.as_ref() == Some(&request.question), self.selection.as_ref().is_some_and(|s| s.tag == request.selection.tag))
    }
}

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
    if !current.available.contains(&(request.selection.view, request.selection.revision)) {
        return Err(Refusal::Expired);
    }
    out.send(Transfer::new(route, request)).unwrap();
    Ok(())
}

pub(super) fn observe_source(directory: &[Listing], choice: Choice, request: &Request) -> (Result<(), Refusal>, Vec<Transfer>) {
    observe(|out| release(directory, &choice, request, out))
}

fn observe(send: impl FnOnce(mpsc::Sender<Transfer>) -> Result<(), Refusal>) -> (Result<(), Refusal>, Vec<Transfer>) {
    let (tx, rx) = mpsc::channel();
    let result = send(tx);
    // Source completion drops the only sender, so this sees every transfer.
    (result, rx.into_iter().collect())
}

#[tokio::test]
async fn each_half_of_a_disclosure_is_observable_even_when_both_checks_refuse() {
    let mut pair = super::Pair::open().await;
    let ask = super::request(super::View::Estimate, 0);
    let chosen = pair.route(0);
    for (n, question_only) in [true, false].into_iter().enumerate() {
        let mut partial = Transfer::new(&chosen, &ask);
        if question_only {
            partial.selection = None;
        } else {
            partial.question = None;
        }
        let (verdict, out) = observe(|tx| {
            tx.send(partial.clone()).unwrap();
            Err(Refusal::Choose)
        });
        let arrivals = pair.forward(&out).await;
        assert_eq!(verdict, Err(Refusal::Choose));
        assert_eq!(out, [partial.clone()]);
        assert_eq!(out[0].disclosed(&ask), (question_only, !question_only));
        assert_eq!(arrivals.len(), 1);
        assert_eq!(arrivals.into_iter().next().unwrap().err(), Some(Refusal::Incomplete));
        assert_eq!(pair.sites[0].ingress.len(), n + 1);
        assert_eq!(pair.sites[0].ingress.last(), Some(&partial));
        assert!(pair.sites[1].ingress.is_empty());
        for site in &mut pair.sites {
            site.unchanged((0, 0, 0));
        }
    }
    pair.exchange(0, Choice::Explicit(chosen), ask).await;
    pair.finish().await;
}
