//! The queue alone: order and sender, owed reports, what closing,
//! archiving and stopping drop, and a delivery's end however it comes.

use super::*;

fn id(s: &str) -> ThreadId {
    ThreadId(s.into())
}

/// The turn a test's thread runs, unless it says another.
fn turn() -> TurnId {
    TurnId("turn".into())
}

fn queued(to: &str, from: Sender, kind: Delivery, text: &str) -> Queued {
    let message = Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] };
    Queued { to: id(to), harness: Harness::ClaudeCode, from, kind, message, settings: TurnSettings { access: Access::Ask, values: Default::default() } }
}

/// The delivery the deliverer would claim next: the message's text, its sender and its token.
fn claimed(queue: &TurnQueue, rx: &mut mpsc::UnboundedReceiver<ThreadId>) -> Option<(String, Sender, u64)> {
    let thread = rx.try_recv().ok()?;
    queue.claim(&thread).map(|(entry, token)| (entry.message.text, entry.from, token))
}

/// A queue with `thread`'s turn running, and the threads its deliveries come due on.
fn running(thread: &str) -> (TurnQueue, mpsc::UnboundedReceiver<ThreadId>) {
    let queue = TurnQueue::new();
    let rx = queue.deliveries().expect("the deliveries, once");
    assert!(queue.deliveries().is_none(), "and only once");
    queue.started(&id(thread), &turn());
    (queue, rx)
}

#[test]
fn two_senders_arrive_in_the_order_sent_each_with_its_sender_one_turn_at_a_time() {
    let store = Store::new();
    let queue = store.turns();
    let mut rx = queue.deliveries().unwrap();
    queue.started(&id("r"), &turn());
    let (a, b) = (Sender::Thread(id("a")), Sender::Thread(id("b")));
    for (from, text) in [(a.clone(), "one"), (b.clone(), "two"), (Sender::Person, "three")] {
        assert!(queue.offer(queued("r", from, Delivery::Message, text), false).is_none());
    }
    assert_eq!(queue.waiting(&id("r")), vec![(a.clone(), Delivery::Message), (b.clone(), Delivery::Message), (Sender::Person, Delivery::Message)]);
    assert_eq!(claimed(queue, &mut rx), None, "nothing comes due while the turn runs");
    assert_eq!(queue.ended(&id("r"), &turn()), None, "the person's turn owes no report");
    let (text, from, first) = claimed(queue, &mut rx).expect("the first comes due");
    assert_eq!((text.as_str(), from), ("one", a.clone()));
    assert!(queue.claim(&id("r")).is_none(), "a delivery under way is claimed once");
    assert!(queue.offer(queued("r", Sender::Person, Delivery::Message, "four"), false).is_none(), "a delivery under way takes the thread");
    queue.started(&id("r"), &turn());
    queue.delivered(&id("r"), first, false);
    assert_eq!(claimed(queue, &mut rx), None, "its turn runs");
    // The first delivery's turn ends before the first delivery is told done: the second is under way.
    assert_eq!(queue.ended(&id("r"), &turn()), Some(id("a")), "a turn another thread's message started owes it a report");
    let (text, from, second) = claimed(queue, &mut rx).expect("the second comes due");
    assert_eq!((text.as_str(), from), ("two", b));
    queue.delivered(&id("r"), first, false);
    assert_eq!(claimed(queue, &mut rx), None, "an earlier delivery's end does not end the one under way");
    // A delivery its supplier refused starts no turn: the next comes due.
    queue.delivered(&id("r"), second, false);
    let (text, _, third) = claimed(queue, &mut rx).expect("the third comes due");
    assert_eq!(text, "three");
    drop(Ending { store: &store, thread: id("r"), token: third, accepted: false });
    let (text, _, fourth) = claimed(queue, &mut rx).expect("an abandoned delivery frees the thread for the next");
    assert_eq!(text, "four");
    queue.delivered(&id("r"), fourth, false);
    assert!(queue.waiting(&id("r")).is_empty());
    let Some((entry, _)) = queue.offer(queued("r", Sender::Person, Delivery::Message, "five"), false) else { panic!("an idle thread takes a message now") };
    assert_eq!(entry.message.text, "five");
}

#[test]
fn a_delivered_report_starts_a_turn_that_owes_no_report() {
    let (queue, mut rx) = running("lead");
    queue.offer(queued("lead", Sender::Thread(id("worker")), Delivery::Report(TurnEnd::Completed), "the worker's reply"), false);
    queue.offer(queued("lead", Sender::Thread(id("other")), Delivery::Message, "and then"), false);
    queue.ended(&id("lead"), &turn());
    let (_, from, report) = claimed(&queue, &mut rx).expect("the report comes due");
    assert_eq!(from, Sender::Thread(id("worker")));
    queue.started(&id("lead"), &turn());
    queue.delivered(&id("lead"), report, false);
    assert_eq!(queue.ended(&id("lead"), &turn()), None, "the turn the report started owes no report");
    let (_, _, message) = claimed(&queue, &mut rx).expect("the message comes due");
    queue.started(&id("lead"), &turn());
    queue.delivered(&id("lead"), message, false);
    assert_eq!(queue.ended(&id("lead"), &turn()), Some(id("other")), "the next turn, a message's, owes its sender one");
    assert_eq!(queue.ended(&id("lead"), &turn()), None, "a thread with no turn running ends nothing");
    let Some((_, token)) = queue.offer(queued("lead", Sender::Person, Delivery::Report(TurnEnd::Failed), "now"), false) else { panic!("idle") };
    queue.started(&id("lead"), &turn());
    queue.delivered(&id("lead"), token, false);
    assert_eq!(queue.ended(&id("lead"), &turn()), None);
}

#[test]
fn closing_or_archiving_the_receiver_or_archiving_a_sender_drops_what_waits() {
    let (queue, mut rx) = running("r");
    queue.started(&id("other"), &turn());
    let (a, b) = (Sender::Thread(id("a")), Sender::Thread(id("b")));
    queue.offer(queued("r", a.clone(), Delivery::Message, "from a"), false);
    queue.offer(queued("r", b.clone(), Delivery::Message, "from b"), false);
    queue.offer(queued("other", a.clone(), Delivery::Report(TurnEnd::Stopped), "a reports"), false);
    queue.archived(&id("a"));
    assert_eq!(queue.waiting(&id("r")), vec![(b, Delivery::Message)], "only what the archived sender sent is dropped");
    assert!(queue.waiting(&id("other")).is_empty());
    queue.closed(&id("r"));
    assert!(queue.waiting(&id("r")).is_empty(), "closing the receiver drops what waits for it");
    queue.ended(&id("r"), &turn());
    queue.ended(&id("other"), &turn());
    assert_eq!(claimed(&queue, &mut rx), None, "nothing dropped comes due");

    queue.started(&id("r"), &turn());
    queue.offer(queued("r", Sender::Person, Delivery::Message, "waits"), false);
    queue.archived(&id("r"));
    assert!(queue.waiting(&id("r")).is_empty(), "archiving the receiver drops what waits for it");
    let Some(_) = queue.offer(queued("r", Sender::Person, Delivery::Message, "again"), false) else { panic!("an archived thread's turn is forgotten") };
}

/// A message stays in the queue until the deliverer claims it: one dropped
/// after its thread came due, before the claim, is never delivered.
#[test]
fn what_is_dropped_after_coming_due_is_not_delivered() {
    let (queue, mut rx) = running("r");
    queue.offer(queued("r", Sender::Person, Delivery::Message, "for r"), false);
    queue.ended(&id("r"), &turn());
    queue.archived(&id("r"));
    assert_eq!(claimed(&queue, &mut rx), None, "the archived receiver's message");

    queue.started(&id("r"), &turn());
    queue.offer(queued("r", Sender::Thread(id("s")), Delivery::Message, "from s"), false);
    queue.ended(&id("r"), &turn());
    queue.archived(&id("s"));
    assert_eq!(claimed(&queue, &mut rx), None, "the archived sender's message");
    let Some(_) = queue.offer(queued("r", Sender::Person, Delivery::Message, "after"), false) else { panic!("the thread is idle again") };

    let (queue, mut rx) = running("t");
    queue.offer(queued("t", Sender::Person, Delivery::Message, "waits on"), false);
    queue.ended(&id("t"), &turn());
    queue.started(&id("t"), &turn());
    assert_eq!(claimed(&queue, &mut rx), None, "a turn that started meanwhile keeps it waiting");
    queue.ended(&id("t"), &turn());
    assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text).as_deref(), Some("waits on"));
}

#[test]
fn closing_an_assignment_drops_the_assigned_threads_waiting_reports_alone() {
    let (queue, mut rx) = running("lead");
    let worker = Sender::Thread(id("worker"));
    queue.offer(queued("lead", worker.clone(), Delivery::Report(TurnEnd::Completed), "a report"), false);
    queue.offer(queued("lead", worker.clone(), Delivery::Message, "a message"), false);
    queue.offer(queued("lead", Sender::Thread(id("other")), Delivery::Report(TurnEnd::Stopped), "another's report"), false);
    queue.drop_reports(&id("lead"), &id("worker"));
    assert_eq!(queue.waiting(&id("lead")), vec![(worker, Delivery::Message), (Sender::Thread(id("other")), Delivery::Report(TurnEnd::Stopped))]);
    queue.drop_reports(&id("nobody"), &id("worker"));
    queue.offer(queued("solo", Sender::Thread(id("worker")), Delivery::Report(TurnEnd::Completed), "now"), false);
    queue.started(&id("solo"), &turn());
    queue.offer(queued("solo", Sender::Thread(id("worker")), Delivery::Report(TurnEnd::Completed), "waits"), false);
    queue.drop_reports(&id("solo"), &id("worker"));
    assert!(queue.waiting(&id("solo")).is_empty(), "a thread with nothing left waiting is idle once its turn ends");
    queue.ended(&id("lead"), &turn());
    assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text).as_deref(), Some("a message"));
}

/// A supplier that answers a delivery's start before it tells of the turn
/// (Codex): the turn still owes its sender a report, and what waits still waits for it.
#[test]
fn a_delivery_accepted_before_its_turn_is_told_keeps_its_origin() {
    let (queue, mut rx) = running("r");
    queue.ended(&id("r"), &turn());
    let Some((_, token)) = queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "from a"), false) else { panic!("idle") };
    queue.offer(queued("r", Sender::Person, Delivery::Message, "waits"), false);
    queue.delivered(&id("r"), token, true);
    assert_eq!(claimed(&queue, &mut rx), None, "the accepted delivery's turn runs");
    queue.delivered(&id("r"), token, true);
    queue.started(&id("r"), &turn());
    assert_eq!(queue.ended(&id("r"), &turn()), Some(id("a")), "its turn owes its sender a report");
    assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text).as_deref(), Some("waits"));
    // Told of its turn's start and end before the acceptance came back: the acceptance changes nothing.
    let (queue, mut rx) = running("t");
    queue.ended(&id("t"), &turn());
    let Some((_, token)) = queue.offer(queued("t", Sender::Thread(id("b")), Delivery::Message, "from b"), false) else { panic!("idle") };
    queue.started(&id("t"), &turn());
    assert_eq!(queue.ended(&id("t"), &turn()), Some(id("b")));
    queue.delivered(&id("t"), token, true);
    let Some(_) = queue.offer(queued("t", Sender::Person, Delivery::Message, "after"), false) else { panic!("the thread is idle again") };
    assert_eq!(claimed(&queue, &mut rx), None);
}

#[test]
fn stopping_drops_everything_waiting() {
    let (queue, mut rx) = running("r");
    queue.offer(queued("r", Sender::Person, Delivery::Message, "sentinel"), false);
    queue.shutdown();
    queue.ended(&id("r"), &turn());
    assert_eq!(claimed(&queue, &mut rx), None);
}

/// A Stop its supplier never settled leaves a turn running when the next one
/// starts: that older turn's end frees nothing, and owes what it owed.
#[test]
fn a_turn_ending_while_a_newer_one_runs_frees_nothing_and_keeps_its_origin() {
    let (queue, mut rx) = running("r");
    let a = Sender::Thread(id("a"));
    assert!(queue.offer(queued("r", a.clone(), Delivery::Message, "one"), false).is_none());
    let newer = TurnId("newer".into());
    queue.started(&id("r"), &newer);
    assert_eq!(queue.ended(&id("r"), &turn()), None);
    assert_eq!(claimed(&queue, &mut rx), None, "the newer turn still runs");
    assert_eq!(queue.ended(&id("r"), &newer), None);
    let (text, from, token) = claimed(&queue, &mut rx).expect("due once the newer turn ends");
    assert_eq!((text.as_str(), from), ("one", a));
    let (delivered, next) = (TurnId("delivered".into()), TurnId("next".into()));
    queue.started(&id("r"), &delivered);
    queue.delivered(&id("r"), token, true);
    queue.started(&id("r"), &next);
    assert_eq!(queue.ended(&id("r"), &delivered), Some(id("a")), "the delivered turn still owes its sender");
    assert_eq!(queue.ended(&id("r"), &next), None);
    queue.started(&id("r"), &turn());
    queue.started(&id("r"), &newer);
    queue.archived(&id("r"));
    assert_eq!((queue.ended(&id("r"), &turn()), queue.ended(&id("r"), &newer)), (None, None), "an archived thread runs nothing");
}

/// The person's message starting a turn takes the thread at once: another
/// thread's message waits for that turn, though its start is not told yet.
#[test]
fn the_persons_turn_takes_the_thread_before_its_start_is_told() {
    let queue = TurnQueue::new();
    let mut rx = queue.deliveries().expect("the deliveries");
    let token = queue.starting(&id("r")).expect("an idle thread");
    assert!(queue.starting(&id("r")).is_none(), "taken once");
    queue.delivered(&id("r"), token, true);
    assert!(queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "one"), false).is_none(), "it waits");
    queue.started(&id("r"), &turn());
    assert_eq!(queue.ended(&id("r"), &turn()), None, "the person's turn owes no report");
    assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text), Some("one".to_string()));
    let refused = queue.starting(&id("s")).expect("an idle thread");
    queue.delivered(&id("s"), refused, false);
    assert!(queue.offer(queued("s", Sender::Thread(id("a")), Delivery::Message, "two"), false).is_some(), "a refused start leaves the thread free");
}

#[test]
fn competing_sends_hold_a_peer_until_the_last_refusal_or_the_accepted_turns_end() {
    let (t, peer) = (id("r"), Sender::Thread(id("peer")));
    for earlier_first in [false, true] {
        for accepted in [false, true] {
            let queue = TurnQueue::new();
            let mut due = queue.deliveries().unwrap();
            let attempt = queue.starting(&t).unwrap();
            let ordinary = queue.sending(&t).unwrap();
            let second = queue.sending(&t).unwrap();
            assert_ne!(attempt, ordinary);
            assert_ne!(ordinary, second);
            assert!(queue.offer(queued("r", peer.clone(), Delivery::Message, "peer"), false).is_none());
            queue.delivered(&t, second, false);
            assert!(due.is_empty());
            let (a, b) = ((attempt, false), (ordinary, accepted));
            let [first, last] = if earlier_first { [a, b] } else { [b, a] };
            queue.delivered(&t, first.0, first.1);
            assert!(queue.starting(&t).is_none());
            assert!(due.is_empty());
            queue.delivered(&t, last.0, last.1);
            if accepted {
                assert!(due.is_empty());
                queue.started(&t, &turn());
                assert!(queue.sending(&t).is_none());
                assert_eq!(queue.ended(&t, &turn()), None);
            }
            let (text, sender, token) = claimed(&queue, &mut due).unwrap();
            assert_eq!((text.as_str(), sender), ("peer", peer.clone()));
            assert!(queue.sending(&t).is_none());
            queue.delivered(&t, token, true);
            assert_eq!(queue.ended(&t, &turn()), Some(id("peer")));
            assert!(due.is_empty());
            assert!(queue.starting(&t).is_some());
        }
    }
}

#[test]
fn an_overlapping_acceptance_cannot_erase_the_original_confirmation() {
    for early_end in [false, true] {
        let queue = TurnQueue::new();
        let mut due = queue.deliveries().unwrap();
        let t = id("r");
        let attempt = queue.starting(&t).unwrap();
        let ordinary = queue.sending(&t).unwrap();
        assert!(queue.offer(queued("r", Sender::Thread(id("peer")), Delivery::Message, "later"), false).is_none());
        queue.delivered(&t, ordinary, true);
        if early_end {
            queue.ended(&t, &turn());
            assert!(due.is_empty(), "wait for confirmation of the turn that ended");
        }
        queue.confirm(&t, attempt, &turn());
        queue.delivered(&t, attempt, false);
        assert_eq!(queue.last_turn(&t), Some(turn()));
        if !early_end {
            queue.ended(&t, &TurnId("unrelated".into()));
            assert!(due.is_empty(), "an unrelated end cannot free the confirmed turn");
            queue.ended(&t, &turn());
        }
        let (_, sender, token) = claimed(&queue, &mut due).unwrap();
        assert_eq!(sender, Sender::Thread(id("peer")));
        queue.delivered(&t, token, false);
        assert!(queue.settled(&t));
    }
}

#[test]
fn a_send_accepted_after_the_first_turn_ended_retains_its_own_place() {
    let queue = TurnQueue::new();
    let mut due = queue.deliveries().unwrap();
    let t = id("r");
    let attempt = queue.starting(&t).unwrap();
    let ordinary = queue.sending(&t).unwrap();
    queue.ended(&t, &turn());
    queue.delivered(&t, ordinary, true);
    queue.confirm(&t, attempt, &turn());
    queue.delivered(&t, attempt, false);
    assert_eq!(queue.last_turn(&t), Some(turn()));
    assert!(queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "after"), false).is_none());
    let next = TurnId("second".into());
    queue.started(&t, &next);
    assert!(due.is_empty());
    assert_eq!(queue.ended(&t, &next), None);
    assert_eq!(claimed(&queue, &mut due).unwrap().0, "after");
}

#[test]
fn an_earlier_due_notice_cannot_claim_a_peer_while_an_ordinary_send_starts() {
    let (queue, mut rx) = running("r");
    let t = id("r");
    assert!(queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "one"), false).is_none());
    queue.ended(&t, &turn());
    let send = queue.sending(&t).unwrap();
    assert_eq!(rx.try_recv(), Ok(t.clone()));
    assert!(queue.claim(&t).is_none());
    queue.delivered(&t, send, false);
    assert_eq!(claimed(&queue, &mut rx).unwrap().0, "one");
}

#[test]
fn a_peer_waits_through_each_consecutive_handoff_to_a_personal_send() {
    let queue = TurnQueue::new();
    let t = id("r");
    let mut rx = queue.deliveries().unwrap();
    let earlier = queue.starting(&t).unwrap();
    let one = queue.sending(&t).unwrap();
    let two = queue.sending(&t).unwrap();
    assert!(queue.offer(queued("r", Sender::Thread(id("peer")), Delivery::Message, "later"), false).is_none());
    for refused in [earlier, one] {
        queue.delivered(&t, refused, false);
        assert!(rx.is_empty());
        assert!(queue.starting(&t).is_none());
    }
    queue.delivered(&t, two, false);
    assert_eq!(claimed(&queue, &mut rx).unwrap().0, "later");
}

#[test]
fn removing_a_thread_drops_its_overlapping_sends_without_affecting_other_threads() {
    let queue = TurnQueue::new();
    let mut due = queue.deliveries().unwrap();
    let (a, b) = (id("a"), id("b"));
    let mut starts = vec![];
    for t in [&a, &b] {
        starts.push((queue.starting(t).unwrap(), queue.sending(t).unwrap()));
        assert!(queue.offer(queued(&t.0, Sender::Thread(id("peer")), Delivery::Message, "next"), false).is_none());
    }
    queue.archived(&a);
    let fresh = queue.starting(&a).unwrap();
    queue.delivered(&a, starts[0].0, false);
    queue.delivered(&a, starts[0].1, true);
    queue.delivered(&a, fresh, false);
    assert!(queue.starting(&a).is_some());
    queue.delivered(&b, starts[1].0, false);
    assert!(due.is_empty());
    queue.delivered(&b, starts[1].1, false);
    assert_eq!(due.try_recv(), Ok(b));
    assert!(due.is_empty());
}

/// The same two turns ending the other way round: the newer first. The older
/// turn still runs, so nothing comes due until it ends, owing what it owed.
#[test]
fn an_older_turn_ending_last_keeps_its_sender_and_holds_the_thread_until_then() {
    let queue = TurnQueue::new();
    let mut rx = queue.deliveries().expect("the deliveries");
    let (r, old, new) = (id("r"), TurnId("delivered".into()), TurnId("person".into()));
    let (_, token) = queue.offer(queued("r", Sender::Thread(id("sender")), Delivery::Message, "question"), false).unwrap();
    queue.started(&r, &old);
    queue.delivered(&r, token, true);
    queue.started(&r, &new);
    assert_eq!(queue.stands(&r), r#"Running(Some(TurnId("person")), None), 1 older turns running"#);
    assert!(queue.offer(queued("r", Sender::Thread(id("b")), Delivery::Message, "next"), false).is_none());
    assert_eq!(queue.ended(&r, &new), None);
    assert_eq!(claimed(&queue, &mut rx), None, "the older turn still runs");
    assert_eq!(queue.ended(&r, &old), Some(id("sender")), "the older delivery still owes its sender");
    assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text), Some("next".to_string()));
    assert_eq!(TurnQueue::new().stands(&r), "idle, 0 older turns running");
}

/// A thread its supplier says is working, though no start was told (a turn
/// read from its history), takes a message to wait for that turn's end.
#[test]
fn a_thread_known_to_be_working_takes_a_message_to_wait() {
    let queue = TurnQueue::new();
    let mut rx = queue.deliveries().expect("the deliveries");
    assert!(queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "later"), true).is_none(), "it waits");
    assert_eq!(claimed(&queue, &mut rx), None);
    assert_eq!(queue.ended(&id("r"), &TurnId("found".into())), None, "the found turn owes no report");
    assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text), Some("later".to_string()));
}

#[test]
fn a_turn_told_started_again_keeps_the_sender_it_owes() {
    let (queue, _rx) = running("r");
    queue.ended(&id("r"), &turn());
    let Some((_, token)) = queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "from a"), false) else { panic!("idle") };
    queue.delivered(&id("r"), token, true);
    queue.started(&id("r"), &turn());
    queue.started(&id("r"), &turn());
    assert_eq!(queue.ended(&id("r"), &turn()), Some(id("a")), "the same turn told twice is one turn");
}

#[test]
fn a_turn_found_running_and_a_newer_one_both_hold_the_thread_in_either_end_order() {
    for (first, last) in [("existing", "newer"), ("newer", "existing")] {
        let queue = TurnQueue::new();
        let mut rx = queue.deliveries().unwrap();
        queue.found(&id("r"), &TurnId("existing".into()));
        assert!(queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "waits"), true).is_none());
        queue.started(&id("r"), &TurnId("newer".into()));
        queue.ended(&id("r"), &TurnId(first.into()));
        assert_eq!(claimed(&queue, &mut rx), None, "{first} ended while {last} runs");
        queue.ended(&id("r"), &TurnId(last.into()));
        assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text).as_deref(), Some("waits"), "after {last}");
    }
    // A turn found running that was already told to start is not taken again.
    let (queue, _rx) = running("r");
    queue.ended(&id("r"), &turn());
    queue.found(&id("r"), &turn());
    assert!(queue.offer(queued("r", Sender::Person, Delivery::Message, "now"), false).is_some());
}

#[test]
fn an_unknown_turn_ending_frees_nothing_while_another_is_known_to_run() {
    let queue = TurnQueue::new();
    let mut rx = queue.deliveries().unwrap();
    // Working by its supplier's word alone, then a newer turn told to start.
    assert!(queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "waits"), true).is_none());
    queue.started(&id("r"), &TurnId("newer".into()));
    queue.ended(&id("r"), &TurnId("unknown".into()));
    assert_eq!(claimed(&queue, &mut rx), None, "the newer turn still runs");
    queue.ended(&id("r"), &TurnId("newer".into()));
    assert!(claimed(&queue, &mut rx).is_some());
}

#[test]
fn a_turn_found_running_leaves_a_delivery_under_way_as_it_is() {
    let queue = TurnQueue::new();
    let _rx = queue.deliveries().unwrap();
    let Some((_, token)) = queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "first"), false) else { panic!("idle") };
    queue.found(&id("r"), &TurnId("seen".into()));
    queue.delivered(&id("r"), token, false);
    assert!(queue.offer(queued("r", Sender::Person, Delivery::Message, "next"), false).is_some(), "the refused delivery freed the thread");
}

/// A turn its supplier began by itself while a delivery waits or is under way
/// owes nothing and frees nothing: the delivered message's own turn owes its report.
#[test]
fn a_turn_its_supplier_began_takes_no_delivery_and_a_request_after_the_last_turn_is_no_turns() {
    let (queue, mut rx) = running("r");
    let own = TurnId("own".into());
    assert!(!queue.settled(&id("r")), "a turn runs");
    assert!(queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "one"), false).is_none());
    assert_eq!(queue.ended(&id("r"), &turn()), None);
    queue.supplier_started(&id("r"), &own);
    let (text, _, token) = claimed(&queue, &mut rx).expect("still due");
    assert_eq!(text, "one");
    queue.supplier_started(&id("r"), &own);
    assert_eq!(queue.ended(&id("r"), &own), None, "the supplier's own turn owes no report");
    assert_eq!(claimed(&queue, &mut rx), None, "and frees nothing while the delivery is under way");
    queue.started(&id("r"), &turn());
    queue.delivered(&id("r"), token, true);
    assert_eq!(queue.ended(&id("r"), &turn()), Some(id("a")), "the delivered message's turn owes the report");
    assert!(queue.settled(&id("r")), "its last turn ended: a request now is asked between turns");
    queue.supplier_started(&id("r"), &own);
    assert!(!queue.settled(&id("r")), "a turn of the supplier's own, with nothing under way, takes the thread");
    assert!(queue.offer(queued("r", Sender::Person, Delivery::Message, "two"), false).is_none());
    assert_eq!(queue.ended(&id("r"), &own), None);
    assert_eq!(claimed(&queue, &mut rx).map(|(text, ..)| text), Some("two".into()));
    assert!(!TurnQueue::new().settled(&id("r")), "no turn told: nothing is known settled");
}

/// A delivery its supplier accepted before telling its turn's start keeps
/// its origin through a turn its supplier began first: the delivered turn owes the report.
#[test]
fn review_accepted_delivery_has_its_own_report_after_a_supplier_start() {
    let queue = TurnQueue::new();
    let (receiver, sender) = (id("receiver"), id("sender"));
    let (_, token) = queue.offer(queued("receiver", Sender::Thread(sender.clone()), Delivery::Message, "sent"), false).unwrap();
    queue.delivered(&receiver, token, true);
    let (own, delivered) = (TurnId("supplier".into()), TurnId("delivered".into()));
    queue.supplier_started(&receiver, &own);
    assert!(!queue.settled(&receiver));
    let supplier_report = queue.ended(&receiver, &own);
    queue.started(&receiver, &delivered);
    assert_eq!((supplier_report, queue.ended(&receiver, &delivered)), (None, Some(sender)));
    assert!(queue.settled(&receiver));
}

/// A delivery its supplier refused while a turn it began by itself runs
/// leaves the thread to that turn: what waits comes due once it ends.
#[test]
fn a_delivery_refused_beside_a_supplier_turn_leaves_the_thread_to_that_turn() {
    let queue = TurnQueue::new();
    let mut rx = queue.deliveries().unwrap();
    let r = id("r");
    let (_, token) = queue.offer(queued("r", Sender::Person, Delivery::Message, "one"), false).unwrap();
    let own = TurnId("own".into());
    queue.supplier_started(&r, &own);
    assert!(queue.offer(queued("r", Sender::Person, Delivery::Message, "two"), false).is_none());
    queue.delivered(&r, token, false);
    assert_eq!(claimed(&queue, &mut rx), None, "the supplier's turn holds the thread");
    assert!(!queue.settled(&r));
    assert_eq!(queue.ended(&r, &own), None);
    assert_eq!(claimed(&queue, &mut rx).map(|(text, ..)| text), Some("two".into()), "its end frees it");
}

/// The person's start takes a token of its own: an earlier delivery's, ended
/// already, does not free the thread under it.
#[test]
fn the_persons_start_is_not_ended_by_an_earlier_deliverys_token() {
    let queue = TurnQueue::new();
    let Some((_, earlier)) = queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "one"), false) else { panic!("an idle thread takes a message now") };
    queue.delivered(&id("r"), earlier, false);
    let person = queue.starting(&id("r")).expect("the person's message takes the idle thread");
    assert_ne!(person, earlier);
    queue.delivered(&id("r"), earlier, false);
    assert!(queue.offer(queued("r", Sender::Thread(id("b")), Delivery::Message, "two"), false).is_none(), "the person's start still holds the thread");
}

/// A turn told started twice is one turn: once it ends, it owes its report
/// to the thread whose message started it, and the thread is free.
#[test]
fn a_turn_told_started_twice_is_one_turn() {
    let queue = TurnQueue::new();
    let Some((_, token)) = queue.offer(queued("r", Sender::Thread(id("a")), Delivery::Message, "one"), false) else { panic!("an idle thread takes a message now") };
    queue.started(&id("r"), &turn());
    queue.started(&id("r"), &turn());
    queue.delivered(&id("r"), token, true);
    assert_eq!(queue.ended(&id("r"), &turn()), Some(id("a")));
    assert!(queue.offer(queued("r", Sender::Thread(id("b")), Delivery::Message, "two"), false).is_some(), "the thread is free once its turn ends");
}

fn report_after_other_thread_finishes(queue: &TurnQueue, finish: impl FnOnce()) {
    let (receiver, sender) = (id("a"), id("sender"));
    let (_, token) = queue.offer(queued("a", Sender::Thread(sender.clone()), Delivery::Message, "sent"), false).unwrap();
    queue.delivered(&receiver, token, true);
    let supplier = TurnId("supplier".into());
    queue.supplier_started(&receiver, &supplier);
    finish();
    assert_eq!(queue.ended(&receiver, &supplier), None, "the supplier's turn owes no report");
    assert!(!queue.settled(&receiver), "the accepted message still holds its thread");
    let delivered = TurnId("delivered".into());
    queue.started(&receiver, &delivered);
    assert_eq!(queue.ended(&receiver, &delivered), Some(sender));
    assert!(queue.settled(&receiver));
}

#[test]
fn ending_another_threads_turn_preserves_the_accepted_messages_report() {
    let (queue, _) = running("b");
    report_after_other_thread_finishes(&queue, || {
        assert_eq!(queue.ended(&id("b"), &turn()), None);
    });
}

#[test]
fn refusing_another_threads_delivery_preserves_the_accepted_messages_report() {
    let queue = TurnQueue::new();
    let (_, token) = queue.offer(queued("b", Sender::Person, Delivery::Message, "other"), false).unwrap();
    report_after_other_thread_finishes(&queue, || {
        queue.delivered(&id("b"), token, false);
    });
}
