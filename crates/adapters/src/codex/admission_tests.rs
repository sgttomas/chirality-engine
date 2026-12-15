//! A single connection with no core queue, so a public refusal cannot mask
//! a missing check on the adapter's side of the port.
use crate::api::*;
use crate::codex::{CodexAdapter, CodexStore, Inner};
use crate::codex_store::tests::NoInstalls;
use crate::installed::Launchable;
use crate::port_tests::*;
use crate::ports::HarnessAdapter;
use crate::sink::{Gate, InstallChange, SinkMode, Update};
use crate::transport::{ConnectFuture, Connection, Connector, Stopper};
use TurnAdmission::{Accepted, NotIdle};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

struct Link(Mutex<Option<Connection>>);
impl Connector for Link {
    fn connect(&self, _: Option<Launchable>) -> ConnectFuture {
        let link = self.0.lock().unwrap().take().expect("unexpected replacement");
        Box::pin(async move { Ok(link) })
    }
}
struct NoProcess;
impl Stopper for NoProcess {
    fn stop(&self) {}
    fn kill(&self) {}
}

struct Wire {
    sent: mpsc::UnboundedReceiver<String>,
    reply: mpsc::UnboundedSender<String>,
    ended: crate::transport::Ended,
}

impl Wire {
    async fn routed(&self, adapter: &CodexAdapter, frame: Value) {
        let session = adapter.0.session().unwrap();
        let previous = session.client.routed();
        self.reply.send(frame.to_string()).unwrap();
        while session.client.routed() == previous {
            tokio::task::yield_now().await;
        }
    }

    async fn read(&mut self, method: &str) -> Value {
        let frame: Value = serde_json::from_str(&self.sent.recv().await.unwrap()).unwrap();
        assert_eq!(frame["method"], method);
        frame
    }

    fn answer(&self, request: Value, result: Value) {
        self.reply.send(json!({"id":request["id"],"result":result}).to_string()).unwrap();
    }

    async fn respond(&mut self, method: &str, result: Value) {
        let request = self.read(method).await;
        self.answer(request, result);
    }

    async fn note(&self, adapter: &CodexAdapter, method: &str, params: Value) {
        self.routed(adapter, json!({"method":method,"params":params})).await;
        assert!(adapter.0.session().unwrap().client.drained().await);
    }

    async fn withheld(&mut self, adapter: &CodexAdapter, t: &ThreadSummary) {
        tokio::select! {
            result = adapter.try_start_turn(&t.project, &t.id, input(), settings()) => assert_eq!(result, Ok(NotIdle)),
            frame = self.sent.recv() => panic!("unexpected supplier input during refusal: {frame:?}"),
        }
        assert!(self.sent.is_empty());
    }
}

fn unopened() -> (CodexAdapter, Wire) {
    let gate = Gate::empty();
    let sink = gate.sink(Harness::Codex, SinkMode::Standard);
    let install = InstallState::Ready { version: "0.174.0".into(), path: "codex".into(), update_available: None, rollback_version: None };
    sink.commit(vec![Update::Install(InstallChange::new(move |s| s.install = install))]).unwrap();
    let store = Arc::new(CodexStore::new(sink, Arc::new(NoInstalls(gate.observed()))));
    let config =
        EngineConfig { harnesses: Default::default(), state_dir: Default::default(), workflow_roots: vec![], tools: None, external: vec![] };
    let (outgoing, sent) = mpsc::unbounded_channel();
    let (reply, incoming) = mpsc::unbounded_channel();
    let ended = crate::transport::Ended::default();
    let connection = Connection { outgoing, incoming, stopper: Box::new(NoProcess), ended: ended.clone() };
    let link = Arc::new(Link(Mutex::new(Some(connection))));
    let native = sessions(&gate, config.harnesses.clone());
    let adapter = CodexAdapter(Inner::new(config, native, Arc::new(NoInstalls(gate.observed())), store, link));
    (adapter, Wire { sent, reply, ended })
}

async fn open() -> (CodexAdapter, Wire, ThreadSummary) {
    let (adapter, mut wire) = unopened();
    let (ready, ()) = tokio::join!(adapter.start(), async {
        wire.respond("initialize", json!({"userAgent":"chirality/0.174.0 (test)"})).await;
        wire.read("initialized").await;
        wire.respond("account/read", json!({"account":null})).await;
        wire.respond("model/list", json!({"data":[], "nextCursor":null})).await;
    });
    ready.unwrap();
    let target = thread(Harness::Codex);
    adapter.projects_changed(&[project()]);
    adapter.recorded(vec![target.clone()]);
    assert!(adapter.capabilities().offers(HarnessAction::Steer));
    assert!(!adapter.capabilities().session_settings);
    (adapter, wire, target)
}

fn load(status: &str) -> Value {
    json!({"thread":{"id":"thread","cwd":"/project","status":{"type":status}}})
}

fn turn(id: &str, state: &str) -> Value {
    json!({"id":id,"status":state,"items":[]})
}

#[tokio::test]
async fn a_transport_that_ended_before_recovery_started_cannot_hold_a_conditional_send() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        wire.ended.mark();
        assert!(adapter.0.live_session().is_none());
        assert!(adapter.0.restarting.try_lock().is_ok());
        wire.withheld(&adapter, &t).await;
        adapter.shutdown().await;
    })
    .await;
}

#[tokio::test]
async fn only_the_matching_reply_establishes_new_settings_and_assignment_access() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        let session = adapter.0.session().unwrap();
        session.mark_loaded(&t.id, None);
        let established = crate::codex_settings::CodexSettings { model: "old".into(), effort: None, access: Access::Ask };
        adapter.0.store.update_thread(&t.id, |e| {
            e.access_known = true;
            e.settings = Some(established.clone());
        });
        let mut next = settings();
        next.access = Access::FullAccess;
        next.values.insert("model".into(), "new".into());
        let offer = adapter.try_start_turn(&t.project, &t.id, input(), next.clone());
        let (result, ()) = tokio::join!(offer, async {
            let request = wire.read("turn/start").await;
            let started = json!({"threadId":"thread","turn":turn("selected","inProgress")});
            wire.note(&adapter, "turn/started", started).await;
            assert_eq!(adapter.access_ceiling(&t.id), Some(Access::Ask));
            assert_eq!(adapter.0.store.summary(&t.id).unwrap().settings, Some(established.told()));
            wire.answer(request, json!({"turn":turn("selected","inProgress")}));
        });
        assert_eq!(result, Ok(Accepted { turn: TurnId("selected".into()) }));
        assert_eq!(adapter.access_ceiling(&t.id), Some(Access::FullAccess));
        assert_eq!(adapter.0.store.summary(&t.id).unwrap().settings, Some(next));
        wire.note(&adapter, "turn/completed", json!({"threadId":"thread","turn":turn("selected","completed")})).await;

        let lower = TurnSettings { access: Access::ReadOnly, ..settings() };
        let offer = adapter.try_start_turn(&t.project, &t.id, input(), lower);
        let (result, ()) = tokio::join!(offer, async {
            let request = wire.read("turn/start").await;
            assert_eq!(adapter.access_ceiling(&t.id), Some(Access::ReadOnly));
            wire.answer(request, json!({"turn":turn("lower","inProgress")}));
        });
        assert!(matches!(result, Ok(Accepted { .. })));
        adapter.shutdown().await;
    })
    .await;
}

fn approval(thread: &str) -> Value {
    json!({"id":77, "method":"item/commandExecution/requestApproval",
        "params":{"threadId":thread, "turnId":"prior", "itemId":"item", "command":"pwd", "cwd":"/project"}})
}

#[tokio::test]
async fn a_known_request_or_failed_status_precludes_even_the_load() {
    for (frame, status) in [
        (approval("thread"), ThreadStatus::NeedsApproval),
        (json!({"id":99,"method":"item/tool/requestUserInput","params":{"threadId":"thread","turnId":"prior","itemId":"item",
            "questions":[{"id":"q","header":"Q","question":"Continue?","isOther":true,"options":[]}]}}), ThreadStatus::NeedsAnswer),
        (json!({"method":"thread/status/changed","params":{"threadId":"thread","status":{"type":"systemError"}}}),
            ThreadStatus::Failed { message: "Codex reported an error".into() }),
    ] {
        within(async {
            let (adapter, mut wire, t) = open().await;
            wire.routed(&adapter, frame).await;
            let session = adapter.0.session().unwrap();
            assert!(session.client.drained().await);
            assert_eq!(adapter.0.store.summary(&t.id).unwrap().status, status);
            assert!(!adapter.0.work.occupied(&t.id.0));
            wire.withheld(&adapter, &t).await;
            assert!(session.loaded(&t.id).is_none());
            adapter.shutdown().await;
        })
        .await;
    }
}

#[tokio::test]
async fn a_request_waiting_for_publication_holds_its_nearest_known_ancestor() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        let session = adapter.0.session().unwrap();
        let store = &adapter.0.store;
        let child = ThreadId("child".into());
        store.set_parent(ThreadId("leaf".into()), child.clone());
        store.set_parent(child, t.id.clone());
        session.mark_loaded(&t.id, None);
        wire.routed(&adapter, json!({"method":"account/updated","params":{}})).await;
        let account = wire.read("account/read").await;
        wire.routed(&adapter, approval("leaf")).await;
        assert_eq!(store.summary(&t.id).unwrap().status, ThreadStatus::Idle);
        wire.withheld(&adapter, &t).await;
        wire.answer(account, json!({"account":null}));
        assert!(session.client.drained().await);
        assert_eq!(store.summary(&t.id).unwrap().status, ThreadStatus::NeedsApproval);
        wire.withheld(&adapter, &t).await;
        adapter.shutdown().await;
    })
    .await;
}

#[tokio::test]
async fn a_busy_load_must_be_rechecked_on_that_connection_before_one_fresh_start() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        let offer = || adapter.try_start_turn(&t.project, &t.id, input(), settings());
        let wrong = adapter.try_start_turn(&ProjectId("other".into()), &t.id, input(), settings()).await;
        assert!(matches!(wrong, Err(EngineError::NotFound { .. })));
        for method in ["thread/resume", "thread/read"] {
            let (answer, ()) = tokio::join!(offer(), wire.respond(method, load("active")));
            assert_eq!(answer, Ok(NotIdle));
            assert!(wire.sent.is_empty());
        }
        let (answer, ()) = tokio::join!(offer(), async {
            wire.respond("thread/read", load("idle")).await;
            let request = wire.read("turn/start").await;
            assert_eq!(request["params"]["threadId"], "thread");
            assert_eq!(request["params"]["input"][0]["text"], "inspect");
            wire.answer(request, json!({"turn":turn("one","inProgress")}));
        });
        assert_eq!(answer, Ok(Accepted { turn: TurnId("one".into()) }));
        assert_eq!(offer().await, Ok(NotIdle));
        let (sent, ()) = tokio::join!(adapter.prompt(&t.id, input(), settings()), async {
            let request = wire.read("turn/steer").await;
            assert_eq!(request["params"]["expectedTurnId"], "one");
            wire.answer(request, json!({}));
        });
        sent.unwrap();
        wire.note(&adapter, "turn/completed", json!({"threadId":"thread","turn":turn("one","completed")})).await;
        assert_eq!(adapter.0.store.summary(&t.id).unwrap().status, ThreadStatus::Idle);
        let (reused, ()) = tokio::join!(offer(), wire.respond("turn/start", json!({"turn":turn("one","inProgress")})));
        assert!(matches!(reused, Err(EngineError::Supplier { .. })));
        assert!(wire.sent.is_empty());
        adapter.shutdown().await;
    })
    .await;
}

#[tokio::test]
async fn activity_or_a_different_target_during_load_withholds_the_input() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        let offer = || adapter.try_start_turn(&t.project, &t.id, input(), settings());
        let session = adapter.0.session().unwrap();
        let (loaded, ()) = tokio::join!(adapter.0.ensure_loaded(&session, &t.id), wire.respond("thread/resume", load("active")));
        loaded.unwrap();
        let (answer, ()) = tokio::join!(offer(), async {
            let read = wire.read("thread/read").await;
            wire.note(&adapter, "thread/status/changed", json!({"threadId":"thread","status":{"type":"active"}})).await;
            wire.answer(read, load("idle"));
        });
        assert_eq!(answer, Ok(NotIdle));
        assert_eq!(offer().await, Ok(NotIdle));
        wire.note(&adapter, "thread/status/changed", json!({"threadId":"thread","status":{"type":"idle"}})).await;
        session.forget_loaded(&t.id);
        let (answer, ()) = tokio::join!(offer(), async {
            let read = wire.read("thread/resume").await;
            adapter.0.store.update_thread(&t.id, |entry| entry.project = ProjectId("elsewhere".into()));
            wire.answer(read, load("idle"));
        });
        assert!(matches!(answer, Err(EngineError::NotFound { .. })));
        assert!(wire.sent.is_empty());
        adapter.shutdown().await;
    })
    .await;
}

#[tokio::test]
async fn a_pending_notification_and_an_active_status_each_prevent_a_load() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        let offer = || adapter.try_start_turn(&t.project, &t.id, input(), settings());
        let session = adapter.0.session().unwrap();
        // Keep the reader ahead of the event handler, then let it catch up.
        wire.reply.send(json!({"method":"account/updated","params":{}}).to_string()).unwrap();
        let account = wire.read("account/read").await;
        let at = session.client.routed();
        wire.reply
            .send(json!({"method":"thread/status/changed","params":{"threadId":"thread","status":{"type":"active"}}}).to_string())
            .unwrap();
        while session.client.routed() == at {
            tokio::task::yield_now().await;
        }
        assert!(session.client.pending_for(&t.id.0));
        assert!(!adapter.0.work.occupied(&t.id.0));
        assert_eq!(offer().await, Ok(NotIdle));
        wire.answer(account, json!({"account":null}));
        assert!(session.client.drained().await);
        assert!(adapter.0.work.occupied(&t.id.0));
        assert_eq!(offer().await, Ok(NotIdle));
        assert!(wire.sent.is_empty());
        wire.note(&adapter, "thread/status/changed", json!({"threadId":"thread","status":{"type":"idle"}})).await;

        // Once a replacement is live it can take a bounded start even
        // while the restart task still owns the project listing.
        adapter.0.store.bound(&t.id);
        let listing = adapter.0.restarting.lock().await;
        let (result, ()) = tokio::join!(offer(), async {
            wire.respond("thread/resume", load("idle")).await;
            let request = wire.read("turn/start").await;
            let sandbox = &request["params"]["sandboxPolicy"];
            assert_eq!(sandbox["type"], "workspaceWrite");
            assert_eq!(sandbox["excludeTmpdirEnvVar"], true);
            assert_eq!(sandbox["excludeSlashTmp"], true);
            wire.answer(request, json!({"turn":turn("bounded","inProgress")}));
        });
        drop(listing);
        assert_eq!(result, Ok(Accepted { turn: TurnId("bounded".into()) }));
        adapter.shutdown().await;
    })
    .await;
}

#[tokio::test]
async fn a_first_conditional_send_can_connect_but_cannot_skip_startup() {
    within(async {
        let (adapter, mut wire) = unopened();
        let first = thread(Harness::Codex);
        let other = ThreadSummary { id: ThreadId("other".into()), ..first.clone() };
        adapter.projects_changed(&[project()]);
        adapter.recorded(vec![first.clone(), other.clone()]);
        let offer = adapter.try_start_turn(&first.project, &first.id, input(), settings());
        let (result, ()) = tokio::join!(offer, async {
            wire.respond("initialize", json!({"userAgent":"chirality/0.174.0 (test)"})).await;
            wire.read("initialized").await;
            let account = wire.read("account/read").await;
            assert!(adapter.0.live_session().is_some());
            assert!(adapter.0.connected.ended().is_none());
            // A replacement is still starting. Its event consumer is not ready.
            let replacement = adapter.0.restarting.lock().await;
            wire.withheld(&adapter, &other).await;
            drop(replacement);
            wire.answer(account, json!({"account":null}));
            wire.respond("model/list", json!({"data":[], "nextCursor":null})).await;
            // The initial listing also asks about the children of both recorded roots.
            for _ in 0..3 {
                wire.respond("thread/list", json!({"data":[], "nextCursor":null})).await;
            }
            wire.respond("thread/resume", load("idle")).await;
            let request = wire.read("turn/start").await;
            assert_eq!(request["params"]["threadId"], first.id.0);
            wire.answer(request, json!({"turn":turn("admitted","inProgress")}));
        });
        assert_eq!(result, Ok(Accepted { turn: TurnId("admitted".into()) }));
        adapter.shutdown().await;
    })
    .await;
}

#[tokio::test]
async fn a_receipt_without_a_start_notification_holds_until_its_own_completion() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        let session = adapter.0.session().unwrap();
        session.mark_loaded(&t.id, None);
        let offer = || adapter.try_start_turn(&t.project, &t.id, input(), settings());
        let (answer, ()) = tokio::join!(offer(), wire.respond("turn/start", json!({"turn":turn("first","inProgress")})));
        assert_eq!(answer, Ok(Accepted { turn: TurnId("first".into()) }));
        wire.note(&adapter, "thread/status/changed", json!({"threadId":"thread","status":{"type":"idle"}})).await;
        assert_eq!(adapter.0.store.summary(&t.id).unwrap().status, ThreadStatus::Idle);
        wire.withheld(&adapter, &t).await;
        wire.note(&adapter, "turn/completed", json!({"threadId":"thread","turn":turn("other","completed")})).await;
        wire.withheld(&adapter, &t).await;
        wire.note(&adapter, "turn/completed", json!({"threadId":"thread","turn":turn("first","completed")})).await;
        let (answer, ()) = tokio::join!(offer(), wire.respond("turn/start", json!({"turn":turn("next","inProgress")})));
        assert_eq!(answer, Ok(Accepted { turn: TurnId("next".into()) }));
        adapter.shutdown().await;
    })
    .await;
}

#[tokio::test]
async fn a_late_start_reply_after_unload_cannot_restore_the_old_session() {
    for reloaded in [false, true] {
        within(async {
            let (adapter, mut wire, t) = open().await;
            let session = adapter.0.session().unwrap();
            session.mark_loaded(&t.id, None);
            let before = adapter.0.store.summary(&t.id).unwrap();
            let offer = || adapter.try_start_turn(&t.project, &t.id, input(), settings());
            let (result, ()) = tokio::join!(offer(), async {
                let request = wire.read("turn/start").await;
                wire.note(&adapter, "thread/closed", json!({"threadId":"thread"})).await;
                if reloaded {
                    session.mark_loaded(&t.id, None);
                }
                wire.answer(request, json!({"turn":turn("lost","inProgress")}));
            });
            assert!(matches!(result, Err(EngineError::Supplier { .. })), "{result:?}");
            assert_eq!(adapter.0.store.summary(&t.id).unwrap(), before);
            assert_eq!(session.loaded(&t.id).is_some(), reloaded);
            assert!(wire.sent.is_empty());
            let (fresh, ()) = tokio::join!(offer(), async {
                if !reloaded {
                    wire.respond("thread/resume", load("idle")).await;
                }
                wire.respond("turn/start", json!({"turn":turn("fresh","inProgress")})).await;
            });
            assert_eq!(fresh, Ok(Accepted { turn: TurnId("fresh".into()) }));
            adapter.shutdown().await;
        })
        .await;
    }
}

#[tokio::test]
async fn a_read_of_a_busy_load_cannot_reopen_it_after_a_close() {
    within(async {
        let (adapter, mut wire, t) = open().await;
        let session = adapter.0.session().unwrap();
        let offer = || adapter.try_start_turn(&t.project, &t.id, input(), settings());
        let (first, ()) = tokio::join!(offer(), wire.respond("thread/resume", load("active")));
        assert_eq!(first, Ok(NotIdle));
        let mut attempt = std::pin::pin!(offer());
        let read = tokio::select! {
            early = &mut attempt => panic!("no recheck: {early:?}"),
            read = wire.read("thread/read") => read,
        };
        wire.note(&adapter, "thread/closed", json!({"threadId":"thread"})).await;
        wire.answer(read, load("idle"));
        tokio::select! {
            result = &mut attempt => assert_eq!(result, Ok(NotIdle)),
            frame = wire.sent.recv() => panic!("a stale read sent {frame:?}"),
        }
        assert!(wire.sent.is_empty());
        assert!(session.loaded(&t.id).is_none());
        adapter.shutdown().await;
    })
    .await;
}
