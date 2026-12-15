//! Standard native sessions over controlled frame transports. Observe
//! configuration traffic and actual handler entry apart from the receipt.

mod controls;

use super::*;
use crate::testkit::{
    ceiling::Given,
    fake,
    frames::{StandIn, stand_in},
    indication::driver::Channel,
};
use Harness::{Antigravity, ClaudeCode};
use TurnAdmission::{Accepted, NeedsPreparation, NotIdle};
use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;

const SESSION: &str = "00000000-0000-0000-0000-000000000151";
const INPUT: &str = "Examine the same rows.";
const LIMIT: Duration = Duration::from_secs(5);

fn selected(harness: Harness, model: &str, mode: &str) -> TurnSettings {
    let key = if harness == ClaudeCode { "permissionMode" } else { "mode" };
    let values = [("model".into(), model.into()), (key.into(), mode.into())].into();
    TurnSettings { access: Access::Unknown, values }
}

fn current() -> TurnSettings {
    TurnSettings { access: Access::Unknown, values: Default::default() }
}

fn success(request: &Value, result: Value) -> Value {
    json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":result}})
}

async fn discover(cli: &mut StandIn, harness: Harness) -> Channel {
    let init = cli.next().await.unwrap();
    let mut app = None;
    if harness == ClaudeCode {
        assert_eq!(init["request"]["subtype"], "initialize");
        cli.say(&success(
            &init,
            json!({
                "mcp_servers_applied":true,"current_permission_mode":"default",
                "models":[{"value":"default","displayName":"Default"},{"value":"other","displayName":"Other"}]
            }),
        ));
        let status = cli.next().await.unwrap();
        assert_eq!(status["request"]["subtype"], "mcp_status");
        let mut connected = Vec::new();
        for (name, config) in init["request"]["mcpServers"].as_object().unwrap() {
            let channel = Channel::offered(config, "headers");
            let tools = channel.rpc("tools/list", json!({})).await["result"]["tools"].clone();
            assert!(tools.is_array());
            connected.push(json!({"name":name,"status":"connected","source":"dynamic","tools":tools}));
            if name == "work" {
                app = Some(channel);
            }
        }
        cli.say(&success(&status, json!({"mcpServers":connected})));
    } else {
        assert_eq!(init["method"], "initialize");
        cli.say(&json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}));
        let request = cli.next().await.unwrap();
        assert_eq!(request["method"], "session/new");
        for server in request["params"]["mcpServers"].as_array().unwrap() {
            let channel = Channel::acp(server);
            assert!(channel.rpc("tools/list", json!({})).await["result"]["tools"].is_array());
            if server["name"] == "work" {
                app = Some(channel);
            }
        }
        let select = |id: &str, other: &str| {
            json!({"id":id,"name":id,"type":"select","currentValue":"default",
            "options":[{"name":"Default","value":"default"},{"name":other,"value":other}]})
        };
        cli.say(&json!({"jsonrpc":"2.0","id":request["id"],"result":{"sessionId":SESSION,
            "configOptions":[select("model","other"),select("mode","plan")]}}));
    }
    app.expect("application namespace")
}

struct Native {
    engine: Engine,
    project: ProjectId,
    thread: ThreadId,
    harness: Harness,
    given: Arc<Given>,
    cli: StandIn,
    endpoint: Channel,
    calls: mpsc::UnboundedReceiver<ToolCall>,
    events: broadcast::Receiver<Numbered>,
    root: std::path::PathBuf,
}

impl Native {
    async fn open(harness: Harness, full: bool) -> Self {
        Self::with_policy(harness, full, ToolPolicy::Standard).await
    }

    async fn with_policy(harness: Harness, full: bool, policy: ToolPolicy) -> Self {
        let (tx, calls) = mpsc::unbounded_channel();
        let tools = AppTools {
            namespaces: vec![ToolNamespace {
                name: "work".into(),
                description: "Host".into(),
                tools: vec![AppTool {
                    name: "inspect".into(),
                    description: "Read selection.".into(),
                    approval: ToolApproval::Ask,
                    input_schema: json!({"type":"object"}),
                }],
            }],
            handler: Arc::new(move |call: ToolCall| {
                tx.send(call).unwrap();
                async { ToolOutput::text("read") }
            }),
        };
        let root = fake::fresh_root("native-admission");
        let mut harnesses = crate::testkit::harness::harnesses(&root, None, None, None);
        harnesses.each.entry(harness).or_default().tools = policy;
        let config = EngineConfig { harnesses, state_dir: root.join("state"), workflow_roots: vec![], tools: Some(tools), external: vec![] };
        let (connector, mut wires) = fake::FakeCodex::new();
        let engine = Engine::start_with(config, connector, None).await.unwrap();
        let mut wire = wires.recv().await.unwrap();
        let folder = root.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        let project = fake::add_listing(&engine, &mut wire, &folder.canonicalize().unwrap(), vec![fake::thread("peer", "", "Peer")]).await.id;
        let (frames, mut cli) = stand_in();
        let given = Arc::new(Given::default());
        *given.session.lock().unwrap() = Some(SESSION.into());
        given.frames.lock().unwrap().push_back(frames);
        engine.checked().await;
        assert!(engine.inner().harnesses.suppliers.set(given.clone()).is_ok());
        engine.inner().installs.publish(
            harness,
            InstallState::Ready {
                version: chirality_engine_install::versions(harness).tested.into(),
                path: "/scripted/native".into(),
                update_available: None,
                rollback_version: None,
            },
        );
        let events = engine.subscribe();
        let mode = if full { "bypassPermissions" } else { "default" };
        let options = if full { selected(harness, "default", mode) } else { current() };
        let starting = engine.start_thread(&project, harness, message("Ready."), options);
        let (started, endpoint) = tokio::join!(starting, async {
            let channel = discover(&mut cli, harness).await;
            if full {
                let confirm = cli.next().await.unwrap();
                assert_eq!(confirm["request"], json!({"subtype":"set_permission_mode","mode":mode}));
                cli.say(&success(&confirm, json!({"mode":mode})));
            }
            channel
        });
        let thread = started.unwrap();
        assert!(engine.snapshot().harnesses.iter().find(|h| h.harness == harness).unwrap().capabilities.session_settings);
        let mut site = Self { engine, project, thread, harness, given, cli, endpoint, calls, events, root };
        let (turn, request) = site.prompt("Ready.", mode).await;
        site.end(&turn, &request, false).await;
        site
    }

    fn summary(&self) -> ThreadSummary {
        self.engine.snapshot().threads.into_iter().find(|t| t.id == self.thread).unwrap()
    }

    async fn event(&mut self) -> Event {
        let event = timeout(LIMIT, self.events.recv()).await.expect("missing native event").unwrap().event;
        assert!(!matches!(event, Event::Queued { .. } | Event::Dequeued { .. }), "{event:?}");
        event
    }

    async fn started(&mut self) -> TurnId {
        loop {
            if let Event::TurnStarted { thread, turn } = self.event().await {
                assert_eq!(thread, self.thread);
                return turn;
            }
        }
    }

    async fn prompt(&mut self, input: &str, mode: &str) -> (TurnId, Value) {
        let frame = self.cli.next().await.unwrap();
        if self.harness == ClaudeCode {
            assert_eq!(frame["type"], "user");
            assert_eq!(frame["session_id"], SESSION);
            assert_eq!(frame["message"]["content"], input);
            self.cli.say(&json!({"type":"command_lifecycle","state":"started","session_id":SESSION,"command_uuid":frame["uuid"]}));
            self.cli.say(&json!({"type":"system","subtype":"init","session_id":SESSION,"permissionMode":mode}));
        } else {
            assert_eq!(frame["method"], "session/prompt");
            assert_eq!(frame["params"]["sessionId"], SESSION);
            assert_eq!(frame["params"]["prompt"][0]["text"], input);
        }
        self.cli.taken().await;
        (self.started().await, frame)
    }

    async fn check(&mut self, expected: Option<&TurnId>) {
        let reply = self.endpoint.rpc("tools/call", json!({"name":"inspect","arguments":{}})).await;
        if let Some(turn) = expected {
            assert_eq!(reply["result"]["content"][0]["text"], "read");
            let seen = self.calls.try_recv().unwrap();
            assert_eq!((&seen.project, &seen.thread, &seen.turn), (&self.project, &self.thread, turn));
        } else {
            assert_eq!(reply["error"]["code"], -32000);
            assert!(self.calls.is_empty());
        }
    }

    async fn end(&mut self, turn: &TurnId, request: &Value, stopped: bool) {
        if self.harness == ClaudeCode {
            let subtype = if stopped { "error_during_execution" } else { "success" };
            self.cli.say(&json!({"type":"result","session_id":SESSION,"is_error":stopped,"subtype":subtype}));
        } else {
            let reason = if stopped { "cancelled" } else { "end_turn" };
            self.cli.say(&json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":reason}}));
        }
        loop {
            match self.event().await {
                Event::TurnEnded { thread, turn: actual, state } => {
                    assert_eq!((&thread, &actual), (&self.thread, turn));
                    assert_eq!(state, if stopped { TurnState::Interrupted } else { TurnState::Completed });
                    break;
                }
                Event::TurnStarted { .. } => panic!("unexpected additional turn"),
                _ => {}
            }
        }
        self.check(None).await;
    }

    async fn attempt(&self, settings: TurnSettings) -> TurnAdmission {
        let call = self.engine.try_start_turn(&self.project, &self.thread, message(INPUT), settings);
        timeout(LIMIT, call).await.expect("admission waited for another turn").unwrap()
    }

    async fn declined(&self, settings: TurnSettings, reason: TurnAdmission) {
        let before = self.summary();
        assert_eq!(self.attempt(settings).await, reason);
        assert_eq!(self.summary(), before);
        assert_eq!(self.given.started.load(Ordering::SeqCst), 1);
        assert!(self.engine.snapshot().queued.is_none());
        assert!(self.cli.sent.is_empty(), "a refusal sent a control or prompt");
    }

    async fn allowed(&mut self, settings: TurnSettings, mode: &str) -> (TurnId, Value) {
        let Accepted { turn } = self.attempt(settings).await else { panic!("prepared thread refused") };
        let (actual, frame) = self.prompt(INPUT, mode).await;
        assert_eq!(turn, actual);
        let hub = &self.engine.inner().harnesses;
        let slot = hub.session_slot(&hub.session_key(&self.project, self.harness, Some(&self.thread)).unwrap()).unwrap();
        let live = slot.open().lock().await.as_ref().unwrap().live.clone();
        assert_eq!(live.lock().unwrap().turns.last().unwrap().id, turn);
        self.check(Some(&turn)).await;
        (turn, frame)
    }

    async fn close(mut self) {
        assert!(self.engine.snapshot().queued.is_none());
        self.engine.shutdown().await;
        assert!(self.cli.sent.is_empty());
        assert!(self.calls.is_empty());
        while let Ok(n) = self.events.try_recv() {
            assert!(!matches!(n.event, Event::TurnStarted { .. } | Event::Queued { .. } | Event::Dequeued { .. }));
        }
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

#[tokio::test]
async fn both_native_harnesses_return_the_created_turn_for_identical_requests() {
    for h in [ClaudeCode, Antigravity] {
        let mut site = Native::open(h, false).await;
        let selected = selected(h, "default", "default");
        let (one, frame) = site.allowed(selected.clone(), "default").await;
        site.declined(selected.clone(), NotIdle).await;
        site.end(&one, &frame, false).await;
        let (two, frame) = site.allowed(selected, "default").await;
        assert_ne!(one, two);
        site.end(&two, &frame, false).await;
        site.close().await;
    }
}

#[tokio::test]
async fn native_stop_withdraws_calls_while_an_unended_turn_still_blocks_admission() {
    for h in [ClaudeCode, Antigravity] {
        let mut site = Native::open(h, false).await;
        let (turn, frame) = site.allowed(current(), "default").await;
        let (engine, thread) = (site.engine.clone(), site.thread.clone());
        let stop = tokio::spawn(async move { engine.interrupt(&thread).await });
        let request = site.cli.next().await.unwrap();
        site.check(None).await;
        if h == ClaudeCode {
            assert_eq!(request["request"]["subtype"], "interrupt");
            site.cli.say(&success(&request, json!({})));
        } else {
            assert_eq!(request["method"], "session/cancel");
        }
        stop.await.unwrap().unwrap();
        site.declined(selected(h, "other", "plan"), NotIdle).await;
        site.end(&turn, &frame, true).await;
        let (turn, frame) = site.allowed(current(), "default").await;
        site.end(&turn, &frame, false).await;
        site.close().await;
    }
}

#[tokio::test]
async fn a_reaped_session_with_an_open_output_pipe_cannot_take_another_prompt() {
    for harness in [ClaudeCode, Antigravity] {
        let site = Native::open(harness, false).await;
        let hub = &site.engine.inner().harnesses;
        let key = hub.session_key(&site.project, harness, Some(&site.thread)).unwrap();
        let slot = hub.session_slot(&key).unwrap();
        let session = slot.open().lock().await.as_ref().unwrap().session.clone();
        site.cli.process.exit(0);
        timeout(LIMIT, session.exited()).await.expect("process reaped");
        site.declined(current(), NeedsPreparation).await;
        site.close().await;
    }
}

#[tokio::test]
async fn an_admitted_native_turn_whose_prompt_write_fails_is_reported_as_failed() {
    for h in [ClaudeCode, Antigravity] {
        let mut site = Native::open(h, false).await;
        site.cli.sent.close();
        let Accepted { turn } = site.attempt(current()).await else { panic!("the write follows admission") };
        assert_eq!(site.started().await, turn);
        loop {
            if let Event::TurnEnded { turn: ended, state, .. } = site.event().await {
                assert_eq!(turn, ended);
                assert!(matches!(state, TurnState::Failed { .. }));
                break;
            }
        }
        site.close().await;
    }
}
