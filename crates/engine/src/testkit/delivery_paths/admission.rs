//! A host with only one sender still competes with deliveries the engine
//! makes on its own. Hold the supplier's reply to distinguish them.
use super::*;

fn destination(engine: &Engine, name: &str) -> (ProjectId, ThreadId) {
    let to = engine.snapshot().threads.into_iter().find(|t| t.id == id(name)).unwrap();
    (to.project, to.id)
}

fn request(engine: &Engine, name: &str, input: &str) -> tokio::task::JoinHandle<Result<TurnAdmission>> {
    let (project, target) = destination(engine, name);
    let (engine, input) = (engine.clone(), text(input));
    tokio::spawn(async move { engine.try_start_turn(&project, &target, input, settings(Access::Ask)).await })
}

async fn refused(engine: &Engine) {
    let before = engine.snapshot();
    let outcome = tokio::time::timeout(Duration::from_secs(1), request(engine, "b", "do not dispatch")).await;
    assert_eq!(outcome.expect("waited behind earlier work").unwrap(), Ok(TurnAdmission::NotIdle));
    assert_eq!(engine.snapshot().queued, before.queued);
}

async fn fresh(engine: &Engine, wire: &mut Wire, thread: &str, turn_id: &str) {
    let next = request(engine, thread, "fresh");
    let frame = delivered(wire, turn_id, "workspaceWrite").await;
    assert_eq!(frame["params"]["threadId"], thread);
    assert_eq!(frame["params"]["input"][0]["text"], "fresh");
    assert_eq!(next.await.unwrap(), Ok(TurnAdmission::Accepted { turn: TurnId(turn_id.into()) }));
    wire.send(note("turn/started", thread, turn_id, "inProgress"));
    until(engine, thread, |s| *s == ThreadStatus::Working).await;
    wire.send(note("turn/completed", thread, turn_id, "completed"));
    until(engine, thread, |s| *s == ThreadStatus::Idle).await;
}

async fn begin_ordinary(engine: Engine) -> impl Future<Output = Result<()>> {
    let mut ordinary = Box::pin(async move { engine.send(&id("b"), text("ordinary"), settings(Access::Ask)).await });
    // Poll the send into admission before offering the peer message.
    tokio::select! {
        biased;
        result = &mut ordinary => panic!("send completed before admission: {result:?}"),
        () = std::future::ready(()) => {}
    }
    ordinary
}

/// The person sends during a conditional resume. Neither the refusal nor
/// the person's caller going away may turn a later delivery into a steer.
#[tokio::test]
async fn a_refused_start_cannot_release_a_peer_into_a_persons_turn() {
    for (conditional, abandon, report) in [(false, false, None), (true, false, None), (true, true, Some(TurnEnd::Completed))] {
        let (engine, _wires, mut wire, cwd) = engine_with("conditional-person-peer").await;
        let attempt = conditional.then(|| request(&engine, "b", "conditional"));
        let mut load = if conditional { Some(wire.next().await) } else { None };
        let target = id("b");
        let ordinary = begin_ordinary(engine.clone()).await;
        if load.is_none() {
            load = Some(wire.next().await);
        }
        let resume = load.unwrap();
        assert_eq!(resume["method"], "thread/resume");
        assert_eq!(resume["params"]["threadId"], "b");
        let peer = engine.send_from(&target, id("a"), report, text("peer"));
        tokio::time::timeout(Duration::from_secs(3), peer).await.unwrap().unwrap();
        assert_eq!(engine.waiting(Some(&target)), 1);
        let ordinary = (!abandon).then_some(ordinary);
        wire.send(json!({"id":resume["id"],"result":{"thread":{"id":"b","status":{"type":"active"},"cwd":cwd},"sandbox":{"type":"workspaceWrite"}}}));
        if let Some(job) = attempt {
            assert_eq!(job.await.unwrap(), Ok(TurnAdmission::NotIdle));
        }
        let start = wire.next().await;
        assert_eq!(start["method"], "turn/start");
        assert_eq!(start["params"]["input"][0]["text"], "ordinary");
        wire.send(json!({"id":start["id"],"result":{"turn":turn("person","inProgress",json!([]))}}));
        if let Some(send) = ordinary {
            tokio::time::timeout(Duration::from_secs(3), send).await.unwrap().unwrap();
        }
        wire.quiet().await;
        wire.send(note("turn/started", "b", "person", "inProgress"));
        until(&engine, "b", |s| *s == ThreadStatus::Working).await;
        assert_eq!(engine.waiting(Some(&target)), 1);
        wire.send(note("turn/completed", "b", "person", "completed"));
        let next = wire.next().await;
        assert_eq!(next["method"], "turn/start");
        assert_eq!(next["params"]["threadId"], "b");
        let (from, body) = crate::assignment::mark::parse(next["params"]["input"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!((from.thread, from.report, body), (id("a"), report, "peer"));
        assert_eq!(engine.take_owed_report(&target, &TurnId("person".into())), None);
        wire.send(json!({"id":next["id"],"result":{"turn":turn("delivery","inProgress",json!([]))}}));
        wire.send(note("turn/started", "b", "delivery", "inProgress"));
        until(&engine, "b", |s| *s == ThreadStatus::Working).await;
        wire.send(note("turn/completed", "b", "delivery", "completed"));
        until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
        assert_eq!(engine.take_owed_report(&target, &TurnId("delivery".into())), report.is_none().then(|| id("a")));
        if report.is_none() {
            wire.answer("thread/read", json!({"thread":thread("b",&cwd,"worker")})).await;
            wire.answer("thread/turns/list", json!({"data":[kept("delivery","peer","Peer reply.")],"nextCursor":null})).await;
            let reply = delivered(&mut wire, "reply", "workspaceWrite").await;
            assert_eq!(reply["params"]["threadId"], "a");
            let (from, body) = crate::assignment::mark::parse(reply["params"]["input"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!((&from.thread, from.report, body), (&target, Some(TurnEnd::Completed), "Peer reply."));
        }
        wire.quiet().await;
        engine.shutdown().await;
        std::fs::remove_dir_all(std::path::PathBuf::from(cwd).parent().unwrap()).unwrap();
    }
}

#[tokio::test]
async fn a_steer_acknowledged_after_the_turn_ends_does_not_hold_a_peer_forever() {
    let (engine, _wires, mut wire, cwd) = engine_with("conditional-late-steer").await;
    let conditional = request(&engine, "b", "first");
    wire.answer("thread/resume", json!({"thread":thread("b",&cwd,"worker")})).await;
    let start = wire.next().await;
    assert_eq!(start["method"], "turn/start");
    let ordinary = begin_ordinary(engine.clone()).await;
    from_a(&engine, "b", "peer").await.unwrap().unwrap();
    let first = TurnId("first".into());
    wire.send(note("turn/started", "b", "first", "inProgress"));
    wire.send(json!({"id":start["id"],"result":{"turn":turn("first","inProgress",json!([]))}}));
    assert_eq!(conditional.await.unwrap(), Ok(TurnAdmission::Accepted { turn: first.clone() }));
    let steer = wire.next().await;
    assert_eq!(steer["method"], "turn/steer");
    assert_eq!(steer["params"]["input"][0]["text"], "ordinary");
    wire.send(note("turn/completed", "b", "first", "completed"));
    until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
    assert_eq!(engine.take_owed_report(&id("b"), &first), None);
    wire.send(json!({"id":steer["id"], "result":{}}));
    tokio::time::timeout(Duration::from_secs(3), ordinary).await.unwrap().unwrap();
    let next = wire.next().await;
    assert_eq!(next["method"], "turn/start");
    assert!(marked_by_a(&next, "peer"));
    wire.send(json!({"id":next["id"],"result":{"turn":turn("peer","inProgress",json!([]))}}));
    engine.shutdown().await;
    std::fs::remove_dir_all(std::path::PathBuf::from(cwd).parent().unwrap()).unwrap();
}

#[tokio::test]
async fn a_peer_or_report_in_flight_holds_only_the_addressed_thread() {
    for report in [false, true] {
        let (engine, _wires, mut wire, cwd) = engine_with("conditional-peer").await;
        let mut observed = engine.subscribe();
        let incoming = if report {
            let e = engine.clone();
            tokio::spawn(async move { e.send_from(&id("b"), id("a"), Some(TurnEnd::Completed), text("report")).await })
        } else {
            from_a(&engine, "b", "peer")
        };
        wire.answer("thread/resume", json!({"thread":thread("b",&cwd,"worker")})).await;
        let first = wire.next().await;
        assert_eq!(first["method"], "turn/start");
        assert!(first["params"]["input"][0]["text"].as_str().unwrap().contains(if report { "report" } else { "peer" }));
        until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
        assert!(engine.snapshot().queued.is_none());
        refused(&engine).await;
        fresh(&engine, &mut wire, "a", "unrelated").await;
        refused(&engine).await;
        wire.send(json!({"id":first["id"],"result":{"turn":turn("incoming","inProgress",json!([]))}}));
        wire.send(note("turn/started", "b", "incoming", "inProgress"));
        incoming.await.unwrap().unwrap();
        until(&engine, "b", |s| *s == ThreadStatus::Working).await;
        refused(&engine).await;
        wire.send(note("turn/completed", "b", "incoming", "completed"));
        until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
        fresh(&engine, &mut wire, "b", "requested").await;
        wire.quiet().await;
        assert!(!std::iter::from_fn(|| observed.try_recv().ok()).any(|n| matches!(n.event, Event::Queued { .. } | Event::Dequeued { .. })));
        engine.shutdown().await;
        std::fs::remove_dir_all(std::path::PathBuf::from(cwd).parent().unwrap()).unwrap();
    }
}

#[tokio::test]
async fn an_uncertain_peer_delivery_keeps_the_thread_until_history_has_answered() {
    let (engine, mut wires, mut wire, cwd) = engine_with("conditional-history").await;
    person_turn(&engine, &mut wire, "b", "original", Access::Ask, Some(json!({"type":"workspaceWrite"}))).await;
    from_a(&engine, "b", "Go.").await.unwrap().unwrap();
    wire.send(note("turn/completed", "b", "original", "completed"));
    assert_eq!(wire.next().await["method"], "turn/start");
    wire.kill();
    let mut wire = tokio::time::timeout(Duration::from_secs(5), wires.recv()).await.unwrap().unwrap();
    loop {
        let frame = wire.next().await;
        let params = &frame["params"];
        let result = match frame["method"].as_str() {
            Some("thread/list") => {
                let entries = if params["ancestorThreadId"].is_string() { vec![] } else { listed(&cwd) };
                json!({"data":entries,"nextCursor":null})
            }
            Some("thread/read") => json!({"thread":thread(params["threadId"].as_str().unwrap(), &cwd, "worker")}),
            Some("thread/turns/list") if params["threadId"] == "b" => {
                until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
                refused(&engine).await;
                wire.send(json!({"id":frame["id"],"result":{"data":[kept("incoming","Go.","Done.")],"nextCursor":null}}));
                break;
            }
            other => panic!("unexpected request before recovery: {other:?}"),
        };
        wire.send(json!({"id":frame["id"],"result":result}));
    }
    wire.quiet().await;
    fresh(&engine, &mut wire, "b", "after-recovery").await;
    wire.quiet().await;
    engine.shutdown().await;
    std::fs::remove_dir_all(std::path::PathBuf::from(cwd).parent().unwrap()).unwrap();
}

#[tokio::test]
async fn an_unsettled_stop_never_turns_a_conditional_attempt_into_a_steer() {
    let (engine, _wires, mut wire, cwd) = engine_with("conditional-unsettled").await;
    person_turn(&engine, &mut wire, "b", "old", Access::Ask, Some(json!({"type":"workspaceWrite"}))).await;
    let stopping = tokio::spawn({
        let e = engine.clone();
        async move { e.interrupt(&id("b")).await }
    });
    let stop = wire.next().await;
    assert_eq!(stop["method"], "turn/interrupt");
    refused(&engine).await;
    assert!(matches!(stopping.await.unwrap(), Err(EngineError::Supplier { .. })));
    refused(&engine).await;
    wire.quiet().await;
    wire.send(json!({"id":stop["id"],"result":{}}));
    wire.send(note("turn/completed", "b", "old", "interrupted"));
    until(&engine, "b", |s| *s == ThreadStatus::Idle).await;
    fresh(&engine, &mut wire, "b", "after-stop").await;
    wire.quiet().await;
    engine.shutdown().await;
    std::fs::remove_dir_all(std::path::PathBuf::from(cwd).parent().unwrap()).unwrap();
}
