use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::ports::HarnessInstalls;
use chirality_engine_core::Observed;

use crate::sink::{Gate, InstallChange, SinkMode, Update};

/// Install state read from a store of its own, with nothing to install.
pub(crate) struct NoInstalls(pub Observed);

#[async_trait]
impl HarnessInstalls for NoInstalls {
    fn state(&self, harness: Harness) -> HarnessState {
        self.0.harness(harness)
    }
    async fn check_updates(&self) -> Result<()> {
        Ok(())
    }
    async fn install(&self, _harness: Harness, _update: bool) -> Result<()> {
        Ok(())
    }
    async fn cancel(&self, _harness: Harness) -> Result<()> {
        Ok(())
    }
    async fn rollback(&self, _harness: Harness) -> Result<()> {
        Ok(())
    }
}

/// A Codex store over a core of its own: the core, and the store.
pub(crate) fn detached() -> (Observed, CodexStore) {
    detached_over(&Gate::empty())
}

/// A Codex store over `gate`'s core: the core, and the store.
fn detached_over(gate: &Arc<Gate>) -> (Observed, CodexStore) {
    let sink = gate.sink(Harness::Codex, SinkMode::Standard);
    (gate.observed(), CodexStore::new(sink, Arc::new(NoInstalls(gate.observed()))))
}

fn id(s: &str) -> ThreadId {
    ThreadId(s.into())
}

fn entry(project: &str) -> ThreadEntry {
    ThreadEntry {
        project: ProjectId(project.into()),
        cwd: "/p".into(),
        title: None,
        forked_from: None,
        updated_at: 1,
        settings: None,
        access_known: false,
        starting: None,
        active_turn: None,
        last_ended: None,
        unsettled: None,
        failed: None,
        unread: false,
        subagent: None,
        assigned_by: None,
    }
}

fn ask(n: &str, shown: &str, asked: &str) -> Pending {
    Pending {
        request: PendingRequest { id: RequestId(n.into()), thread: id(shown), request: Request::Permissions { reason: None } },
        generation: 1,
        rpc_id: Value::from(n),
        method: "item/permissions/requestApproval".into(),
        params: Value::Null,
        asked_by: id(asked),
    }
}

#[test]
fn no_thread_becomes_its_own_ancestor_and_every_walk_ends() {
    let (_core, store) = detached();
    store.set_parent(id("worker"), id("root"));
    store.set_parent(id("inner"), id("worker"));
    // A worker's message to its root names the root; were it a parent, the two would be each other's.
    store.set_parent(id("root"), id("worker"));
    store.set_parent(id("root"), id("inner"));
    store.set_parent(id("root"), id("root"));
    assert_eq!(store.owner(id("inner")), id("root"));
    assert_eq!(store.owner(id("root")), id("root"));
    // A map that holds a cycle all the same ends where the walk comes back.
    store.state.lock().unwrap().parents.insert(id("root"), id("inner"));
    assert_eq!(store.owner(id("inner")), id("root"));
    assert_eq!(store.shown_on(id("inner")), id("inner"));
}

#[test]
fn a_thread_removed_takes_the_requests_about_it() {
    let (core, store) = detached();
    store.add_pending(ask("1", "worker", "worker"));
    store.add_pending(ask("2", "lead", "inner"));
    store.add_pending(ask("3", "lead", "lead"));
    store.remove_thread(&id("worker"));
    store.drop_requests(&id("inner"));
    let left: Vec<_> = core.snapshot().pending.into_iter().map(|p| p.id.0).collect();
    assert_eq!(left, ["3"]);
}

#[test]
fn the_core_holds_each_summary_the_adapter_announces_and_none_it_does_not() {
    let (core, store) = detached();
    let mut events = core.subscribe();
    store.upsert_thread(id("a"), None, false, |_| entry("p"));
    // The same summary again: nothing to tell.
    store.upsert_thread(id("a"), None, false, |_| entry("p"));
    store.add_pending(ask("1", "a", "a"));
    assert_eq!(core.summary(&id("a")), store.summary(&id("a")));
    assert_eq!(core.summary(&id("a")).unwrap().status, ThreadStatus::NeedsApproval);
    assert!(store.take_pending(&RequestId("1".into())).is_some());
    assert!(store.take_pending(&RequestId("1".into())).is_none(), "answered once");
    let told: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).map(|n| n.event).collect();
    assert!(matches!(&told[..], [Event::Thread { .. }, Event::Pending { .. }, Event::Thread { .. }, Event::Resolved { .. }, Event::Thread { .. }]), "{told:?}");
    assert_eq!(core.snapshot().threads, store.summaries());
    store.remove_thread(&id("a"));
    assert!(core.snapshot().threads.is_empty());
}

#[test]
fn codex_runtime_is_the_adapters_and_install_state_the_installs() {
    let gate = Gate::empty();
    let (core, store) = detached_over(&gate);
    let ready = InstallState::Ready { version: "2".into(), path: "codex".into(), update_available: None, rollback_version: None };
    gate.sink(Harness::Codex, SinkMode::Standard).commit(vec![Update::Install(InstallChange::new(move |s| s.install = ready))]).unwrap();
    store.change_harness(Harness::Codex, |s| {
        s.runtime = HarnessRuntime::Running;
        s.running_version = Some("1".into());
    });
    let (shown, told) = (store.harness(Harness::Codex), core.harness(Harness::Codex));
    assert_eq!(shown, told);
    assert!(shown.pending_restart && shown.runtime == HarnessRuntime::Running);
    let account = Account::SignedOut;
    let before = core.seq();
    store.set_account(account.clone());
    store.set_account(account);
    assert_eq!(core.seq(), before + 1, "an account told once");
}

#[test]
fn only_codex_shows_the_runtime_the_adapter_set() {
    let (core, store) = detached();
    store.change_harness(Harness::Codex, |s| s.runtime = HarnessRuntime::Running);
    assert_eq!(store.harness(Harness::Codex).runtime, HarnessRuntime::Running);
    assert_eq!(store.harness(Harness::ClaudeCode), core.harness(Harness::ClaudeCode), "another harness is as the core shows it");
    assert_eq!(store.harness(Harness::ClaudeCode).runtime, HarnessRuntime::Idle);
}

#[test]
fn a_reply_asked_for_before_a_rename_keeps_the_title_and_one_after_it_does_not() {
    let (_core, store) = detached();
    let titled = |title: &str| ThreadEntry { title: Some(title.into()), ..entry("p") };
    store.upsert_thread(id("a"), None, false, |_| titled("First"));
    let before = store.renames();
    store.renamed();
    store.update_thread(&id("a"), |e| e.title = Some("Renamed".into()));
    store.upsert_thread(id("a"), Some(before), false, |_| titled("Stale"));
    assert_eq!(store.thread(&id("a")).unwrap().title.as_deref(), Some("Renamed"), "read before the rename");
    let after = store.renames();
    store.upsert_thread(id("a"), Some(after), false, |_| titled("Fresh"));
    assert_eq!(store.thread(&id("a")).unwrap().title.as_deref(), Some("Fresh"), "read after the rename");
}

#[test]
fn a_snapshot_lists_the_newest_first_and_ties_by_id() {
    let (_core, store) = detached();
    for (name, at) in [("b", 1), ("a", 1), ("c", 2)] {
        store.upsert_thread(id(name), None, false, |_| ThreadEntry { updated_at: at, ..entry("p") });
    }
    let project = Project { id: ProjectId("p".into()), name: "p".into(), path: "/p".into() };
    store.set_projects(vec![project.clone()]);
    let snapshot = store.snapshot();
    assert_eq!(snapshot.threads.iter().map(|t| t.id.0.as_str()).collect::<Vec<_>>(), ["c", "a", "b"]);
    assert_eq!(snapshot.projects, vec![project]);
}

#[test]
fn a_change_wakes_whoever_waits_on_the_store() {
    let (_core, store) = detached();
    let mut changes = store.subscribe();
    store.upsert_thread(id("a"), None, false, |_| entry("p"));
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    store.set_parent(id("b"), id("a"));
    assert!(!changes.has_changed().unwrap(), "nothing told, nothing to wake for");
}
