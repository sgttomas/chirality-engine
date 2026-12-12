use super::*;

#[test]
fn a_process_admits_a_bounded_number_of_tool_request_ids() {
    let mut leases = Leases::new(Attribution::SessionBound);
    let generation = leases.begin(ThreadId("t".into()), TurnId("1".into()), ProjectId("p".into())).unwrap();
    leases.taken.extend((0..CALLS_PER_PROCESS as i64).map(|n| (None, 0, Key::Number(-n - 1))));
    let refused = leases.admit(None, 0, &Id::Number(1), generation, &Limits::default()).err().expect("refused");
    assert_eq!(serde_json::to_value(refused).unwrap()["code"], -32000);
}

#[test]
fn a_cancellation_reaches_only_its_callers_running_call() {
    let mut leases = Leases::new(Attribution::SharedProcess);
    let generation = leases.begin(ThreadId("a".into()), TurnId("1".into()), ProjectId("p".into())).unwrap();
    let admitted = leases.admit(Some("a"), 0, &Id::Number(1), generation, &Limits::default()).ok().unwrap();
    leases.cancel(None, 0, &Id::Number(1));
    leases.cancel(Some("b"), 0, &Id::Number(1));
    leases.cancel(Some("a"), 0, &Id::Number(2));
    leases.cancel(Some("a"), 1, &Id::Number(1));
    assert!(!*admitted.cancelled.borrow(), "nor its request of the same ID to another server");
    leases.cancel(Some("a"), 0, &Id::Number(1));
    assert!(*admitted.cancelled.borrow());
    leases.finish(&admitted.thread, admitted.generation, 0, &Id::Number(1));
    assert_eq!((leases.running, leases.active[&admitted.thread].pending.len()), (0, 0), "a finished call holds nothing");
    leases.withdraw(&admitted.thread, admitted.generation + 1);
    assert!(leases.active.contains_key(&admitted.thread), "a later generation's withdrawal is not this lease's");
}

/// Each namespace is an MCP server of its own, whose requests a client numbers
/// apart: a caller's first call to each takes the same ID, as Codex 0.174.0's
/// does, and is cancelled alone; one ID taken twice on one server is refused.
#[test]
fn a_request_id_is_the_callers_own_on_each_server() {
    let mut leases = Leases::new(Attribution::SharedProcess);
    let generation = leases.begin(ThreadId("a".into()), TurnId("1".into()), ProjectId("p".into())).unwrap();
    let first = leases.admit(Some("a"), 0, &Id::Number(1), generation, &Limits::default()).ok().unwrap();
    let other = leases.admit(Some("a"), 1, &Id::Number(1), generation, &Limits::default()).ok().expect("the same ID on another server");
    leases.cancel(Some("a"), 1, &Id::Number(1));
    assert_eq!((*first.cancelled.borrow(), *other.cancelled.borrow()), (false, true), "a cancellation reaches the call to its own server alone");
    leases.finish(&first.thread, first.generation, 0, &Id::Number(1));
    let again = leases.admit(Some("a"), 0, &Id::Number(1), generation, &Limits::default()).err().expect("refused");
    assert_eq!(serde_json::to_value(again).unwrap()["message"], "The tool request ID was already used.");
    leases.finish(&other.thread, other.generation, 1, &Id::Number(1));
}

/// A contained endpoint's record, lease and map of running calls are
/// reserved when it starts: its calls and turns, up to its record, grow none
/// of them, a text request ID's included, and a repeated text ID is refused.
#[test]
fn a_reserved_record_holds_its_calls_without_growing() {
    let mut leases = Leases::reserved(Attribution::SessionBound, 8, 4);
    let (record, active, pending) = (leases.taken.capacity(), leases.active.capacity(), leases.spare.capacity());
    assert!(record >= 8 && active >= 1 && pending >= 4);
    let thread = ThreadId("t".into());
    let id = |n: i64| if n % 2 == 0 { Id::Number(n) } else { Id::Text(format!("{n:r>256}")) };
    leases.hold(thread.clone()).unwrap();
    for (turn, ids) in [("1", 0..4), ("2", 4..8)] {
        let generation = leases.begin(thread.clone(), TurnId(turn.into()), ProjectId("p".into())).unwrap();
        for n in ids {
            let admitted = leases.admit(None, 0, &id(n), generation, &Limits::default()).ok().unwrap();
            assert_eq!(leases.active[&thread].pending.capacity(), pending, "a running call grows no map");
            leases.finish(&admitted.thread, admitted.generation, 0, &id(n));
        }
        leases.withdraw(&thread, generation);
    }
    assert_eq!((leases.taken.len(), leases.taken.capacity(), leases.active.capacity(), leases.spare.capacity()), (8, record, active, pending));
    assert!(leases.taken.iter().all(|(caller, _, _)| caller.is_none()), "a session-bound record names no caller");
    let generation = leases.begin(thread.clone(), TurnId("3".into()), ProjectId("p".into())).unwrap();
    assert!(leases.admit(None, 0, &id(8), generation, &Limits::default()).is_err(), "and admits no more than it holds");
    let mut fresh = Leases::reserved(Attribution::SessionBound, 8, 4);
    let generation = fresh.begin(thread, TurnId("1".into()), ProjectId("p".into())).unwrap();
    let admitted = fresh.admit(None, 0, &id(1), generation, &Limits::default()).ok().unwrap();
    fresh.finish(&admitted.thread, admitted.generation, 0, &id(1));
    let repeated = fresh.admit(None, 0, &id(1), generation, &Limits::default()).err().expect("a text ID used again");
    assert_eq!(serde_json::to_value(repeated).unwrap()["code"], -32602);
}

/// A contained endpoint's record at a process's every request ID: 65,536
/// distinct text IDs of 256 bytes, over 64 turns of 1,024 calls, fill it
/// with no growth of the record, the lease or its map of running calls; the
/// next ID is refused at the process's limit.
#[test]
fn a_record_of_every_request_id_a_process_admits_holds_them_without_growing() {
    let limits = Limits { concurrent_calls: 1, calls_per_turn: 1024, ..Limits::default() };
    let mut leases = Leases::reserved(Attribution::SessionBound, CALLS_PER_PROCESS, limits.concurrent_calls);
    let reserved = (leases.taken.capacity(), leases.active.capacity(), leases.spare.capacity());
    assert!(reserved.0 >= CALLS_PER_PROCESS, "the whole record is reserved at start");
    let thread = ThreadId("t".into());
    let text = |n: usize| format!("r{n:0>255}");
    assert_eq!((text(0).len(), text(CALLS_PER_PROCESS).len()), (256, 256), "each the longest text ID");
    let id = |n: usize| Id::Text(text(n));
    leases.hold(thread.clone()).unwrap();
    assert_eq!(CALLS_PER_PROCESS, 64 * limits.calls_per_turn);
    for turn in 0..64 {
        let first = turn * limits.calls_per_turn;
        let generation = leases.begin(thread.clone(), TurnId(turn.to_string()), ProjectId("p".into())).unwrap();
        let map = leases.active[&thread].pending.capacity();
        assert_eq!(map, reserved.2, "turn {turn} takes the reserved map of running calls");
        for n in first..first + limits.calls_per_turn {
            let id = id(n);
            let admitted = leases.admit(None, 0, &id, generation, &limits).ok().unwrap_or_else(|| panic!("entry {} admitted", n + 1));
            assert_eq!(leases.active[&thread].pending.capacity(), map, "a running call grows no map");
            leases.finish(&admitted.thread, admitted.generation, 0, &id);
            assert_eq!((leases.taken.capacity(), leases.active.capacity()), (reserved.0, reserved.1), "entry {} grows nothing", n + 1);
        }
        leases.withdraw(&thread, generation);
        assert_eq!(leases.spare.capacity(), reserved.2, "the withdrawn map is kept for the next turn");
    }
    assert_eq!((leases.taken.len(), leases.taken.capacity(), leases.active.capacity(), leases.spare.capacity()), (CALLS_PER_PROCESS, reserved.0, reserved.1, reserved.2));
    let generation = leases.begin(thread, TurnId("64".into()), ProjectId("p".into())).unwrap();
    let refused = leases.admit(None, 0, &id(CALLS_PER_PROCESS), generation, &limits).err().expect("entry 65,537 refused");
    assert_eq!(refused.refusal(), Some(Refusal::CallLimit));
    let refused = serde_json::to_value(refused).unwrap();
    assert_eq!((&refused["code"], &refused["message"]), (&serde_json::json!(-32000), &serde_json::json!("The process's application tool call limit has been reached.")));
}
