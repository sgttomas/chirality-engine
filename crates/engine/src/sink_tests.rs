use std::sync::Arc;
use std::time::Duration;

use super::*;

fn delta(n: usize) -> Update {
    Update::Stream(StreamEvent::ItemDelta { thread: ThreadId("t".into()), turn: TurnId("u".into()), item: ItemId("i".into()), kind: TextKind::AgentMessage, text: n.to_string() })
}

fn texts(events: &mut tokio::sync::broadcast::Receiver<Numbered>) -> Vec<(u64, String)> {
    std::iter::from_fn(|| events.try_recv().ok())
        .map(|n| match n.event {
            Event::ItemDelta { text, .. } => (n.seq, text),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// Waits, off the runtime, until `done` holds.
fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_commit_is_in_the_snapshot_when_it_returns() {
    let store = Arc::new(Store::new());
    let sink = Gate::new(store.clone()).sink(Harness::ClaudeCode, SinkMode::Standard);
    sink.commit(vec![delta(1), delta(2)]).unwrap();
    assert_eq!(store.seq(), 2);
    sink.commit(Vec::new()).unwrap();
    assert_eq!(store.seq(), 2, "nothing to tell, no number");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_sink_holds_standard_commits_and_never_holds_more_than_its_capacity() {
    let store = Arc::new(Store::new());
    let gate = Gate::with_capacity(store.clone(), 4);
    let (filler, standard) = (gate.sink(Harness::ClaudeCode, SinkMode::Contained), gate.sink(Harness::Antigravity, SinkMode::Standard));
    let mut events = store.subscribe();
    gate.hold();
    for n in 0..4 {
        filler.commit(vec![delta(n)]).unwrap();
    }
    let waiter = tokio::spawn({
        let standard = standard.clone();
        async move { standard.ready().await }
    });
    let committers: Vec<_> = (4..9)
        .map(|n| {
            let standard = standard.clone();
            std::thread::spawn(move || standard.commit(vec![delta(n)]).unwrap())
        })
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((gate.waiting(), store.seq()), (4, 0), "full, nothing more admitted and nothing told");
    assert!(!waiter.is_finished() && committers.iter().all(|c| !c.is_finished()), "every standard producer waits");
    gate.release();
    for committer in committers {
        committer.join().unwrap();
    }
    tokio::time::timeout(Duration::from_secs(5), waiter).await.expect("room again").unwrap();
    let told = texts(&mut events);
    assert_eq!(told.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), (1..=9).collect::<Vec<_>>(), "every change told, numbered without a gap");
    assert_eq!(told[..4].iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["0", "1", "2", "3"], "in the order admitted");
}

#[test]
fn while_the_core_is_held_every_sink_keeps_one_order_and_a_flush_returns() {
    let store = Arc::new(Store::new());
    let gate = Gate::new(store.clone());
    let (contained, standard) = (gate.sink(Harness::Codex, SinkMode::Contained), gate.sink(Harness::ClaudeCode, SinkMode::Standard));
    let mut events = store.subscribe();
    gate.hold();
    contained.commit(vec![delta(0)]).unwrap();
    standard.commit(vec![delta(1), delta(2)]).unwrap();
    gate.flush_now();
    assert_eq!((gate.waiting(), store.seq()), (2, 0), "held: admitted, below capacity, nothing told");
    gate.release();
    gate.flush_now();
    let order: Vec<String> = texts(&mut events).into_iter().map(|(_, t)| t).collect();
    assert_eq!(order, ["0", "1", "2"]);
}

/// A commit made under an adapter's lock while another caller applies returns
/// at once: it neither waits on the store nor holds up the runtime's one thread.
#[tokio::test]
async fn a_commit_below_capacity_never_waits_while_another_caller_applies() {
    let (store, native) = {
        let store = Arc::new(Store::new());
        let gate = Gate::new(store.clone());
        let native = crate::harness::native_store::NativeStore::new([Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec());
        (store, (gate, native))
    };
    let (gate, native) = native;
    let mut events = store.subscribe();
    let busy = store.busy();
    let applying = std::thread::spawn({
        let sink = gate.sink(Harness::Codex, SinkMode::Standard);
        move || sink.commit(vec![delta(0)]).unwrap()
    });
    until("another caller applies, waiting on the busy store", || gate.waiting() == 1);
    native.emit(StreamEvent::ItemDelta { thread: ThreadId("claudeCode:s".into()), turn: TurnId("u".into()), item: ItemId("i".into()), kind: TextKind::AgentMessage, text: "1".into() });
    assert_eq!(gate.waiting(), 2, "admitted, and returned without waiting");
    assert_eq!(tokio::spawn(async { 7 }).await.unwrap(), 7, "the runtime's one thread goes on");
    let flushing = std::thread::spawn({
        let gate = gate.clone();
        move || gate.flush_now()
    });
    std::thread::sleep(Duration::from_millis(50));
    assert!(!flushing.is_finished(), "a flush waits until both are applied");
    drop(busy);
    applying.join().unwrap();
    flushing.join().unwrap();
    assert_eq!(store.seq(), 2);
    let order: Vec<String> = texts(&mut events).into_iter().map(|(_, t)| t).collect();
    assert_eq!(order, ["0", "1"], "applied in the order admitted");
}

#[tokio::test]
async fn a_full_sink_refuses_a_contained_session_and_keeps_what_it_holds() {
    let store = Arc::new(Store::new());
    let gate = Gate::with_capacity(store.clone(), 1);
    let sink = gate.sink(Harness::ClaudeCode, SinkMode::Contained);
    gate.hold();
    sink.commit(vec![delta(0)]).unwrap();
    assert_eq!(sink.commit(vec![delta(1)]), Err(Exhausted));
    assert!(sink.fence().is_err(), "a fence needs room too");
    gate.release();
    assert_eq!(store.seq(), 1, "what it held is told; what it refused never entered");
    sink.commit(vec![delta(2)]).unwrap();
    until("applied on a thread of its own", || store.seq() == 2);
    assert_eq!(store.seq(), 2);
}

#[test]
fn a_contained_session_never_waits_on_a_busy_store() {
    let store = Arc::new(Store::new());
    let gate = Gate::with_capacity(store.clone(), 1);
    let busy = store.busy();
    let producers: Vec<_> = (0..3)
        .map(|n| {
            let sink = gate.sink(Harness::ClaudeCode, SinkMode::Contained);
            std::thread::spawn(move || sink.commit(vec![delta(n)]))
        })
        .collect();
    until("every producer returns while the store is busy", || producers.iter().all(|p| p.is_finished()));
    let results: Vec<_> = producers.into_iter().map(|p| p.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
    assert_eq!(results.iter().filter(|r| **r == Err(Exhausted)).count(), 2, "{results:?}");
    drop(busy);
    until("the one admitted is applied", || store.seq() == 1);
}

#[test]
fn a_fence_numbers_what_was_committed_before_it() {
    let store = Arc::new(Store::new());
    let gate = Gate::new(store.clone());
    let sink = gate.sink(Harness::Antigravity, SinkMode::Standard);
    sink.commit(vec![delta(0), delta(1)]).unwrap();
    let fence = sink.fence().unwrap();
    sink.commit(vec![delta(2)]).unwrap();
    assert_eq!(gate.resolve(fence), Some(2));
    assert_eq!(store.seq(), 3);
}

#[test]
fn an_install_change_shows_what_it_is_and_not_what_it_does() {
    assert_eq!(format!("{:?}", Update::Install(InstallChange::new(|s| s.managed = true))), "Install(InstallChange)");
}

/// One caller applies at a time: a commit made while another is applying waits behind it, in order.
#[test]
fn one_drainer_applies_at_a_time_in_order() {
    let store = Arc::new(Store::new());
    let gate = Gate::new(store.clone());
    let mut events = store.subscribe();
    let busy = store.busy();
    let first = std::thread::spawn({
        let sink = gate.sink(Harness::Codex, SinkMode::Standard);
        move || sink.commit(vec![delta(0)]).unwrap()
    });
    until("the first batch is being applied", || gate.waiting() == 1);
    let second = std::thread::spawn({
        let sink = gate.sink(Harness::ClaudeCode, SinkMode::Standard);
        move || sink.commit(vec![delta(1)]).unwrap()
    });
    until("the second batch waits behind the first", || gate.waiting() == 2);
    drop(busy);
    first.join().unwrap();
    second.join().unwrap();
    let order: Vec<String> = texts(&mut events).into_iter().map(|(_, t)| t).collect();
    assert_eq!(order, ["0", "1"]);
}

/// A flush returns once what was admitted before it is applied, and at once while the core is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flush_waits_for_what_another_caller_applies() {
    let store = Arc::new(Store::new());
    let gate = Gate::new(store.clone());
    let busy = store.busy();
    let applying = std::thread::spawn({
        let sink = gate.sink(Harness::Codex, SinkMode::Standard);
        move || sink.commit(vec![delta(0)]).unwrap()
    });
    until("another caller applies", || gate.waiting() == 1);
    let flushing = tokio::spawn({
        let gate = gate.clone();
        async move { gate.flush().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!flushing.is_finished(), "the flush waits for the batch being applied");
    drop(busy);
    tokio::time::timeout(Duration::from_secs(5), flushing).await.expect("applied, the flush returns").unwrap();
    assert_eq!(store.seq(), 1);
    applying.join().unwrap();
    gate.hold();
    gate.sink(Harness::Codex, SinkMode::Contained).commit(vec![delta(1)]).unwrap();
    tokio::time::timeout(Duration::from_secs(5), gate.flush()).await.expect("held: a flush does not wait");
}
