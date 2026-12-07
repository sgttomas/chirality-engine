use serde_json::json;

use super::*;

fn out(method: &str, id: u64) -> Entry {
    Entry::ExpectOutbound { label: method.into(), frame: json!({"id": id, "method": method, "params": {"threadId": "t"}}) }
}

/// Plays `expected`, sending `sent` (methods, with ids in sending order); the failure, if any.
async fn play_out(expected: Vec<Entry>, sent: &[&str]) -> Option<String> {
    let replay = Replay::new(expected, Places::new(vec![]));
    let connection = replay.connect(None).await.unwrap();
    for (id, method) in sent.iter().enumerate() {
        let _ = connection.outgoing.send(json!({"id": id + 1, "method": method, "params": {"threadId": "t"}}).to_string());
    }
    for _ in 0..50 {
        if replay.failure().is_some() || replay.cursor.lock().unwrap().at == sent.len() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    replay.failure()
}

#[tokio::test]
async fn only_a_read_of_history_comes_out_of_its_place() {
    assert!(play_out(vec![out("thread/turns/list", 1), out("turn/start", 2)], &["turn/start", "thread/turns/list"]).await.is_none());
    assert!(play_out(vec![out("turn/start", 1), out("thread/turns/list", 2)], &["thread/turns/list", "turn/start"]).await.is_none());
    let reversed = play_out(vec![out("turn/interrupt", 1), out("turn/steer", 2)], &["turn/steer", "turn/interrupt"]).await;
    assert!(reversed.is_some_and(|f| f.contains("turn/interrupt")));
}

fn answer(method: &str, id: u64) -> Entry {
    Entry::EmitInbound { label: method.into(), frame: json!({"id": id, "result": {"of": method}}) }
}

/// What a restarted Codex is sent: the engine's listing of its threads,
/// and the person's next request, from two tasks. Recorded in one order
/// and sent in the other, each is taken, and answered with its own id.
#[tokio::test]
async fn the_listing_of_threads_and_a_request_come_in_either_order_and_each_has_its_answer() {
    let recorded = vec![out("thread/list", 2), out("thread/resume", 3), answer("thread/list", 2), answer("thread/resume", 3)];
    let replay = Replay::new(recorded, Places::new(vec![]));
    let mut connection = replay.connect(None).await.unwrap();
    for (id, method) in [(7, "thread/resume"), (8, "thread/list")] {
        connection.outgoing.send(json!({"id": id, "method": method, "params": {"threadId": "t"}}).to_string()).unwrap();
    }
    for answered in [json!({"id": 8, "result": {"of": "thread/list"}}), json!({"id": 7, "result": {"of": "thread/resume"}})] {
        let line = tokio::time::timeout(Duration::from_secs(5), connection.incoming.recv()).await.expect("an answer").expect("the connection is open");
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), answered);
    }
    assert_eq!(replay.failure(), None);
    replay.finish();
}

/// A frame the recording does not have next is told the moment it is
/// sent, and to one who asks afterwards; until then nothing is.
#[tokio::test]
async fn what_differed_is_told_as_soon_as_it_does_and_where_the_recording_stands() {
    let replay = Replay::new(vec![out("turn/start", 1), out("turn/interrupt", 2)], Places::new(vec![]));
    assert_eq!(replay.stands(), "its recording waits for the engine to send turn/start");
    let connection = replay.connect(None).await.unwrap();
    let send = |id: u64, method: &str| connection.outgoing.send(json!({"id": id, "method": method, "params": {"threadId": "t"}}).to_string()).unwrap();
    send(1, "turn/start");
    taken(&replay, 1).await;
    assert_eq!(replay.stands(), "its recording waits for the engine to send turn/interrupt");
    assert!(tokio::time::timeout(Duration::from_millis(50), replay.failed()).await.is_err(), "nothing has differed");
    let waiting = tokio::spawn({
        let replay = replay.clone();
        async move { replay.failed().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    send(2, "turn/steer");
    let told = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("told at once").unwrap();
    assert!(told.starts_with("frame turn/interrupt differs"), "{told}");
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), replay.failed()).await.expect("told again"), told);

    let whole = Replay::new(vec![out("turn/start", 1)], Places::new(vec![]));
    let connection = whole.connect(None).await.unwrap();
    connection.outgoing.send(json!({"id": 1, "method": "turn/start", "params": {"threadId": "t"}}).to_string()).unwrap();
    taken(&whole, 1).await;
    assert_eq!(whole.stands(), "its recording is over");
}

/// A wait for the recording to reach a frame returns only once every frame before it is sent,
/// though the frame it waits for is like one before; it ends at once if the run differs.
#[tokio::test]
async fn a_wait_for_a_frame_ends_once_the_engine_has_sent_all_before_it() {
    let listing = |id: u64| Entry::ExpectOutbound { label: "thread/list".into(), frame: json!({"id": id, "method": "thread/list", "params": {"threadId": "t"}}) };
    let replay = Replay::new(vec![listing(1), out("thread/read", 2), listing(3)], Places::new(vec![]));
    let connection = replay.connect(None).await.unwrap();
    let send = |id: u64, method: &str| connection.outgoing.send(json!({"id": id, "method": method, "params": {"threadId": "t"}}).to_string()).unwrap();
    let like = json!({"method": "thread/list", "params": {"threadId": "t"}});
    let reached = || tokio::time::timeout(Duration::from_millis(100), replay.reached(2, &like));
    assert!(reached().await.is_err(), "nothing is sent");
    send(1, "thread/list");
    assert!(reached().await.is_err(), "the read is not sent");
    send(2, "thread/read");
    assert!(reached().await.is_ok());
    let other = Replay::new(vec![listing(1), out("thread/read", 2), listing(3)], Places::new(vec![]));
    let connection = other.connect(None).await.unwrap();
    connection.outgoing.send(json!({"id": 1, "method": "turn/start", "params": {}}).to_string()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), other.reached(2, &like)).await.expect("a run that differed waits for nothing");
}

/// A wait primed before Codex is recorded ending is told when the recording moves past it.
#[tokio::test]
async fn a_wait_is_told_when_codex_is_recorded_ending() {
    let replay = Replay::new(vec![Entry::RuntimeExit, out("initialize", 1)], Places::new(vec![]));
    let waiting = tokio::spawn({
        let replay = replay.clone();
        async move { replay.reached(1, &json!({"method": "initialize", "params": {"threadId": "t"}})).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let _connection = replay.connect(None).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("told at once").unwrap();
}

/// When a wait for the frame after one Codex says returns, what Codex said is already there to
/// be read: a large frame, read with no wait the moment the wait returns, by a waiter on a
/// thread of its own, which runs the moment it is told rather than after the replay yields.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_returns_after_what_codex_said_before_it() {
    let large = Entry::EmitInbound { label: "warning".into(), frame: json!({"method": "warning", "params": {"message": "x".repeat(1 << 20)}}) };
    for _ in 0..12 {
        let replay = Replay::new(vec![large.clone(), out("initialize", 1)], Places::new(vec![]));
        let (mut frames, stand_in) = super::super::frames::stand_in();
        let waiting = std::thread::spawn({
            let replay = replay.clone();
            move || {
                tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(async {
                    replay.reached(1, &json!({"method": "initialize", "params": {"threadId": "t"}})).await;
                    tokio::time::timeout(Duration::ZERO, frames.source.next()).await.is_ok_and(|f| f.is_ok())
                })
            }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let told = Told { differed: replay.differed.clone(), moved: replay.moved.clone() };
        tokio::spawn(play(replay.cursor.clone(), replay.places.clone(), told, stand_in, Ending::default()));
        let said = tokio::time::timeout(Duration::from_secs(5), tokio::task::spawn_blocking(move || waiting.join().unwrap())).await.expect("reached").unwrap();
        assert!(said, "what Codex said is not there yet");
    }
}

/// Returns once the recording has taken its first `entries` entries.
async fn taken(replay: &Replay, entries: usize) {
    for _ in 0..500 {
        if replay.cursor.lock().unwrap().at == entries {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the recording took its first {entries} entries");
}
