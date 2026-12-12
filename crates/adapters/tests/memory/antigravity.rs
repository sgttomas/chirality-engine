//! The same allocation checks across ACP writes, notifications and actual
//! bridge calls. Frames and the HTTP client belong to the test host.
use chirality_engine_adapters::contained::{antigravity::ContainedAntigravity, *};
use serde_json::{Value, json};
use std::sync::Arc;

use super::harness::{Host, NAMESPACE, Plane, THREAD, answering, bounded, catalog, config, run};
use super::{LIMITS, World, meter, scenario};

struct Session {
    session: Arc<ContainedAntigravity>,
    events: NativeEvents,
    host: Host,
    plane: Plane,
}

fn update(body: Value) -> String {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":THREAD,"update":body}}).to_string()
}

impl Session {
    async fn open(world: &World) -> Self {
        let (config, mut host) = config(LIMITS, catalog(answering(), 16), &world.supplier, "/scratch/work");
        let (session, events) = meter::session(|| ContainedAntigravity::new(config)).unwrap();
        let session = Arc::new(session);
        let connect = run(&session, |s| Box::pin(async move { s.connect().await }));
        assert_eq!(host.written().await["method"], "initialize");
        assert!(host.feed(|| json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}).to_string()).await);
        let new = host.written().await;
        let plane = Plane::antigravity(&new);
        assert_eq!(world.codex.rpc(&plane, 1, "tools/list", json!({})).await.0, 200);
        assert!(host.feed(|| json!({"jsonrpc":"2.0","id":2,"result":{"sessionId":THREAD}}).to_string()).await);
        connect.await.unwrap().unwrap();
        Self { session, events, host, plane }
    }

    async fn start(&mut self, length: usize) -> i64 {
        let text = "x".repeat(length);
        run(&self.session, move |s| Box::pin(async move { s.send_text(&text).await.map(drop) })).await.unwrap().unwrap();
        let sent = self.host.written().await;
        assert_eq!(sent["params"]["prompt"][0]["text"].as_str().unwrap().len(), length);
        sent["id"].as_i64().unwrap()
    }

    async fn turn(&mut self, world: &World, length: usize) {
        let id = self.start(length).await;
        for (kind, status) in [("tool_call", "in_progress"), ("tool_call_update", "completed")] {
            assert!(
                self.host
                    .feed(|| {
                        let args = json!({"ServerName":NAMESPACE,"ToolName":"solve","Arguments":{"value":7}});
                        update(json!({"sessionUpdate":kind,"name":"call_mcp_tool","toolCallId":"t","status":status,"args":args,"rawInput":args}))
                    })
                    .await
            );
            if kind == "tool_call" {
                let (status, reply) = world.codex.call(&self.plane, id, "solve", || json!({"value":7})).await;
                assert_eq!(status, 200);
                assert_eq!(reply["result"]["content"][0]["text"], "solve answered");
            }
        }
        assert!(self.host.feed(|| json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":"end_turn"}}).to_string()).await);
        for method in [Method::ItemStarted, Method::ItemCompleted, Method::TurnCompleted] {
            assert!(matches!(self.events.try_recv(), Ok(Some(ContainedEvent::Notification {method: m, ..})) if m == method));
        }
        assert_eq!(self.events.try_recv(), Ok(None));
    }

    async fn finish(self, cause: TerminationCause) {
        meter::session(|| self.session.close());
        assert_eq!(self.session.terminal_cause(), Some(cause));
        bounded("ACP finished", self.session.finished()).await;
        if meter::measured() {
            assert!(meter::settled().await <= 64 * 1024);
        }
    }
}

pub async fn scenarios(world: &World) {
    scenario("Antigravity catalog calls, fixed reservation after startup", &LIMITS, || async {
        let mut s = Session::open(world).await;
        let startup = meter::settled().await;
        for len in [4, 130_800] {
            s.turn(world, len).await;
            assert_eq!(meter::settled().await, startup);
        }
        s.finish(TerminationCause::HostClosed).await;
    })
    .await;
    for (label, len, slots) in [("Antigravity unread string budget", 70_000, 1), ("Antigravity full event ring", 1, 512)] {
        scenario(label, &LIMITS, || async {
            let mut s = Session::open(world).await;
            s.start(2).await;
            let msg = update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"x".repeat(len)}}));
            for _ in 0..slots {
                assert!(s.host.feed(|| msg.clone()).await);
            }
            assert_eq!(s.session.terminal_cause(), None);
            assert!(s.host.feed(|| msg.clone()).await);
            let cause = TerminationCause::Protocol(Fault::OverBudget);
            assert_eq!(s.events.recv().await, Some(ContainedEvent::Closed { cause }));
            s.finish(cause).await;
        })
        .await;
    }
}
