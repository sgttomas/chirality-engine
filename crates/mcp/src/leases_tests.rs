use super::*;

#[test]
fn a_process_admits_a_bounded_number_of_tool_request_ids() {
    let mut leases = Leases::new(Attribution::SessionBound);
    let generation = leases.begin(ThreadId("t".into()), TurnId("1".into()), ProjectId("p".into())).unwrap();
    leases.taken.extend((0..CALLS_PER_PROCESS as i64).map(|n| (ThreadId("t".into()), Id::Number(-n - 1))));
    let refused = leases.admit(None, &Id::Number(1), generation, &Limits::default()).err().expect("refused");
    assert_eq!(serde_json::to_value(refused).unwrap()["code"], -32000);
}

#[test]
fn a_cancellation_reaches_only_its_callers_running_call() {
    let mut leases = Leases::new(Attribution::SharedProcess);
    let generation = leases.begin(ThreadId("a".into()), TurnId("1".into()), ProjectId("p".into())).unwrap();
    let admitted = leases.admit(Some("a"), &Id::Number(1), generation, &Limits::default()).ok().unwrap();
    leases.cancel(None, &Id::Number(1));
    leases.cancel(Some("b"), &Id::Number(1));
    leases.cancel(Some("a"), &Id::Number(2));
    assert!(!*admitted.cancelled.borrow());
    leases.cancel(Some("a"), &Id::Number(1));
    assert!(*admitted.cancelled.borrow());
    leases.finish(&admitted.thread, admitted.generation, &Id::Number(1));
    assert_eq!((leases.running, leases.active[&admitted.thread].pending.len()), (0, 0), "a finished call holds nothing");
    leases.withdraw(&admitted.thread, admitted.generation + 1);
    assert!(leases.active.contains_key(&admitted.thread), "a later generation's withdrawal is not this lease's");
}
