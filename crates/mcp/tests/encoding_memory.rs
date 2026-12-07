//! The endpoint's encoding, measured: a counting global allocator sees every
//! allocation on every thread (the runtime's workers serve the endpoint, the
//! test's own thread drives the client), and the peak a maximum-size request
//! and response add must stay within [`Limits::request_reservation`].
//!
//! The workload runs once unmeasured first, so one-time runtime state is not
//! counted. Then everything it uses (the bridges, requests, response buffers
//! and the handler's answers) is made and dropped inside the measured window,
//! and the signed difference in live bytes across the window must be zero.
//! A peak is taken from each request's start, so what the test made before it
//! is not the endpoint's. Run with `--nocapture` to print the figures.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use chirality_engine_core::api::*;
use chirality_engine_mcp::{Attribution, Bridge, Endpoint, Limits};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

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

/// Bytes live now, and the most live since the last [`reset`].
fn reset() -> isize {
    let live = LIVE.load(SeqCst);
    PEAK.store(live, SeqCst);
    live
}

fn peak_since(base: isize) -> usize {
    (PEAK.load(SeqCst) - base).max(0) as usize
}

/// A request already written out, and a buffer its response is read into.
struct Exchange {
    request: Vec<u8>,
    response: Vec<u8>,
}

impl Exchange {
    /// A call whose arguments are `{"a":"…"}` of exactly `argument_bytes`.
    fn call(ep: &Endpoint, id: usize, argument_bytes: usize) -> Self {
        let arguments = format!(r#"{{"a":"{}"}}"#, "x".repeat(argument_bytes - 8));
        assert_eq!(arguments.len(), argument_bytes);
        Self::with(ep, id, &arguments)
    }

    fn with(ep: &Endpoint, id: usize, arguments: &str) -> Self {
        let url = ep.servers()[0].url().strip_prefix("http://").unwrap();
        let (host, path) = url.split_at(url.find('/').unwrap());
        let body = format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"check","arguments":{arguments}}}}}"#);
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            ep.authorization(),
            body.len()
        );
        Self { request: [head.into_bytes(), body.into_bytes()].concat(), response: vec![0; 10 * 1024 * 1024] }
    }

    /// Sends the request and reads the whole response; the status and the body's length.
    async fn run(&mut self, addr: &str) -> (u16, usize) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(&self.request).await.unwrap();
        let mut read = 0;
        loop {
            let n = stream.read(&mut self.response[read..]).await.unwrap();
            if n == 0 {
                break;
            }
            read += n;
        }
        let text = &self.response[..read];
        let status = std::str::from_utf8(&text[9..12]).unwrap().parse().unwrap();
        let body = text.windows(4).position(|w| w == b"\r\n\r\n").map_or(0, |at| read - at - 4);
        (status, body)
    }
}

fn address(ep: &Endpoint) -> String {
    let url = ep.servers()[0].url().strip_prefix("http://").unwrap();
    url[..url.find('/').unwrap()].to_owned()
}

fn namespace() -> ToolNamespace {
    ToolNamespace {
        name: "measure".into(),
        description: "Measured.".into(),
        tools: vec![AppTool { name: "check".into(), description: "Check.".into(), input_schema: json!({"type":"object"}), approval: ToolApproval::Ask }],
    }
}

/// A bridge whose handler answers each call with the next prepared text.
async fn bridge(limits: Limits, answers: Arc<Mutex<Vec<String>>>) -> Bridge {
    Bridge::start_raw(&[namespace()], Attribution::SessionBound, limits, move |_| {
        let text = answers.lock().unwrap().pop().expect("a prepared answer");
        async move { ToolOutput { success: true, content: vec![ToolContent::Text(text)] } }
    })
    .await
    .unwrap()
}

/// The longest text whose encoded response is within `limits.response_bytes`.
fn largest_answer(limits: &Limits) -> String {
    "y".repeat(limits.response_bytes - 128)
}

fn lease(bridge: &Bridge) -> chirality_engine_mcp::TurnLease {
    bridge.begin(ThreadId("t".into()), TurnId("1".into()), ProjectId("p".into())).unwrap()
}

/// What one run of the workload measured, in bytes.
struct Figures {
    single: usize,
    concurrent: usize,
    hosted: usize,
}

/// Maximum calls one at a time and four at once on a raw bridge, then an
/// 800 KB array with a duplicate key through `Bridge::start`'s handler.
async fn workload(limits: Limits) -> Figures {
    let calls = 8;
    let answers = Arc::new(Mutex::new((0..calls + 4).map(|_| largest_answer(&limits)).collect::<Vec<_>>()));
    let bridge = bridge(limits, answers.clone()).await;
    let ep = bridge.endpoint().clone();
    let addr = address(&ep);
    let turn = lease(&bridge);
    let mut exchanges: Vec<_> = (0..calls).map(|id| Exchange::call(&ep, id, limits.argument_bytes)).collect();
    let mut single = 0;
    for exchange in &mut exchanges {
        let base = reset();
        let (status, body) = exchange.run(&addr).await;
        assert_eq!(status, 200);
        assert!(body > limits.response_bytes - 256 && body <= limits.response_bytes, "a maximum-size response: {body}");
        single = single.max(peak_since(base));
    }
    let mut together: Vec<_> = (0..4).map(|id| Exchange::call(&ep, 100 + id, limits.argument_bytes)).collect();
    let base = reset();
    for (status, _) in futures_util::future::join_all(together.iter_mut().map(|e| e.run(&addr))).await {
        assert_eq!(status, 200);
    }
    let concurrent = peak_since(base);
    drop(turn);
    bridge.close().await;
    drop((bridge, ep, answers, exchanges, together));

    // The hosted path: the handler gets the exact text, and nothing parses it on the way.
    let numbers = vec!["1"; 400_000].join(",");
    let arguments = Arc::new(format!(r#"{{"a":[{numbers}],"a":[0]}}"#));
    let exact = Arc::new(AtomicUsize::new(0));
    let (expected, seen) = (arguments.clone(), exact.clone());
    let handler: Arc<dyn ToolHandler> = Arc::new(move |call: ToolCall| {
        if call.arguments == *expected {
            seen.fetch_add(1, Relaxed);
        }
        async { ToolOutput { success: true, content: vec![] } }
    });
    let hosted = Bridge::start(Arc::new(AppTools { namespaces: vec![namespace()], handler }), Attribution::SessionBound).await.unwrap();
    let turn = lease(&hosted);
    let mut exchange = Exchange::with(hosted.endpoint(), 1, &arguments);
    let addr = address(hosted.endpoint());
    let base = reset();
    assert_eq!(exchange.run(&addr).await.0, 200);
    let hosted_peak = peak_since(base);
    assert_eq!(exact.load(Relaxed), 1, "the handler got the arguments' exact text, duplicate key and all");
    drop(turn);
    hosted.close().await;
    drop((hosted, exchange, arguments, exact));
    Figures { single, concurrent, hosted: hosted_peak }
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
async fn maximum_requests_and_responses_stay_within_the_stated_reservation() {
    let limits = Limits::default();
    workload(limits).await;
    let before = settled().await;
    let figures = workload(limits).await;
    let retained = settled().await - before;
    println!(
        "bridge workload (limits {limits:?}): one maximum call peak {} bytes, four at once {} bytes, an 800 KB duplicate-key array \
         through Bridge::start {} bytes, request reservation {} bytes, endpoint reservation {} bytes, retained after close {retained} bytes",
        figures.single,
        figures.concurrent,
        figures.hosted,
        limits.request_reservation(),
        limits.encoding_reservation()
    );
    let reservation = limits.request_reservation();
    assert!(figures.single <= reservation, "{} bytes over the reservation {reservation}", figures.single);
    assert!(figures.single >= limits.response_bytes, "the endpoint's own threads are counted: {}", figures.single);
    assert!(figures.concurrent <= 4 * reservation, "{} bytes over four requests' reservation", figures.concurrent);
    assert!(figures.hosted <= reservation, "{} bytes over the reservation on the hosted path", figures.hosted);
    assert_eq!(retained, 0, "nothing the workload made is kept");
}
