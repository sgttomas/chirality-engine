//! The session harnesses' adapter on the ports: what it changes reaches the
//! core through its sink, and a turn takes in nothing while the sink is full.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chirality_engine_adapters::harness::port::*;
use crate::api::*;
use chirality_engine_adapters::harness::Selections;
use crate::harness::over_installs;
use crate::harness::install::Installs;
use crate::harness::native_store::NativeStore;
use crate::harness::output::{Live, TurnOutput};
use crate::ports::{HarnessAdapter, History};
use crate::sink::{Gate, SinkMode};

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("chirality-native-port-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir.canonicalize().unwrap())
}

/// A Claude Code thread as the core's routing index hands it to the adapter.
fn recorded(id: &ThreadId, project: &ProjectId, title: Option<&str>) -> ThreadSummary {
    ThreadSummary {
        harness: Harness::ClaudeCode,
        id: id.clone(),
        project: project.clone(),
        title: title.map(str::to_string),
        status: ThreadStatus::Idle,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: 1,
        settings: Some(TurnSettings { access: Access::Unknown, values: Default::default() }),
    }
}

fn native(gate: &Arc<Gate>) -> Arc<NativeStore> {
    Arc::new(NativeStore::new([Harness::Antigravity, Harness::ClaudeCode].map(|h| gate.sink(h, SinkMode::Standard)).to_vec()))
}

#[tokio::test]
async fn a_projects_threads_come_and_go_and_are_marked_read_through_the_sink() {
    let root = scratch("projects");
    let project = crate::projects::project_for(&root.0).unwrap();
    let gate = Gate::empty();
    let core = gate.observed();
    let store = native(&gate);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, None, None));
    let hub = Arc::new(over_installs(installs, Default::default(), None, store.clone()));
    let id = ThreadId("claudeCode:s1".into());
    let adapter = NativeAdapter::new(Harness::ClaudeCode, hub.clone(), Vec::new());
    adapter.projects_changed(std::slice::from_ref(&project));
    adapter.recorded(vec![recorded(&id, &project.id, Some("Earlier"))]);
    adapter.project_added(&project).await.unwrap();
    assert_eq!(core.summary(&id).and_then(|t| t.title), Some("Earlier".into()), "the project's thread is taken in");
    store.change_native(&id, |t| t.unread = true);
    adapter.mark_read(&id);
    assert!(!core.summary(&id).unwrap().unread, "read");
    adapter.project_removed(&project.id).await;
    assert!(core.summary(&id).is_none(), "the project's thread leaves with it");
}

#[tokio::test]
async fn a_turn_takes_in_nothing_while_the_sink_is_full() {
    let gate = Gate::empty_with_capacity(1);
    let core = gate.observed();
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let out = TurnOutput::begin(native(&gate), live, Default::default(), ThreadId("antigravity:s".into()), message).unwrap();
    assert_eq!(core.seq(), 2, "the turn's start and its message, told as they happen");
    gate.hold();
    let filler = gate.sink(Harness::ClaudeCode, SinkMode::Contained);
    filler.commit(vec![crate::sink::Update::Account(Account::SignedOut)]).unwrap();
    let waiting = tokio::spawn({
        let out = out.clone();
        async move { out.ready().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished(), "the next frame waits for room");
    gate.release();
    tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("room again, the frame is taken in").unwrap();
}

/// A session that is open and does nothing of its own.
struct Quiet;

#[async_trait::async_trait]
impl crate::harness::adapter::NativeSession for Quiet {
    fn alive(&self) -> bool {
        true
    }
    fn id(&self) -> &str {
        "s1"
    }
    fn options(&self) -> Vec<HarnessOption> {
        Vec::new()
    }
    fn take_history(&self) -> Vec<Turn> {
        Vec::new()
    }
    async fn configure(&self, _: Selections) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }
    async fn prompt(&self, _: String, _: Selections, _: TurnOutput) -> Result<TurnState> {
        Ok(TurnState::Completed)
    }
    async fn interrupt(&self) -> Result<()> {
        Ok(())
    }
    async fn close(&self) {}
}

/// A read that waits for its session while text streams holds that text and
/// is numbered after it: the events after the read's number add it no twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_made_while_text_streams_is_numbered_after_the_text_it_holds() {
    let root = scratch("read-race");
    let project = crate::projects::project_for(&root.0).unwrap();
    let gate = Gate::empty();
    let core = gate.observed();
    let store = native(&gate);
    store.set_projects(vec![project.clone()]);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, None, None));
    let hub = Arc::new(over_installs(installs, Default::default(), None, store.clone()));
    let id = ThreadId("claudeCode:s1".into());
    store.publish_native(recorded(&id, &project.id, None));
    let slot = hub.session_slot(&hub.session_key(&project.id, Harness::ClaudeCode, Some(&id)).unwrap()).unwrap();
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    *slot.open().lock().await = Some(crate::harness::Open { tools: None, session: Arc::new(Quiet), live: live.clone(), worker: None, running: None });
    let message = Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] };
    let out = TurnOutput::begin(store.clone(), live, Default::default(), id.clone(), message).unwrap();
    let mut events = core.subscribe();
    // The read begins while its session is held, as another call would hold it.
    let held = slot.open().lock().await;
    let adapter = NativeAdapter::new(Harness::ClaudeCode, hub.clone(), Vec::new());
    let before = core.seq();
    let reading = tokio::spawn(async move { adapter.history(&ThreadId("claudeCode:s1".into())).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    out.delta(ItemId("assistant".into()), TextKind::AgentMessage, "partial text".into());
    drop(held);
    let (turns, fence) = match reading.await.unwrap().unwrap() {
        History::Fenced { turns, fence } => (turns, fence),
        other => panic!("{other:?}"),
    };
    let seq = gate.resolve(fence).unwrap();
    assert!(seq > before, "numbered after the text it holds");
    let mut text = match &turns.last().unwrap().items.last().unwrap().body {
        ItemBody::AgentMessage { text, .. } => text.clone(),
        other => panic!("{other:?}"),
    };
    // What an interface does with the read: each delta numbered after it is added.
    for numbered in std::iter::from_fn(|| events.try_recv().ok()).filter(|n| n.seq > seq) {
        if let Event::ItemDelta { text: more, .. } = numbered.event {
            text.push_str(&more);
        }
    }
    assert_eq!(text, "partial text", "the streamed text once");
}

/// A session that echoes whatever is chosen without confirming it.
struct Taking;

#[async_trait::async_trait]
impl crate::harness::adapter::NativeSession for Taking {
    fn alive(&self) -> bool {
        true
    }
    fn allows_full_access(&self) -> bool {
        true
    }
    fn confirmed_options(&self) -> Option<Vec<HarnessOption>> {
        None
    }
    fn id(&self) -> &str {
        "s1"
    }
    fn options(&self) -> Vec<HarnessOption> {
        Vec::new()
    }
    fn take_history(&self) -> Vec<Turn> {
        Vec::new()
    }
    async fn configure(&self, settings: Selections) -> Result<Vec<HarnessOption>> {
        let option = |(id, current): (String, String)| HarnessOption { id: id.clone(), label: id, current: current.clone(), choices: vec![HarnessChoice { id: current.clone(), label: current }] };
        Ok(settings.into_iter().map(option).collect())
    }
    async fn prompt(&self, _: String, _: Selections, _: TurnOutput) -> Result<TurnState> {
        Ok(TurnState::Completed)
    }
    async fn interrupt(&self) -> Result<()> {
        Ok(())
    }
    async fn close(&self) {}
}

#[tokio::test]
async fn a_full_access_selection_echoed_without_confirmation_cannot_start_a_turn() {
    let natives = crate::testkit::ceiling::Natives::new();
    let project = &natives.project.id;
    let slot = natives.hub.session_slot(&natives.hub.session_key(project, Harness::ClaudeCode, None).unwrap()).unwrap();
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    *slot.open().lock().await = Some(crate::harness::Open { tools: None, session: Arc::new(Taking), live, worker: None, running: None });
    let chosen = crate::testkit::ceiling::selecting("permissionMode", "bypassPermissions");
    let opened = natives.adapter(Harness::ClaudeCode).open(project, crate::ceiling_tests::message("go"), chosen).await;
    assert_eq!(opened, Err(crate::harness::invalid("Claude Code reported full access without a confirmed selection.")));
    assert!(slot.open().lock().await.is_none());
    assert!(natives.hub.store.native_ids(project).is_empty());
}

/// What the person chooses for a thread is told to the core as its settings, which the core's routing index keeps.
#[tokio::test]
async fn a_choice_made_for_a_thread_is_told_as_its_settings() {
    let root = scratch("chosen");
    let project = crate::projects::project_for(&root.0).unwrap();
    let gate = Gate::empty();
    let core = gate.observed();
    let store = native(&gate);
    store.set_projects(vec![project.clone()]);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, None, None));
    let hub = Arc::new(over_installs(installs, Default::default(), None, store.clone()));
    let id = ThreadId("claudeCode:s1".into());
    store.publish_native(recorded(&id, &project.id, None));
    let slot = hub.session_slot(&hub.session_key(&project.id, Harness::ClaudeCode, Some(&id)).unwrap()).unwrap();
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    *slot.open().lock().await = Some(crate::harness::Open { tools: None, session: Arc::new(Taking), live, worker: None, running: None });
    let chosen = TurnSettings { access: Access::Unknown, values: [("model".to_string(), "opus".to_string())].into() };
    hub.options(&project.id, Harness::ClaudeCode, Some(&id), Some(chosen.values.clone())).await.unwrap();
    assert_eq!(core.summary(&id).and_then(|t| t.settings), Some(chosen));
}

/// A session whose choices follow what is chosen: model `b` adds a reasoning level.
#[derive(Default)]
struct Menu {
    chosen: Mutex<Selections>,
    configured: Mutex<Vec<Selections>>,
    refuses: bool,
}

#[async_trait::async_trait]
impl crate::harness::adapter::NativeSession for Menu {
    fn alive(&self) -> bool {
        true
    }
    fn id(&self) -> &str {
        "s1"
    }
    fn options(&self) -> Vec<HarnessOption> {
        let chosen = self.chosen.lock().unwrap();
        let option = |id: &str, current: &str, choices: &[&str]| HarnessOption {
            id: id.into(),
            label: id.into(),
            current: current.into(),
            choices: choices.iter().map(|c| HarnessChoice { id: c.to_string(), label: c.to_string() }).collect(),
        };
        let model = chosen.get("model").map_or("a", String::as_str);
        let mut options = vec![option("model", model, &["a", "b"]), option("permissionMode", "default", &["default", "bypassPermissions"])];
        if model == "b" {
            options.push(option("effort", chosen.get("effort").map_or("low", String::as_str), &["low", "high"]));
        }
        options
    }
    fn take_history(&self) -> Vec<Turn> {
        Vec::new()
    }
    async fn configure(&self, settings: Selections) -> Result<Vec<HarnessOption>> {
        if self.refuses {
            return Err(EngineError::Invalid { message: "refused".into() });
        }
        self.configured.lock().unwrap().push(settings.clone());
        self.chosen.lock().unwrap().extend(settings);
        Ok(self.options())
    }
    async fn prompt(&self, _: String, _: Selections, _: TurnOutput) -> Result<TurnState> {
        Ok(TurnState::Completed)
    }
    async fn interrupt(&self) -> Result<()> {
        Ok(())
    }
    async fn close(&self) {}
}

#[tokio::test]
async fn a_reopened_threads_choices_are_made_again_in_the_runtimes_order() {
    let root = scratch("restored");
    let project = crate::projects::project_for(&root.0).unwrap();
    let store = native(&Gate::empty());
    store.set_projects(vec![project.clone()]);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, None, None));
    let hub = over_installs(installs, Default::default(), None, store);
    let slot = hub.session_slot(&hub.session_key(&project.id, Harness::ClaudeCode, None).unwrap()).unwrap();
    let open = |session: Arc<Menu>| crate::harness::Open { tools: None, session, live: Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 })), worker: None, running: None };
    let saved = || Selections::from([("effort".into(), "high".into()), ("model".into(), "b".into()), ("mode".into(), "gone".into()), ("permissionMode".into(), "bypassPermissions".into())]);
    let menu = Arc::new(Menu::default());
    hub.restore_saved(&slot, open(menu.clone()), saved()).await.expect("the session, its choices made");
    let one = |id: &str, value: &str| Selections::from([(id.to_string(), value.to_string())]);
    assert_eq!(*menu.configured.lock().unwrap(), [one("model", "b"), one("effort", "high")], "the level once the model offers it; one not offered is left");
    let unoffered = Arc::new(Menu::default());
    let kept = Selections::from([("model".into(), "a".into()), ("effort".into(), "xhigh".into())]);
    hub.restore_saved(&slot, open(unoffered.clone()), kept).await.expect("the session");
    assert!(unoffered.configured.lock().unwrap().is_empty(), "nothing is chosen that is already current or not offered");
    let past = Arc::new(Menu::default());
    hub.restore_saved(&slot, open(past.clone()), Selections::from([("model".into(), "b".into()), ("effort".into(), "xhigh".into())])).await.expect("the session");
    assert_eq!(*past.configured.lock().unwrap(), [one("model", "b")], "a level the new model does not offer is left");
    let refusing = Arc::new(Menu { refuses: true, ..Menu::default() });
    let refused = hub.restore_saved(&slot, open(refusing), saved()).await.err();
    assert_eq!(refused, Some(EngineError::Invalid { message: "refused".into() }), "a choice refused closes the session");
}

/// A transport that refuses to reserve its input after the public view and
/// the adapter's read of the session both said idle.
struct Contended;

#[async_trait::async_trait]
impl crate::harness::adapter::NativeSession for Contended {
    fn alive(&self) -> bool { true }
    fn id(&self) -> &str { "s1" }
    fn options(&self) -> Vec<HarnessOption> { vec![] }
    fn take_history(&self) -> Vec<Turn> { vec![] }
    async fn configure(&self, _: Selections) -> Result<Vec<HarnessOption>> { panic!("unexpected configuration") }
    fn reserve(self: Arc<Self>, _: &TurnId, _: String) -> Option<crate::harness::adapter::PreparedPrompt> { None }
    async fn prompt(&self, _: String, _: Selections, _: TurnOutput) -> Result<TurnState> { panic!("unexpected prompt") }
    async fn interrupt(&self) -> Result<()> { Ok(()) }
    async fn close(&self) {}
}

#[tokio::test]
async fn only_an_open_idle_native_session_with_a_reserved_input_can_publish_a_conditional_turn() {
    use crate::harness::Open;
    use crate::harness::adapter::NativeSession;
    use TurnAdmission::{Accepted, NeedsPreparation, NotIdle};

    let root = scratch("conditional");
    let project = crate::projects::project_for(&root.0).unwrap();
    let gate = Gate::empty();
    let core = gate.observed();
    let store = native(&gate);
    let installs = Installs::alone(&crate::testkit::harness::harnesses(&root.0, None, None, None));
    let hub = Arc::new(over_installs(installs, Default::default(), None, store.clone()));
    let id = ThreadId("claudeCode:s1".into());
    let adapter = NativeAdapter::new(Harness::ClaudeCode, hub.clone(), vec![]);
    adapter.projects_changed(std::slice::from_ref(&project));
    let baseline = recorded(&id, &project.id, None);
    adapter.recorded(vec![baseline.clone()]);
    let ask = async || adapter.try_start_turn(&project.id, &id, crate::testkit::harness::text("offer"), baseline.settings.clone().unwrap()).await;
    let mut events = core.subscribe();
    assert_eq!(ask().await, Ok(NeedsPreparation));
    let key = hub.session_key(&project.id, Harness::ClaudeCode, Some(&id)).unwrap();
    let slot = hub.session_slot(&key).unwrap();
    assert_eq!(ask().await, Ok(NeedsPreparation));
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let open = |session: Arc<dyn NativeSession>| Open { tools: None, session, live: live.clone(), worker: None, running: None };
    *slot.open().lock().await = Some(open(Arc::new(Contended)));
    assert_eq!(ask().await, Ok(NotIdle));
    assert_eq!(core.summary(&id).as_ref(), Some(&baseline));
    assert!(live.lock().unwrap().turns.is_empty());
    assert!(events.try_recv().is_err());

    *slot.open().lock().await = Some(open(Arc::new(Quiet)));
    store.change_native(&id, |entry| entry.status = ThreadStatus::NeedsApproval);
    assert_eq!(ask().await, Ok(NotIdle));
    store.change_native(&id, |entry| entry.status = ThreadStatus::Idle);
    assert!(live.lock().unwrap().turns.is_empty());
    let Accepted { turn } = ask().await.unwrap() else { panic!("idle thread refused") };
    assert_eq!(live.lock().unwrap().turns[0].id, turn);
    hub.close(None).await;
    assert!(matches!(ask().await, Err(EngineError::Invalid { .. })));
}
