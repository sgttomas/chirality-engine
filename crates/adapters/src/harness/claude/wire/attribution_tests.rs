//! The boundaries between an offered command, Claude Code's own work and
//! the matching start, including frames that the supplier sends out of turn.
use super::*;

fn frame(value: Value) -> Frame {
    serde_json::from_value(value).unwrap()
}

fn started() -> Value {
    json!({"type":"command_lifecycle","state":"started","command_uuid":"offered","session_id":"session"})
}

fn pending() -> (Dispatch, mpsc::UnboundedReceiver<Between>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let turn = ActiveTurn {
        prompt: "offered".into(),
        channel: mpsc::channel(8).0,
        begun: false,
        grant: Grant::Waiting,
        live: Some(TurnId("command".into())),
        lease: None,
        stopped: false,
        published: None,
    };
    (Dispatch { between: Some(tx), turn: Some(turn), ..Default::default() }, rx)
}

#[test]
fn a_confirmation_identifies_a_top_level_start_in_the_selected_session() {
    let start = started();
    assert!(frame(start.clone()).starts("offered"));
    for (key, value) in [
        ("type", json!("system")),
        ("state", json!("queued")),
        ("command_uuid", json!("other")),
        ("session_id", Value::Null),
        ("parent_tool_use_id", json!("task")),
    ] {
        let mut changed = start.clone();
        changed[key] = value;
        let changed = frame(changed);
        assert!(!changed.starts("offered"), "{key}");
        assert!(!changed.begins("offered"), "{key}");
    }
    let mut grant = Grant::Waiting;
    grant.observe(&frame(start), "offered");
    grant.observe(&frame(json!({"type":"system","subtype":"init","permissionMode":BYPASS,"session_id":"session"})), "offered");
    for other in [
        json!({"type":"command_lifecycle","command_uuid":"other","state":"completed"}),
        json!({"type":"other","command_uuid":"offered","state":"completed"}),
        started(),
    ] {
        grant.observe(&frame(other), "offered");
        assert!(grant == Grant::Full);
    }
}

#[test]
fn only_a_parent_frame_naming_the_prompt_can_identify_its_result_without_a_start() {
    for mut marker in [
        json!({"type":"user","uuid":"offered"}),
        json!({"type":"system","subtype":"init","user_message_uuids":["another","offered"]}),
    ] {
        let (mut state, between) = pending();
        let message = frame(marker.clone());
        assert!(!message.starts("offered"));
        assert!(message.begins("offered"));
        assert!(!message.begins("absent"));
        assert!(matches!(routed(&mut state, &message), Ok(Route::Turn(_, None))));
        assert!(state.next.is_none() && between.is_empty());
        assert!(state.turn.as_ref().unwrap().lease.is_none());
        assert!(matches!(routed(&mut state, &frame(json!({"type":"result"}))), Ok(Route::Turn(_, None))));
        assert!(state.turn.is_none());
        marker["parent_tool_use_id"] = json!("child");
        assert!(!frame(marker).begins("offered"));
    }
    for other in [
        json!({"type":"assistant","uuid":"offered"}),
        json!({"type":"user","uuid":"other"}),
        json!({"type":"system","subtype":"init","user_message_uuids":["other"]}),
    ] {
        let (mut state, between) = pending();
        let _ = routed(&mut state, &frame(other)).unwrap();
        assert!(!state.turn.unwrap().begun);
        assert!(state.next.is_none() && between.is_empty());
    }
}

#[test]
fn supplier_authority_is_fixed_at_init_even_when_publication_is_late() {
    for (enabled, session, stopped) in [(true, Some("session"), false), (false, Some("session"), true), (true, None, true)] {
        let (mut state, mut between) = pending();
        state.supplier_tools = enabled;
        let init = frame(json!({"type":"system","subtype":"init","session_id":session}));
        let _ = routed(&mut state, &init).unwrap();
        let Between::Turn { .. } = between.try_recv().unwrap() else { panic!("missing supplier turn") };
        state.supplier_tools = true;
        assert_eq!(state.turn.unwrap().stopped, stopped);
    }
}

#[test]
fn only_a_parent_init_before_our_start_creates_a_separate_turn() {
    let (mut state, mut between) = pending();
    for other in [
        json!({"type":"system","subtype":"status"}),
        json!({"type":"other","subtype":"init"}),
        json!({"type":"system","subtype":"init","parent_tool_use_id":"task"}),
    ] {
        assert!(matches!(routed(&mut state, &frame(other)), Ok(Route::Turn(_, _))));
        assert!(state.next.is_none() && between.is_empty());
    }
    let init = frame(json!({"type":"system","subtype":"init"}));
    let end = frame(json!({"type":"result"}));
    let Ok(Route::Turn(supplier, None)) = routed(&mut state, &init) else { panic!("missing supplier turn") };
    let Between::Turn { frames: _rx, source, .. } = between.try_recv().unwrap() else { panic!("missing supplier channel") };
    assert!(source.upgrade().unwrap().same_channel(&supplier));
    assert_eq!(state.next.as_ref().unwrap().prompt, "offered");
    assert!(matches!(routed(&mut state, &end), Ok(Route::Turn(tx, Some(_))) if tx.same_channel(&supplier)));
    let Ok(Route::Turn(user, None)) = routed(&mut state, &frame(started())) else { panic!("missing user turn") };
    assert!(!user.same_channel(&supplier));
    assert!(matches!(routed(&mut state, &init), Ok(Route::Turn(tx, None)) if tx.same_channel(&user)));
    assert!(state.next.is_none() && between.is_empty());
    assert!(matches!(routed(&mut state, &end), Ok(Route::Turn(tx, None)) if tx.same_channel(&user)));
    assert!(matches!(routed(&mut state, &end), Ok(Route::Between(..))));
    assert!(state.turn.is_none());
}

#[test]
fn a_stale_registration_cannot_activate_a_different_turn() {
    let (mut state, _) = pending();
    state.expected = Some(TurnId("another".into()));
    assert!(matches!(routed(&mut state, &frame(started())), Ok(Route::Turn(_, _))));
    assert!(state.turn.as_ref().unwrap().lease.is_none());
    assert_eq!(state.expected, Some(TurnId("another".into())));
}

#[test]
fn a_connection_without_a_between_turn_reader_keeps_its_pending_command() {
    let (mut state, _) = pending();
    state.between = None;
    let init = frame(json!({"type":"system","subtype":"init"}));
    assert!(matches!(routed(&mut state, &init), Ok(Route::Turn(_, _))));
    assert!(state.next.is_none());
    assert_eq!(state.turn.unwrap().prompt, "offered");
}

#[tokio::test]
async fn close_and_read_failure_revoke_tools_before_the_supplier_exits() {
    for fault in [false, true] {
        tokio::time::timeout(Duration::from_secs(4), end_while_running(fault)).await.expect("session termination stalled");
    }
}

async fn end_while_running(fault: bool) {
    use crate::api::{Message, ProjectId, ThreadId};
    use crate::harness::{TurnOutput, native_store, output::Live};
    use crate::mcp::{Attribution, Bridge};
    use chirality_engine_anchor::SupervisedChild;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (process, mut cli) = SupervisedChild::double().unwrap();
    let conn = Connection::over(frames::piped(process, None, MAX_FRAME), "session");
    let mut between = conn.between();
    let (_core, store) = native_store::detached();
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let thread = ThreadId("claudeCode:session".into());
    let project = ProjectId("project".into());
    let message = Message { text: "go".into(), attachments: vec![], threads: vec![], workflow: None };
    let out = TurnOutput::begin(store, live, Arc::default(), thread.clone(), message).unwrap();
    let tools =
        Arc::new(Bridge::serve(&chirality_engine_core::assignment::Binding::new().served(None), Attribution::SessionBound).await.unwrap());
    let command = out.turn_id();
    conn.hosted(NativeThread { host: out.host(), tools: Some(tools.clone()), project: project.clone() }, command);
    let mut rx = conn.turn_of("offered", Some(command.clone())).unwrap();
    cli.stdout.write_all(format!("{}\n", started()).as_bytes()).await.unwrap();
    assert!(matches!(rx.recv().await, Some(Ok(TurnFrame::Message(_)))));
    assert!(tools.active(&thread, command, &project));

    if fault {
        cli.stdout.write_all(b"invalid frame\n").await.unwrap();
        assert!(matches!(rx.recv().await, Some(Err(_))));
        assert!(!tools.active(&thread, command, &project));
        assert!(!conn.alive());
        cli.exit(0);
    } else {
        let mut closing = std::pin::pin!(conn.close());
        let mut byte = [0];
        tokio::select! {
            biased;
            () = &mut closing => panic!("close returned before the process exited"),
            count = cli.stdin.read(&mut byte) => assert_eq!(count.unwrap(), 0, "supplier input must be closed"),
        }
        assert!(!tools.active(&thread, command, &project));
        // The output pipe can still deliver another init before process exit.
        let init = json!({"type":"system","subtype":"init","session_id":"session"});
        cli.stdout.write_all(format!("{}\n{init}\n", json!({"type":"result"})).as_bytes()).await.unwrap();
        let Between::Turn { source, frames: _frames, .. } = between.recv().await.unwrap() else { panic!("missing supplier turn") };
        let own = TurnId("supplier".into());
        conn.own_is(&source, own.clone()).unwrap();
        assert!(!tools.active(&thread, &own, &project));
        cli.exit(0);
        closing.await;
    }
    tools.close().await;
}

#[tokio::test]
async fn cancellation_can_only_retire_a_command_with_a_matching_nonempty_id() {
    use chirality_engine_anchor::SupervisedChild;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let (process, mut cli) = SupervisedChild::double().unwrap();
    let conn = Connection::over(frames::piped(process, None, MAX_FRAME), "session");
    let mut between = conn.between();
    let mut requests = BufReader::new(&mut cli.stdin).lines();
    tokio::time::timeout(Duration::from_secs(4), async {
        let mut command = conn.turn("offered").unwrap();
        for id in ["other", "offered", ""] {
            if id.is_empty() {
                let init = json!({"type":"system","subtype":"init","session_id":"session"});
                cli.stdout.write_all(format!("{init}\n").as_bytes()).await.unwrap();
                assert!(matches!(between.recv().await, Some(Between::Turn { .. })));
            }
            let control = conn.control(json!({"subtype":"interrupt","cancel_queued":true}), Some(Arc::default()));
            let reply = async {
                let request: Value = serde_json::from_str(&requests.next_line().await.unwrap().unwrap()).unwrap();
                let response = json!({"type":"control_response","response":{"subtype":"success",
                    "request_id":request["request_id"],"response":{"cancelled":[id]}}});
                cli.stdout.write_all(format!("{response}\n").as_bytes()).await.unwrap();
            };
            let (sent, ()) = tokio::join!(control, reply);
            sent.unwrap();
            let remaining = conn.state.lock().unwrap().turn.is_some();
            assert_eq!(remaining, id != "offered");
            if !remaining {
                assert!(matches!(command.recv().await, Some(Ok(TurnFrame::Cancelled))));
            }
        }
    })
    .await
    .expect("interrupt did not settle");
    cli.exit(0);
}

#[test]
fn conditional_admission_cannot_overtake_an_init_or_request_already_read_by_the_wire() {
    for incoming in [
        json!({"type":"system","subtype":"init"}),
        json!({"type":"control_request","request_id":"pending"}),
        json!({"type":"system","subtype":"task_started","task_id":"a"}),
    ] {
        let (tx, _unpublished) = mpsc::unbounded_channel();
        let mut state = Dispatch { between: Some(tx), ..Default::default() };
        let command = TurnId("conditional".into());
        let init = incoming["subtype"] == "init";
        let _ = routed(&mut state, &frame(incoming)).unwrap();
        assert_eq!(state.unpublished, 1);
        assert!(state.reserve("first", &command, || true).is_none());
        assert!(state.next.is_none());
        if init {
            let _ = routed(&mut state, &frame(json!({"type":"result"}))).unwrap();
            assert!(state.reserve("still held", &command, || true).is_none());
        }
        state.unpublished -= 1;
        assert!(state.reserve("busy", &command, || false).is_none());
        assert!(state.turn.is_none());
        let _rx = state.reserve("fresh", &command, || true).unwrap();
        assert!(state.reserve("competing", &command, || true).is_none());
        let active = state.turn.as_ref().unwrap();
        assert_eq!(active.prompt, "fresh");
        assert_eq!(active.live.as_ref(), Some(&command));
        assert!(state.next.is_none());
    }
    let mut ended = Dispatch { ended: Some(invalid("closed")), ..Default::default() };
    assert!(ended.reserve("closed", &TurnId("conditional".into()), || true).is_none());
}

#[test]
fn non_request_frames_do_not_hold_future_work() {
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut state = Dispatch { between: Some(tx), ..Default::default() };
    for event in [
        json!({"type":"system","subtype":"status"}),
        json!({"type":"command_lifecycle","state":"completed"}),
        json!({"type":"control_cancel_request","request_id":"earlier"}),
    ] {
        assert!(matches!(routed(&mut state, &frame(event)), Ok(Route::Between(..))));
        assert_eq!(state.unpublished, 0);
    }
    let _rx = state.reserve("new", &TurnId("new".into()), || true).unwrap();
}

struct Reserved {
    conn: Connection,
    cli: chirality_engine_anchor::Double,
    between: mpsc::UnboundedReceiver<Between>,
    rx: mpsc::Receiver<Result<TurnFrame>>,
    caller: NativeThread,
    command: TurnId,
}

impl Reserved {
    async fn start() -> Self {
        use crate::api::{Message, ProjectId, ThreadId};
        use crate::harness::{TurnOutput, native_store, output::Live};
        use crate::mcp::{Attribution, Bridge};
        use tokio::io::AsyncWriteExt;

        let (process, mut cli) = chirality_engine_anchor::SupervisedChild::double().unwrap();
        let conn = Connection::over(frames::piped(process, None, MAX_FRAME), "session");
        let between = conn.between();
        let (_core, store) = native_store::detached();
        let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
        let message = Message { text: "go".into(), attachments: vec![], threads: vec![], workflow: None };
        let out = TurnOutput::begin(store, live, Arc::default(), ThreadId("claudeCode:session".into()), message).unwrap();
        let catalog = chirality_engine_core::assignment::Binding::new().served(None);
        let tools = Arc::new(Bridge::serve(&catalog, Attribution::SessionBound).await.unwrap());
        let caller = NativeThread { host: out.host(), tools: Some(tools), project: ProjectId("project".into()) };
        let command = out.turn_id().clone();
        let mut rx = conn.reserve("offered", &command, || true).unwrap();
        conn.hosted(caller.clone(), &command);
        cli.stdout.write_all(format!("{}\n", started()).as_bytes()).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Ok(TurnFrame::Message(_)))));
        let running = Self { conn, cli, between, rx, caller, command };
        assert!(running.active(&running.command));
        running
    }

    fn active(&self, turn: &TurnId) -> bool {
        self.caller.tools.as_ref().unwrap().active(self.caller.host.thread(), turn, &self.caller.project)
    }

    fn reserve_next(&self) -> bool {
        self.conn.reserve("next", &TurnId("later".into()), || true).is_some()
    }

    async fn close(self) {
        self.cli.exit(0);
        self.caller.tools.unwrap().close().await;
    }
}

#[tokio::test]
async fn a_failed_reader_retires_the_reserved_turn_before_the_error_fits() {
    use tokio::io::AsyncWriteExt;
    tokio::time::timeout(Duration::from_secs(4), async {
        let mut r = Reserved::start().await;
        let capacity = r.rx.max_capacity();
        let full = format!("{}\n", json!({"type":"stream_event","session_id":"session"})).repeat(capacity);
        r.cli.stdout.write_all(format!("{full}invalid frame\n").as_bytes()).await.unwrap();
        while r.conn.alive() {
            tokio::task::yield_now().await;
        }
        assert_eq!(r.rx.len(), capacity);
        assert!(!r.active(&r.command), "the undelivered error kept the lease active");
        assert!(!r.reserve_next());
        for _ in 0..capacity {
            assert!(matches!(r.rx.recv().await, Some(Ok(TurnFrame::Message(_)))));
        }
        assert!(matches!(r.rx.recv().await, Some(Err(_))));
        assert!(!r.reserve_next());
        r.close().await;
    })
    .await
    .expect("the reader did not report the failure");
}

#[tokio::test]
async fn a_supplier_turn_awaiting_publication_blocks_admission_and_respects_stop() {
    use tokio::io::AsyncWriteExt;
    for stop in [false, true] {
        tokio::time::timeout(Duration::from_secs(4), async {
            let mut r = Reserved::start().await;
            let end = json!({"type":"result","session_id":"session"});
            let init = json!({"type":"system","subtype":"init","session_id":"session"});
            r.cli.stdout.write_all(format!("{end}\n{init}\n").as_bytes()).await.unwrap();
            let Between::Turn { mut frames, source, after, published } = r.between.recv().await.unwrap() else {
                panic!("expected supplier turn")
            };
            assert_eq!(after.as_ref(), Some(&r.command));
            assert!(!r.active(&r.command));
            if stop {
                r.conn.withdraw_tools(None);
            }
            assert!(!r.reserve_next());
            r.conn.published();
            let own = TurnId("supplier".into());
            r.conn.own_is(&source, own.clone()).unwrap();
            assert!(!r.reserve_next());
            assert_eq!(r.active(&own), !stop, "publication changed the authority left by Stop");
            assert!(matches!(frames.recv().await, Some(Ok(TurnFrame::Message(f))) if f.subtype.as_deref() == Some("init")));
            r.cli.stdout.write_all(format!("{end}\n").as_bytes()).await.unwrap();
            assert!(matches!(frames.recv().await, Some(Ok(TurnFrame::Message(f))) if f.kind == "result"));
            assert!(!r.active(&own));
            published.send(()).unwrap();
            assert!(r.reserve_next());
            r.close().await;
        })
        .await
        .expect("the supplier turn did not finish");
    }
}
