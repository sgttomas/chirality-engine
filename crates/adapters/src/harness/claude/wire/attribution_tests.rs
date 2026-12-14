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
