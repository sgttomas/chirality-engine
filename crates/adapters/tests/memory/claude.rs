//! The contained allocator harness with Claude Code's recorded startup,
//! messages and catalog call. Only the fresh prompt UUID varies.
use chirality_engine_adapters::contained::{claude::ContainedClaude, *};
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

use super::harness::{Host, Plane, answering, bounded, catalog, config, run};
use super::{LIMITS, World, meter, scenario};

struct Session {
    session: Arc<ContainedClaude>,
    events: ContainedEvents,
    host: Host,
    tape: Vec<Value>,
    plane: Option<Plane>,
    id: Uuid,
}

fn line(entry: &Value) -> Value {
    serde_json::from_str(entry["line"].as_str().unwrap()).unwrap()
}

impl Session {
    fn new(world: &World) -> Session {
        let tape: Vec<Value> = include_str!("../fixtures/contained/claude_catalog.ndjson").lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let id =
            Uuid::parse_str(line(tape.iter().find(|e| e["type"] == "outbound" && line(e)["type"] == "user").unwrap())["session_id"].as_str().unwrap())
                .unwrap();
        let (config, host) = config(LIMITS, catalog(answering(), 16), &world.supplier, "/scratch/work");
        let (session, events) = meter::session(|| ContainedClaude::new(config, id)).unwrap();
        Session { session: Arc::new(session), events, host, tape, plane: None, id }
    }

    async fn open(world: &World) -> Session {
        let mut s = Self::new(world);
        let connect = run(&s.session, |session| Box::pin(async move { session.connect().await }));
        for entry in &s.tape {
            match entry["type"].as_str().unwrap() {
                "outbound" if line(entry)["type"] == "user" => break,
                "outbound" => {
                    let sent = s.host.written().await;
                    if sent["request"]["subtype"] == "initialize" {
                        s.plane = Some(Plane::claude(&sent));
                    }
                }
                "inbound" => {
                    s.host.feed(|| entry["line"].as_str().unwrap().to_owned()).await;
                }
                "mcp_request" => {
                    let (status, _) = world.codex.recorded(s.plane.as_ref().unwrap(), entry).await;
                    let recorded = s.tape.iter().find(|e| e["type"] == "mcp_response" && e["seq"] == entry["seq"]).unwrap();
                    assert_eq!(recorded["status"], status);
                }
                _ => {}
            }
        }
        connect.await.unwrap().unwrap();
        s
    }

    async fn start(&mut self, length: usize) -> String {
        let text = "x".repeat(length);
        let sent = run(&self.session, move |session| Box::pin(async move { session.send_text(&text).await })).await.unwrap().unwrap();
        let written = self.host.written().await;
        assert_eq!(written["uuid"], sent.0);
        assert_eq!(written["message"]["content"].as_str().unwrap().len(), length);
        let id = written["uuid"].as_str().unwrap().to_owned();
        drop(sent);
        id
    }

    async fn turn(&mut self, world: &World, n: i64) {
        let id = self.start(if n == 1 { 4 } else { 130_800 }).await;
        let mut recorded = None;
        for entry in &self.tape {
            match entry["type"].as_str().unwrap() {
                "outbound" if line(entry)["type"] == "user" => recorded = Some(line(entry)["uuid"].as_str().unwrap().to_owned()),
                "inbound" if recorded.is_some() => {
                    self.host.feed(|| entry["line"].as_str().unwrap().replace(recorded.as_ref().unwrap(), &id)).await;
                }
                "mcp_request" if entry["request"]["method"] == "tools/call" => {
                    let (status, reply) = world
                        .codex
                        .post(self.plane.as_ref().unwrap(), || {
                            let mut call = entry["request"].clone();
                            call["id"] = json!(n);
                            call.to_string()
                        })
                        .await;
                    assert_eq!(status, 200);
                    assert_eq!(reply["result"]["content"][0]["text"], "solve answered");
                }
                _ => {}
            }
        }
        let mut ended = false;
        while let Ok(Some(event)) = self.events.try_recv() {
            ended |= matches!(event, ContainedEvent::Notification { method: Method::TurnCompleted, .. });
        }
        assert!(ended && self.session.terminal_cause().is_none());
    }

    async fn finish(self, cause: TerminationCause) {
        meter::session(|| self.session.close());
        assert_eq!(self.session.terminal_cause(), Some(cause));
        bounded("Claude Code finished", self.session.finished()).await;
        if meter::measured() {
            assert!(meter::settled().await <= 64 * 1024);
        }
    }
}

pub async fn scenarios(world: &World) {
    scenario("Claude Code closed before connect", &LIMITS, || async {
        Session::new(world).finish(TerminationCause::HostClosed).await;
    })
    .await;
    scenario("Claude Code recorded calls, fixed reservation after startup", &LIMITS, || async {
        let mut s = Session::open(world).await;
        let startup = meter::settled().await;
        for n in 1..=2 {
            s.turn(world, n).await;
            assert_eq!(meter::settled().await, startup);
        }
        s.finish(TerminationCause::HostClosed).await;
    })
    .await;
    for (label, len) in [("Claude Code unread string budget", 70_000), ("Claude Code full event ring", 1)] {
        scenario(label, &LIMITS, || async {
            let mut s = Session::open(world).await;
            let id = s.start(2).await;
            s.host.feed(|| json!({"type":"command_lifecycle","state":"started","session_id":s.id.to_string(),"command_uuid":id}).to_string()).await;
            drop(s.events.recv().await);
            let message = json!({"role":"assistant","content":[{"type":"text","text":"x".repeat(len)}]});
            let msg = json!({"type":"assistant","session_id":s.id.to_string(),"message":message}).to_string();
            let slots = if len == 1 { 512 } else { 1 };
            for _ in 0..slots {
                assert!(s.host.feed(|| msg.clone()).await);
            }
            assert_eq!(s.session.terminal_cause(), None);
            s.host.feed(|| msg.clone()).await;
            let cause = TerminationCause::Protocol(Fault::OverBudget);
            assert_eq!(s.events.recv().await, Some(ContainedEvent::Closed { cause }));
            s.finish(cause).await;
        })
        .await;
    }
}
