use super::*;

/// A delta for an item not seen yet starts it as its kind says, with no status its supplier did not give.
#[test]
fn a_delta_starts_the_item_its_kind_names() {
    let (_core, store) = super::super::native_store::detached();
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let out = TurnOutput::begin(store, live.clone(), Arc::default(), ThreadId("claudeCode:t".into()), message).unwrap();
    out.delta(ItemId("c".into()), TextKind::Command, "ok".into());
    let body = live.lock().unwrap().turns[0].items.last().unwrap().body.clone();
    assert_eq!(body, ItemBody::Command { command: String::new(), cwd: Default::default(), output: "ok".into(), exit_code: None, status: None });
}

fn opened(id: &ThreadId) -> (chirality_engine_core::Observed, Arc<NativeStore>, Arc<Mutex<Live>>, Arc<Replies>) {
    let (core, store) = super::super::native_store::detached();
    store.publish_native(ThreadSummary {
        harness: Harness::ClaudeCode,
        id: id.clone(),
        project: ProjectId("p".into()),
        title: None,
        status: ThreadStatus::Idle,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: 0,
        settings: None,
    });
    let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
    (core, store, live, Arc::default())
}

fn said(id: &str, text: &str) -> Item {
    Item { id: ItemId(id.into()), body: ItemBody::AgentMessage { text: text.into(), phase: None }, done: true }
}

fn settled() -> TurnSettings {
    TurnSettings { access: Access::Unknown, values: Default::default() }
}

#[test]
fn an_item_of_an_ended_turn_is_told_again_and_a_turn_of_the_suppliers_own_begins_once_none_runs() {
    let id = ThreadId("claudeCode:t".into());
    let (_core, store, live, replies) = opened(&id);
    let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let out = TurnOutput::begin(store, live.clone(), replies, id, message).unwrap();
    let host = out.host();
    assert_eq!(host.begin_own().err(), Some(invalid("A turn is already running.")));
    out.finish(TurnState::Completed, settled());
    out.revise(said("s", "one"));
    out.revise(said("s", "two"));
    assert_eq!(live.lock().unwrap().turns[0].items[1..], [said("s", "two")], "added, then changed in place");
    host.begin_own().unwrap();
    let view = live.lock().unwrap();
    assert!(view.running() && view.turns[1].items.is_empty(), "a turn no one sent a message to");
}

/// A turn its supplier began beside the engine's ends on its own: the
/// engine's goes on, its thread working, and once it ends the thread is idle.
#[test]
fn a_turn_its_supplier_began_beside_the_engines_ends_on_its_own() {
    let id = ThreadId("claudeCode:t".into());
    let (core, store, live, replies) = opened(&id);
    let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let engine = TurnOutput::begin(store, live.clone(), replies, id.clone(), message).unwrap();
    let host = engine.host();
    assert!(host.begin_own().is_err() && engine.host().begin_own_beside().is_ok_and(|own| {
        own.item(said("o", "Its own."));
        own.finish(TurnState::Failed { message: "It broke.".into() }, settled());
        true
    }));
    assert_eq!(core.summary(&id).unwrap().status, ThreadStatus::Working, "the engine's turn goes on");
    let running = { let view = live.lock().unwrap(); (view.engine_running(), view.supplier_running()) };
    assert_eq!(running, (true, false));
    engine.item(said("m", "Mine."));
    engine.finish(TurnState::Completed, settled());
    let view = live.lock().unwrap();
    assert_eq!((view.turns[0].items[1].clone(), view.turns[1].items[0].clone()), (said("m", "Mine."), said("o", "Its own.")));
    drop(view);
    assert_eq!(core.summary(&id).unwrap().status, ThreadStatus::Idle);
    assert!(TurnOutput::begin_with(host, None, true).is_err(), "none beside when nothing runs");
}

/// A request withdrawn between turns leaves a status that is not a wait on the person as it is.
#[tokio::test]
async fn a_request_withdrawn_leaves_a_failed_thread_failed() {
    let id = ThreadId("claudeCode:t".into());
    let (core, store, live, replies) = opened(&id);
    let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let out = TurnOutput::begin(store.clone(), live, replies.clone(), id.clone(), message).unwrap();
    out.finish(TurnState::Completed, settled());
    let asked = tokio::spawn({
        let host = out.host();
        async move { host.ask(Request::Choice { title: "Allow?".into(), detail: None, options: Vec::new() }).await }
    });
    while replies.pending().is_none() {
        tokio::task::yield_now().await;
    }
    let failed = ThreadStatus::Failed { message: "It broke.".into() };
    store.change_native(&id, |t| t.status = failed.clone());
    asked.abort();
    let _ = asked.await;
    assert_eq!((core.summary(&id).unwrap().status, replies.pending()), (failed, None));
}

/// A turn its supplier began by itself is told as one: a delivery under way stays the queue's.
#[test]
fn a_turn_its_supplier_began_leaves_a_delivery_under_way_as_it_was() {
    let id = ThreadId("claudeCode:t".into());
    let (core, store, live, replies) = opened(&id);
    let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let out = TurnOutput::begin(store, live, replies, id.clone(), message).unwrap();
    out.finish(TurnState::Completed, settled());
    core.delivering(&id).expect("the thread is idle");
    out.host().begin_own().unwrap();
    assert!(core.stands(&id).starts_with("Delivering"), "{}", core.stands(&id));
}

#[tokio::test]
async fn a_request_between_turns_reaches_the_person_and_leaves_its_thread_as_it_was() {
    let id = ThreadId("claudeCode:t".into());
    let (core, store, live, replies) = opened(&id);
    let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
    let out = TurnOutput::begin(store, live, replies.clone(), id.clone(), message).unwrap();
    out.finish(TurnState::Completed, settled());
    assert_eq!(out.ask(Request::Question { questions: Vec::new() }).await.err(), Some(invalid("This turn has ended.")));
    let status = || core.summary(&id).unwrap().status;
    let pending = || replies.0.lock().unwrap().keys().next().cloned();

    let form = Request::Form { title: "Asked".into(), fields: Vec::new() };
    let asked = tokio::spawn({
        let host = out.host();
        async move { host.ask(form).await }
    });
    while pending().is_none() {
        tokio::task::yield_now().await;
    }
    assert_eq!(status(), ThreadStatus::NeedsAnswer);
    replies.answer(&pending().unwrap(), Answer::Form { values: Default::default() }).unwrap();
    assert_eq!(asked.await.unwrap(), Ok(Answer::Form { values: Default::default() }));
    assert_eq!(status(), ThreadStatus::Idle, "answered, with no turn running");

    let choice = Request::Choice { title: "Allow?".into(), detail: None, options: Vec::new() };
    let withdrawn = tokio::spawn({
        let host = out.host();
        async move { host.ask(choice).await }
    });
    while pending().is_none() {
        tokio::task::yield_now().await;
    }
    assert_eq!(status(), ThreadStatus::NeedsApproval);
    let later = out.host().begin_own().unwrap();
    later.finish(TurnState::Completed, settled());
    assert!(pending().is_some(), "a turn's end withdraws its own requests, not one asked between turns");
    withdrawn.abort();
    let _ = withdrawn.await;
    assert_eq!((status(), pending()), (ThreadStatus::Idle, None), "withdrawn by its supplier");
}
