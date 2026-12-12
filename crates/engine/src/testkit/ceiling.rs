//! Each harness at the adapter port under an assigner's ceiling. Claude Code
//! and Antigravity answer from their recorded frames, changed only where a
//! session is set to another level and its supplier reports the level it
//! took; Codex is the scripted app-server, answering `thread/start` with the
//! sandbox it was asked for as Codex 0.174.0 reports one.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;
use tokio::task::JoinHandle;

use crate::api::*;
use crate::frames::Frames;
use crate::harness::install::Installs;
use crate::harness::recorded_tests::{Scratch, places, project};
use crate::harness::supplied::Suppliers;
use crate::harness::{Harnesses, NativeAdapter};
use crate::ports::HarnessAdapter;
use crate::testkit::frames::{play, stand_in};
use crate::testkit::scripted_codex::{Wire, listed};
use crate::testkit::transcript::{self, Entry};
use crate::Engine;

/// A recorded transcript: `<supplier>/<scenario>.ndjson` under the fixtures.
pub fn fixture(path: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(path)
}

/// What stands where each native session's supplier would be, in order, and
/// how many suppliers the session manager started.
#[derive(Default)]
pub struct Given {
    pub frames: Mutex<VecDeque<Frames>>,
    pub started: AtomicUsize,
    pub session: Mutex<Option<String>>,
}

impl Suppliers for Given {
    fn instead(&self, _: Harness) -> Option<Frames> {
        self.started.fetch_add(1, Ordering::SeqCst);
        self.frames.lock().unwrap().pop_front()
    }
    fn launched(&self, _: Harness, frames: Frames) -> Frames {
        frames
    }
    fn new_session(&self) -> Option<String> {
        self.session.lock().unwrap().clone()
    }
}

/// Claude Code and Antigravity under one session manager, each ready at its
/// Tested Version, their suppliers given.
pub struct Natives {
    pub hub: Arc<Harnesses>,
    pub given: Arc<Given>,
    pub events: chirality_engine_core::Observed,
    pub project: Project,
    pub root: Scratch,
}

impl Natives {
    pub fn new() -> Natives {
        Natives::with(None)
    }

    /// As a standard session is, served the engine's own namespace, as the recordings of one hold.
    pub fn served() -> Natives {
        Natives::with(Some(Arc::new(crate::assignment::Binding::new().served(None))))
    }

    fn with(tools: Option<Arc<crate::Served>>) -> Natives {
        let root = Scratch::new();
        let project = project(&root.0);
        let (events, native) = crate::harness::native_store::detached();
        native.set_projects(vec![project.clone()]);
        let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, None, None));
        for (harness, version) in [(Harness::ClaudeCode, "2.1.337"), (Harness::Antigravity, "1.5.22")] {
            installs.publish(harness, InstallState::Ready { version: version.into(), path: "/work/supplier".into(), update_available: None, rollback_version: None });
            installs.mark_checked(harness);
        }
        let hub = Arc::new(crate::harness::served_over_installs(installs, Default::default(), tools, native));
        let given = Arc::new(Given::default());
        let _ = hub.suppliers.set(given.clone());
        Natives { hub, given, events, project, root }
    }

    pub fn adapter(&self, harness: Harness) -> NativeAdapter {
        NativeAdapter::new(harness, self.hub.clone(), Vec::new())
    }

    /// Opens a thread of `harness` with `text` over `entries`, bounded by
    /// `ceiling` where one is given; with the replay, which ends once the
    /// session manager has closed.
    pub async fn start(&self, harness: Harness, entries: Vec<Entry>, text: &str, settings: TurnSettings, ceiling: Option<Access>) -> (Result<ThreadId>, JoinHandle<std::result::Result<(), String>>) {
        let session = entries.iter().find_map(|entry| match entry {
            Entry::ExpectOutbound { frame, .. } if frame["type"] == "user" => frame["session_id"].as_str().map(String::from),
            _ => None,
        });
        *self.given.session.lock().unwrap() = session;
        let (frames, supplier) = stand_in();
        self.given.frames.lock().unwrap().push_back(frames);
        let played = tokio::spawn(play(entries, places(&self.root.0), supplier));
        let message = Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] };
        let adapter = self.adapter(harness);
        let opened = match ceiling {
            Some(ceiling) => adapter.open_bounded(&self.project.id, message, settings, ceiling).await,
            None => adapter.open(&self.project.id, message, settings).await,
        };
        (opened, played)
    }

    /// [`Natives::start`], once its turn has ended where it opened; its session stays open.
    pub async fn turned(&self, harness: Harness, entries: Vec<Entry>, text: &str, settings: TurnSettings, ceiling: Option<Access>) -> (Result<ThreadId>, JoinHandle<std::result::Result<(), String>>) {
        let mut events = self.events.subscribe();
        let (opened, played) = self.start(harness, entries, text, settings, ceiling).await;
        if opened.is_ok() {
            turn_ended(&mut events).await;
        }
        (opened, played)
    }

    /// [`Natives::turned`], then closed, with the replay's outcome.
    pub async fn run(&self, harness: Harness, entries: Vec<Entry>, text: &str, settings: TurnSettings, ceiling: Option<Access>) -> (Result<ThreadId>, std::result::Result<(), String>) {
        let (opened, played) = self.turned(harness, entries, text, settings, ceiling).await;
        (opened, self.closed(played).await)
    }

    /// Closes the session manager, and gives the replay's outcome.
    pub async fn closed(&self, played: JoinHandle<std::result::Result<(), String>>) -> std::result::Result<(), String> {
        self.hub.close(None).await;
        tokio::time::timeout(Duration::from_secs(30), played).await.expect("the replay ended in time").unwrap()
    }
}

/// How the next turn ends.
pub async fn turn_ended(events: &mut Receiver<Numbered>) -> TurnState {
    let ended = async {
        loop {
            if let Event::TurnEnded { state, .. } = events.recv().await.unwrap().event {
                return state;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), ended).await.expect("the turn ended in time")
}

/// The next request put to the person.
pub async fn pending(events: &mut Receiver<Numbered>) -> PendingRequest {
    let asked = async {
        loop {
            if let Event::Pending { request } = events.recv().await.unwrap().event {
                return request;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), asked).await.expect("a request reached the person")
}

/// What the work in `turns` gave back: each command's output and each tool's result.
pub fn outputs(turns: &[Turn]) -> Vec<String> {
    let given = |item: &Item| match &item.body {
        ItemBody::Command { output, .. } if !output.is_empty() => Some(output.clone()),
        ItemBody::ToolCall { result, .. } => result.clone(),
        _ => None,
    };
    turns.iter().flat_map(|turn| &turn.items).filter_map(given).collect()
}

/// Settings with one selection of the supplier's own.
pub fn selecting(id: &str, value: &str) -> TurnSettings {
    TurnSettings { access: Access::Unknown, values: [(id.to_string(), value.to_string())].into() }
}

/// `entries`, the recorded frames of a Claude Code or Antigravity session,
/// as its supplier answers one set to `set.0` by reporting `set.1`.
pub fn set_to(harness: Harness, mut entries: Vec<Entry>, set: Option<(&str, &str)>) -> Vec<Entry> {
    let Some((mode, reported)) = set else { return entries };
    let first = |method: &str| {
        entries.iter().position(|e| matches!(e, Entry::ExpectOutbound { frame, .. } if frame["type"] == method || frame["method"] == method)).expect("the recorded prompt")
    };
    let (at, asked, answered) = if harness == Harness::ClaudeCode {
        let at = first("user");
        let id = "00000000-0000-0000-0000-000000000901";
        for entry in &mut entries {
            if let Entry::EmitInbound { frame, .. } = entry
                && frame["permissionMode"].is_string()
            {
                frame["permissionMode"] = json!(reported);
            }
        }
        let asked = json!({"type": "control_request", "request_id": id, "request": {"subtype": "set_permission_mode", "mode": mode}});
        let answered = json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": {"mode": reported}}});
        (at, asked, answered)
    } else {
        let at = first("session/prompt");
        let id = entries_id(&entries[at]);
        let mut options = session_new(&entries)["configOptions"].clone();
        for option in options.as_array_mut().unwrap().iter_mut().filter(|o| o["id"] == "mode") {
            option["currentValue"] = json!(reported);
        }
        for entry in &mut entries[at..] {
            if let Entry::ExpectOutbound { frame, .. } | Entry::EmitInbound { frame, .. } = entry
                && let Some(n) = frame["id"].as_u64().filter(|n| *n >= id)
            {
                frame["id"] = json!(n + 1);
            }
        }
        let params = json!({"sessionId": session_new(&entries)["sessionId"], "configId": "mode", "value": mode});
        let asked = json!({"id": id, "jsonrpc": "2.0", "method": "session/set_config_option", "params": params});
        (at, asked, json!({"id": id, "jsonrpc": "2.0", "result": {"configOptions": options}}))
    };
    entries.splice(at..at, [Entry::ExpectOutbound { label: "set".into(), frame: asked }, Entry::EmitInbound { label: "set".into(), frame: answered }]);
    entries
}

fn entries_id(entry: &Entry) -> u64 {
    let Entry::ExpectOutbound { frame, .. } = entry else { panic!("a request") };
    frame["id"].as_u64().expect("a numbered request")
}

/// Antigravity's recorded answer to `session/new`.
pub fn session_new(entries: &[Entry]) -> Value {
    entries.iter().find_map(|e| match e {
        Entry::EmitInbound { frame, .. } if frame["result"]["sessionId"].is_string() => Some(frame["result"].clone()),
        _ => None,
    }).expect("the recorded session/new")
}

/// The recorded frames of `harness`'s `text_turn`.
pub fn text_turn(harness: Harness) -> Vec<Entry> {
    let supplier = if harness == Harness::ClaudeCode { "claude" } else { "antigravity" };
    transcript::read_at(&transcript::fixture_of(supplier, "text_turn"))
}

/// A sandbox policy as Codex 0.174.0 reports one, by its kind, with network
/// access where `network`.
pub fn codex_policy(kind: &str, network: bool) -> Value {
    match kind {
        "readOnly" => json!({"type": "readOnly", "networkAccess": network}),
        "workspaceWrite" => json!({"type": "workspaceWrite", "writableRoots": [], "networkAccess": network, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false}),
        "dangerFullAccess" => json!({"type": "dangerFullAccess"}),
        other => panic!("Codex 0.174.0 reports no sandbox {other}"),
    }
}

/// What the scripted Codex answers `thread/start` with, whatever it was asked:
/// the sandbox policy and approval policy it reports, the person reviewing.
pub struct Reports {
    pub sandbox: Value,
    pub approval: &'static str,
}

/// What a bounded Codex open sent and how it ended: `thread/start`'s
/// params, `turn/start`'s if one was sent, whether the thread was
/// unsubscribed, and the outcome.
pub struct CodexOpen {
    pub start: Value,
    pub turn: Option<Value>,
    pub unsubscribed: Option<Value>,
    pub opened: Result<ThreadId>,
}

/// Opens thread `child` bounded by `ceiling` on the scripted Codex, which
/// answers `thread/start` with `reports`.
pub async fn codex_open(engine: &Engine, wire: &mut Wire, project: &Path, child: &str, settings: TurnSettings, ceiling: Access, reports: Reports) -> CodexOpen {
    let codex = engine.harness_adapter(Harness::Codex).clone();
    let id = engine.snapshot().projects[0].id.clone();
    let message = Message { text: "Check the piles.".into(), attachments: vec![], workflow: None, threads: vec![] };
    let mut opening = tokio::spawn(async move { codex.open_bounded(&id, message, settings, ceiling).await });
    let frame = next(wire).await;
    assert_eq!(frame["method"], "thread/start", "{frame}");
    let start = frame["params"].clone();
    let mut thread = listed(project);
    thread["id"] = json!(child);
    let result = json!({"thread": thread, "sandbox": reports.sandbox, "approvalPolicy": reports.approval, "approvalsReviewer": "user", "activePermissionProfile": null});
    wire.send(json!({"id": frame["id"], "result": result}));
    let (mut turn, mut unsubscribed) = (None, None);
    let opened = loop {
        tokio::select! {
            opened = &mut opening => break opened.unwrap(),
            frame = next(wire) => {
                let result = match frame["method"].as_str() {
                    Some("turn/start") => {
                        turn = Some(frame["params"].clone());
                        json!({"turn": {"id": format!("{child}-turn"), "items": [], "status": "inProgress", "error": null}})
                    }
                    Some("thread/unsubscribe") => {
                        unsubscribed = Some(frame["params"].clone());
                        json!({"status": "unsubscribed"})
                    }
                    _ => panic!("{frame}"),
                };
                wire.send(json!({"id": frame["id"], "result": result}));
            }
        }
    };
    CodexOpen { start, turn, unsubscribed, opened }
}

/// The next frame the engine sends the scripted Codex.
pub async fn next(wire: &mut Wire) -> Value {
    tokio::time::timeout(Duration::from_secs(5), wire.from_engine.recv()).await.expect("a frame").expect("open")
}

/// The assigned supplier lists its tools during the session handshake.
pub async fn discover(request: &Value, response: &Value) {
    let mut plane = super::native_plane::Plane::default();
    plane.sent(request);
    plane.after(response, &[]).await.unwrap();
}
