//! The supplier side of the exchange. Observe the inputs Engine actually sent
//! and use only the endpoints offered to the scripted suppliers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use super::host::{Host, Reference, Refusal, Shared};
use crate::testkit::{ceiling::Given, fake, frames, harness, mcp_replay};
use crate::{
    Access, AppTools, Engine, Event, Harness, HarnessAction, InstallState, ItemBody, Numbered, ProjectId, Reach, ThreadId, ThreadStatus,
    ToolCall, TurnId, TurnSettings, TurnState,
};

#[derive(Clone)]
pub struct Channel {
    url: String,
    authorization: String,
}

impl Channel {
    pub(in crate::testkit) fn offered(config: &Value, headers: &str) -> Self {
        Self {
            url: config["url"].as_str().expect("offered server").into(),
            authorization: config[headers]["Authorization"].as_str().expect("server authorization").into(),
        }
    }

    pub(in crate::testkit) fn acp(server: &Value) -> Self {
        assert_eq!(server["headers"][0]["name"], "Authorization");
        Self {
            url: server["url"].as_str().unwrap().into(),
            authorization: server["headers"][0]["value"].as_str().unwrap().into(),
        }
    }

    pub async fn rpc(&self, method: &str, params: Value) -> Value {
        let id = uuid::Uuid::new_v4().to_string();
        let body = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        let response = tokio::time::timeout(Duration::from_secs(10), mcp_replay::post(&self.url, &self.authorization, &body.to_string()))
            .await
            .expect("the bridge answers")
            .unwrap();
        assert_eq!(response["id"], id);
        response
    }

    async fn request(&self, method: &str, params: Value) -> Value {
        let response = self.rpc(method, params).await;
        assert!(response["result"].is_object(), "bridge refusal: {}", response["error"]);
        response["result"].clone()
    }

    async fn list(&self) -> Value {
        self.request("tools/list", json!({})).await["tools"].clone()
    }
}

pub struct Prompt {
    pub question: String,
    pub reference: Reference,
    pub turn: TurnId,
}

pub struct Answer {
    pub call: ToolCall,
    pub text: String,
    pub failed: bool,
}

pub struct Driver {
    pub engine: Engine,
    pub project: ProjectId,
    pub target: ThreadId,
    pub other: ThreadId,
    pub events: Vec<Event>,
    pub host: Shared,
    pub codex: fake::Wire,
    pub(in crate::testkit) native: Option<frames::StandIn>,
    server: Option<Channel>,
    signals: broadcast::Receiver<Numbered>,
    pub calls: mpsc::UnboundedReceiver<ToolCall>,
    root: PathBuf,
    sequence: u64,
    count: usize,
    resumes: usize,
}

fn settings(native: bool) -> TurnSettings {
    if native { TurnSettings { access: Access::Ask, values: Default::default() } } else { harness::settings(Access::Ask) }
}

async fn next(events: &mut broadcast::Receiver<Numbered>) -> Numbered {
    tokio::time::timeout(Duration::from_secs(5), events.recv()).await.expect("missing Engine event").unwrap()
}

impl Driver {
    pub async fn open(host: Shared, supplier: Harness) -> Self {
        let tools = Host::tools(&host);
        Self::configured(host, supplier, tools).await
    }

    pub async fn configured(host: Shared, supplier: Harness, mut tools: AppTools) -> Self {
        let (sent, calls) = mpsc::unbounded_channel();
        let handler = tools.handler;
        tools.handler = Arc::new(move |call: ToolCall| {
            sent.send(call.clone()).unwrap();
            handler.call(call)
        });
        let (engine, _, mut codex, _, folder) = fake::start_engine("indication", Some(tools)).await;
        let other = ThreadId("other".into());
        let mut listed = vec![fake::thread(&other.0, "", "An unrelated conversation")];
        if supplier == Harness::Codex {
            listed.push(fake::thread("chosen", "", "Quantities"));
        }
        let project = fake::add_listing(&engine, &mut codex, &folder, listed).await.id;
        let (target, native, server) = match supplier {
            Harness::ClaudeCode => {
                let (thread, wire, channel) = claude(&engine, &project, "work").await;
                (thread, Some(wire), Some(channel))
            }
            Harness::Codex => (ThreadId("chosen".into()), None, None),
            _ => unreachable!(),
        };
        host.lock().unwrap().listen(&engine);
        let signals = engine.subscribe();
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.threads.len(), 2);
        for id in [&target, &other] {
            assert!(snapshot.threads.iter().any(|t| t.id == *id && t.project == project && t.status == ThreadStatus::Idle));
        }
        let state = snapshot.harnesses.iter().find(|s| s.harness == supplier).unwrap();
        assert_eq!(state.capabilities.offers(HarnessAction::Steer), native.is_none());
        Self {
            engine,
            project,
            target,
            other,
            events: vec![],
            host,
            codex,
            native,
            server,
            signals,
            calls,
            root: folder.parent().unwrap().into(),
            sequence: snapshot.seq,
            count: 0,
            resumes: 0,
        }
    }

    async fn observe(&mut self, until: impl Fn(&Event) -> bool) {
        loop {
            let n = next(&mut self.signals).await;
            if n.seq <= self.sequence && self.events.is_empty() {
                continue;
            }
            assert_eq!(n.seq, self.sequence + 1);
            self.sequence = n.seq;
            let reached = until(&n.event);
            self.events.push(n.event);
            if reached {
                break;
            }
        }
    }

    // A native send during a running turn succeeds before the supplier sees it.
    pub async fn enqueue(&mut self, key: &Reference) -> String {
        tokio::time::timeout(Duration::from_secs(5), Host::ask(&self.host, &self.engine, key, settings(true)))
            .await
            .expect("a queued send returns while the first turn runs")
            .unwrap();
        let queue = self.engine.snapshot().queued.unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].thread, self.target);
        self.observe(|e| matches!(e, Event::Queued { queued } if queued == &queue[0])).await;
        assert!(self.native.as_ref().unwrap().sent.is_empty());
        queue[0].message.text.clone()
    }

    pub async fn send(&mut self, key: &Reference) -> Prompt {
        let (engine, host) = (self.engine.clone(), self.host.clone());
        let sending = Host::ask(&host, &engine, key, settings(self.native.is_some()));
        let (sent, prompt) = tokio::join!(sending, self.receive());
        sent.unwrap();
        prompt
    }

    pub async fn receive(&mut self) -> Prompt {
        self.count += 1;
        let text = match &mut self.native {
            Some(claude) => {
                let frame = claude.next().await.unwrap();
                assert_eq!(frame["type"], "user");
                assert_eq!(format!("claudeCode:{}", frame["session_id"].as_str().unwrap()), self.target.0);
                begin(claude, &frame);
                frame["message"]["content"].as_str().unwrap().to_owned()
            }
            None => self.codex_input().await,
        };
        self.observe(|e| {
            matches!(e, Event::Item { item, .. }
            if matches!(&item.body, ItemBody::UserMessage { text: actual, .. } if *actual == text))
        })
        .await;
        let Some(Event::Item { thread, turn, .. }) = self.events.last() else { unreachable!() };
        assert_eq!(thread, &self.target);
        assert!(
            self.events
                .iter()
                .rev()
                .find(|e| matches!(e, Event::TurnStarted { .. } | Event::TurnEnded { .. }))
                .is_some_and(|e| matches!(e, Event::TurnStarted { thread: t, turn: id } if id == turn && t == thread))
        );
        let (question, reference) = text.rsplit_once("\nReference ").expect("a local reference");
        Prompt { question: question.into(), reference: Reference(reference.into()), turn: turn.clone() }
    }

    pub async fn no_dispatch(&mut self, key: &Reference, reason: Refusal) {
        let before = self.engine.snapshot();
        let result = tokio::time::timeout(Duration::from_secs(5), Host::ask(&self.host, &self.engine, key, settings(self.native.is_some())))
            .await
            .unwrap();
        assert_eq!(result, Err(reason));
        assert_eq!(self.engine.snapshot().queued, before.queued);
        self.codex.quiet().await;
    }

    async fn codex_input(&mut self) -> String {
        let thread = &self.target.0;
        let mut frame = self.codex.next().await;
        if frame["method"] == "thread/resume" {
            self.resumes += 1;
            assert_eq!(frame["params"]["threadId"], *thread);
            let server = Channel::offered(&frame["params"]["config"]["mcp_servers"]["work"], "http_headers");
            assert_eq!(server.list().await[0]["name"], "inspect");
            self.server = Some(server);
            let cwd = self.root.join("project");
            self.codex.send(json!({"id":frame["id"],"result":{"thread":fake::thread(thread, cwd.to_str().unwrap(), "Quantities")}}));
            frame = self.codex.next().await;
        }
        assert_eq!(frame["params"]["threadId"], *thread);
        let input = &frame["params"]["input"];
        assert_eq!(input.as_array().unwrap().len(), 1);
        let turn = if frame["method"] == "turn/start" {
            let id = format!("turn-{}", self.count);
            let turn = fake::turn(&id, "inProgress", json!([]));
            self.codex.send(json!({"id":frame["id"],"result":{"turn":turn}}));
            self.codex.send(json!({"method":"turn/started","params":{"threadId":thread,"turn":turn}}));
            id
        } else {
            assert_eq!(frame["method"], "turn/steer");
            self.codex.send(json!({"id":frame["id"],"result":{}}));
            frame["params"]["expectedTurnId"].as_str().unwrap().to_owned()
        };
        let item = json!({"type":"userMessage","id":format!("in-{}", self.count),"content":input});
        self.codex.send(json!({"method":"item/completed","params":{"threadId":thread,"turnId":turn,"item":item}}));
        input[0]["text"].as_str().unwrap().into()
    }

    pub async fn inspect(&mut self, echo: Option<&Reference>, turn: &TurnId) -> Answer {
        let args = echo.map_or(json!({}), |key| json!({"reference":key}));
        self.invoke("inspect", args, turn).await
    }

    pub fn channel(&self) -> &Channel {
        self.server.as_ref().expect("endpoint received from the supplier configuration")
    }

    pub async fn offered(&self) -> Vec<String> {
        let list = self.channel().list().await;
        list.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect()
    }

    pub async fn resume(&mut self, key: &Reference) -> Prompt {
        assert!(self.native.is_none());
        let target = self.target.clone();
        let prior = self.resumes;
        let previous = self.server.take().unwrap();
        self.codex.send(json!({"method":"thread/closed","params":{"threadId":target.0}}));
        // The following name change has crossed the same stream when it reaches the host.
        self.codex.send(json!({"method":"thread/name/updated","params":{"threadId":target.0,"threadName":"Unloaded"}}));
        self.observe(|e| matches!(e, Event::Thread { thread } if thread.id == target && thread.title.as_deref() == Some("Unloaded"))).await;
        let params = json!({"name":"highlight","arguments":{"reference":key},"_meta":{"threadId":target.0}});
        let late = previous.rpc("tools/call", params).await;
        assert_eq!(late["error"]["code"], -32000);
        assert!(self.calls.is_empty());
        let prompt = self.send(key).await;
        assert_eq!(self.resumes, prior + 1);
        let offered = self.server.as_ref().unwrap();
        assert!(offered.url == previous.url && offered.authorization == previous.authorization, "the same Codex process endpoint");
        prompt
    }

    pub async fn invoke(&mut self, tool: &str, args: Value, turn: &TurnId) -> Answer {
        let mut params = json!({"name":tool,"arguments":args});
        if self.native.is_none() {
            params["_meta"] = json!({"threadId":self.target.0});
        }
        let result = self.server.as_ref().unwrap().request("tools/call", params).await;
        let call = self.calls.try_recv().expect("the real handler was invoked");
        assert!(self.calls.is_empty());
        assert_eq!((&call.project, &call.thread, &call.turn), (&self.project, &self.target, turn));
        assert_eq!(call.namespace.as_deref(), Some("work"));
        assert_eq!(call.tool, tool);
        assert_eq!(serde_json::from_str::<Value>(&call.arguments).unwrap(), args);
        assert_eq!(result["content"].as_array().unwrap().len(), 1);
        let text = result["content"][0]["text"].as_str().unwrap().into();
        Answer { call, text, failed: result["isError"] == true }
    }

    pub async fn return_answer(&mut self, answer: &Answer) {
        let turn = &answer.call.turn;
        let text = &answer.text;
        let id = uuid::Uuid::new_v4().to_string();
        if let Some(claude) = &self.native {
            assert!(claude.sent.is_empty(), "a second prompt arrived before the reply");
            let session = self.target.0.strip_prefix("claudeCode:").unwrap();
            claude.say(&json!({"type":"assistant","session_id":session,"uuid":id,
                "message":{"id":id,"role":"assistant","content":[{"type":"text","text":text}]}}));
            end(claude, session, text);
        } else {
            let item = json!({"id":id,"type":"agentMessage","text":text});
            self.codex.send(json!({"method":"item/completed","params":{"threadId":self.target.0,"turnId":turn.0,"item":item}}));
        }
        self.observe(|e| {
            matches!(e, Event::Item { thread, turn: t, item } if thread == &answer.call.thread && t == turn &&
            item.done && matches!(&item.body, ItemBody::AgentMessage { text: actual, .. } if actual == text))
        })
        .await;
    }

    pub async fn finish(&mut self, turn: &TurnId) {
        let thread = self.target.clone();
        if self.native.is_none() {
            self.codex.send(json!({"method":"turn/completed","params":{"threadId":thread.0,"turn":fake::turn(&turn.0,"completed",json!([]))}}));
        }
        self.observe(|e| matches!(e, Event::TurnEnded { thread: t, turn: id, state: TurnState::Completed } if *t == thread && id == turn)).await;
    }

    pub async fn archive(&mut self, key: &Reference) {
        let thread = self.target.clone();
        let (archived, ()) = tokio::join!(self.engine.archive(&thread), async {
            let frame = self.codex.next().await;
            assert_eq!(frame["method"], "thread/archive");
            assert_eq!(frame["params"]["threadId"], thread.0);
            self.codex.send(json!({"id":frame["id"],"result":{}}));
        });
        archived.unwrap();
        self.observe(|e| matches!(e, Event::ThreadRemoved { thread: id } if id == &thread)).await;
        let remaining = self.engine.snapshot().threads;
        let [other] = remaining.as_slice() else { panic!("only the unselected thread should remain") };
        assert_eq!((&other.id, &other.status), (&self.other, &ThreadStatus::Idle));

        let params = json!({"name":"inspect","arguments":{"reference":key},"_meta":{"threadId":thread.0}});
        let refused = self.server.as_ref().unwrap().rpc("tools/call", params).await;
        assert_eq!(refused["error"]["code"], -32000);
        assert!(refused.get("result").is_none());
        assert!(self.calls.is_empty(), "the archived lease reached the handler");
    }

    fn check_destination(&self) {
        assert!(self.events.iter().all(|e| match e {
            Event::TurnStarted { thread, .. }
            | Event::TurnEnded { thread, .. }
            | Event::Item { thread, .. }
            | Event::ItemDelta { thread, .. } => thread == &self.target,
            Event::Queued { queued } => queued.thread == self.target,
            _ => true,
        }));
    }

    pub fn select_other(&mut self) -> Vec<Event> {
        self.check_destination();
        std::mem::swap(&mut self.target, &mut self.other);
        std::mem::take(&mut self.events)
    }

    pub async fn close(mut self) -> Vec<Event> {
        assert!(self.engine.snapshot().queued.is_none());
        assert!(self.calls.is_empty());
        self.engine.shutdown().await;
        loop {
            match self.signals.try_recv() {
                Ok(n) => {
                    assert_eq!(n.seq, self.sequence + 1);
                    self.sequence = n.seq;
                    self.events.push(n.event);
                }
                Err(broadcast::error::TryRecvError::Lagged(count)) => panic!("lost {count} events"),
                Err(_) => break,
            }
        }
        self.check_destination();
        if let Some(native) = &self.native {
            assert!(native.sent.is_empty());
        }
        self.codex.quiet().await;
        std::fs::remove_dir_all(self.root).unwrap();
        self.events
    }
}

fn begin(wire: &frames::StandIn, prompt: &Value) {
    wire.say(&json!({"type":"command_lifecycle","session_id":prompt["session_id"],
        "command_uuid":prompt["uuid"],"state":"started"}));
}

fn end(wire: &frames::StandIn, session: &str, text: &str) {
    wire.say(&json!({"type":"result","subtype":"success","is_error":false,"session_id":session,"result":text}));
}

pub(in crate::testkit) async fn claude(engine: &Engine, project: &ProjectId, namespace: &str) -> (ThreadId, frames::StandIn, Channel) {
    let (frames, mut wire) = frames::stand_in();
    let given = Arc::new(Given::default());
    given.frames.lock().unwrap().push_back(frames);
    engine.checked().await;
    assert!(engine.inner().harnesses.suppliers.set(given).is_ok());
    engine.inner().installs.publish(
        Harness::ClaudeCode,
        InstallState::Ready {
            version: chirality_engine_install::versions(Harness::ClaudeCode).tested.into(),
            path: "/scripted/claude".into(),
            update_available: None,
            rollback_version: None,
        },
    );
    let mut events = engine.subscribe();
    let opening = engine.start_thread(project, Harness::ClaudeCode, harness::text("Ready"), settings(true));
    let (opened, server) = tokio::join!(opening, async {
        let init = wire.next().await.unwrap();
        assert_eq!(init["request"]["subtype"], "initialize");
        let servers = init["request"]["mcpServers"].as_object().unwrap();
        let channel = Channel::offered(&servers[namespace], "headers");
        let success = |request: &Value, reply: Value| {
            json!({"type":"control_response",
            "response":{"subtype":"success","request_id":request["request_id"],"response":reply}})
        };
        wire.say(&success(
            &init,
            json!({"mcp_servers_applied":true,"current_permission_mode":"default",
            "models":[{"value":"default","displayName":"Default"}]}),
        ));
        let status = wire.next().await.unwrap();
        assert_eq!(status["request"]["subtype"], "mcp_status");
        let mut connected = vec![];
        for (name, config) in servers {
            let tools = Channel::offered(config, "headers").list().await;
            connected.push(json!({"name":name,"status":"connected","source":"dynamic","tools":tools}));
        }
        wire.say(&success(&status, json!({"mcpServers":connected})));
        let prompt = wire.next().await.unwrap();
        assert_eq!(prompt["message"]["content"], "Ready");
        begin(&wire, &prompt);
        let session = prompt["session_id"].as_str().unwrap();
        wire.say(&json!({"type":"system","subtype":"init","session_id":session,"permissionMode":"default"}));
        end(&wire, session, "Ready");
        channel
    });
    let thread = opened.unwrap();
    loop {
        if let Event::TurnEnded { thread: t, state, .. } = next(&mut events).await.event {
            assert_eq!((&t, state), (&thread, TurnState::Completed));
            break;
        }
    }
    (thread, wire, server)
}
