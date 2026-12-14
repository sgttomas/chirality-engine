//! Window and thread closure are simulated host actions. Closing a view
//! removes it from the shared workbook that both hosts actually use.
use super::*;

impl Site {
    pub(super) fn for_thread(&self, id: &ThreadId) -> Policy {
        if *id != self.driver.other {
            return self.policy;
        }
        let closed = self.policy.closed.filter(|part| matches!(part, Closure::Host));
        Policy { closed, generation: self.other_generation, ..self.policy }
    }

    pub(super) fn close(&mut self, what: Closure) {
        self.policy.closed = Some(what);
        self.policy.generation += 1;
        if matches!(what, Closure::Host) {
            self.other_generation += 1;
        }
    }

    pub(super) fn reopen(&mut self) {
        self.policy.closed = None;
    }
}

impl Pair {
    fn retire_view(&mut self, view: View) {
        for site in &mut self.sites {
            site.policy.views[view as usize] += 1;
        }
    }

    pub(super) fn remove_draft(&mut self, view: View, revision: usize) -> super::super::indication::host::Cells {
        let host = self.sites[0].driver.host.clone();
        let cells = host.lock().unwrap().book().views.get_mut(&view).unwrap().drafts[revision].take().unwrap();
        self.retire_view(view);
        cells
    }

    fn close_view(&mut self, view: View) -> Sheet {
        let removed = self.sites[0].driver.host.lock().unwrap().book().views.remove(&view).unwrap();
        self.retire_view(view);
        removed
    }
}

#[tokio::test]
async fn closing_the_shared_view_retires_its_associations_without_losing_the_other_view() {
    let mut pair = Pair::open().await;
    let routes = [pair.route(0), pair.route(1)];
    pair.exchange(0, Choice::Explicit(routes[0].clone()), request(View::Estimate, 0)).await;
    pair.exchange(1, Choice::Explicit(routes[1].clone()), request(View::Schedule, 0)).await;
    let ask = request(View::Schedule, 1);
    let removed = pair.close_view(View::Schedule);
    for (index, prior) in routes.iter().enumerate() {
        let current = pair.route(index);
        pair.denied(index, prior, &ask, Refusal::Expired).await;
        // Even with the current generation, the workbook must refuse a missing view.
        let site = &mut pair.sites[index];
        let choices = site.driver.host.lock().unwrap().choices.len();
        assert_eq!(site.admit(Transfer::new(&current, &ask)), Err(Refusal::Expired));
        assert_eq!(site.driver.host.lock().unwrap().choices.len(), choices);
        pair.denied(index, &current, &ask, Refusal::Expired).await;
    }
    pair.exchange(0, Choice::Prior(routes[0].clone()), request(View::Estimate, 1)).await;
    let host = pair.sites[0].driver.host.clone();
    assert!(host.lock().unwrap().book().views.insert(View::Schedule, removed).is_none());
    for (index, prior) in routes.iter().enumerate() {
        pair.denied(index, prior, &ask, Refusal::Expired).await;
    }
    let fresh = pair.route(1);
    pair.exchange(1, Choice::Explicit(fresh), request(View::Schedule, 1)).await;
    pair.finish().await;
}

#[tokio::test]
async fn a_running_turn_grants_no_permission_to_steer_or_queue_another_question() {
    for supplier in [Harness::Codex, Harness::ClaudeCode] {
        let sheet = Sheet { saved: [(8, 10)].into(), drafts: vec![Some([(8, 80)].into())], highlights: vec![] };
        let work = Workbook { views: [(View::Estimate, sheet)].into(), reads: vec![] };
        let mut site = Site::open(1, Arc::new(Mutex::new(work)), supplier).await;
        let directory = site.listings();
        let route = &directory.iter().find(|l| l.route.to.thread == site.driver.target).unwrap().route;
        let allowed = request(View::Estimate, 0);
        let (_, prompt) = site.receive(Transfer::new(route, &allowed)).await.unwrap();
        assert_eq!(prompt.question, allowed.question);
        let active = site.drain();
        assert!(active.iter().any(|e| matches!(e, Event::TurnStarted { turn, .. } if turn == &prompt.turn)));
        assert!(!active.iter().any(|e| matches!(e, Event::TurnEnded { .. })));
        let next = request(View::Estimate, 0);
        let (ready, mut out) = observe_source(&directory, Choice::Prior(route.clone()), &next);
        ready.unwrap();
        assert_eq!(out, [Transfer::new(route, &next)]);
        site.policy.destination = Access::Withdrawn;
        assert_eq!(site.receive(out.pop().unwrap()).await.err(), Some(Refusal::Destination));
        site.unchanged((1, 0, 0));
        let reply = site.driver.inspect(Some(&prompt.reference), &prompt.turn).await;
        assert!(!reply.failed);
        site.driver.return_answer(&reply).await;
        site.driver.finish(&prompt.turn).await;
        let observed = site.driver.close().await;
        assert_eq!(observed.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 1);
        assert_eq!(observed.iter().filter(|e| matches!(e, Event::Item { .. })).count(), 2);
        assert!(!observed.iter().any(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. })));
    }
}
