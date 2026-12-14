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
