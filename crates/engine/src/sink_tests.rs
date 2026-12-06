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

#[test]
fn a_commit_is_in_the_snapshot_when_it_returns() {
    let store = Arc::new(Store::new());
    let sink = Gate::new(store.clone()).sink(Harness::ClaudeCode, SinkMode::Standard);
    sink.commit(vec![delta(1), delta(2)]).unwrap();
    assert_eq!(store.seq(), 2);
    sink.commit(Vec::new()).unwrap();
    assert_eq!(store.seq(), 2, "nothing to tell, no number");
}

#[tokio::test]
async fn a_full_sink_makes_a_standard_adapter_wait_and_loses_nothing() {
    let store = Arc::new(Store::new());
    let gate = Gate::with_capacity(store.clone(), 2);
    let sink = gate.sink(Harness::Antigravity, SinkMode::Standard);
    let mut events = store.subscribe();
    gate.hold();
    let adapter = tokio::spawn({
        let sink = sink.clone();
        async move {
            for n in 0..6 {
                sink.ready().await;
                sink.commit(vec![delta(n)]).unwrap();
            }
        }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!adapter.is_finished(), "the adapter waits while the sink is full");
    assert_eq!((gate.waiting(), store.seq()), (2, 0), "held, nothing told and nothing dropped");
    gate.release();
    tokio::time::timeout(Duration::from_secs(5), adapter).await.expect("released, the adapter goes on").unwrap();
    let told = texts(&mut events);
    assert_eq!(told, (0..6).map(|n| (n as u64 + 1, n.to_string())).collect::<Vec<_>>(), "every change, in order, numbered");
}

#[tokio::test]
async fn while_the_core_holds_every_sink_keeps_one_order() {
    let store = Arc::new(Store::new());
    let gate = Gate::new(store.clone());
    let (codex, claude) = (gate.sink(Harness::Codex, SinkMode::Standard), gate.sink(Harness::ClaudeCode, SinkMode::Standard));
    let mut events = store.subscribe();
    gate.hold();
    codex.commit(vec![delta(0)]).unwrap();
    claude.commit(vec![delta(1), delta(2)]).unwrap();
    let settled = tokio::spawn({
        let gate = gate.clone();
        async move { gate.settled().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!settled.is_finished(), "a read waits for what was committed before it");
    gate.release();
    // Released, a commit is applied in its own step again.
    codex.commit(vec![delta(3)]).unwrap();
    settled.await.unwrap();
    let order: Vec<String> = texts(&mut events).into_iter().map(|(_, t)| t).collect();
    assert_eq!(order, ["0", "1", "2", "3"]);
}

#[test]
fn a_full_sink_refuses_a_contained_session_and_keeps_what_it_holds() {
    let store = Arc::new(Store::new());
    let gate = Gate::with_capacity(store.clone(), 1);
    let sink = gate.sink(Harness::ClaudeCode, SinkMode::Contained);
    gate.hold();
    sink.commit(vec![delta(0)]).unwrap();
    assert_eq!(sink.commit(vec![delta(1)]), Err(Exhausted));
    gate.release();
    assert_eq!(store.seq(), 1, "what it held is told; what it refused never entered");
    sink.commit(vec![delta(2)]).unwrap();
    assert_eq!(store.seq(), 2);
}
