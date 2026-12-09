//! The Codex adapter under a sink the core holds full: it waits, Codex's
//! answers still reach their callers, nothing is lost, and once the core
//! takes changes again every event arrives in order with its number.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::Reach;
use crate::api::*;
use crate::testkit::CodexSettings;
use crate::Engine;
use crate::sink::CAPACITY;
use crate::transport::{ConnectFuture, Connection, Connector, Ended, Stopper};

/// A Codex the test speaks for: the handshake, account and models are
/// answered for it; every other frame the first connection's engine sends
/// reaches the test, and a later connection's is answered by no one.
struct Scripted {
    to_engine: Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>,
    from_engine: Mutex<Option<mpsc::UnboundedSender<Value>>>,
}

struct Stop(Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>, Ended);

impl Stopper for Stop {
    fn stop(&self) {
        self.1.mark();
        self.0.lock().unwrap().take();
    }
    fn kill(&self) {
        self.stop();
    }
    fn reaped(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::ready(()))
    }
}

impl Connector for Scripted {
    fn connect(&self, _prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (in_tx, in_rx) = mpsc::unbounded_channel::<String>();
        *self.to_engine.lock().unwrap() = Some(in_tx);
        let (to_engine, to_test) = (self.to_engine.clone(), self.from_engine.lock().unwrap().take());
        tokio::spawn(async move {
            while let Some(text) = out_rx.recv().await {
                let frame: Value = serde_json::from_str(&text).unwrap();
                let result = match frame["method"].as_str().unwrap_or_default() {
                    "initialize" => json!({ "userAgent": "chirality/0.174.0 (scripted)" }),
                    "account/read" => json!({ "account": null }),
                    "model/list" => json!({ "data": [], "nextCursor": null }),
                    // A thread's subagents, which these threads have none of.
                    "thread/list" if frame["params"]["ancestorThreadId"].is_string() => json!({ "data": [], "nextCursor": null }),
                    "initialized" => continue,
                    _ => {
                        if let Some(to_test) = &to_test {
                            let _ = to_test.send(frame);
                        }
                        continue;
                    }
                };
                if let Some(line) = to_engine.lock().unwrap().as_ref() {
                    let _ = line.send(json!({ "id": frame["id"], "result": result }).to_string());
                }
            }
        });
        let ended = Ended::default();
        let stopper = Box::new(Stop(self.to_engine.clone(), ended.clone()));
        Box::pin(async move { Ok(Connection { outgoing: out_tx, incoming: in_rx, stopper, ended }) })
    }
}

struct Wire {
    to_engine: Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>,
    from_engine: mpsc::UnboundedReceiver<Value>,
}

impl Wire {
    fn send(&self, frame: Value) {
        self.to_engine.lock().unwrap().as_ref().expect("Codex runs").send(frame.to_string()).unwrap();
    }

    async fn answer(&mut self, method: &str, result: Value) {
        let frame = tokio::time::timeout(Duration::from_secs(5), self.from_engine.recv()).await.expect("a frame").expect("open");
        assert_eq!(frame["method"], method, "{frame}");
        self.send(json!({ "id": frame["id"], "result": result }));
    }
}

fn listed(cwd: &Path) -> Value {
    json!({"id": "t", "forkedFromId": null, "parentThreadId": null, "preview": "", "model": "m", "reasoningEffort": null,
           "updatedAt": 1, "status": {"type": "idle"}, "cwd": cwd.display().to_string(), "name": null, "turns": []})
}

/// An engine on the scripted Codex with one project holding thread `t`.
async fn engine(name: &str) -> (Engine, Wire, std::path::PathBuf) {
    engine_over(name, |scripted| scripted).await
}

/// [`engine`], its Codex started through what `connector` makes of the scripted one.
async fn engine_over(name: &str, connector: impl FnOnce(Arc<Scripted>) -> Arc<dyn Connector>) -> (Engine, Wire, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("chirality-port-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("project")).unwrap();
    let config = EngineConfig {
        harnesses: crate::testkit::harness::harnesses(&root, None, None, None),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    };
    let (to_test, from_engine) = mpsc::unbounded_channel();
    let to_engine = Arc::new(Mutex::new(None));
    let connector = connector(Arc::new(Scripted { to_engine: to_engine.clone(), from_engine: Mutex::new(Some(to_test)) }));
    let engine = Engine::start_with(config, connector, None).await.expect("the engine starts");
    let mut wire = Wire { to_engine, from_engine };
    let project = root.join("project").canonicalize().unwrap();
    crate::testkit::fake::routed(&engine, &project, &[listed(&project)]);
    let adding = tokio::spawn({
        let (engine, project) = (engine.clone(), project.clone());
        async move { engine.add_project(project).await }
    });
    wire.answer("thread/list", json!({ "data": [listed(&project)], "nextCursor": null })).await;
    tokio::time::timeout(Duration::from_secs(5), adding).await.expect("the project is added").unwrap().unwrap();
    (engine, wire, root)
}

fn delta(n: usize) -> Value {
    json!({"method": "item/agentMessage/delta", "params": {"threadId": "t", "turnId": "turn-1", "itemId": "msg-1", "delta": n.to_string()}})
}

async fn until(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_sink_makes_codex_wait_with_nothing_lost_and_never_holds_more_than_its_capacity() {
    let (engine, mut wire, root) = engine("full-sink").await;
    let (gate, before) = (engine.gate().clone(), engine.snapshot().seq);
    let mut events = engine.subscribe();
    gate.hold();
    // Another session's changes fill the sink while the core holds them.
    let filler = gate.sink(Harness::ClaudeCode, crate::sink::SinkMode::Contained);
    let filled = |n: usize| crate::sink::Update::Stream(crate::sink::StreamEvent::ItemDelta { thread: ThreadId("filler".into()), turn: TurnId("f".into()), item: ItemId("f".into()), kind: TextKind::AgentMessage, text: n.to_string() });
    for n in 0..CAPACITY {
        filler.commit(vec![filled(n)]).unwrap();
    }
    let sent = 40;
    for n in 0..sent {
        wire.send(delta(n));
    }
    // Renames asked for while the sink is full each wait for room before they reach Codex.
    let renames: Vec<_> = (0..5)
        .map(|n| {
            let engine = engine.clone();
            tokio::spawn(async move { engine.rename(&ThreadId("t".into()), format!("Piles {n}")).await })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(tokio::time::timeout(Duration::from_millis(100), wire.from_engine.recv()).await.is_err(), "no rename reached Codex");
    assert_eq!(gate.waiting(), CAPACITY, "never more than the sink holds");
    assert_eq!(engine.snapshot().seq, before, "nothing is told while the core holds its changes");
    assert!(renames.iter().all(|r| !r.is_finished()), "each rename waits for room");
    assert!(engine.inner().session().is_ok(), "the session goes on");
    gate.release();
    for _ in 0..5 {
        wire.answer("thread/name/set", json!({})).await;
    }
    for rename in renames {
        tokio::time::timeout(Duration::from_secs(10), rename).await.expect("released, each rename returns").unwrap().unwrap();
    }
    let (mut deltas, mut last, mut filler_seen, mut renamed) = (Vec::new(), before, 0, 0);
    while deltas.len() < sent || renamed < 5 {
        let numbered = tokio::time::timeout(Duration::from_secs(10), events.recv()).await.expect("every event arrives").unwrap();
        assert_eq!(numbered.seq, last + 1, "numbered without a gap");
        last = numbered.seq;
        match numbered.event {
            Event::ItemDelta { thread, text, .. } if thread.0 == "filler" => {
                assert_eq!(text.parse::<usize>().unwrap(), filler_seen, "the held batches first, in order");
                filler_seen += 1;
            }
            Event::ItemDelta { text, .. } => {
                assert_eq!(filler_seen, CAPACITY, "Codex's waited behind the held batches");
                deltas.push(text.parse::<usize>().unwrap());
            }
            Event::Thread { thread } if thread.title.as_deref().is_some_and(|t| t.starts_with("Piles")) => renamed += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(deltas, (0..sent).collect::<Vec<_>>(), "every delta, in the order Codex sent it");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_tells_its_requests_through_the_port_and_takes_the_answer_as_given() {
    let (engine, mut wire, root) = engine("port-requests").await;
    let codex = engine.harness_adapter(Harness::Codex).clone();
    let question = json!({"id": 7, "method": "item/tool/requestUserInput", "params": {"threadId": "t", "turnId": "turn-1", "itemId": "ask-1",
        "questions": [{"id": "pick", "header": "Pick", "question": "Which?", "isOther": true, "isSecret": false, "options": [{"label": "A", "description": "a"}]}]}});
    wire.send(question);
    until("the question reaches the person", || !engine.snapshot().pending.is_empty()).await;
    let pending = engine.snapshot().pending[0].clone();
    assert_eq!(pending.thread, ThreadId("t".into()));
    assert!(matches!(pending.request, Request::Question { .. }), "{pending:?}");
    let answer = Answer::Answers { answers: vec![("pick".into(), "A".into())] };
    let answering = tokio::spawn({
        let (engine, id) = (engine.clone(), pending.id.clone());
        async move { engine.answer(&id, answer).await }
    });
    let reply = tokio::time::timeout(Duration::from_secs(5), wire.from_engine.recv()).await.unwrap().unwrap();
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["result"]["answers"]["pick"]["answers"], json!(["A"]), "{reply}");
    answering.await.unwrap().unwrap();
    assert!(engine.snapshot().pending.is_empty(), "answered once, gone");
    assert_eq!(codex.access_ceiling(&ThreadId("t".into())), Some(Access::ReadOnly), "the listed thread's access is unknown");
    assert_eq!(codex.subagent_caller(&ThreadId("t".into())), None, "a top-level thread is its own caller");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

fn turn_started() -> Value {
    json!({"method": "turn/started", "params": {"threadId": "t", "turn": {"id": "turn-1", "items": [], "status": "inProgress", "error": null}}})
}

/// The next event that `pick` takes, within a few seconds.
async fn next<T>(events: &mut tokio::sync::broadcast::Receiver<Numbered>, pick: impl Fn(Event) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(found) = pick(events.recv().await.unwrap().event) {
                return found;
            }
        }
    })
    .await
    .expect("the event comes")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_plans_errors_and_death_reach_the_core_through_its_sink() {
    let (engine, wire, root) = engine("port-stream").await;
    let mut events = engine.subscribe();
    wire.send(turn_started());
    wire.send(json!({"method": "turn/plan/updated", "params": {"threadId": "t", "turnId": "turn-1", "explanation": null, "plan": [{"step": "Read", "status": "inProgress"}]}}));
    let plan = next(&mut events, |e| match e {
        Event::Item { item, .. } => Some(item.body),
        _ => None,
    })
    .await;
    assert!(matches!(plan, ItemBody::Plan { .. }), "{plan:?}");
    wire.send(json!({"method": "error", "params": {"threadId": "t", "turnId": "turn-1", "willRetry": false, "error": {"message": "Out of credits", "codexErrorInfo": null, "additionalDetails": null}}}));
    let error = next(&mut events, |e| match e {
        Event::Item { item: Item { body: ItemBody::Error { message }, .. }, .. } => Some(message),
        _ => None,
    })
    .await;
    assert_eq!(error, "Out of credits");
    // Codex dies with the turn running: its end is told, failed.
    wire.to_engine.lock().unwrap().take();
    let ended = next(&mut events, |e| match e {
        Event::TurnEnded { turn, state, .. } => Some((turn, state)),
        _ => None,
    })
    .await;
    assert_eq!(ended, (TurnId("turn-1".into()), TurnState::Failed { message: "Codex stopped during this turn".into() }));
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_offers_the_models_it_lists_and_the_core_keeps_its_projects() {
    let (engine, _wire, root) = engine("port-options").await;
    let project = engine.snapshot().projects[0].clone();
    let listed = crate::testkit::harness::codex_state(&engine.snapshot()).models.clone();
    let offered = engine.harness_options(&project.id, Harness::Codex, None, None).await.expect("Codex offers its options");
    assert_eq!(offered.first().map(|o| o.choices.len()), (!listed.is_empty()).then_some(listed.len()), "a model option of the models Codex lists, none before it lists them");
    assert_eq!(engine.add_project(project.path.clone()).await.unwrap(), project, "the same folder is the same project");
    assert!(matches!(engine.remove_project(&ProjectId("elsewhere".into())).await, Err(EngineError::NotFound { .. })));
    engine.cancel_sign_in(Harness::Codex).await.expect("no sign-in to cancel");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A listing gives a thread's model and effort, not its access; its options start from its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listed_threads_access_is_unknown_and_its_options_start_from_its_own_settings() {
    let (engine, _wire, root) = engine("port-thread-options").await;
    let (project, t) = (engine.snapshot().projects[0].id.clone(), ThreadId("t".into()));
    let summary = |engine: &Engine| engine.snapshot().threads.into_iter().find(|s| s.id == t).and_then(|s| s.settings);
    let model_m = [("model".to_string(), "m".to_string())];
    assert_eq!(summary(&engine), Some(TurnSettings { access: Access::Unknown, values: model_m.clone().into() }), "listed with model and effort only");
    let model = |id: &str, is_default| Model { id: id.into(), name: id.into(), efforts: vec![Effort("low".into()), Effort("high".into())], default_effort: Some(Effort("low".into())), is_default };
    engine.inner().store.set_models(vec![model("d", true), model("m", false)]);
    let current = |offered: Vec<HarnessOption>| offered.into_iter().map(|o| o.current).collect::<Vec<_>>();
    let options = |thread: Option<ThreadId>, settings: Option<TurnSettings>| {
        let (engine, project) = (engine.clone(), project.clone());
        async move { current(engine.harness_options(&project, Harness::Codex, thread.as_ref(), settings).await.unwrap()) }
    };
    assert_eq!(options(Some(t.clone()), None).await, ["m", "low"], "the thread's own model");
    assert_eq!(options(None, None).await, ["d", "low"], "a new thread's: Codex's default");
    assert_eq!(options(Some(ThreadId("unknown".into())), None).await, ["d", "low"]);
    let chosen = TurnSettings { access: Access::Unknown, values: [("model".to_string(), "d".to_string())].into() };
    assert_eq!(options(Some(t.clone()), Some(chosen)).await, ["d", "low"], "a selection over the thread's own");
    engine.inner().store.update_thread(&t, |e| e.settings = Some(CodexSettings { model: "m".into(), effort: Some(Effort("high".into())), access: Access::FullAccess }));
    assert_eq!(options(Some(t.clone()), None).await, ["m", "high"]);
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_under_way_is_cancelled_with_codex() {
    let (engine, mut wire, root) = engine("port-sign-in").await;
    let signing = tokio::spawn({
        let engine = engine.clone();
        async move { engine.sign_in(Harness::Codex).await }
    });
    wire.answer("account/login/start", json!({ "type": "chatgpt", "loginId": "login-1", "authUrl": "https://example.invalid/auth" })).await;
    signing.await.unwrap().unwrap();
    assert_eq!(crate::testkit::harness::codex_state(&engine.snapshot()).account.clone(), Account::SigningIn { url: "https://example.invalid/auth".into() });
    let cancelling = tokio::spawn({
        let engine = engine.clone();
        async move { engine.cancel_sign_in(Harness::Codex).await }
    });
    let frame = tokio::time::timeout(Duration::from_secs(5), wire.from_engine.recv()).await.unwrap().unwrap();
    assert_eq!((&frame["method"], &frame["params"]["loginId"]), (&json!("account/login/cancel"), &json!("login-1")));
    wire.send(json!({ "id": frame["id"], "result": {} }));
    cancelling.await.unwrap().unwrap();
    assert_ne!(crate::testkit::harness::codex_state(&engine.snapshot()).account.clone(), Account::SigningIn { url: "https://example.invalid/auth".into() }, "the account is read again");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A sign-in Codex starts other than with ChatGPT is refused in Codex's words, and the account is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_codex_does_not_start_with_chatgpt_is_refused() {
    let (engine, mut wire, root) = engine("port-sign-in-other").await;
    let before = crate::testkit::harness::codex_state(&engine.snapshot()).account.clone();
    let signing = tokio::spawn({
        let engine = engine.clone();
        async move { engine.sign_in(Harness::Codex).await }
    });
    wire.answer("account/login/start", json!({ "type": "apiKey" })).await;
    let refused = signing.await.unwrap();
    assert_eq!(refused, Err(EngineError::Supplier { harness: Harness::Codex, message: "Codex did not start a ChatGPT sign-in".into() }));
    assert_eq!(crate::testkit::harness::codex_state(&engine.snapshot()).account, before);
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subagents_caller_is_its_root_thread() {
    let (engine, _wire, root) = engine("port-caller").await;
    let (child, grandchild) = (ThreadId("child".into()), ThreadId("grandchild".into()));
    engine.inner().store.set_parent(child.clone(), ThreadId("t".into()));
    engine.inner().store.set_parent(grandchild.clone(), child);
    assert_eq!(engine.harness_adapter(Harness::Codex).subagent_caller(&grandchild), Some(ThreadId("t".into())));
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unkept_thread_whose_turn_ended_reads_codexs_refusal() {
    let (engine, mut wire, root) = engine("port-unkept-ended").await;
    let thread = ThreadId("t".into());
    engine.inner().session().unwrap().mark_unkept(&thread, engine.snapshot().seq);
    let mut events = engine.subscribe();
    wire.send(turn_started());
    wire.send(json!({"method": "turn/completed", "params": {"threadId": "t", "turn": {"id": "turn-1", "items": [], "status": "completed", "error": null}}}));
    next(&mut events, |e| matches!(e, Event::TurnEnded { .. }).then_some(())).await;
    let reading = tokio::spawn({
        let engine = engine.clone();
        async move { engine.read_thread(&ThreadId("t".into())).await }
    });
    let frame = tokio::time::timeout(Duration::from_secs(5), wire.from_engine.recv()).await.unwrap().unwrap();
    assert_eq!(frame["method"], "thread/read");
    wire.send(json!({ "id": frame["id"], "error": { "code": -32600, "message": "thread not loaded" } }));
    assert!(reading.await.unwrap().is_err(), "a turn of it has ended, so its history is Codex's to give");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assigned_thread_starts_no_higher_than_its_assigners_access() {
    let (engine, _wire, root) = engine("port-ceiling").await;
    let thread = ThreadId("t".into());
    let codex = engine.harness_adapter(Harness::Codex);
    assert_eq!(codex.access_ceiling(&thread), Some(Access::ReadOnly), "a listed thread's access is a stand-in: read only");
    let settings = CodexSettings { model: "m".into(), effort: None, access: Access::FullAccess };
    engine.inner().store.update_thread(&thread, |e| e.settings = Some(settings.clone()));
    assert_eq!(codex.access_ceiling(&thread), Some(Access::ReadOnly), "not known until the engine starts a turn");
    engine.inner().store.update_thread(&thread, |e| e.starting = Some(settings.clone()));
    assert_eq!(codex.access_ceiling(&thread), Some(Access::FullAccess), "a turn being started has its access");
    engine.inner().store.update_thread(&thread, |e| {
        e.starting = None;
        e.access_known = true;
    });
    assert_eq!(codex.access_ceiling(&thread), Some(Access::FullAccess), "known once a turn was started with it");
    assert_eq!(codex.access_ceiling(&ThreadId("unknown".into())), None);
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_subagents_first_read_is_empty_and_numbered_from_before_it_was_told() {
    let (engine, mut wire, root) = engine("port-subagent-unkept").await;
    let mut events = engine.subscribe();
    wire.send(json!({"method": "item/started", "params": {"threadId": "t", "turnId": "turn-1",
        "item": {"type": "subAgentActivity", "id": "spawn-1", "kind": "started", "agentThreadId": "c", "agentPath": "/root/c"}}}));
    let told = loop {
        let numbered = tokio::time::timeout(Duration::from_secs(5), events.recv()).await.expect("the subagent is told").unwrap();
        if matches!(&numbered.event, Event::Thread { thread } if thread.id.0 == "c") {
            break numbered.seq;
        }
    };
    let reading = tokio::spawn({
        let engine = engine.clone();
        async move { engine.read_thread(&ThreadId("c".into())).await }
    });
    let frame = tokio::time::timeout(Duration::from_secs(5), wire.from_engine.recv()).await.unwrap().unwrap();
    assert_eq!(frame["method"], "thread/read");
    wire.send(json!({ "id": frame["id"], "error": { "code": -32600, "message": "thread not loaded" } }));
    let view = reading.await.unwrap().expect("an unkept subagent reads as empty");
    assert!(view.turns.is_empty());
    assert_eq!(view.seq, told - 1, "every event about it is after the view's number");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A Codex killed as if it had died takes no more frames.
#[tokio::test]
async fn a_killed_codex_takes_no_more_frames() {
    let (engine, wire, root) = engine("killed").await;
    engine.inner().kill_codex();
    assert!(wire.to_engine.lock().unwrap().is_none(), "the killed Codex is gone");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// The scripted Codex the first time; every later start fails.
struct FirstOnly(Arc<Scripted>, std::sync::atomic::AtomicBool);

impl Connector for FirstOnly {
    fn connect(&self, prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        if self.1.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Box::pin(std::future::ready(Err("no Codex starts".to_string())));
        }
        self.0.connect(prepared)
    }
}

/// With no Codex running, a kill ends nothing and a removed project's threads still leave.
#[tokio::test]
async fn with_no_codex_running_a_kill_ends_nothing_and_a_removed_projects_threads_leave() {
    let (engine, _wire, root) = engine_over("absent", |scripted| Arc::new(FirstOnly(scripted, Default::default()))).await;
    engine.inner().kill_codex();
    until("the dead Codex is no longer current", || engine.inner().session().is_err()).await;
    engine.inner().kill_codex();
    let project = engine.snapshot().projects[0].id.clone();
    assert_eq!(engine.snapshot().threads.len(), 1, "its thread is kept while no Codex runs");
    engine.remove_project(&project).await.unwrap();
    assert!(engine.snapshot().threads.is_empty(), "the removed project's thread left");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// The scripted Codex's engine, made but not started.
fn made(name: &str, connector: Arc<dyn Connector>) -> (Engine, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("chirality-port-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let config = EngineConfig {
        harnesses: crate::testkit::harness::harnesses(&root, None, None, None),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    };
    (Engine::made_with(config, connector, None).expect("the engine is made"), root)
}

fn scripted(to_engine: &Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>) -> Scripted {
    Scripted { to_engine: to_engine.clone(), from_engine: Mutex::new(None) }
}

/// Connects only once the test lets it.
struct Gated {
    codex: Scripted,
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl Connector for Gated {
    fn connect(&self, prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        let (connecting, entered, release) = (self.codex.connect(prepared), self.entered.clone(), self.release.clone());
        Box::pin(async move {
            entered.notify_one();
            release.notified().await;
            connecting.await
        })
    }
}

/// A Codex that connects as the engine shuts down is ended, and its start fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_codex_that_connects_as_the_engine_shuts_down_is_ended() {
    let to_engine = Arc::new(Mutex::new(None));
    let (entered, release) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (engine, root) = made("shut-connecting", Arc::new(Gated { codex: scripted(&to_engine), entered: entered.clone(), release: release.clone() }));
    let connecting = tokio::spawn({
        let engine = engine.clone();
        async move { engine.connect().await }
    });
    entered.notified().await;
    let shutting = tokio::spawn({
        let engine = engine.clone();
        async move { engine.shutdown().await }
    });
    let shut = HarnessRuntime::Failed { message: "the engine has shut down".into() };
    tokio::time::timeout(Duration::from_secs(5), async {
        while engine.snapshot().harnesses[Harness::Codex as usize].runtime != shut {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the shutdown begins");
    release.notify_one();
    assert!(connecting.await.unwrap().is_err(), "the start fails");
    tokio::time::timeout(Duration::from_secs(5), shutting).await.expect("the shutdown ends").unwrap();
    assert!(to_engine.lock().unwrap().is_none(), "the Codex that connected is ended");
    let _ = std::fs::remove_dir_all(root);
}

/// A Codex that never answers `initialize` has not started when its time is up.
#[tokio::test(start_paused = true)]
async fn a_codex_that_never_answers_initialize_has_not_started_in_time() {
    struct Silent(Mutex<Vec<mpsc::UnboundedReceiver<String>>>);
    impl Connector for Silent {
        fn connect(&self, _prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
            let (outgoing, unread) = mpsc::unbounded_channel();
            let (to_engine, incoming) = mpsc::unbounded_channel();
            self.0.lock().unwrap().push(unread);
            let ended = Ended::default();
            let stopper = Box::new(Stop(Arc::new(Mutex::new(Some(to_engine))), ended.clone()));
            Box::pin(async move { Ok(Connection { outgoing, incoming, stopper, ended }) })
        }
    }
    let (engine, root) = made("initialize-timeout", Arc::new(Silent(Mutex::default())));
    let started = engine.connect().await;
    assert!(matches!(&started, Err(EngineError::Unavailable { harness: Harness::Codex, message }) if message == "Codex did not start in time"), "{started:?}");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A Codex retired to move to another version acts on nothing it still sends.
#[tokio::test]
async fn a_retired_codex_acts_on_nothing_it_still_sends() {
    let to_engine = Arc::new(Mutex::new(None));
    let (engine, root) = made("retired", Arc::new(scripted(&to_engine)));
    let (session, incoming) = engine.inner().open(None).await.expect("Codex opens");
    let signed_in = json!({ "method": "account/updated", "params": { "authMode": "chatgpt", "planType": "plus" } });
    to_engine.lock().unwrap().as_ref().expect("Codex runs").send(signed_in.to_string()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while session.client.routed() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("Codex's notification waits to be handled");
    let before = crate::testkit::harness::codex_state(&engine.snapshot()).account.clone();
    session.retired.store(true, std::sync::atomic::Ordering::SeqCst);
    tokio::time::timeout(Duration::from_secs(5), engine.inner().clone().run(session, incoming)).await.expect("its loop ends");
    assert_eq!(crate::testkit::harness::codex_state(&engine.snapshot()).account.clone(), before, "what it sent is not acted on");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

/// A Codex that ends after another took its place is left ended: the newer
/// one stays the running Codex.
#[tokio::test]
async fn a_codex_that_ends_after_another_took_its_place_is_left_ended() {
    let to_engine = Arc::new(Mutex::new(None));
    let (engine, root) = made("superseded", Arc::new(scripted(&to_engine)));
    let (first, first_incoming) = engine.inner().open(None).await.expect("Codex opens");
    let (second, _second_incoming) = engine.inner().open(None).await.expect("another opens");
    tokio::time::timeout(Duration::from_secs(5), engine.inner().clone().run(first, first_incoming)).await.expect("the first one's loop ends");
    assert!(Arc::ptr_eq(&engine.inner().session().unwrap(), &second), "the newer Codex still runs");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
