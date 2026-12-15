use super::*;
use crate::sink::InstallChange;

#[test]
fn events_are_numbered_in_order_and_a_snapshot_knows_the_last_it_holds() {
    let store = Store::new();
    let mut events = store.subscribe();
    assert_eq!(store.snapshot().seq, 0);
    let running = || vec![Update::Runtime(RuntimePatch { runtime: Some(HarnessRuntime::Running), running_version: None })];
    store.apply(Harness::Codex, running());
    store.apply(Harness::Codex, vec![Update::Account(Account::SignedOut)]);
    store.apply(Harness::Codex, vec![Update::ThreadRemoved(ThreadId("t".into()))]);
    let seqs: Vec<u64> = std::iter::from_fn(|| events.try_recv().ok()).map(|n| n.seq).collect();
    assert_eq!(seqs, [1, 2, 3]);
    assert_eq!(store.snapshot().seq, 3);
    // No change, no event, no number.
    store.apply(Harness::Codex, running());
    store.apply(Harness::Codex, vec![Update::Runtime(RuntimePatch { runtime: None, running_version: Some(None) })]);
    assert_eq!(store.snapshot().seq, 3);
    store.apply(Harness::Codex, vec![Update::Runtime(RuntimePatch { runtime: None, running_version: Some(Some("1".into())) })]);
    assert_eq!((store.harness(Harness::Codex).runtime, store.harness(Harness::Codex).running_version), (HarnessRuntime::Running, Some("1".into())), "each field the patch leaves out stays");
}

#[test]
fn a_new_threads_events_wait_while_any_assignment_opens_on_its_harness() {
    let store = Store::new();
    let mut events = store.subscribe();
    let (first, second) = (store.opening(Harness::Codex), store.opening(Harness::Codex));
    let thread = ThreadSummary { id: ThreadId("w".into()), harness: Harness::Codex, project: ProjectId("p".into()), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 1, settings: None };
    store.apply(Harness::Codex, vec![Update::Thread(thread)]);
    drop(first);
    assert!(events.try_recv().is_err(), "held while the other assignment opens");
    drop(second);
    assert!(matches!(events.try_recv().map(|n| n.event), Ok(Event::Thread { thread }) if thread.id.0 == "w"));
    store.apply(Harness::Codex, vec![Update::Stream(StreamEvent::TurnStarted { thread: ThreadId("w".into()), turn: TurnId("u".into()) })]);
    assert!(matches!(events.try_recv().map(|n| n.event), Ok(Event::TurnStarted { .. })), "once released, its events are told as they come");
    // Events about no thread are never held.
    let unheld = [Event::Projects { projects: vec![] }, Event::Resolved { request: RequestId("r".into()) }];
    assert!(unheld.iter().all(|e| about(e).is_none()));
}

#[test]
fn a_held_requests_resolution_is_told_after_it_and_the_snapshot_agrees() {
    let store = Store::new();
    let mut events = store.subscribe();
    let holding = store.opening(Harness::ClaudeCode);
    let thread = ThreadSummary { id: ThreadId("w".into()), harness: Harness::ClaudeCode, project: ProjectId("p".into()), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 1, settings: None };
    let request = PendingRequest { id: RequestId("r".into()), thread: thread.id.clone(), request: Request::Permissions { reason: None } };
    store.apply(Harness::ClaudeCode, vec![Update::Thread(thread), Update::Pending(request), Update::Resolved(RequestId("r".into()))]);
    assert!(events.try_recv().is_err(), "all held while the assignment opens");
    assert_eq!(store.holding(), (vec![ThreadId("w".into())], 3));
    drop(holding);
    assert_eq!(store.holding(), (Vec::new(), 0));
    let told: Vec<&str> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|n| match n.event {
            Event::Thread { .. } => "thread",
            Event::Pending { .. } => "pending",
            Event::Resolved { .. } => "resolved",
            _ => "other",
        })
        .collect();
    assert_eq!(told, ["thread", "pending", "resolved"]);
    assert!(store.snapshot().pending.is_empty(), "a subscriber that applies them ends where the snapshot is");
    // A request of a thread not held is resolved at once.
    store.apply(Harness::ClaudeCode, vec![Update::Resolved(RequestId("gone".into()))]);
    assert!(matches!(events.try_recv().map(|n| n.event), Ok(Event::Resolved { .. })));
}

#[test]
fn a_thread_is_born_before_its_first_event_and_requests_keep_their_owner() {
    let store = Store::new();
    store.apply(Harness::Codex, vec![Update::Stream(StreamEvent::TurnStarted { thread: ThreadId("other".into()), turn: TurnId("t".into()) })]);
    let thread = ThreadSummary {
        id: ThreadId("a".into()),
        harness: Harness::ClaudeCode,
        project: ProjectId("p".into()),
        title: None,
        status: ThreadStatus::Idle,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: 1,
        settings: None,
    };
    store.apply(Harness::ClaudeCode, vec![Update::Thread(thread.clone()), Update::Thread(thread)]);
    assert_eq!(store.born(&ThreadId("a".into())), Some(1));
    let request = PendingRequest { id: RequestId("r".into()), thread: ThreadId("a".into()), request: Request::Permissions { reason: None } };
    store.apply(Harness::ClaudeCode, vec![Update::Pending(request)]);
    assert_eq!(store.request_owner(&RequestId("r".into())), Some(Harness::ClaudeCode));
    store.apply(Harness::ClaudeCode, vec![Update::Resolved(RequestId("r".into())), Update::ThreadRemoved(ThreadId("a".into()))]);
    assert_eq!((store.request_owner(&RequestId("r".into())), store.born(&ThreadId("a".into()))), (None, None));
    assert!(store.snapshot().threads.is_empty());
}

#[test]
fn an_account_and_models_are_their_harnesses_and_told_with_it() {
    let store = Store::new();
    let mut events = store.subscribe();
    let model = Model { id: "m".into(), name: "M".into(), efforts: vec![], default_effort: None, is_default: true };
    store.apply(Harness::ClaudeCode, vec![Update::Account(Account::SignedOut), Update::Models(vec![model.clone()])]);
    let told: Vec<(Harness, Account, usize)> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|n| match n.event {
            Event::Harness { state } => (state.harness, state.account, state.models.len()),
            other => panic!("a harness event, not {other:?}"),
        })
        .collect();
    assert_eq!(told, [(Harness::ClaudeCode, Account::SignedOut, 0), (Harness::ClaudeCode, Account::SignedOut, 1)]);
    let snapshot = store.snapshot();
    assert_eq!((&snapshot.harnesses[Harness::ClaudeCode as usize].models, &snapshot.harnesses[Harness::Codex as usize].account), (&vec![model], &Account::Unknown), "another harness's are its own");
    store.apply(Harness::ClaudeCode, vec![Update::Account(Account::SignedOut)]);
    assert!(events.try_recv().is_err(), "an unchanged account tells nothing");
}

#[test]
fn declared_actions_are_told_with_the_harness() {
    let store = Store::new();
    store.declare(Harness::Antigravity, HarnessCapabilities { actions: vec![HarnessAction::Send], settings: vec![HarnessSetting::Model], tool_pre_approval: false, session_settings: false, external_mcp_auth: false });
    let mut events = store.subscribe();
    store.apply(Harness::Antigravity, vec![Update::Install(InstallChange::new(|s| s.managed = true))]);
    let Ok(Numbered { event: Event::Harness { state }, .. }) = events.try_recv() else { panic!("a harness event") };
    assert_eq!((state.capabilities.actions, state.capabilities.settings), (vec![HarnessAction::Send], vec![HarnessSetting::Model]));
}

#[test]
fn an_install_change_keeps_to_the_install_and_a_fence_is_read_once() {
    let store = Store::new();
    store.apply(Harness::Codex, vec![Update::Install(InstallChange::new(|s| {
        s.managed = true;
        s.runtime = HarnessRuntime::Running;
        s.capabilities.actions = vec![HarnessAction::Send];
    }))]);
    let state = store.harness(Harness::Codex);
    assert!(state.managed);
    assert_eq!((state.runtime, state.capabilities), (HarnessRuntime::Idle, HarnessCapabilities::default()), "the installs set no runtime and no actions");
    store.apply(Harness::Codex, vec![Update::Fence(7)]);
    assert_eq!(store.take_fence(7), Some(1));
    assert_eq!(store.take_fence(7), None);
    assert_eq!(store.seq(), 1, "a fence is told to no one");
}
