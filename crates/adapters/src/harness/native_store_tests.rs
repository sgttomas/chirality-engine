//! A commit the native store makes under its own lock while another caller
//! applies returns at once, in the order admitted.

use std::time::Duration;

use super::*;
use crate::sink::{Gate, SinkMode};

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

/// A commit made under an adapter's lock while another caller applies returns
/// at once: it neither waits on the store nor holds up the runtime's one thread.
#[tokio::test]
async fn a_commit_below_capacity_never_waits_while_another_caller_applies() {
    let gate = Gate::empty();
    let store = gate.observed();
    let native = NativeStore::new([Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec());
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
