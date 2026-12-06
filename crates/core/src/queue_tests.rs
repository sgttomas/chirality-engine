//! The queue alone: order and sender, reports, and what closing, archiving
//! and stopping drop.

use super::*;

fn id(s: &str) -> ThreadId {
    ThreadId(s.into())
}

fn queued(to: &str, from: Sender, kind: Delivery, text: &str) -> Queued {
    let message = Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] };
    Queued { to: id(to), harness: Harness::ClaudeCode, from, kind, message, settings: SessionSettings::Harness(HarnessSettings::default()) }
}

/// The text of each delivery due so far.
fn due(rx: &mut mpsc::UnboundedReceiver<Due>) -> Vec<(String, Sender, u64)> {
    std::iter::from_fn(|| rx.try_recv().ok()).map(|d| (d.entry.message.text, d.entry.from, d.token)).collect()
}

/// A queue with `thread`'s turn running, and its deliveries.
fn running(thread: &str) -> (TurnQueue, mpsc::UnboundedReceiver<Due>) {
    let queue = TurnQueue::new();
    let rx = queue.deliveries().expect("the deliveries, once");
    assert!(queue.deliveries().is_none(), "and only once");
    queue.started(&id(thread));
    (queue, rx)
}

#[test]
fn two_senders_arrive_in_the_order_sent_each_with_its_sender_one_turn_at_a_time() {
    let (queue, mut rx) = running("r");
    let lead = Sender::Thread(id("lead"));
    for (from, text) in [(Sender::Person, "one"), (lead.clone(), "two"), (Sender::Person, "three")] {
        assert!(queue.offer(queued("r", from, Delivery::Message, text)).is_none());
    }
    assert_eq!(queue.waiting(&id("r")), vec![(Sender::Person, Delivery::Message), (lead.clone(), Delivery::Message), (Sender::Person, Delivery::Message)]);
    assert!(due(&mut rx).is_empty(), "nothing arrives while the turn runs");
    assert!(queue.ended(&id("r")), "a turn a message started reports");
    let first = due(&mut rx);
    assert_eq!(first.iter().map(|(t, f, _)| (t.as_str(), f.clone())).collect::<Vec<_>>(), [("one", Sender::Person)]);
    assert!(queue.offer(queued("r", Sender::Person, Delivery::Message, "four")).is_none(), "a delivery under way takes the thread");
    queue.started(&id("r"));
    queue.delivered(&id("r"), first[0].2);
    assert!(due(&mut rx).is_empty(), "its turn runs");
    // The first delivery's turn ends before the first delivery is told done: the second is under way.
    queue.ended(&id("r"));
    let second = due(&mut rx);
    assert_eq!(second.iter().map(|(t, f, _)| (t.as_str(), f.clone())).collect::<Vec<_>>(), [("two", lead)]);
    queue.delivered(&id("r"), first[0].2);
    assert!(due(&mut rx).is_empty(), "an earlier delivery's end does not end the one under way");
    // A delivery its supplier refused starts no turn: the next comes due.
    queue.delivered(&id("r"), second[0].2);
    let third = due(&mut rx);
    assert_eq!(third.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>(), ["three"]);
    queue.delivered(&id("r"), third[0].2 + 1);
    assert!(due(&mut rx).is_empty(), "another delivery's token ends nothing");
    queue.delivered(&id("r"), third[0].2);
    let fourth = due(&mut rx);
    queue.delivered(&id("r"), fourth[0].2);
    assert!(queue.waiting(&id("r")).is_empty());
    let Some((entry, _)) = queue.offer(queued("r", Sender::Person, Delivery::Message, "five")) else { panic!("an idle thread takes a message now") };
    assert_eq!(entry.message.text, "five");
}

#[test]
fn a_delivered_report_starts_a_turn_that_sends_no_report() {
    let (queue, mut rx) = running("lead");
    queue.offer(queued("lead", Sender::Thread(id("worker")), Delivery::Report, "the worker's reply"));
    queue.offer(queued("lead", Sender::Person, Delivery::Message, "and then"));
    assert!(queue.ended(&id("lead")), "the person's turn reports");
    let report = due(&mut rx);
    assert_eq!(report[0].1, Sender::Thread(id("worker")));
    queue.started(&id("lead"));
    queue.delivered(&id("lead"), report[0].2);
    assert!(!queue.ended(&id("lead")), "the turn the report started sends no report");
    let message = due(&mut rx);
    queue.started(&id("lead"));
    queue.delivered(&id("lead"), message[0].2);
    assert!(queue.ended(&id("lead")), "the next turn, a message's, reports");
    assert!(queue.ended(&id("lead")), "a thread with no turn running ends nothing");
    let Some((_, token)) = queue.offer(queued("lead", Sender::Thread(id("worker")), Delivery::Report, "now")) else { panic!("idle") };
    queue.delivered(&id("lead"), token);
    let Some(_) = queue.offer(queued("lead", Sender::Person, Delivery::Message, "after")) else { panic!("a refused report leaves the thread idle") };
    queue.started(&id("lead"));
    assert!(queue.ended(&id("lead")), "and marks no later turn");
}

#[test]
fn closing_or_archiving_the_receiver_or_archiving_a_sender_drops_what_waits() {
    let (queue, mut rx) = running("r");
    queue.started(&id("other"));
    let (a, b) = (Sender::Thread(id("a")), Sender::Thread(id("b")));
    queue.offer(queued("r", a.clone(), Delivery::Message, "from a"));
    queue.offer(queued("r", b.clone(), Delivery::Message, "from b"));
    queue.offer(queued("other", a.clone(), Delivery::Report, "a reports"));
    queue.archived(&id("a"));
    assert_eq!(queue.waiting(&id("r")), vec![(b, Delivery::Message)], "only what the archived sender sent is dropped");
    assert!(queue.waiting(&id("other")).is_empty());
    queue.closed(&id("r"));
    assert!(queue.waiting(&id("r")).is_empty(), "closing the receiver drops what waits for it");
    queue.ended(&id("r"));
    queue.ended(&id("other"));
    assert!(due(&mut rx).is_empty(), "nothing dropped is delivered");

    queue.started(&id("r"));
    queue.offer(queued("r", Sender::Person, Delivery::Message, "waits"));
    queue.archived(&id("r"));
    assert!(queue.waiting(&id("r")).is_empty(), "archiving the receiver drops what waits for it");
    let Some(_) = queue.offer(queued("r", Sender::Person, Delivery::Message, "again")) else { panic!("an archived thread's turn is forgotten") };
}

#[test]
fn stopping_drops_everything_waiting() {
    let (queue, mut rx) = running("r");
    queue.offer(queued("r", Sender::Person, Delivery::Message, "sentinel"));
    queue.shutdown();
    queue.ended(&id("r"));
    assert!(due(&mut rx).is_empty());
}
