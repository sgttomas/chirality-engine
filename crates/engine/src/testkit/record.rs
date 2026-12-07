//! Recording and replaying transcripts through the engine's own client.
//!
//! The recorder taps every frame the production client sends and receives
//! while it drives the real Codex. The replay connector stands in for the
//! Codex process: it checks each frame the engine sends against the next
//! `expect_outbound`, in order, and plays each `emit_inbound` back once every
//! frame before it was sent. A read the engine sends (of a thread's history,
//! or of the threads Codex has) may come a little out of its place, before or
//! after another request (tasks running at once send in either order);
//! nothing else may. A request's id is not compared, and Codex's answer goes
//! back with the id it was sent with.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{Notify, Semaphore, mpsc};

use super::transcript::{Entry, Places, Scrubber, VERSION, same};
use crate::rpc::{Direction, Tap};
use crate::transport::{ConnectFuture, Connection, Connector};

// ---------- recording ----------

#[derive(Default)]
struct Log {
    entries: Vec<Entry>,
    /// Methods of requests by id, each way, to label their answers.
    sent: HashMap<String, String>,
    received: HashMap<String, String>,
}

pub struct Recorder {
    log: Arc<Mutex<Log>>,
    stopping: Arc<AtomicBool>,
}

impl Recorder {
    pub fn new() -> Recorder {
        Recorder { log: Arc::default(), stopping: Arc::default() }
    }

    pub fn tap(&self) -> Tap {
        let log = self.log.clone();
        let stopping = self.stopping.clone();
        Arc::new(move |direction, line| {
            if stopping.load(Ordering::SeqCst) {
                return;
            }
            let Ok(frame) = serde_json::from_str::<Value>(line) else { return };
            let mut log = log.lock().unwrap();
            let id = frame.get("id").filter(|v| !v.is_null()).map(Value::to_string);
            let method = frame.get("method").and_then(Value::as_str).map(str::to_string);
            let label = match (&method, &id, direction) {
                (Some(m), Some(id), Direction::Out) => {
                    log.sent.insert(id.clone(), m.clone());
                    m.clone()
                }
                (Some(m), Some(id), Direction::In) => {
                    log.received.insert(id.clone(), m.clone());
                    m.clone()
                }
                (Some(m), None, _) => m.clone(),
                (None, Some(id), Direction::Out) => log.received.get(id).cloned().unwrap_or_default(),
                (None, Some(id), Direction::In) => log.sent.get(id).cloned().unwrap_or_default(),
                (None, None, _) => String::new(),
            };
            log.entries.push(match direction {
                Direction::Out => Entry::ExpectOutbound { label, frame },
                Direction::In => Entry::EmitInbound { label, frame },
            });
        })
    }

    /// Wraps a connector so a Codex that ends is recorded as `runtime_exit`.
    pub fn connector(&self, inner: Arc<dyn Connector>) -> Arc<dyn Connector> {
        Arc::new(RecordingConnector { inner, log: self.log.clone(), stopping: self.stopping.clone() })
    }

    /// Stops recording; what follows (the engine shutting Codex down) is not part of the scenario.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
    }

    /// The scrubbed transcript.
    pub fn finish(&self, scenario: &str, places: Places) -> Vec<Entry> {
        let log = self.log.lock().unwrap();
        let mut scrubber = Scrubber::new(places);
        let mut out = vec![Entry::TranscriptStart { protocol: "codex.app-server".into(), version: VERSION.into(), scenario: scenario.into() }];
        for entry in &log.entries {
            out.push(match entry.clone() {
                Entry::ExpectOutbound { label, frame } => Entry::ExpectOutbound { label, frame: scrubber.scrub(frame) },
                Entry::EmitInbound { label, frame } => Entry::EmitInbound { label, frame: scrubber.scrub(frame) },
                other => other,
            });
        }
        out
    }
}

struct RecordingConnector {
    inner: Arc<dyn Connector>,
    log: Arc<Mutex<Log>>,
    stopping: Arc<AtomicBool>,
}

impl Connector for RecordingConnector {
    fn prepare(&self) -> crate::transport::PrepareFuture {
        self.inner.prepare()
    }

    fn connect(&self, prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        let (inner, log, stopping) = (self.inner.clone(), self.log.clone(), self.stopping.clone());
        Box::pin(async move {
            let Connection { outgoing, mut incoming, stopper, ended } = inner.connect(prepared).await?;
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(async move {
                while let Some(line) = incoming.recv().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
                if !stopping.load(Ordering::SeqCst) {
                    log.lock().unwrap().entries.push(Entry::RuntimeExit);
                }
            });
            Ok(Connection { outgoing, incoming: rx, stopper, ended })
        })
    }
}

// ---------- replaying ----------

/// How far ahead of the next expected frame a request the engine sends may be found: tasks that
/// run at once (a report's or a read's look at history, a delivery's turn) send in either order.
const LOOKAHEAD: usize = 24;

/// The requests that may come out of their place: the engine's reads, which change nothing. One
/// of a thread's history is made by a report or a delivery; the threads Codex has are listed by
/// the task that started Codex, once it runs, while the person's next request goes out in
/// another. Nothing else passes another frame, so what the person causes keeps its order.
const READS: [&str; 3] = ["thread/turns/list", "thread/read", "thread/list"];

struct Cursor {
    entries: Vec<Entry>,
    /// The first entry not yet played or matched.
    at: usize,
    /// Expected frames after `at` already matched.
    matched: HashSet<usize>,
    failure: Option<String>,
}

impl Cursor {
    /// Moves past the frames already matched; whether there were any.
    fn skip_matched(&mut self) -> bool {
        let from = self.at;
        while self.matched.remove(&self.at) {
            self.at += 1;
        }
        self.at != from
    }
}

pub struct Replay {
    cursor: Arc<Mutex<Cursor>>,
    places: Places,
    /// Told when the run first departs from the recording.
    differed: Arc<Notify>,
    /// Told each time the recording moves on, or differs.
    moved: Arc<Notify>,
    /// At a `runtime_exit`, Codex ends once the engine closes its input, as
    /// it does when the engine shuts down, rather than ending by itself.
    ended_by_engine: bool,
    /// When set, Codex ends at a `runtime_exit` only once the scenario has
    /// ended it ([`Replay::kill`]), as it did live; one permit per end.
    kills: Option<Arc<Semaphore>>,
}

impl Replay {
    pub fn new(entries: Vec<Entry>, places: Places) -> Arc<Replay> {
        Replay::ending(entries, places, false)
    }

    /// [`Replay::new`]; with `ended_by_engine`, Codex is recorded ending at
    /// each `runtime_exit` because the engine shut down.
    pub fn ending(entries: Vec<Entry>, places: Places, ended_by_engine: bool) -> Arc<Replay> {
        let entries = entries.into_iter().filter(|e| !matches!(e, Entry::TranscriptStart { .. })).collect();
        Arc::new(Replay { cursor: Arc::new(Mutex::new(Cursor { entries, at: 0, matched: HashSet::new(), failure: None })), places, differed: Arc::default(), moved: Arc::default(), ended_by_engine, kills: None })
    }

    /// [`Replay::new`], with Codex ending at each `runtime_exit` only once
    /// [`Replay::kill`] has been called for it, so the engine has done all it
    /// did live before the scenario ended Codex.
    pub fn killed_by_scenario(entries: Vec<Entry>, places: Places) -> Arc<Replay> {
        let mut replay = Arc::into_inner(Replay::new(entries, places)).expect("a new replay is not shared");
        replay.kills = Some(Arc::new(Semaphore::new(0)));
        Arc::new(replay)
    }

    /// Ends Codex at the recording's next `runtime_exit`, now or once it gets there.
    pub fn kill(&self) {
        if let Some(kills) = &self.kills {
            kills.add_permits(1);
        }
    }

    pub fn failure(&self) -> Option<String> {
        self.cursor.lock().unwrap().failure.clone()
    }

    /// What differed, as soon as something has. The connection is held from
    /// then on, so a call the engine is waiting on may never be answered.
    pub async fn failed(&self) -> String {
        loop {
            let told = self.differed.notified();
            if let Some(failure) = self.failure() {
                return failure;
            }
            told.await;
        }
    }

    /// Returns once the recording stands at its `nth` (from 1) expected frame that is `frame`
    /// whatever its id, every frame before it played or matched, or once the run has differed.
    pub async fn reached(&self, nth: usize, frame: &Value) {
        let target = {
            let cursor = self.cursor.lock().unwrap();
            let mut found = cursor.entries.iter().enumerate().filter(|(_, e)| matches!(e, Entry::ExpectOutbound { frame: f, .. } if same(&without_id(f), &without_id(frame))));
            nth.checked_sub(1).and_then(|i| found.nth(i)).map(|(n, _)| n).unwrap_or_else(|| panic!("the recording has no frame {nth} like {frame}"))
        };
        loop {
            let told = self.moved.notified();
            {
                let cursor = self.cursor.lock().unwrap();
                if cursor.failure.is_some() || cursor.at >= target {
                    return;
                }
            }
            told.await;
        }
    }

    /// Where the recording stands: the frame it waits for the engine to send, if it waits for one.
    pub fn stands(&self) -> String {
        let cursor = self.cursor.lock().unwrap();
        match cursor.entries.get(cursor.at) {
            Some(Entry::ExpectOutbound { label, .. }) => format!("its recording waits for the engine to send {label}"),
            Some(_) => "its recording is being played".into(),
            None => "its recording is over".into(),
        }
    }

    /// Fails unless every expected frame was sent and none differed.
    pub fn finish(&self) {
        let cursor = self.cursor.lock().unwrap();
        if let Some(failure) = &cursor.failure {
            panic!("replay: {failure}");
        }
        let left: Vec<&str> = cursor.entries[cursor.at..]
            .iter()
            .enumerate()
            .filter(|(n, _)| !cursor.matched.contains(&(cursor.at + n)))
            .filter_map(|(_, e)| match e {
                Entry::ExpectOutbound { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert!(left.is_empty(), "replay: the engine never sent {left:?}");
    }
}

/// A request the engine sends (not an answer to Codex, not a notification).
fn is_request(frame: &Value) -> bool {
    frame.get("method").is_some() && frame.get("id").is_some_and(|id| !id.is_null())
}

fn is_read(frame: &Value) -> bool {
    is_request(frame) && frame["method"].as_str().is_some_and(|m| READS.contains(&m))
}

/// The frame without its id.
fn without_id(frame: &Value) -> Value {
    let mut frame = frame.clone();
    if let Some(map) = frame.as_object_mut() {
        map.remove("id");
    }
    frame
}

/// Whether `actual` is the expected frame: the engine's requests whatever their ids (which depend on
/// the order it sent them in), anything else exactly.
fn matches(expected: &Value, actual: &Value) -> bool {
    if is_request(expected) && is_request(actual) { same(&without_id(expected), &without_id(actual)) } else { same(expected, actual) }
}

impl Connector for Replay {
    fn connect(&self, _prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        let (cursor, places, differed, moved) = (self.cursor.clone(), self.places.clone(), self.differed.clone(), self.moved.clone());
        let ending = Ending { by_engine: self.ended_by_engine, kills: self.kills.clone() };
        Box::pin(async move {
            // The recording stands where Codex's process would: at the frame transport seam.
            let (frames, stand_in) = super::frames::stand_in();
            tokio::spawn(play(cursor, places, Told { differed, moved }, stand_in, ending));
            Ok(Connection::over(frames))
        })
    }
}

/// How Codex ends at a `runtime_exit`.
#[derive(Default)]
struct Ending {
    /// Once the engine closes its input.
    by_engine: bool,
    /// Once the scenario has ended it.
    kills: Option<Arc<Semaphore>>,
}

/// Who is told when the recording differs, and when it moves on.
struct Told {
    differed: Arc<Notify>,
    moved: Arc<Notify>,
}

async fn play(cursor: Arc<Mutex<Cursor>>, places: Places, told: Told, mut stand_in: super::frames::StandIn, ending: Ending) {
    let fail = |message: String| {
        cursor.lock().unwrap().failure.get_or_insert(message);
        told.differed.notify_waiters();
        told.moved.notify_waiters();
    };
    // The id each recorded request of the engine's was sent with, for Codex's answer.
    let mut ids: HashMap<String, Value> = HashMap::new();
    loop {
        let entry = {
            let mut c = cursor.lock().unwrap();
            if c.failure.is_some() {
                return;
            }
            if c.skip_matched() {
                told.moved.notify_waiters();
            }
            c.entries.get(c.at).cloned()
        };
        // Moves past the entry once it is played, telling whoever waits on the recording.
        let advance = || {
            cursor.lock().unwrap().at += 1;
            told.moved.notify_waiters();
        };
        match entry {
            None => {
                // The transcript is over; anything more the engine sends is extra.
                if let Some(line) = stand_in.sent.recv().await {
                    fail(format!("an extra frame after the transcript ended: {}", String::from_utf8_lossy(&line)));
                }
                return;
            }
            Some(Entry::EmitInbound { mut frame, .. }) => {
                if frame.get("method").is_none()
                    && let Some(id) = frame.get("id").map(Value::to_string)
                    && let Some(sent) = ids.remove(&id)
                {
                    frame["id"] = sent;
                }
                let frame = places.map_strings(frame, &|p, s| p.to_real(s));
                stand_in.say(&frame);
                advance();
            }
            Some(Entry::RuntimeExit) => {
                if let Some(kills) = &ending.kills {
                    // A frame already sent is taken first, though the scenario has ended Codex since.
                    tokio::select! {
                        biased;
                        sent = stand_in.sent.recv() => {
                            if let Some(line) = sent {
                                fail(format!("a frame before the scenario ended Codex: {}", String::from_utf8_lossy(&line)));
                            }
                            return;
                        }
                        permit = kills.acquire() => permit.expect("the kills are never closed").forget(),
                    }
                }
                advance();
                if ending.by_engine && let Some(line) = stand_in.sent.recv().await {
                    fail(format!("a frame after Codex was recorded ending: {}", String::from_utf8_lossy(&line)));
                }
                return;
            }
            Some(Entry::ExpectOutbound { label, frame: expected }) => match tokio::time::timeout(Duration::from_secs(15), stand_in.sent.recv()).await {
                Ok(Some(line)) => {
                    let actual: Value = serde_json::from_slice(&line).unwrap_or(Value::Null);
                    let actual = places.map_strings(actual, &|p, s| p.to_placeholders(s));
                    let found = {
                        let mut c = cursor.lock().unwrap();
                        let at = c.at;
                        let end = (at + LOOKAHEAD).min(c.entries.len());
                        // Found later than its place only if it, or every frame it passes, is a read.
                        let passes_reads = |n: usize| {
                            (at..n).all(|k| c.matched.contains(&k) || !matches!(&c.entries[k], Entry::ExpectOutbound { frame, .. } if !is_read(frame)))
                        };
                        let found = (at..end).find(|n| {
                            !c.matched.contains(n)
                                && matches!(&c.entries[*n], Entry::ExpectOutbound { frame, .. } if matches(frame, &actual))
                                && (*n == at || is_read(&actual) || passes_reads(*n))
                        });
                        if let Some(n) = found {
                            c.matched.insert(n);
                            if let Entry::ExpectOutbound { frame, .. } = &c.entries[n]
                                && let (Some(recorded), Some(sent)) = (frame.get("id"), actual.get("id"))
                                && is_request(frame)
                            {
                                ids.insert(recorded.to_string(), sent.clone());
                            }
                        }
                        found
                    };
                    if found.is_none() {
                        fail(format!("frame {label} differs\nexpected: {expected}\n  actual: {actual}"));
                        // Codex is not to seem to die: hold the connection until the engine ends.
                        while stand_in.sent.recv().await.is_some() {}
                        return;
                    }
                }
                Ok(None) => return,
                Err(_) => {
                    fail(format!("the engine did not send {label}: {expected}"));
                    return;
                }
            },
            Some(Entry::TranscriptStart { .. }) => advance(),
        }
    }
}

#[cfg(test)]
#[path = "record_kill.rs"]
mod kill_tests;

#[cfg(test)]
mod tests {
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
}
