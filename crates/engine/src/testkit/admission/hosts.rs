//! The observers know the original choices independently of the messages
//! and turn IDs the two hosts use. Each host uses only the public API.
mod crew;
mod pad;

use crew::{Offer, Planner};
use pad::{Attempt, Choice, Copy, Pad};
use serde_json::json;
use std::sync::{Arc, Mutex};

use crate::testkit::{
    harness,
    indication::{
        driver::Driver,
        host::{Host, Reference, View},
        workbook,
    },
};
use crate::{Access, AppTool, AppTools, Event, Harness, ThreadId, ToolApproval, ToolCall, ToolNamespace, ToolOutput, TurnSettings};

fn settings(h: Harness) -> TurnSettings {
    if h == Harness::Codex { harness::settings(Access::Ask) } else { TurnSettings { access: Access::Ask, values: Default::default() } }
}

async fn session(h: Harness, inspect: impl Fn(&ToolCall) -> Option<String> + Send + Sync + 'static) -> Driver {
    let tool = AppTool {
        name: "inspect".into(),
        description: "Read the selected work.".into(),
        input_schema: json!({"type":"object"}),
        approval: ToolApproval::PreApproved,
    };
    let tools = AppTools {
        namespaces: vec![ToolNamespace { name: "work".into(), description: "Host operations.".into(), tools: vec![tool] }],
        handler: Arc::new(move |call: ToolCall| {
            let reply = inspect(&call);
            async move { reply.map(ToolOutput::text).unwrap_or_else(|| ToolOutput::failure("unavailable")) }
        }),
    };
    let host = Host::new(1, Arc::new(Mutex::new(workbook(0))), (ThreadId("other".into()), View::Schedule));
    Driver::configured(host, h, tools).await
}

async fn finish(driver: Driver) {
    let events = driver.close().await;
    assert!(!events.iter().any(|e| matches!(e, Event::Queued { .. } | Event::Dequeued { .. })));
    assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnStarted { .. })).count(), 2);
}

#[tokio::test]
async fn a_changed_copy_or_focus_does_not_redirect_the_accepted_question() {
    for harness in [Harness::Codex, Harness::ClaudeCode] {
        let first = Copy { accounts: ["start", "issue"], revision: 7 };
        let second = Copy { accounts: ["issue", "start"], revision: 8 };
        let pad = Arc::new(Mutex::new(Pad { visible: first.clone(), allowed: true, sent: vec![], reads: vec![] }));
        let mut driver = session(harness, {
            let pad = pad.clone();
            move |call| pad.lock().unwrap().inspect(call)
        })
        .await;
        let (engine, p, t) = (driver.engine.clone(), driver.project.clone(), driver.target.clone());
        let a = Choice { project: p.clone(), thread: t.clone(), copy: first.clone(), reference: "copy-A" };
        let b = Choice { copy: second.clone(), reference: "copy-B", ..a.clone() };
        let ask = async |c: &Choice, to: &ThreadId| Pad::ask(&pad, &engine, c, (&p, to), settings(harness)).await.unwrap();
        assert_eq!(ask(&a, &driver.other).await, Attempt::Declined);
        let (sent, prompt) = tokio::join!(ask(&a, &t), driver.receive());
        assert_eq!(sent, Attempt::Sent(prompt.turn.clone()));
        assert_eq!(prompt.reference.0, "copy-A");
        pad.lock().unwrap().visible = second.clone();
        assert_eq!(ask(&a, &t).await, Attempt::Declined);
        assert_eq!(ask(&b, &t).await, Attempt::Held);
        assert!(engine.snapshot().queued.is_none());
        assert!(driver.inspect(Some(&Reference(b.reference.into())), &prompt.turn).await.failed);
        assert!(pad.lock().unwrap().reads.is_empty());
        let reply = driver.inspect(Some(&prompt.reference), &prompt.turn).await;
        assert_eq!(reply.text, "start then issue (copy 7)");
        driver.return_answer(&reply).await;
        driver.finish(&prompt.turn).await;
        let (sent, later) = tokio::join!(ask(&b, &t), driver.receive());
        assert_eq!(sent, Attempt::Sent(later.turn.clone()));
        assert_ne!(later.turn, prompt.turn);
        assert_eq!(later.reference.0, "copy-B");
        assert_eq!(prompt.question, later.question);
        assert!(driver.inspect(Some(&prompt.reference), &later.turn).await.failed);
        let answer = driver.inspect(Some(&later.reference), &later.turn).await;
        assert_eq!(answer.text, "issue then start (copy 8)");
        pad.lock().unwrap().allowed = false;
        assert!(driver.inspect(Some(&later.reference), &later.turn).await.failed);
        assert_eq!(pad.lock().unwrap().reads, [first, second]);
        driver.return_answer(&answer).await;
        driver.finish(&later.turn).await;
        finish(driver).await;
    }
}

#[tokio::test]
async fn retiring_a_held_request_leaves_a_late_reply_on_its_original_arrangement() {
    for harness in [Harness::Codex, Harness::ClaudeCode] {
        let work = Arc::new(tokio::sync::Mutex::new(Planner { revision: 12, ..Default::default() }));
        let mut driver = session(harness, {
            let work = work.clone();
            move |call| work.try_lock().ok()?.respond(call)
        })
        .await;
        let engine = driver.engine.clone();
        let offer =
            |number, revision, audience| Offer { project: driver.project.clone(), thread: driver.target.clone(), number, revision, audience };
        let (a, b, c) = (offer(107, 12, "South"), offer(108, 12, "Lead"), offer(119, 13, "North"));
        work.lock().await.held = vec![a, b.clone()];
        let dispatch = async || work.lock().await.dispatch(&engine, settings(harness)).await.unwrap();
        let (sent, request) = tokio::join!(dispatch(), driver.receive());
        assert_eq!(sent.as_ref(), Some(&request.turn));
        assert_eq!(request.reference.0, "107");
        assert_eq!(dispatch().await, None);
        assert_eq!(work.lock().await.held, [b]);
        assert!(engine.snapshot().queued.is_none());
        assert!(driver.inspect(Some(&Reference("108".into())), &request.turn).await.failed);
        let reply = driver.inspect(Some(&request.reference), &request.turn).await;
        assert_eq!(reply.text, "South · crew held");
        work.lock().await.withdraw();
        assert!(work.lock().await.held.is_empty());
        assert!(driver.inspect(Some(&request.reference), &request.turn).await.failed);
        driver.return_answer(&reply).await;
        driver.finish(&request.turn).await;
        assert_eq!(dispatch().await, None);
        work.lock().await.held.push(c);
        let (next, prompt) = tokio::join!(dispatch(), driver.receive());
        assert_eq!(next.as_ref(), Some(&prompt.turn));
        assert_ne!(next, sent);
        assert_eq!(prompt.reference.0, "119");
        assert!(driver.inspect(Some(&request.reference), &prompt.turn).await.failed);
        let result = driver.inspect(Some(&prompt.reference), &prompt.turn).await;
        assert_eq!(result.text, "North · crew held");
        driver.return_answer(&result).await;
        driver.finish(&prompt.turn).await;
        let mut plan = work.lock().await;
        for event in &driver.events {
            plan.hear(event);
        }
        assert_eq!(plan.reads, [107, 119]);
        assert_eq!(plan.replies, [(107, 12, "South · crew held".into()), (119, 13, "North · crew held".into())]);
        drop(plan);
        finish(driver).await;
    }
}
