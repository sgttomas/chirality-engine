//! Every harness through the same operations: a thread starts on the harness
//! named, with the settings and access given; an account's actions reach the
//! harness named where it declares sign-in; and connecting starts each harness
//! independently.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use super::tests::{NoInstalls, config, project_p};
use super::*;
use crate::sink::Gate;

/// A harness that keeps what it is asked, whose start fails when told to, and
/// which declares sign-in unless it is Antigravity.
struct Recording {
    harness: Harness,
    fails_start: bool,
    calls: Mutex<Vec<&'static str>>,
    opened: Mutex<Vec<TurnSettings>>,
}

impl Recording {
    fn new(harness: Harness, fails_start: bool) -> Arc<Recording> {
        Arc::new(Recording { harness, fails_start, calls: Mutex::default(), opened: Mutex::default() })
    }

    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl HarnessAdapter for Recording {
    fn harness(&self) -> Harness {
        self.harness
    }

    fn capabilities(&self) -> HarnessCapabilities {
        let sign_in = (self.harness != Harness::Antigravity).then_some(HarnessAction::SignIn);
        let sign_out = (self.harness == Harness::Codex).then_some(HarnessAction::SignOut);
        HarnessCapabilities { actions: [Some(HarnessAction::Send), sign_in, sign_out].into_iter().flatten().collect(), settings: Vec::new(), tool_pre_approval: false, session_settings: false, external_mcp_auth: false }
    }

    async fn start(&self) -> Result<()> {
        self.calls.lock().unwrap().push("start");
        match self.fails_start {
            true => Err(EngineError::Unavailable { harness: self.harness, message: "not installed".into() }),
            false => Ok(()),
        }
    }

    async fn open(&self, _project: &ProjectId, _message: Message, settings: TurnSettings) -> Result<ThreadId> {
        self.opened.lock().unwrap().push(settings);
        Ok(ThreadId(format!("{}:opened", self.harness.prefix())))
    }

    async fn prompt(&self, _thread: &ThreadId, _message: Message, _settings: TurnSettings) -> Result<()> {
        Err(crate::ports::unavailable())
    }

    async fn interrupt(&self, _thread: &ThreadId) -> Result<()> {
        Ok(())
    }

    async fn history(&self, _thread: &ThreadId) -> Result<History> {
        Ok(History::Turns(Vec::new()))
    }

    async fn answer(&self, request: &RequestId, _answer: Answer) -> Result<()> {
        Err(EngineError::NotFound { what: format!("request {}", request.0) })
    }

    fn mark_read(&self, _thread: &ThreadId) {}

    async fn options(&self, _project: &ProjectId, _thread: Option<&ThreadId>, _settings: Option<TurnSettings>) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }

    fn projects_changed(&self, _projects: &[Project]) {}

    fn recorded(&self, _threads: Vec<ThreadSummary>) {}

    async fn project_added(&self, _project: &Project) -> Result<()> {
        Ok(())
    }

    async fn project_removed(&self, _project: &ProjectId) {}

    async fn sign_in(&self) -> Result<()> {
        self.calls.lock().unwrap().push("sign in");
        Ok(())
    }

    async fn cancel_sign_in(&self) -> Result<()> {
        self.calls.lock().unwrap().push("cancel sign in");
        Ok(())
    }

    async fn sign_out(&self) -> Result<()> {
        self.calls.lock().unwrap().push("sign out");
        Ok(())
    }
}

/// An engine over a recording adapter for each harness, the start of each in `fails` failing.
fn recording_engine(name: &str, fails: &[Harness]) -> (Engine, Vec<Arc<Recording>>, std::path::PathBuf) {
    let (config, root) = config(name);
    let recording: Vec<Arc<Recording>> = Harness::ALL.into_iter().map(|h| Recording::new(h, fails.contains(&h))).collect();
    let adapters = recording.iter().map(|r| r.clone() as Arc<dyn HarnessAdapter>).collect();
    let engine = Engine::assemble(config, Gate::empty(), adapters, Arc::new(NoInstalls), &[project_p(&root)], &Default::default()).unwrap();
    (engine, recording, root)
}

fn message() -> Message {
    Message { text: "go".into(), attachments: vec![], workflow: None, threads: vec![] }
}

#[tokio::test]
async fn every_harness_starts_a_thread_through_the_one_start_with_the_access_given() {
    let (engine, recording, root) = recording_engine("one-start", &[]);
    let levels = [Access::FullAccess, Access::ReadOnly, Access::Unknown];
    for (harness, access) in Harness::ALL.into_iter().zip(levels) {
        let settings = TurnSettings { access, values: [("model".to_string(), format!("{harness:?}"))].into() };
        let thread = engine.start_thread(&ProjectId("p".into()), harness, message(), settings.clone()).await.unwrap();
        assert_eq!(thread, ThreadId(format!("{}:opened", harness.prefix())));
        assert_eq!(*recording[harness as usize].opened.lock().unwrap(), [settings], "{harness:?} has the settings and access as given");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn an_accounts_actions_reach_the_harness_named_where_it_declares_sign_in() {
    let (engine, recording, root) = recording_engine("accounts", &[]);
    engine.sign_in(Harness::ClaudeCode).await.unwrap();
    engine.cancel_sign_in(Harness::ClaudeCode).await.unwrap();
    engine.sign_out(Harness::Codex).await.unwrap();
    let unsupported = EngineError::unsupported(Harness::Antigravity, HarnessAction::SignIn);
    assert_eq!(engine.sign_in(Harness::Antigravity).await, Err(unsupported.clone()));
    assert_eq!(engine.cancel_sign_in(Harness::Antigravity).await, Err(unsupported));
    for h in [Harness::Antigravity, Harness::ClaudeCode] {
        assert_eq!(engine.sign_out(h).await, Err(EngineError::unsupported(h, HarnessAction::SignOut)));
    }
    let calls: Vec<Vec<&str>> = recording.iter().map(|r| r.calls()).collect();
    assert_eq!(calls, [vec!["sign out"], vec![], vec!["sign in", "cancel sign in"]], "nothing reaches a harness that does not declare sign-in");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn connecting_starts_each_harness_independently_and_fails_only_when_none_can_run() {
    let (engine, recording, root) = recording_engine("connect", &[]);
    engine.connect().await.unwrap();
    assert!(recording.iter().all(|r| r.calls() == ["start"]), "each harness is started once");
    let _ = std::fs::remove_dir_all(root);

    let (engine, recording, root) = recording_engine("connect-one", &[Harness::Codex, Harness::Antigravity]);
    assert_eq!(engine.connect().await, Ok(()), "Claude Code can run, whichever others cannot");
    assert!(recording.iter().all(|r| r.calls() == ["start"]), "a harness that fails stops none after it");
    let _ = std::fs::remove_dir_all(root);

    let (engine, _, root) = recording_engine("connect-none", &Harness::ALL);
    let failed = engine.connect().await;
    assert_eq!(failed, Err(EngineError::Unavailable { harness: Harness::Codex, message: "not installed".into() }), "the first harness's error");
    assert_eq!(failed.unwrap_err().to_string(), "Codex is not running: not installed");
    let _ = std::fs::remove_dir_all(root);
}
