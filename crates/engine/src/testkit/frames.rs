//! Stand-ins at the frame transport seam: a supplier that is no process, whose
//! frames a test or a recording supplies; and a tape of the frames a live
//! supplier exchanged, from which a recording is written.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chirality_engine_anchor::{Double, Stop, SupervisedChild};
use regex::Regex;
use serde_json::Value;
use tokio::sync::mpsc;

use super::transcript::{Entry, Places, Scrubber};
use crate::frames::{FrameError, FrameSink, FrameSource, Frames, Supplier};

/// The supplier's side of [`stand_in`]'s frames.
pub struct StandIn {
    /// The frames the adapter sent, until it closes the supplier's input.
    pub sent: mpsc::UnboundedReceiver<Vec<u8>>,
    /// The frames the supplier says; once dropped, its output has ended.
    pub says: mpsc::UnboundedSender<Vec<u8>>,
    /// The process that is none: it ends when told to, and on a Stop.
    pub process: Double,
    /// Its supervisor's handle, which says whether it has ended.
    pub supervised: Stop,
    /// How many frames it has said, and how many times the adapter has asked for the next.
    counts: Arc<(std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize)>,
    /// Where its recording stands, as [`play`] tells it.
    pub stands: Arc<Mutex<String>>,
}

/// A stand-in that goes away has exited, as a supplier does at the end of its input.
impl Drop for StandIn {
    fn drop(&mut self) {
        self.process.exit(0);
    }
}

impl StandIn {
    pub fn say(&self, frame: &Value) {
        self.counts.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _ = self.says.send(frame.to_string().into_bytes());
    }

    /// Returns once the adapter has taken every frame said and asked for the
    /// next (within a few seconds), and a moment more for what it took to be
    /// handed on: a call the supplier makes beside its frames, as over MCP,
    /// comes after what it said before it.
    pub async fn taken(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        for _ in 0..250 {
            if self.counts.1.load(SeqCst) > self.counts.0.load(SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    /// The adapter's next frame, within a few seconds; `None` once it has closed the supplier's input.
    pub async fn next(&mut self) -> Option<Value> {
        let frame = tokio::time::timeout(Duration::from_secs(5), self.sent.recv()).await.expect("a frame from the adapter")?;
        Some(serde_json::from_slice(&frame).expect("the adapter sends JSON"))
    }
}

/// Frames with no process behind them, and the supplier's side of them.
pub fn stand_in() -> (Frames, StandIn) {
    let (child, process) = SupervisedChild::double().expect("a double");
    let (sent_tx, sent) = mpsc::unbounded_channel();
    let (says, said) = mpsc::unbounded_channel();
    let supervised = child.stop_handle();
    let counts: Arc<(std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize)> = Arc::default();
    let frames = Frames { source: Box::new(Said(said, counts.clone())), sink: Arc::new(Sent(Mutex::new(Some(sent_tx)))), supplier: Supplier::new(child.stop_handle(), None) };
    (frames, StandIn { sent, says, process, supervised, counts, stands: Arc::new(Mutex::new("its recording has not begun".into())) })
}

struct Said(mpsc::UnboundedReceiver<Vec<u8>>, Arc<(std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize)>);

#[async_trait::async_trait]
impl FrameSource for Said {
    async fn next(&mut self) -> Result<Vec<u8>, FrameError> {
        self.1.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.0.recv().await.ok_or(FrameError::Ended)
    }
}

struct Sent(Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>);

#[async_trait::async_trait]
impl FrameSink for Sent {
    async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
        self.0.lock().unwrap().as_ref().and_then(|sent| sent.send(frame.to_vec()).ok()).ok_or(FrameError::Ended)
    }

    async fn close(&self) {
        self.0.lock().unwrap().take();
    }
}

// ---------- recording ----------

/// The frames a supplier and its adapter exchanged, in the order the adapter saw them.
#[derive(Default)]
pub struct Tape(Mutex<Vec<Entry>>);

impl Tape {
    fn note(&self, frame: &[u8], entry: impl FnOnce(String, Value) -> Entry) {
        let frame: Value = serde_json::from_slice(frame).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(frame).into_owned()));
        self.0.lock().unwrap().push(entry(label(&frame), frame));
    }

    /// The recording: scrubbed of the run's paths, ids and times.
    pub fn finish(&self, protocol: &str, version: &str, scenario: &str, places: Places) -> Vec<Entry> {
        let mut out = vec![Entry::TranscriptStart { protocol: protocol.into(), version: version.into(), scenario: scenario.into() }];
        out.extend(self.scrubbed(&mut Scrubber::new(places)));
        out
    }

    /// The frames noted, scrubbed by `scrubber`, which the sessions of one recording share.
    pub fn scrubbed(&self, scrubber: &mut Scrubber) -> Vec<Entry> {
        let scrub = |scrubber: &mut Scrubber, frame| without_process_ids(None, scrubber.scrub(frame));
        let entries = self.0.lock().unwrap().clone();
        entries
            .into_iter()
            .map(|entry| match entry {
                Entry::ExpectOutbound { label, frame } => Entry::ExpectOutbound { label, frame: scrub(scrubber, frame) },
                Entry::EmitInbound { label, frame } => Entry::EmitInbound { label, frame: scrub(scrubber, frame) },
                other => other,
            })
            .collect()
    }
}

/// `frame` without the supplier's process id: as a `pid`, and in the name of a socket it made.
pub(crate) fn without_process_ids(key: Option<&str>, frame: Value) -> Value {
    match frame {
        Value::Number(_) if key == Some("pid") => Value::from(0),
        Value::String(text) => Value::String(Regex::new(r"/\d+\.sock\b").unwrap().replace_all(&text, "/0.sock").into_owned()),
        Value::Array(items) => Value::Array(items.into_iter().map(|item| without_process_ids(None, item)).collect()),
        Value::Object(map) => Value::Object(map.into_iter().map(|(key, value)| (key.clone(), without_process_ids(Some(&key), value))).collect()),
        other => other,
    }
}

/// What a frame is, for a reader of the recording: its method, or its type and subtype.
fn label(frame: &Value) -> String {
    let text = |key: &str| frame.get(key).and_then(Value::as_str);
    match (text("method"), text("type"), text("subtype")) {
        (Some(method), _, _) => method.into(),
        (None, Some(kind), Some(subtype)) => format!("{kind}/{subtype}"),
        (None, Some(kind), None) => kind.into(),
        (None, None, _) => "response".into(),
    }
}

/// `frames`, with every frame that passes noted on `tape`.
pub fn taped(frames: Frames, tape: Arc<Tape>) -> Frames {
    let Frames { source, sink, supplier } = frames;
    Frames { source: Box::new(TapedSource(source, tape.clone())), sink: Arc::new(TapedSink(sink, tape)), supplier }
}

struct TapedSource(Box<dyn FrameSource>, Arc<Tape>);

#[async_trait::async_trait]
impl FrameSource for TapedSource {
    async fn next(&mut self) -> Result<Vec<u8>, FrameError> {
        let frame = self.0.next().await?;
        self.1.note(&frame, |label, frame| Entry::EmitInbound { label, frame });
        Ok(frame)
    }
}

struct TapedSink(Arc<dyn FrameSink>, Arc<Tape>);

#[async_trait::async_trait]
impl FrameSink for TapedSink {
    async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
        self.1.note(frame, |label, frame| Entry::ExpectOutbound { label, frame });
        self.0.send(frame).await
    }

    async fn close(&self) {
        self.0.close().await;
    }
}

/// Keeps the recording an isolated run left under `root` as `supplier`'s
/// `scenario`, with the installed executable's own path taken out.
pub fn keep(root: &std::path::Path, supplier: &str, scenario: &str, binary: &std::path::Path) {
    let recorded = std::fs::read_to_string(root.join(crate::harness::recorded_tests::RECORDING)).expect("the isolated run left its recording");
    let mut text = recorded;
    for path in [binary.canonicalize().unwrap(), binary.to_path_buf()] {
        text = text.replace(path.to_str().unwrap(), &format!("<{supplier}>"));
    }
    let home = std::env::var("HOME").unwrap_or_default();
    assert!(!text.contains(&home) && !text.contains("/Users/") && !text.contains("/var/folders/"), "a path of this machine is left in the recording");
    let path = super::transcript::fixture_of(supplier, scenario);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

// ---------- replaying ----------

/// Plays a recording as the supplier: each `expect_outbound` is the adapter's
/// next frame, and each `emit_inbound` is said once every frame before it was
/// sent. An id the adapter makes up anew each run (recorded as a placeholder)
/// stands for whatever the adapter sends in its place, there and afterwards.
/// Like the supplier, it waits for the adapter's next frame however long the
/// engine is busy elsewhere (another session's turns, in a run of several);
/// one never sent is told when the adapter closes its input. Returns what
/// differed, if anything did.
pub async fn play(entries: Vec<Entry>, places: Places, mut stand_in: StandIn) -> Result<(), String> {
    let ids = Ids::default();
    let mut plane = super::native_plane::Plane::default();
    let said: Vec<Value> = entries.iter().map(|entry| if let Entry::EmitInbound { frame, .. } = entry { frame.clone() } else { Value::Null }).collect();
    let total = entries.len();
    for (at, entry) in entries.into_iter().enumerate() {
        *stand_in.stands.lock().unwrap() = format!("entry {} of {total}: {}", at + 1, shown(&entry));
        match entry {
            Entry::TranscriptStart { .. } => {}
            Entry::RuntimeExit => return Ok(()),
            Entry::EmitInbound { frame, .. } => {
                let frame = places.map_strings(frame, &|places, text| places.to_real(&ids.to_actual(text)));
                plane.before(&frame).await?;
                stand_in.say(&frame);
                if super::native_plane::starts_call(&frame) {
                    stand_in.taken().await;
                }
                plane.after(&frame, &said[at + 1..]).await?;
            }
            Entry::ExpectOutbound { label, frame: expected } => {
                let Some(sent) = stand_in.sent.recv().await else {
                    return Err(format!("the adapter closed its supplier's input before sending {label}: {expected}"));
                };
                let actual: Value = serde_json::from_slice(&sent).map_err(|e| format!("the adapter sent no JSON for {label}: {e}"))?;
                plane.sent(&actual);
                let actual = places.map_strings(actual, &|places, text| places.to_placeholders(text));
                if !ids.same(&expected, &actual) {
                    return Err(format!("frame {label} differs\nexpected: {expected}\n  actual: {actual}"));
                }
            }
        }
    }
    // The recording is over: the supplier stays until the adapter closes its input.
    *stand_in.stands.lock().unwrap() = "its recording is over; it waits for its input to close".into();
    match stand_in.sent.recv().await {
        Some(extra) => Err(format!("an extra frame after the recording ended: {}", String::from_utf8_lossy(&extra))),
        None => Ok(()),
    }
}

/// A recorded entry as a run that waited in vain tells it: what is said or
/// awaited, and its frame (at most a few hundred characters of it).
pub fn shown(entry: &Entry) -> String {
    let (what, label, frame) = match entry {
        Entry::ExpectOutbound { label, frame } => ("waits for the adapter to send", label, frame),
        Entry::EmitInbound { label, frame } => ("says", label, frame),
        Entry::TranscriptStart { .. } => return "its start".into(),
        Entry::RuntimeExit => return "its exit".into(),
    };
    let frame = frame.to_string();
    let cut = frame.char_indices().nth(300).map_or(frame.len(), |(at, _)| at);
    format!("{what} {label}: {}{}", &frame[..cut], if cut < frame.len() { " …" } else { "" })
}

/// What each recorded placeholder id stands for in this run.
#[derive(Default)]
struct Ids(Mutex<HashMap<String, String>>);

const PLACEHOLDER: &str = r"00000000-0000-0000-0000-\d{12}";
const UUID: &str = r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";

impl Ids {
    fn to_actual(&self, text: &str) -> String {
        let ids = self.0.lock().unwrap();
        Regex::new(PLACEHOLDER).unwrap().replace_all(text, |found: &regex::Captures| ids.get(&found[0]).cloned().unwrap_or_else(|| found[0].to_string())).into_owned()
    }

    /// Whether `actual` is `expected`, a placeholder in `expected` standing
    /// for one id in `actual`: the id it first met, from then on.
    fn same(&self, expected: &Value, actual: &Value) -> bool {
        match (expected, actual) {
            (Value::String(expected), Value::String(actual)) => self.same_text(expected, actual),
            (Value::Array(expected), Value::Array(actual)) => expected.len() == actual.len() && expected.iter().zip(actual).all(|(e, a)| self.same(e, a)),
            (Value::Object(expected), Value::Object(actual)) => {
                expected.len() == actual.len() && expected.iter().all(|(key, e)| actual.get(key).is_some_and(|a| self.same(e, a)))
            }
            _ => expected == actual,
        }
    }

    fn same_text(&self, expected: &str, actual: &str) -> bool {
        let placeholders = Regex::new(PLACEHOLDER).unwrap();
        let pattern = placeholders.split(expected).map(regex::escape).collect::<Vec<_>>().join(&format!("({UUID})"));
        let Some(found) = Regex::new(&format!("^{pattern}$")).unwrap().captures(actual) else { return false };
        let mut ids = self.0.lock().unwrap();
        placeholders.find_iter(expected).zip(found.iter().skip(1)).all(|(placeholder, id)| {
            let id = id.map(|id| id.as_str()).unwrap_or_default();
            ids.entry(placeholder.as_str().to_string()).or_insert_with(|| id.to_string()) == id
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_placeholder_stands_for_the_id_it_first_met() {
        let ids = Ids::default();
        let (one, two) = ("00000000-0000-0000-0000-000000000001", "00000000-0000-0000-0000-000000000002");
        let (a, b) = ("4b1c9d2e-0f3a-4c5d-8e6f-7a8b9c0d1e2f", "9f8e7d6c-5b4a-4321-8fed-cba987654321");
        assert!(ids.same(&json!({"id": one, "items": [{"of": format!("turn {one}/{two}")}]}), &json!({"id": a, "items": [{"of": format!("turn {a}/{b}")}]})));
        assert!(ids.same(&json!(one), &json!(a)), "the same id again");
        assert!(!ids.same(&json!(one), &json!(b)), "another id in its place");
        assert!(!ids.same(&json!({"id": two}), &json!({"id": b, "more": 1})), "another key");
        assert!(!ids.same(&json!([two]), &json!([b, b])), "another length");
        assert!(!ids.same(&json!("plain"), &json!("other")));
        assert!(ids.same(&json!({"n": 1, "ok": true, "none": null}), &json!({"n": 1, "ok": true, "none": null})));
        assert_eq!(ids.to_actual(&format!("{one} {two} 00000000-0000-0000-0000-000000000003")), format!("{a} {b} 00000000-0000-0000-0000-000000000003"));
    }

    #[test]
    fn a_recording_keeps_no_process_id() {
        let frame = json!({"pid": 82118, "paths": [{"socket": "/tmp/socks/82118.sock"}], "n": 82118});
        assert_eq!(without_process_ids(None, frame), json!({"pid": 0, "paths": [{"socket": "/tmp/socks/0.sock"}], "n": 82118}));
    }

    /// A frame the adapter sends long after the one before is taken, as a
    /// supplier would; one it never sends is told once it closes the input.
    #[tokio::test(start_paused = true)]
    async fn a_frame_sent_late_is_taken_and_one_never_sent_is_told_at_close() {
        let entries = vec![Entry::ExpectOutbound { label: "user".into(), frame: json!({"type": "user"}) }];
        let (frames, supplier) = stand_in();
        let played = tokio::spawn(play(entries.clone(), Places::new(Vec::new()), supplier));
        tokio::time::sleep(Duration::from_secs(60)).await;
        frames.sink.send(br#"{"type": "user"}"#).await.unwrap();
        frames.sink.close().await;
        assert_eq!(played.await.unwrap(), Ok(()));
        let (frames, supplier) = stand_in();
        let played = tokio::spawn(play(entries, Places::new(Vec::new()), supplier));
        tokio::time::sleep(Duration::from_secs(60)).await;
        frames.sink.close().await;
        assert_eq!(played.await.unwrap(), Err(r#"the adapter closed its supplier's input before sending user: {"type":"user"}"#.into()));
    }

    #[test]
    fn a_frame_is_labelled_by_what_it_is() {
        assert_eq!(label(&json!({"method": "session/new", "id": 1})), "session/new");
        assert_eq!(label(&json!({"type": "system", "subtype": "init"})), "system/init");
        assert_eq!(label(&json!({"type": "user"})), "user");
        assert_eq!(label(&json!({"id": 1, "result": {}})), "response");
    }
}
