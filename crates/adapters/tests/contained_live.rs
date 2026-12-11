//! Codex at its Tested Version in contained mode, live. Ignored: it runs the
//! Codex named by `CHIRALITY_TEST_CODEX` (its native binary) against a
//! loopback stub model with a scratch home, and needs no sign-in. With
//! `CHIRALITY_RECORD_CONTAINED=1` it writes each scenario's frames, the tool
//! plane's exchanges and the model's offer to `tests/fixtures/contained`,
//! which `contained_recorded.rs` replays:
//!
//! `CHIRALITY_TEST_CODEX=… cargo test -p chirality-engine-adapters --test contained_live -- --ignored --test-threads 1`

mod contained_support;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chirality_engine_adapters::codex::contained::{ContainedCodex, ContainedConfig, ContainedEvents};
use chirality_engine_adapters::contained::*;
use chirality_engine_adapters::mcp::{RawToolCall, Refusal};
use chirality_engine_core::api::*;
use contained_support::live::{self, Model, Proxy, Script, Tape, calls, function, message};
use contained_support::{LIMITS, NAMESPACE, options, tool};
use serde_json::{Value, json};
use tokio::sync::Notify;

fn codex() -> Option<PathBuf> {
    std::env::var_os("CHIRALITY_TEST_CODEX").map(PathBuf::from)
}

/// One live session's run: the recording, the calls the handler saw, and
/// the session's end.
struct Run {
    tape: Arc<Mutex<Tape>>,
    session: ContainedCodex,
    events: ContainedEvents,
    calls: Arc<AtomicUsize>,
    entered: Arc<Notify>,
    _model: Model,
    _proxy: Arc<Proxy>,
    root: PathBuf,
}

/// What the handler does with a call.
#[derive(Clone, Copy)]
enum Answer {
    Text,
    Never,
}

async fn start(name: &str, limits: ContainedLimits, script: Script, answer: Answer) -> Run {
    let codex = codex().expect("CHIRALITY_TEST_CODEX names Codex at its Tested Version");
    let tape: Arc<Mutex<Tape>> = Arc::default();
    let root = live::scratch(name);
    {
        let mut t = tape.lock().unwrap();
        t.entries.push(json!({"type": "transcript_start", "protocol": "codex.app-server", "version": "0.174.0", "scenario": name, "launch": "Anchor; --strict-config app-server; tests/fixtures/contained/configuration.json; loopback stub model; /scratch is the run's root"}));
        if let Ok(real) = root.canonicalize() {
            t.redactions.push((real.to_str().unwrap().to_owned(), "/scratch".into()));
        }
        t.redactions.push((root.to_str().unwrap().to_owned(), "/scratch".into()));
    }
    let model = Model::start(tape.clone()).await;
    model.script(name, script);
    live::configure(&root, model.port);
    let proxy = Arc::new(Proxy::start(tape.clone()).await);
    let frames = live::launch(&codex, &root, tape.clone(), proxy.clone());
    let (calls, entered) = (Arc::new(AtomicUsize::new(0)), Arc::new(Notify::new()));
    let (seen, notify) = (calls.clone(), entered.clone());
    let namespace = ToolNamespace { name: NAMESPACE.into(), description: "Contained tools.".into(), tools: vec![tool("solve"), tool("observe")] };
    let handler = Arc::new(move |call: RawToolCall| -> ToolFuture {
        seen.fetch_add(1, Ordering::SeqCst);
        notify.notify_one();
        Box::pin(async move {
            match answer {
                Answer::Text => ToolOutput::text(format!("{} {}", call.tool, call.arguments.get())),
                Answer::Never => std::future::pending().await,
            }
        })
    });
    let config = ContainedConfig { frames, work_dir: root.join("work"), catalog: Catalog { namespace, handler }, limits, project: chirality_engine_core::api::ProjectId("project".into()) };
    let (session, mut events) = ContainedCodex::new(config).unwrap();
    session.connect().await.expect("Codex initializes");
    let opened = session.open_thread(&options()).await.expect("the thread starts");
    assert_eq!(opened.ephemeral, chirality_engine_adapters::codex::contained::Reported::Value(true));
    // Remote control is reported after `initialize`.
    while session.remote_control().is_none() {
        assert!(!matches!(tokio::time::timeout(Duration::from_secs(10), events.recv()).await.unwrap(), Some(ContainedEvent::Closed { .. })));
    }
    Run { tape, session, events, calls, entered, _model: model, _proxy: proxy, root }
}

impl Run {
    /// Sends `STUB[key] go` and waits for its turn to complete, or the session to close.
    async fn turn(&mut self, key: &str) -> Option<TerminationCause> {
        match self.session.send_text(&format!("STUB[{key}] go")).await {
            Ok(_) => self.until_turn_ends().await,
            // What the turn did at once ended the session.
            Err(ContainedError::Closed { cause }) => Some(cause),
            Err(error) => panic!("the turn did not start: {error:?}\n{}", self.tape.lock().unwrap().text()),
        }
    }

    async fn until_turn_ends(&mut self) -> Option<TerminationCause> {
        loop {
            match tokio::time::timeout(Duration::from_secs(30), self.events.recv()).await.expect("the turn ends in time") {
                Some(ContainedEvent::Notification { method: Method::TurnCompleted, .. }) => return None,
                Some(ContainedEvent::Closed { cause }) => return Some(cause),
                Some(_) => {}
                None => panic!("no Closed"),
            }
        }
    }

    /// Closes, records the cause, the host's later cause winning, and writes
    /// the recording when asked.
    async fn finish(self, name: &str) -> Value {
        let first = self.session.terminal_cause();
        self.session.close();
        let cause = self.session.terminal_cause().unwrap();
        if first.is_none() {
            assert_eq!(cause, TerminationCause::HostClosed);
        }
        self.session.close_with_cause(9);
        assert_eq!(self.session.terminal_cause(), Some(TerminationCause::External(9)), "the host's cause wins after another");
        self.session.close();
        assert_eq!(self.session.terminal_cause(), Some(TerminationCause::External(9)), "and a later close never lowers it");
        tokio::time::timeout(Duration::from_secs(10), self.session.finished()).await.expect("the session finishes");
        let cause = serde_json::to_value(cause).unwrap();
        self.tape.lock().unwrap().entries.push(json!({"type": "closed", "cause": cause, "calls": self.calls.load(Ordering::SeqCst)}));
        drop(self.events);
        drop(self.session);
        let text = self.tape.lock().unwrap().text();
        for line in text.lines() {
            assert!(!line.contains("Bearer ") || line.contains("Bearer <bearer>"), "no bearer is recorded: {line}");
        }
        let path = format!("{}/tests/fixtures/contained/{name}.ndjson", env!("CARGO_MANIFEST_DIR"));
        if std::env::var_os("CHIRALITY_RECORD_CONTAINED").is_some() {
            std::fs::write(&path, text).unwrap();
        } else {
            // Each offer the model was given now is the whole offer recorded.
            let offers = |text: &str| -> Vec<Value> {
                text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|e| e["type"] == "model_request").map(|e| e["tools"].clone()).collect()
            };
            let (fresh, recorded) = (offers(&text), offers(&std::fs::read_to_string(&path).unwrap()));
            assert!(!fresh.is_empty() && !recorded.is_empty(), "{name}: an offer");
            for offer in &fresh {
                assert_eq!(offer, &recorded[0], "{name}: the offer as recorded");
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
        cause
    }
}

fn call(name: &str, arguments: Value) -> Script {
    calls(function("call_1", Some(&format!("mcp__{NAMESPACE}")), name, arguments))
}

fn builtin(name: &str, arguments: Value) -> Script {
    calls(function("call_1", None, name, arguments))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "runs Codex at its Tested Version"]
async fn codex_runs_contained_at_its_tested_version() {
    // Two text turns, then the host closes.
    let says: Script = Arc::new(|_| vec![message("msg_1", "Hello from the stub.")]);
    let mut run = start("contained_text_turn", LIMITS, says, Answer::Text).await;
    assert_eq!(run.turn("contained_text_turn").await, None);
    assert_eq!(run.turn("contained_text_turn").await, None);
    assert_eq!(run.finish("contained_text_turn").await, json!("hostClosed"));

    // A catalog call, answered, and the session stays open.
    let mut run = start("contained_catalog_call", LIMITS, call("solve", json!({"x": 1})), Answer::Text).await;
    assert_eq!(run.turn("contained_catalog_call").await, None);
    assert_eq!(run.calls.load(Ordering::SeqCst), 1);
    assert_eq!(run.finish("contained_catalog_call").await, json!("hostClosed"));

    // A catalog call the tool plane refuses: its arguments are over the limit.
    let small = ContainedLimits { argument_bytes: 16, ..LIMITS };
    let mut run = start("contained_bridge_refusal", small, call("solve", json!({"x": "over sixteen bytes"})), Answer::Text).await;
    assert_eq!(run.turn("contained_bridge_refusal").await, Some(TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::InvalidArguments))));
    assert_eq!(run.calls.load(Ordering::SeqCst), 0);
    run.finish("contained_bridge_refusal").await;

    // Each MCP-resource stub, invoked.
    for (name, stub, arguments) in [
        ("contained_list_resources", "list_mcp_resources", json!({})),
        ("contained_list_templates", "list_mcp_resource_templates", json!({})),
        ("contained_read_resource", "read_mcp_resource", json!({"server": NAMESPACE, "uri": "x://y"})),
    ] {
        let mut run = start(name, LIMITS, builtin(stub, arguments), Answer::Text).await;
        let cause = run.turn(name).await;
        // A read's item and its request to the tool plane race: either ends the session, at one rank.
        let raced = name == "contained_read_resource" && cause == Some(TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::UnknownMethod)));
        assert!(cause == Some(TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool)) || raced, "{name}: {cause:?}");
        run.finish(name).await;
    }

    // A tool Codex does not offer, and `request_user_input` in a turn that does
    // not allow it: Codex answers the model itself, and nothing runs.
    for (name, script) in [("contained_unoffered_tool", call("bogus", json!({}))), ("contained_user_input", builtin("request_user_input", json!({"questions": []})))] {
        let mut run = start(name, LIMITS, script, Answer::Text).await;
        assert_eq!(run.turn(name).await, None, "{name}");
        assert_eq!(run.calls.load(Ordering::SeqCst), 0);
        assert_eq!(run.finish(name).await, json!("hostClosed"));
    }

    // A call the handler never answers, then the host interrupts the turn.
    let mut run = start("contained_interrupt", LIMITS, call("solve", json!({})), Answer::Never).await;
    run.session.send_text("STUB[contained_interrupt] go").await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), run.entered.notified()).await.expect("the call reaches the handler");
    run.session.interrupt().await.expect("Codex interrupts");
    assert_eq!(run.until_turn_ends().await, None);
    assert_eq!(run.finish("contained_interrupt").await, json!("hostClosed"));

    // A stream cut short, retried.
    let cut = Arc::new(AtomicUsize::new(0));
    let retried: Script = Arc::new(move |_| match cut.fetch_add(1, Ordering::SeqCst) {
        0 => vec![json!({"type": "cut"})],
        _ => vec![message("msg_1", "Hello after a retry.")],
    });
    let mut run = start("contained_retry", LIMITS, retried, Answer::Text).await;
    assert_eq!(run.turn("contained_retry").await, None);
    assert_eq!(run.finish("contained_retry").await, json!("hostClosed"));
}
