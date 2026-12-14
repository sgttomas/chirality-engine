//! At this boundary the caller can observe a live selection that has
//! not been confirmed, and a session that cannot yet take another prompt.
use crate::api::*;
use crate::harness::{NativeAdapter, NativeSession, Open, Selections, TurnOutput, output::Live};
use crate::port_tests::*;
use crate::ports::HarnessAdapter;
use crate::sink::Gate;
use TurnAdmission::{Accepted, NeedsPreparation, NotIdle};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Copy, PartialEq)]
enum SessionState {
    Closed,
    RefreshRequired,
    Busy,
    Prepared,
    ReportedFull,
    ConfirmedFull,
}

struct Session {
    state: SessionState,
    sent: mpsc::UnboundedSender<(TurnId, String)>,
}

#[async_trait::async_trait]
impl NativeSession for Session {
    fn alive(&self) -> bool {
        self.state != SessionState::Closed
    }
    fn id(&self) -> &str {
        "s"
    }
    fn can_reopen(&self) -> bool {
        self.state != SessionState::Busy
    }
    fn allows_full_access(&self) -> bool {
        matches!(self.state, SessionState::ReportedFull | SessionState::ConfirmedFull)
    }
    fn confirmed_options(&self) -> Option<Vec<HarnessOption>> {
        (self.state != SessionState::ReportedFull).then(|| self.options())
    }
    fn options(&self) -> Vec<HarnessOption> {
        let mode = if self.allows_full_access() { "bypassPermissions" } else { "default" };
        [("model", "selected"), ("permissionMode", mode)]
            .into_iter()
            .map(|(id, current)| HarnessOption { id: id.into(), label: id.into(), current: current.into(), choices: vec![] })
            .collect()
    }
    fn take_history(&self) -> Vec<Turn> {
        vec![]
    }
    async fn configure(&self, _: Selections) -> Result<Vec<HarnessOption>> {
        panic!("conditional start reconfigured a session")
    }
    async fn prompt(&self, input: String, settings: Selections, out: TurnOutput) -> Result<TurnState> {
        assert!(settings.is_empty());
        self.sent.send((out.turn_id().clone(), input)).unwrap();
        Ok(TurnState::Completed)
    }
    async fn interrupt(&self) -> Result<()> {
        unreachable!()
    }
    async fn close(&self) {}
}

fn expected(key: &str, value: &str) -> TurnSettings {
    TurnSettings { access: Access::Unknown, values: [(key.to_owned(), value.to_owned())].into() }
}

#[tokio::test]
async fn only_a_matching_and_confirmed_open_session_can_take_a_prompt() {
    use SessionState::*;
    let full = || expected("permissionMode", "bypassPermissions");
    for (state, selection, refusal) in [
        (Closed, settings(), Some(NeedsPreparation)),
        (RefreshRequired, settings(), Some(NeedsPreparation)),
        (Busy, settings(), Some(NotIdle)),
        (Prepared, expected("model", "another"), Some(NeedsPreparation)),
        (Prepared, expected("unknown", "selected"), Some(NeedsPreparation)),
        (Prepared, full(), Some(NeedsPreparation)),
        (ReportedFull, full(), Some(NeedsPreparation)),
        (ConfirmedFull, settings(), Some(NeedsPreparation)),
        (ConfirmedFull, full(), None),
        (Prepared, expected("model", "selected"), None),
    ] {
        let hub = sessions(&Gate::empty(), HarnessesConfig::default());
        let t = thread(Harness::ClaudeCode);
        let adapter = NativeAdapter::new(t.harness, hub.clone(), vec![]);
        assert!(adapter.capabilities().session_settings);
        adapter.projects_changed(&[project()]);
        adapter.recorded(vec![t.clone()]);
        let key = hub.key(&t.project, t.harness, Some(&t.id)).unwrap();
        let slot = hub.slot(&key).unwrap();
        let live = Arc::new(Mutex::new(Live { turns: vec![], ready: watch::channel(false).0 }));
        let (sent, mut observe) = mpsc::unbounded_channel();
        let open = Open { tools: None, session: Arc::new(Session { state, sent }), live: live.clone(), worker: None, running: None };
        *slot.open.lock().await = Some(open);
        slot.renew.store(state == RefreshRequired, std::sync::atomic::Ordering::Release);
        let result = within(adapter.try_start_turn(&t.project, &t.id, input(), selection)).await.unwrap();
        match refusal {
            Some(reason) => {
                assert_eq!(result, reason);
                assert!(observe.is_empty());
                assert_eq!(hub.record(&t.id).unwrap(), t);
                assert!(live.lock().unwrap().turns.is_empty());
            }
            None => {
                let Accepted { turn } = result else { panic!("prepared session refused") };
                assert_eq!(within(observe.recv()).await.unwrap(), (turn.clone(), input().text));
                assert_eq!(live.lock().unwrap().turns[0].id, turn);
            }
        }
        hub.close(None).await;
    }
}

#[tokio::test]
async fn a_restricted_session_rejects_full_access_before_preparation() {
    let t = thread(Harness::ClaudeCode);
    let mut config = HarnessesConfig::default();
    config.each.entry(t.harness).or_default().tools = ToolPolicy::ApplicationCatalog;
    let adapter = NativeAdapter::new(t.harness, sessions(&Gate::empty(), config), vec![]);
    adapter.projects_changed(&[project()]);
    adapter.recorded(vec![t.clone()]);
    let full = expected("permissionMode", "bypassPermissions");
    let result = adapter.try_start_turn(&t.project, &t.id, input(), full).await;
    assert!(matches!(result, Err(EngineError::Invalid { .. })));
    assert_eq!(adapter.try_start_turn(&t.project, &t.id, input(), settings()).await, Ok(NeedsPreparation));
}
