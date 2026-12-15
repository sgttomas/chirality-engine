//! Control the supplier independently of the public event stream. In
//! particular, a turn can begin and even end before turn/start answers.
mod transport;

use super::*;
use crate::testkit::{
    fake,
    indication::{
        self,
        driver::{Channel, Driver},
        host::{Host, View},
    },
};
use TurnAdmission::{Accepted, NotIdle};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::{sync::broadcast, task::JoinHandle, time::timeout};

const INPUT: &str = "Inspect the selection.";
const LIMIT: Duration = Duration::from_secs(3);

struct Site {
    driver: Driver,
    channel: Option<Channel>,
    events: broadcast::Receiver<Numbered>,
}

impl Site {
    async fn open() -> Self {
        Self::observed(|_| ToolOutput::text("read")).await
    }

    async fn observed(handle: impl Fn(&ToolCall) -> ToolOutput + Send + Sync + 'static) -> Self {
        let host = Host::new(1, Arc::new(Mutex::new(indication::workbook(0))), (ThreadId("other".into()), View::Schedule));
        let mut tools = Host::tools(&host);
        tools.namespaces[0].tools.retain(|t| t.name == "inspect");
        tools.handler = Arc::new(move |call: ToolCall| {
            let answer = handle(&call);
            async move { answer }
        });
        let driver = Driver::configured(host, Harness::Codex, tools).await;
        let events = driver.engine.subscribe();
        Self { driver, channel: None, events }
    }

    fn submit(&self, input: &str, settings: TurnSettings) -> JoinHandle<Result<TurnAdmission>> {
        let d = &self.driver;
        let (engine, project, thread, input) = (d.engine.clone(), d.project.clone(), d.target.clone(), message(input));
        tokio::spawn(async move {
            timeout(Duration::from_secs(15), engine.try_start_turn(&project, &thread, input, settings))
                .await
                .expect("conditional start never settled on the scripted connection")
        })
    }

    fn status(&self) -> ThreadSummary {
        self.driver.engine.snapshot().threads.into_iter().find(|s| s.id == self.driver.target).unwrap()
    }

    async fn resume(&mut self, status: &str) {
        let d = &mut self.driver;
        let frame = d.codex.next().await;
        assert_eq!(frame["method"], "thread/resume");
        assert_eq!(frame["params"]["threadId"], d.target.0);
        self.channel = Some(Channel::offered(&frame["params"]["config"]["mcp_servers"]["work"], "http_headers"));
        let path = d.engine.snapshot().projects[0].path.clone();
        let mut loaded = fake::thread(&d.target.0, path.to_str().unwrap(), "Quantities");
        loaded["status"] = json!({"type":status});
        d.codex.send(json!({"id":frame["id"],"result":{"thread":loaded}}));
    }

    async fn prompt(&mut self, input: &str) -> Value {
        if self.channel.is_none() {
            self.resume("idle").await;
        }
        let frame = self.driver.codex.next().await;
        assert_eq!(frame["method"], "turn/start");
        assert_eq!(frame["params"]["threadId"], self.driver.target.0);
        assert_eq!(frame["params"]["input"][0]["text"], input);
        frame
    }

    fn accept(&self, frame: &Value, id: &str) {
        self.driver.codex.send(json!({"id":frame["id"],"result":turn(id)}));
    }

    async fn started(&mut self, id: &str) {
        let d = &self.driver;
        d.codex.send(json!({"method":"turn/started","params":{"threadId":d.target.0,"turn":turn(id)["turn"]}}));
        loop {
            if let Event::TurnStarted { thread, turn } = timeout(LIMIT, self.events.recv()).await.unwrap().unwrap().event {
                assert_eq!((&thread, turn.0.as_str()), (&d.target, id));
                break;
            }
        }
    }

    async fn busy(&self) {
        let before = self.driver.engine.snapshot();
        let attempt = self.submit("Leave this here.", settings("other"));
        assert_eq!(timeout(LIMIT, attempt).await.expect("waited behind another admission").unwrap().unwrap(), NotIdle);
        assert_eq!(self.driver.engine.snapshot().queued, before.queued);
        assert_eq!(self.status().settings, before.threads.iter().find(|t| t.id == self.driver.target).unwrap().settings);
    }

    async fn active(&mut self, id: &str) -> TurnId {
        let job = self.submit(INPUT, settings("m"));
        let frame = self.prompt(INPUT).await;
        self.accept(&frame, id);
        self.started(id).await;
        let turn = TurnId(id.into());
        assert_eq!(job.await.unwrap().unwrap(), Accepted { turn: turn.clone() });
        turn
    }

    async fn call(&mut self, turn: &TurnId) -> Value {
        let d = &mut self.driver;
        let params = json!({"name":"inspect","arguments":{},"_meta":{"threadId":d.target.0}});
        let result = self.channel.as_ref().unwrap().rpc("tools/call", params).await;
        let call = d.calls.try_recv().expect("handler entry");
        assert_eq!((&call.project, &call.thread, &call.turn), (&d.project, &d.target, turn));
        result["result"].clone()
    }

    async fn close(self) {
        let all = self.driver.close().await;
        assert!(!all.iter().any(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. })));
    }
}

#[tokio::test]
async fn identical_inputs_get_distinct_codex_turns_and_ordinary_steering_is_still_possible() {
    let mut site = Site::open().await;
    for id in ["one", "two"] {
        let active = site.active(id).await;
        assert_eq!(site.call(&active).await["content"][0]["text"], "read");
        site.busy().await;
        let d = &mut site.driver;
        let steer = d.engine.send(&d.target, message("Additional direction"), settings("m"));
        let (sent, ()) = tokio::join!(steer, async {
            let frame = d.codex.next().await;
            assert_eq!(frame["method"], "turn/steer");
            assert_eq!(frame["params"]["expectedTurnId"], id);
            assert_eq!(frame["params"]["input"][0]["text"], "Additional direction");
            d.codex.send(json!({"id":frame["id"],"result":{}}));
        });
        sent.unwrap();
        assert_eq!(site.call(&active).await["content"][0]["text"], "read");
        site.driver.finish(&active).await;
    }
    site.close().await;
}

#[tokio::test]
async fn ordinary_and_conditional_codex_turns_each_observe_their_own_access_limits() {
    let mut site = Site::open().await;
    let (e, t) = (site.driver.engine.clone(), site.driver.target.clone());
    assert!(!e.snapshot().harnesses.iter().find(|h| h.harness == Harness::Codex).unwrap().capabilities.session_settings);
    for (n, (level, assigned)) in
        [(Access::ReadOnly, false), (Access::Ask, false), (Access::FullAccess, false), (Access::Ask, true)].into_iter().enumerate()
    {
        if assigned {
            e.inner().store.bound(&t);
        }
        for conditional in [false, true] {
            let id = format!("case-{n}-{conditional}");
            let mut selected = settings("chosen-model");
            selected.values.insert("effort".into(), "high".into());
            selected.access = level;
            let project = site.driver.project.clone();
            let start = async {
                if conditional {
                    assert_eq!(
                        e.try_start_turn(&project, &t, message(INPUT), selected.clone()).await.unwrap(),
                        Accepted { turn: TurnId(id.clone()) }
                    );
                } else {
                    e.send(&t, message(INPUT), selected.clone()).await.unwrap();
                }
            };
            let frame = async {
                let frame = site.prompt(INPUT).await;
                let params = &frame["params"];
                assert_eq!(params["model"], "chosen-model");
                assert_eq!(params["effort"], "high");
                assert_eq!(params["approvalsReviewer"], "user");
                let (approval, sandbox) = match level {
                    Access::ReadOnly => ("on-request", json!({"type":"readOnly","networkAccess":false})),
                    Access::FullAccess => ("never", json!({"type":"dangerFullAccess"})),
                    Access::Ask => (
                        "on-request",
                        json!({"type":"workspaceWrite","writableRoots":[],"networkAccess":false,"excludeTmpdirEnvVar":assigned,"excludeSlashTmp":assigned}),
                    ),
                    _ => unreachable!(),
                };
                assert_eq!(params["approvalPolicy"], approval);
                assert_eq!(params["sandboxPolicy"], sandbox);
                site.accept(&frame, &id);
                site.started(&id).await;
            };
            tokio::join!(start, frame);
            site.driver.finish(&TurnId(id)).await;
            assert_eq!(site.status().settings, Some(selected));
        }
    }
    site.close().await;
}

#[tokio::test]
async fn activity_at_resume_and_before_publication_withholds_each_attempt() {
    let mut site = Site::open().await;
    let before = site.status();
    for first in [true, false] {
        let job = site.submit(INPUT, settings("do-not-save"));
        if first {
            site.resume("active").await;
        } else {
            site.driver.codex.answer("thread/read", json!({"thread":{"id":site.driver.target.0,"status":{"type":"active"},"cwd":"/"}})).await;
        }
        assert_eq!(timeout(LIMIT, job).await.unwrap().unwrap().unwrap(), NotIdle);
        assert_eq!(site.status(), before);
        site.driver.codex.quiet().await;
    }
    let id = site.driver.target.clone();
    let held = site.submit(INPUT, settings("other"));
    let frame = site.driver.codex.next().await;
    assert_eq!(frame["method"], "thread/read");
    site.driver.codex.send(json!({"method":"thread/status/changed","params":{"threadId":id.0,"status":{"type":"active"}}}));
    site.driver.codex.send(json!({"id":frame["id"],"result":{"thread":fake::thread(&id.0,"/","title")}}));
    assert_eq!(timeout(LIMIT, held).await.unwrap().unwrap().unwrap(), NotIdle);
    assert_eq!(site.status().status, ThreadStatus::Idle);
    site.busy().await;
    site.driver.codex.send(json!({"method":"thread/status/changed","params":{"threadId":id.0,"status":{"type":"idle"}}}));
    site.driver.codex.quiet().await;
    let next = site.active("after-idle").await;
    site.driver.finish(&next).await;
    site.close().await;
}

#[tokio::test]
async fn a_start_stays_exclusive_when_the_first_caller_leaves_or_the_turn_ends_early() {
    for abandoned in [false, true] {
        let mut site = Site::open().await;
        let caller = site.submit(INPUT, settings("m"));
        let frame = site.prompt(INPUT).await;
        assert_eq!(site.status().status, ThreadStatus::Idle);
        if abandoned {
            caller.abort();
            assert!(caller.await.unwrap_err().is_cancelled());
            site.busy().await;
            let d = &site.driver;
            let bad = d.engine.try_start_turn(&ProjectId("wrong".into()), &d.target, message("wrong project"), settings("m")).await;
            assert!(matches!(bad, Err(EngineError::NotFound { .. })));
            site.busy().await;
            site.accept(&frame, "first");
            site.started("first").await;
            site.driver.finish(&TurnId("first".into())).await;
        } else {
            site.started("fast").await;
            site.driver.finish(&TurnId("fast".into())).await;
            assert_eq!(site.status().status, ThreadStatus::Idle);
            site.busy().await;
            site.busy().await;
            site.accept(&frame, "fast");
            assert_eq!(caller.await.unwrap().unwrap(), Accepted { turn: TurnId("fast".into()) });
        }
        let next = site.active("second").await;
        site.driver.finish(&next).await;
        site.close().await;
    }
}

#[tokio::test]
async fn failed_and_reused_turn_replies_never_yield_a_fresh_acceptance_or_an_automatic_retry() {
    let mut site = Site::open().await;
    let original = site.active("original").await;
    site.driver.finish(&original).await;
    for reply in [None, Some("original"), Some("")] {
        let job = site.submit(INPUT, settings("m"));
        let request = site.prompt(INPUT).await;
        match reply {
            None => site.driver.codex.send(json!({"id":request["id"],"error":{"code":-32602,"message":"declined"}})),
            Some(id) => site.accept(&request, id),
        }
        assert!(matches!(job.await.unwrap(), Err(EngineError::Supplier { .. })));
        assert!(site.driver.engine.snapshot().queued.is_none());
        site.driver.codex.quiet().await;
    }
    let next = site.active("fresh").await;
    site.driver.finish(&next).await;
    site.close().await;
}

#[tokio::test]
async fn a_receipt_can_follow_a_call_and_cannot_authorize_a_different_turn() {
    let expected = Arc::new(Mutex::new(None));
    let mut site = Site::observed({
        let expected = expected.clone();
        move |call| {
            if expected.lock().unwrap().as_ref() == Some(&call.turn) { ToolOutput::text("matched") } else { ToolOutput::failure("not matched") }
        }
    })
    .await;
    let start = site.submit(INPUT, settings("m"));
    let frame = site.prompt(INPUT).await;
    site.started("early").await;
    let early = TurnId("early".into());
    assert_eq!(site.call(&early).await["isError"], true);
    assert!(!start.is_finished());
    site.accept(&frame, "early");
    let Accepted { turn } = start.await.unwrap().unwrap() else { panic!("missing acceptance") };
    assert_eq!(turn, early);
    *expected.lock().unwrap() = Some(turn.clone());
    assert_eq!(site.call(&turn).await["content"][0]["text"], "matched");
    site.driver.finish(&turn).await;
    let other = site.active("other").await;
    assert_eq!(site.call(&other).await["isError"], true);
    site.driver.finish(&other).await;
    site.close().await;
}

#[tokio::test]
async fn losing_the_reply_after_an_application_effect_is_an_error_without_a_resend() {
    let observed = Arc::new(Mutex::new(Vec::new()));
    let mut site = Site::observed({
        let observed = observed.clone();
        move |call| {
            observed.lock().unwrap().push(call.turn.clone());
            ToolOutput::text("inspected")
        }
    })
    .await;
    let job = site.submit(INPUT, settings("m"));
    let _frame = site.prompt(INPUT).await;
    site.started("lost").await;
    let id = TurnId("lost".into());
    assert_eq!(site.call(&id).await["content"][0]["text"], "inspected");
    assert!(!job.is_finished());
    site.driver.codex.kill();
    assert!(matches!(timeout(Duration::from_secs(6), job).await.unwrap().unwrap(), Err(EngineError::Unavailable { .. })));
    assert_eq!(*observed.lock().unwrap(), [id]);
    site.close().await;
}
