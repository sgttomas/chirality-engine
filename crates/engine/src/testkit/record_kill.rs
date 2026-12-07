//! A replay whose Codex ends where the scenario ends it, as it did live.

use std::time::Duration;

use serde_json::{Value, json};

use super::*;

fn said(id: u64) -> Entry {
    Entry::EmitInbound { label: "thread/started".into(), frame: json!({"method": "thread/started", "params": {"n": id}}) }
}

/// The next line Codex says, or `None` once its connection has ended; `Err` while it says nothing.
async fn next(connection: &mut Connection) -> Result<Option<String>, tokio::time::error::Elapsed> {
    tokio::time::timeout(Duration::from_millis(200), connection.incoming.recv()).await
}

/// Codex is recorded ending after what it said: it says it, then holds the
/// connection open until the scenario ends it, and ends it at once then.
#[tokio::test]
async fn codex_ends_at_its_recorded_end_only_once_the_scenario_ends_it() {
    let replay = Replay::killed_by_scenario(vec![said(1), Entry::RuntimeExit], Places::new(vec![]));
    let mut connection = replay.connect(None).await.unwrap();
    let first: Value = serde_json::from_str(&next(&mut connection).await.expect("said").expect("open")).unwrap();
    assert_eq!(first["params"]["n"], 1);
    assert!(next(&mut connection).await.is_err(), "the connection is held open");
    assert_eq!(replay.stands(), "its recording is being played");
    replay.kill();
    assert_eq!(next(&mut connection).await.expect("ended at once"), None);
    assert_eq!(replay.failure(), None);
    replay.finish();
}

/// A scenario that ends Codex before the recording reaches its end is not
/// lost: Codex ends there, though only after what it said before it.
#[tokio::test]
async fn an_end_given_before_the_recording_reaches_it_is_kept() {
    let replay = Replay::killed_by_scenario(vec![said(1), Entry::RuntimeExit, said(2), Entry::RuntimeExit], Places::new(vec![]));
    replay.kill();
    let mut connection = replay.connect(None).await.unwrap();
    assert!(next(&mut connection).await.expect("said").is_some());
    assert_eq!(next(&mut connection).await.expect("ended at once"), None);
    let mut restarted = replay.connect(None).await.unwrap();
    assert!(next(&mut restarted).await.expect("said").is_some());
    assert!(next(&mut restarted).await.is_err(), "one end is used once");
    replay.kill();
    assert_eq!(next(&mut restarted).await.expect("ended at once"), None);
    replay.finish();
}

/// A frame the engine sends while Codex waits to be ended departs from the
/// recording, which has Codex ending next.
#[tokio::test]
async fn a_frame_sent_before_the_scenario_ends_codex_differs() {
    let replay = Replay::killed_by_scenario(vec![Entry::RuntimeExit], Places::new(vec![]));
    let connection = replay.connect(None).await.unwrap();
    connection.outgoing.send(json!({"id": 1, "method": "thread/list", "params": {}}).to_string()).unwrap();
    let failure = tokio::time::timeout(Duration::from_secs(5), replay.failed()).await.expect("told");
    assert!(failure.starts_with("a frame before the scenario ended Codex"), "{failure}");
}

/// A frame the engine sent before the scenario ended Codex still differs when
/// the end comes before the replay looks again.
#[tokio::test]
async fn a_frame_sent_just_before_the_scenario_ends_codex_still_differs() {
    use crate::frames::FrameSink;

    let replay = Replay::killed_by_scenario(vec![Entry::RuntimeExit], Places::new(vec![]));
    let (frames, stand_in) = super::super::frames::stand_in();
    let told = Told { differed: replay.differed.clone(), moved: replay.moved.clone() };
    let ending = Ending { by_engine: false, kills: replay.kills.clone() };
    let playing = tokio::spawn(play(replay.cursor.clone(), replay.places.clone(), told, stand_in, ending));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(replay.stands(), "its recording is being played");
    frames.sink.send(json!({"id": 1, "method": "thread/list", "params": {}}).to_string().as_bytes()).await.unwrap();
    replay.kill();
    tokio::time::timeout(Duration::from_secs(5), playing).await.expect("the replay ends").unwrap();
    assert!(replay.failure().is_some_and(|f| f.starts_with("a frame before the scenario ended Codex")), "{:?}", replay.failure());
}
