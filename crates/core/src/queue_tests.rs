//! The queue alone: order and sender, marks and owed reports, what closing,
//! archiving and stopping drop, and a delivery's end however it comes.

use super::*;

fn id(s: &str) -> ThreadId {
    ThreadId(s.into())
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
    assert_eq!(queue.started(&id(thread)), None, "a turn no delivery started is no thread's");
    (queue, rx)
}

#[test]
fn two_senders_arrive_in_the_order_sent_each_with_its_sender_one_turn_at_a_time() {
    let (queue, mut rx) = running("r");
    let (a, b) = (Sender::Thread(id("a")), Sender::Thread(id("b")));
    for (from, text) in [(a.clone(), "one"), (b.clone(), "two"), (Sender::Person, "three")] {
        assert!(queue.offer(queued("r", from, Delivery::Message, text)).is_none());
    }
    assert_eq!(queue.waiting(&id("r")), vec![(a.clone(), Delivery::Message), (b.clone(), Delivery::Message), (Sender::Person, Delivery::Message)]);
    assert_eq!(claimed(&queue, &mut rx), None, "nothing comes due while the turn runs");
    assert_eq!(queue.ended(&id("r")), None, "the person's turn owes no report");
    let (text, from, first) = claimed(&queue, &mut rx).expect("the first comes due");
    assert_eq!((text.as_str(), from), ("one", a.clone()));
    assert!(queue.claim(&id("r")).is_none(), "a delivery under way is claimed once");
    assert!(queue.offer(queued("r", Sender::Person, Delivery::Message, "four")).is_none(), "a delivery under way takes the thread");
    assert_eq!(queue.started(&id("r")), Some(Mark { from: id("a"), report: None }), "its turn is the sender's");
    queue.delivered(&id("r"), first);
    assert_eq!(claimed(&queue, &mut rx), None, "its turn runs");
    // The first delivery's turn ends before the first delivery is told done: the second is under way.
    assert_eq!(queue.ended(&id("r")), Some(id("a")), "a turn another thread's message started owes it a report");
    let (text, from, second) = claimed(&queue, &mut rx).expect("the second comes due");
    assert_eq!((text.as_str(), from), ("two", b));
    queue.delivered(&id("r"), first);
    assert_eq!(claimed(&queue, &mut rx), None, "an earlier delivery's end does not end the one under way");
    // A delivery its supplier refused starts no turn: the next comes due.
    queue.delivered(&id("r"), second);
    let (text, _, third) = claimed(&queue, &mut rx).expect("the third comes due");
    assert_eq!(text, "three");
    drop(Ending { queue: &queue, thread: id("r"), token: third });
    let (text, _, fourth) = claimed(&queue, &mut rx).expect("an abandoned delivery frees the thread for the next");
    assert_eq!(text, "four");
    queue.delivered(&id("r"), fourth);
    assert!(queue.waiting(&id("r")).is_empty());
    let Some((entry, _)) = queue.offer(queued("r", Sender::Person, Delivery::Message, "five")) else { panic!("an idle thread takes a message now") };
    assert_eq!(entry.message.text, "five");
}

#[test]
fn a_delivered_report_starts_a_turn_that_owes_no_report() {
    let (queue, mut rx) = running("lead");
    queue.offer(queued("lead", Sender::Thread(id("worker")), Delivery::Report(TurnEnd::Completed), "the worker's reply"));
    queue.offer(queued("lead", Sender::Thread(id("other")), Delivery::Message, "and then"));
    queue.ended(&id("lead"));
    let (_, from, report) = claimed(&queue, &mut rx).expect("the report comes due");
    assert_eq!(from, Sender::Thread(id("worker")));
    assert_eq!(queue.started(&id("lead")), Some(Mark { from: id("worker"), report: Some(TurnEnd::Completed) }));
    queue.delivered(&id("lead"), report);
    assert_eq!(queue.ended(&id("lead")), None, "the turn the report started owes no report");
    let (_, _, message) = claimed(&queue, &mut rx).expect("the message comes due");
    queue.started(&id("lead"));
    queue.delivered(&id("lead"), message);
    assert_eq!(queue.ended(&id("lead")), Some(id("other")), "the next turn, a message's, owes its sender one");
    assert_eq!(queue.ended(&id("lead")), None, "a thread with no turn running ends nothing");
    let Some((_, token)) = queue.offer(queued("lead", Sender::Person, Delivery::Report(TurnEnd::Failed), "now")) else { panic!("idle") };
    assert_eq!(queue.started(&id("lead")), None, "the person's delivery marks no sender");
    queue.delivered(&id("lead"), token);
    assert_eq!(queue.ended(&id("lead")), None);
}

#[test]
fn closing_or_archiving_the_receiver_or_archiving_a_sender_drops_what_waits() {
    let (queue, mut rx) = running("r");
    queue.started(&id("other"));
    let (a, b) = (Sender::Thread(id("a")), Sender::Thread(id("b")));
    queue.offer(queued("r", a.clone(), Delivery::Message, "from a"));
    queue.offer(queued("r", b.clone(), Delivery::Message, "from b"));
    queue.offer(queued("other", a.clone(), Delivery::Report(TurnEnd::Stopped), "a reports"));
    queue.archived(&id("a"));
    assert_eq!(queue.waiting(&id("r")), vec![(b, Delivery::Message)], "only what the archived sender sent is dropped");
    assert!(queue.waiting(&id("other")).is_empty());
    queue.closed(&id("r"));
    assert!(queue.waiting(&id("r")).is_empty(), "closing the receiver drops what waits for it");
    queue.ended(&id("r"));
    queue.ended(&id("other"));
    assert_eq!(claimed(&queue, &mut rx), None, "nothing dropped comes due");

    queue.started(&id("r"));
    queue.offer(queued("r", Sender::Person, Delivery::Message, "waits"));
    queue.archived(&id("r"));
    assert!(queue.waiting(&id("r")).is_empty(), "archiving the receiver drops what waits for it");
    let Some(_) = queue.offer(queued("r", Sender::Person, Delivery::Message, "again")) else { panic!("an archived thread's turn is forgotten") };
}

/// A message stays in the queue until the deliverer claims it: one dropped
/// after its thread came due, before the claim, is never delivered.
#[test]
fn what_is_dropped_after_coming_due_is_not_delivered() {
    let (queue, mut rx) = running("r");
    queue.offer(queued("r", Sender::Person, Delivery::Message, "for r"));
    queue.ended(&id("r"));
    queue.archived(&id("r"));
    assert_eq!(claimed(&queue, &mut rx), None, "the archived receiver's message");

    queue.started(&id("r"));
    queue.offer(queued("r", Sender::Thread(id("s")), Delivery::Message, "from s"));
    queue.ended(&id("r"));
    queue.archived(&id("s"));
    assert_eq!(claimed(&queue, &mut rx), None, "the archived sender's message");
    let Some(_) = queue.offer(queued("r", Sender::Person, Delivery::Message, "after")) else { panic!("the thread is idle again") };

    let (queue, mut rx) = running("t");
    queue.offer(queued("t", Sender::Person, Delivery::Message, "waits on"));
    queue.ended(&id("t"));
    queue.started(&id("t"));
    assert_eq!(claimed(&queue, &mut rx), None, "a turn that started meanwhile keeps it waiting");
    queue.ended(&id("t"));
    assert_eq!(claimed(&queue, &mut rx).map(|(text, _, _)| text).as_deref(), Some("waits on"));
}

#[test]
fn stopping_drops_everything_waiting() {
    let (queue, mut rx) = running("r");
    queue.offer(queued("r", Sender::Person, Delivery::Message, "sentinel"));
    queue.shutdown();
    queue.ended(&id("r"));
    assert_eq!(claimed(&queue, &mut rx), None);
}
