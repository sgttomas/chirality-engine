//! The shared-process and session-bound endpoints with scripted suppliers.
//! On Codex each app-server admits calls under the running thread's lease.
//! On Claude Code a session can run its own turn ahead of a queued command.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::fake::Wire;
use crate::Reach;
use crate::api::*;
use crate::mcp::Endpoint;

fn tools() -> AppTools {
    let tool = AppTool { name: "check".into(), description: "Check.".into(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask };
    AppTools {
        namespaces: vec![ToolNamespace { name: "estimate".into(), description: "Estimate tools.".into(), tools: vec![tool] }],
        handler: Arc::new(|call: ToolCall| async move { ToolOutput::text(format!("{} {} {}", call.thread.0, call.turn.0, call.project.0)) }),
    }
}

/// A call of `check` by `thread`, as Codex names it; `None` once nothing listens.
async fn call(endpoint: &Endpoint, id: u64, thread: &str) -> Option<Value> {
    let url = endpoint.servers().iter().find(|s| s.name() == "estimate").unwrap().url().strip_prefix("http://").unwrap();
    let (addr, path) = url.split_at(url.find('/').unwrap());
    let mut stream = tokio::net::TcpStream::connect(addr).await.ok()?;
    let body = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"check","arguments":{},"_meta":{"threadId":thread}}}).to_string();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        endpoint.authorization(),
        body.len()
    );
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await.ok()?;
    serde_json::from_str(response.split_once("\r\n\r\n")?.1).ok()
}

/// The answer to `thread`'s call once its turn is admitted, within a few seconds.
async fn admitted(endpoint: &Endpoint, first_id: u64, thread: &str) -> String {
    for id in first_id..first_id + 100 {
        if let Some(text) = call(endpoint, id, thread).await.and_then(|r| r["result"]["content"][0]["text"].as_str().map(str::to_owned)) {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("{thread}'s call was never admitted");
}

fn turn(method: &str, thread: &str, turn: &str) -> Value {
    json!({"method": method, "params": {"threadId": thread, "turn": {"id": turn, "status": if method == "turn/started" { "inProgress" } else { "completed" }, "items": []}}})
}

async fn refused(endpoint: &Endpoint, id: u64, thread: &str) -> bool {
    call(endpoint, id, thread).await.is_none_or(|reply| reply["error"].is_object())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_codex_process_has_an_endpoint_admitting_each_thread_under_its_own_turn() {
    let (engine, mut wires, wire, _, _): (_, _, Wire, _, _) = super::fake::start_engine("tool-plane", Some(tools())).await;
    place(&engine, &["a", "b"]);
    let old = engine.inner().plane.endpoint().expect("an endpoint for the running Codex");
    assert!(refused(&old, 1, "a").await, "no turn runs");
    wire.send(turn("turn/started", "a", "t1"));
    assert_eq!(admitted(&old, 2, "a").await, "a t1 scripted");
    assert!(refused(&old, 200, "b").await, "b's turn is not a's");
    assert!(refused(&old, 201, "stranger").await);
    wire.send(turn("turn/completed", "a", "t1"));
    for id in 300.. {
        if refused(&old, id, "a").await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    wire.send(turn("turn/started", "a", "t2"));
    assert_eq!(admitted(&old, 400, "a").await, "a t2 scripted");

    // Codex dies and is started again: its endpoint ends with it.
    wire.kill();
    let next = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.unwrap().expect("Codex is started again");
    for _ in 0..250 {
        if super::harness::codex_state(&engine.snapshot()).runtime == HarnessRuntime::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let new = engine.inner().plane.endpoint().expect("an endpoint for the new Codex");
    assert_ne!(new.authorization(), old.authorization());
    assert_ne!(new.servers()[0].url(), old.servers()[0].url());
    assert!(refused(&old, 500, "a").await, "the old endpoint admits nothing");
    assert!(refused(&new, 501, "a").await, "no lease carries over to the new process");
    next.send(turn("turn/started", "a", "t3"));
    assert_eq!(admitted(&new, 600, "a").await, "a t3 scripted");
    engine.shutdown().await;
    assert!(engine.inner().plane.endpoint().is_none());
    assert!(refused(&new, 700, "a").await, "nor after shutdown");
}

/// Whenever the engine shows no turn of a thread running, the thread holds no lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_status_saying_no_turn_runs_withdraws_the_threads_lease() {
    let (engine, _wires, wire, _, _): (_, _, Wire, _, _) = super::fake::start_engine("tool-plane-status", Some(tools())).await;
    place(&engine, &["a"]);
    let endpoint = engine.inner().plane.endpoint().unwrap();
    for (n, status) in ["idle", "systemError", "notLoaded"].into_iter().enumerate() {
        let started = format!("t{n}");
        wire.send(turn("turn/started", "a", &started));
        assert_eq!(admitted(&endpoint, 1000 * n as u64, "a").await, format!("a {started} scripted"));
        assert_eq!(engine.inner().plane.leases(), 1);
        wire.send(json!({"method": "thread/status/changed", "params": {"threadId": "a", "status": {"type": status}}}));
        for _ in 0..100 {
            if engine.inner().plane.leases() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(engine.inner().plane.leases(), 0, "{status}");
        assert_eq!(engine.inner().store.thread(&ThreadId("a".into())).unwrap().active_turn, None, "{status}");
        assert!(refused(&endpoint, 1000 * n as u64 + 500, "a").await, "{status}");
    }
    engine.shutdown().await;
}

/// A subagent the engine has not taken in holds a lease in its parent's
/// project; stopping it through the person's answer withdraws that lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopping_answer_withdraws_the_asking_subagents_lease() {
    let (engine, _wires, mut wire, _, _): (_, _, Wire, _, _) = super::fake::start_engine("tool-plane-stop", Some(tools())).await;
    place(&engine, &["a"]);
    engine.inner().store.set_parent(ThreadId("sub".into()), ThreadId("a".into()));
    let endpoint = engine.inner().plane.endpoint().unwrap();
    wire.send(turn("turn/started", "sub", "s1"));
    assert_eq!(admitted(&endpoint, 1, "sub").await, "sub s1 scripted");
    let question = json!({"questions": [{"header": "", "id": "q", "isOther": true, "question": "Which?"}], "threadId": "sub", "turnId": "s1", "itemId": "ask"});
    wire.send(json!({"id": 50, "method": "item/tool/requestUserInput", "params": question}));
    let mut pending = None;
    for _ in 0..100 {
        pending = engine.snapshot().pending.into_iter().next();
        if pending.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let request = pending.expect("the question reaches the person").id;
    let answering = tokio::spawn({
        let engine = engine.clone();
        async move { engine.answer(&request, Answer::Cancel).await }
    });
    assert_eq!(wire.next().await, json!({"id": 50, "result": {"answers": {}}}));
    wire.answer("turn/interrupt", json!({})).await;
    answering.await.unwrap().unwrap();
    assert_eq!(engine.inner().plane.leases(), 0);
    assert!(refused(&endpoint, 2, "sub").await);
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_application_tools_codex_is_served_the_engines_own_namespace_alone() {
    let served = |engine: &crate::Engine| engine.inner().plane.endpoint().expect("an endpoint").servers().iter().map(|s| s.name().to_owned()).collect::<Vec<_>>();
    let (engine, _wires, _wire, _, _) = super::fake::start_engine("tool-plane-none", None).await;
    assert_eq!(served(&engine), ["chirality"]);
    let empty = AppTools { namespaces: vec![], ..tools() };
    engine.shutdown().await;
    let (engine, _wires, wire, _, _) = super::fake::start_engine("tool-plane-empty", Some(empty)).await;
    place(&engine, &["a"]);
    wire.send(turn("turn/started", "a", "t1"));
    assert_eq!(served(&engine), ["chirality"], "no namespace is no application tools");
    engine.shutdown().await;
}

/// The scripted threads, each in a project of the engine's: only such a thread's call reaches the handler.
pub(super) fn place(engine: &crate::Engine, threads: &[&str]) {
    use chirality_engine_adapters::codex::codex_store::ThreadEntry;
    for thread in threads {
        engine.inner().store.upsert_thread(ThreadId((*thread).into()), None, false, |_| ThreadEntry {
            project: ProjectId("scripted".into()),
            cwd: "/scripted".into(),
            title: None,
            forked_from: None,
            updated_at: 0,
            settings: None,
            access_known: false,
            starting: None,
            active_turn: None,
            last_ended: None,
            unsettled: None,
            failed: None,
            unread: false,
            subagent: None,
        });
    }
}

#[tokio::test]
async fn an_application_cannot_take_the_engines_own_namespace() {
    let state = std::env::temp_dir().join(format!("chirality-reserved-{}", std::process::id()));
    let config = |tools: Option<AppTools>, external: Vec<ExternalServer>| EngineConfig { harnesses: HarnessesConfig { managed_dir: Some(state.join("managed")), ..HarnessesConfig::default() }, state_dir: state.clone(), workflow_roots: Vec::new(), tools, external };
    // Even declared exactly as the engine serves it.
    let own = chirality_engine_core::assignment::Binding::new().served(None);
    let as_served = AppTools { namespaces: own.tools().namespaces.clone(), ..tools() };
    let renamed = AppTools { namespaces: vec![ToolNamespace { name: "Chirality".into(), ..tools().namespaces[0].clone() }], ..tools() };
    for refused in [config(Some(as_served), Vec::new()), config(Some(renamed), Vec::new()), config(None, vec![ExternalServer { namespace: "chirality".into(), url: "http://127.0.0.1:9/mcp".into(), auth: None }])] {
        let Err(EngineError::Invalid { message }) = crate::new(refused) else { panic!("the engine's own namespace was taken") };
        assert!(message.contains("engine's own"), "{message}");
    }
    let _ = std::fs::remove_dir_all(state);
}

/// Exercise the session-bound endpoint through the real adapter and its scripted stream.
mod claude {
    use super::*;
    use crate::testkit::{
        fake,
        frames::StandIn,
        harness,
        indication::driver::{self, Channel},
    };
    use tokio::sync::broadcast::Receiver;

    struct Exchange {
        engine: crate::Engine,
        thread: ThreadId,
        project: ProjectId,
        cli: StandIn,
        channel: Channel,
        events: Receiver<Numbered>,
        root: std::path::PathBuf,
    }

    impl Exchange {
        async fn open() -> Self {
            let (engine, _, mut wire, _, folder) = fake::start_engine("claude-caller", Some(tools())).await;
            let project = fake::add_listing(&engine, &mut wire, &folder, vec![]).await.id;
            let (thread, cli, channel) = driver::claude(&engine, &project, "estimate").await;
            let events = engine.subscribe();
            Self { engine, thread, project, cli, channel, events, root: folder.parent().unwrap().into() }
        }

        async fn send(&mut self) -> (TurnId, Value) {
            self.engine
                .send(&self.thread, harness::text("Next"), TurnSettings { access: Access::Ask, values: Default::default() })
                .await
                .unwrap();
            let prompt = self.cli.next().await.unwrap();
            assert_eq!(prompt["message"]["content"], "Next");
            (self.started().await, prompt)
        }

        async fn started(&mut self) -> TurnId {
            loop {
                if let Event::TurnStarted { thread, turn } = self.event().await {
                    assert_eq!(thread, self.thread);
                    return turn;
                }
            }
        }

        async fn event(&mut self) -> Event {
            tokio::time::timeout(Duration::from_secs(5), self.events.recv()).await.expect("missing turn event").unwrap().event
        }

        async fn finish(&mut self, expected: &TurnId) {
            self.cli.say(&json!({"type":"result","subtype":"success","is_error":false}));
            self.ended(expected, TurnState::Completed).await;
            self.check(None).await;
        }

        async fn ended(&mut self, expected: &TurnId, outcome: TurnState) {
            loop {
                match self.event().await {
                    Event::TurnStarted { turn, .. } => panic!("unexpected extra turn {turn:?}"),
                    Event::TurnEnded { thread, turn, state } => {
                        assert_eq!((&thread, &turn, state), (&self.thread, expected, outcome));
                        break;
                    }
                    _ => {}
                }
            }
        }

        async fn stopping(&mut self) -> (tokio::task::JoinHandle<Result<()>>, Value) {
            let (engine, id) = (self.engine.clone(), self.thread.clone());
            let stopping = tokio::spawn(async move { engine.interrupt(&id).await });
            let request = self.cli.next().await.unwrap();
            assert_eq!(request["request"]["subtype"], "interrupt");
            (stopping, request["request_id"].clone())
        }

        fn confirm_stop(&self, id: Value, cancelled: &[Value]) {
            self.cli.say(&json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":{"cancelled":cancelled}}}));
        }

        async fn check(&self, turn: Option<&TurnId>) {
            self.cli.taken().await;
            let answer = self.channel.rpc("tools/call", json!({"name":"check","arguments":{}})).await;
            match turn {
                Some(turn) => assert_eq!(answer["result"]["content"][0]["text"], format!("{} {} {}", self.thread.0, turn.0, self.project.0)),
                None => assert_eq!(answer["error"]["code"], -32000, "unexpected tool dispatch: {answer}"),
            }
        }

        fn start_command(&self, prompt: &Value) {
            self.cli.say(&json!({"type":"command_lifecycle","state":"started","session_id":prompt["session_id"],"command_uuid":prompt["uuid"]}));
        }

        async fn close(self) {
            self.engine.shutdown().await;
            std::fs::remove_dir_all(self.root).unwrap();
        }
    }

    #[tokio::test]
    async fn a_suppliers_turn_before_the_command_starts_has_its_own_lease() {
        let mut x = Exchange::open().await;
        let (command, prompt) = x.send().await;
        x.cli.say(&json!({"type":"command_lifecycle","state":"queued","session_id":prompt["session_id"],"command_uuid":prompt["uuid"]}));
        x.check(None).await;
        x.cli.say(&json!({"type":"system","subtype":"init","session_id":prompt["session_id"],"permissionMode":"default"}));
        let supplier = x.started().await;
        assert_ne!(command, supplier);
        x.check(Some(&supplier)).await;
        x.finish(&supplier).await;
        x.start_command(&prompt);
        x.cli.say(&json!({"type":"system","subtype":"init","session_id":prompt["session_id"],"permissionMode":"default"}));
        x.check(Some(&command)).await;
        x.finish(&command).await;
        x.close().await;
    }

    #[tokio::test]
    async fn stop_withdraws_a_command_before_its_start_is_confirmed() {
        let mut x = Exchange::open().await;
        let (turn, prompt) = x.send().await;
        let (stopping, id) = x.stopping().await;
        x.start_command(&prompt);
        x.check(None).await;
        x.confirm_stop(id, &[]);
        stopping.await.unwrap().unwrap();
        x.finish(&turn).await;
        let (next, prompt) = x.send().await;
        x.start_command(&prompt);
        x.check(Some(&next)).await;
        x.finish(&next).await;
        x.close().await;
    }

    async fn supplier_during_stop(running: bool) {
        let mut x = Exchange::open().await;
        let (command, prompt) = x.send().await;
        if running {
            x.start_command(&prompt);
            x.check(Some(&command)).await;
        }
        let (stopping, id) = x.stopping().await;
        if running {
            x.finish(&command).await;
        }
        let init = json!({"type":"system","subtype":"init","session_id":prompt["session_id"]});
        x.cli.say(&init);
        let supplier = x.started().await;
        assert_ne!(supplier, command);
        x.check(None).await;
        // A supplier turn has no command UUID. An empty cancellation entry cannot end it.
        let cancelled = if running { vec![json!("")] } else { vec![prompt["uuid"].clone()] };
        x.confirm_stop(id, &cancelled);
        stopping.await.unwrap().unwrap();
        if !running {
            x.ended(&command, TurnState::Interrupted).await;
        }
        x.check(None).await;
        x.finish(&supplier).await;
        x.cli.say(&init);
        let later = x.started().await;
        x.check(None).await;
        x.finish(&later).await;
        let (fresh, prompt) = x.send().await;
        x.start_command(&prompt);
        x.check(Some(&fresh)).await;
        x.finish(&fresh).await;
        x.cli.say(&init);
        let own = x.started().await;
        x.check(Some(&own)).await;
        x.finish(&own).await;
        x.close().await;
    }

    #[tokio::test]
    async fn a_supplier_turn_during_stop_of_a_pending_command_cannot_restore_tools() {
        supplier_during_stop(false).await;
    }

    #[tokio::test]
    async fn a_supplier_turn_during_stop_of_a_running_command_cannot_restore_tools() {
        supplier_during_stop(true).await;
    }

    #[tokio::test]
    async fn an_init_naming_the_command_cannot_substitute_for_its_start() {
        for stopped in [false, true] {
            let mut x = Exchange::open().await;
            let (command, prompt) = x.send().await;
            if stopped {
                let (stopping, id) = x.stopping().await;
                x.confirm_stop(id, &[]);
                stopping.await.unwrap().unwrap();
            }
            x.cli.say(&json!({"type":"system","subtype":"init","session_id":prompt["session_id"],"user_message_uuids":[prompt["uuid"]]}));
            x.check(None).await;
            x.finish(&command).await;
            x.close().await;
        }
    }

    #[tokio::test]
    async fn an_init_without_a_session_can_report_activity_but_cannot_admit_a_call() {
        let mut x = Exchange::open().await;
        x.cli.say(&json!({"type":"system","subtype":"init"}));
        let own = x.started().await;
        x.check(None).await;
        x.finish(&own).await;
        x.close().await;
    }

    #[tokio::test]
    async fn a_closed_endpoint_cannot_lend_a_turn_another_lease() {
        for own in [true, false] {
            let mut x = Exchange::open().await;
            let hub = &x.engine.inner().harnesses;
            let key = hub.session_key(&x.project, Harness::ClaudeCode, Some(&x.thread)).unwrap();
            let slot = hub.session_slot(&key).unwrap();
            let tools = slot.open().lock().await.as_ref().unwrap().tools.clone().unwrap();
            tools.close().await;
            let started = if own {
                x.cli.say(&json!({"type":"system","subtype":"init","session_id":x.thread.0.strip_prefix("claudeCode:").unwrap()}));
                x.started().await
            } else {
                let (turn, prompt) = x.send().await;
                x.start_command(&prompt);
                turn
            };
            loop {
                if let Event::TurnEnded { turn, state, .. } = x.event().await {
                    assert_eq!(turn, started);
                    assert_eq!(state, TurnState::Failed { message: "The MCP bridge has closed.".into() });
                    break;
                }
            }
            x.close().await;
        }
    }

    #[tokio::test]
    async fn only_the_sessions_own_started_command_can_obtain_a_lease() {
        let mut x = Exchange::open().await;
        let (turn, prompt) = x.send().await;
        for frame in [
            json!({"type":"command_lifecycle","state":"started","session_id":prompt["session_id"],"command_uuid":"other"}),
            json!({"type":"command_lifecycle","state":"started","command_uuid":prompt["uuid"]}),
            json!({"type":"command_lifecycle","state":"started","session_id":prompt["session_id"],"command_uuid":prompt["uuid"],"parent_tool_use_id":"task"}),
            json!({"type":"user","uuid":prompt["uuid"]}),
            json!({"type":"system","subtype":"status","user_message_uuids":[prompt["uuid"]]}),
        ] {
            x.cli.say(&frame);
            x.check(None).await;
        }
        x.start_command(&prompt);
        x.check(Some(&turn)).await;
        x.finish(&turn).await;
        x.close().await;
    }
}
