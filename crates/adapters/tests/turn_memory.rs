//! The allocation baseline of one recorded turn on one adapter: Claude Code's
//! `text_turn`, replayed at the frame transport seam, with every allocation
//! on every thread counted by a global allocator. Peak and retained bytes are
//! printed (`--nocapture`) for the record; the checks are that the turn
//! completes, the measure sees it, and nothing it made is kept.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use chirality_engine_core::api::*;
use chirality_engine_adapters::frames::{FrameError, FrameSink, FrameSource, Frames, Supplier};
use chirality_engine_adapters::harness::{Selections, claude};
use chirality_engine_adapters::harness::native_store::detached;
use chirality_engine_adapters::harness::output::{Live, Replies, TurnOutput};
use chirality_engine_anchor::SupervisedChild;
use serde_json::Value;
use tokio::sync::mpsc;

struct Counting;

static LIVE: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);

// SAFETY: every call is passed to `System` unchanged; the counters only observe sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's layout is passed through as `GlobalAlloc::alloc` requires.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE.fetch_add(layout.size() as isize, SeqCst) + layout.size() as isize;
            PEAK.fetch_max(live, SeqCst);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `alloc` above with this layout.
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size() as isize, SeqCst);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const SESSION: &str = "00000000-0000-0000-0000-000000000002";
const REQUEST: &str = "00000000-0000-0000-0000-000000000001";
const PROMPT: &str = "00000000-0000-0000-0000-000000000003";

struct Said(mpsc::UnboundedReceiver<Vec<u8>>);

#[async_trait::async_trait]
impl FrameSource for Said {
    async fn next(&mut self) -> std::result::Result<Vec<u8>, FrameError> {
        self.0.recv().await.ok_or(FrameError::Ended)
    }
}

struct Sent(Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>);

#[async_trait::async_trait]
impl FrameSink for Sent {
    async fn send(&self, frame: &[u8]) -> std::result::Result<(), FrameError> {
        self.0.lock().unwrap().as_ref().and_then(|sent| sent.send(frame.to_vec()).ok()).ok_or(FrameError::Ended)
    }

    async fn close(&self) {
        self.0.lock().unwrap().take();
    }
}

/// Plays the recording's supplier side: answers each frame the adapter sends
/// with the frames recorded after it, the recording's ids replaced by the
/// adapter's own.
async fn supply(script: Vec<(bool, String)>, mut sent: mpsc::UnboundedReceiver<Vec<u8>>, says: mpsc::UnboundedSender<Vec<u8>>) {
    let (mut request, mut prompt) = (String::new(), String::new());
    for (outbound, frame) in script {
        if outbound {
            let Some(bytes) = sent.recv().await else { return };
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            if let Some(id) = value["request_id"].as_str() {
                request = id.to_owned();
            }
            if let Some(id) = value["uuid"].as_str() {
                prompt = id.to_owned();
            }
        } else {
            let frame = frame.replace(REQUEST, &request).replace(PROMPT, &prompt);
            if says.send(frame.into_bytes()).is_err() {
                return;
            }
        }
    }
    while sent.recv().await.is_some() {}
}

fn recording() -> Vec<(bool, String)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/fixtures/claude/text_turn.ndjson")).unwrap();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|entry| entry["type"] != "transcript_start")
        .map(|entry| (entry["type"] == "expect_outbound", entry["frame"].to_string()))
        .collect()
}

/// The turn, from reading its recording to its session's close, all made and dropped here.
async fn one_turn() {
    let script = recording();
    let message = Message { text: "STUB[hello] go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let (observed, store) = detached();
    let (child, process) = SupervisedChild::double().unwrap();
    let (sent_tx, sent) = mpsc::unbounded_channel();
    let (says, said) = mpsc::unbounded_channel();
    let frames = Frames { source: Box::new(Said(said)), sink: Arc::new(Sent(Mutex::new(Some(sent_tx)))), supplier: Supplier::new(child.stop_handle(), None) };
    let supplier = tokio::spawn(supply(script, sent, says));
    let session = claude::over(frames, SESSION.into(), Vec::new(), true, None, &[], ToolPolicy::Standard).await.unwrap();
    let thread = ThreadId(format!("{}:{SESSION}", Harness::ClaudeCode.prefix()));
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let out = TurnOutput::begin(store.clone(), live.clone(), Arc::new(Replies::default()), thread, message).unwrap();
    let state = session.prompt("STUB[hello] go".into(), Selections::new(), out).await.unwrap();
    assert_eq!(state, TurnState::Completed);
    let turn = live.lock().unwrap().turns.pop().unwrap();
    assert!(turn.items.iter().any(|i| matches!(&i.body, ItemBody::AgentMessage { text, .. } if text == "Hello from the stub.")), "{turn:?}");
    session.close().await;
    process.exit(0);
    let _ = supplier.await;
    drop((session, store, observed, child, live, turn));
}

/// Live bytes once they stop changing: a finished task's last few bytes go
/// when the runtime next looks at it.
async fn settled() -> isize {
    let mut last = LIVE.load(SeqCst);
    let mut steady = 0;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let now = LIVE.load(SeqCst);
        steady = if now == last { steady + 1 } else { 0 };
        last = now;
        if steady == 5 {
            break;
        }
    }
    last
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_recorded_claude_code_turn_is_counted() {
    // Once unmeasured, so one-time runtime state is not counted.
    one_turn().await;
    let before = settled().await;
    PEAK.store(before, SeqCst);
    one_turn().await;
    let peak = PEAK.load(SeqCst) - before;
    // The supplier's supervisor thread lets go of what it holds once it has seen the exit.
    let retained = settled().await - before;
    println!("one recorded Claude Code turn (text_turn): peak {peak} bytes, retained after close {retained} bytes");
    assert!(peak > 0, "the turn's allocations are counted");
    assert_eq!(retained, 0, "nothing the turn made is kept");
}
