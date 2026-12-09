//! The access ceiling at the adapter port (DEL-04-04 AC-002, AC-003): for
//! every ordered pair of harnesses and every level an assigner's supplier
//! reports, a thread opened under the assigner's ceiling starts at a level
//! its own supplier reports within that ceiling, or is refused with no
//! supplier started.

use serde_json::{Value, json};

use crate::api::*;
use crate::ports::HarnessAdapter;
use crate::testkit::ceiling::*;
use crate::testkit::scripted_codex::{engine, listed};
use crate::Engine;

use Access::*;

/// The grant of each level a supplier reports, by the supplier's own names,
/// as each supplier describes it at its Tested Version: Codex's sandbox
/// kinds, Claude Code's permission modes.
fn granted(level: &str) -> Access {
    match level {
        "readOnly" | "default" | "plan" | "dontAsk" => ReadOnly,
        "workspaceWrite" | "acceptEdits" => Ask,
        "dangerFullAccess" | "bypassPermissions" => FullAccess,
        _ => Unknown,
    }
}

const SENT: &str = "STUB[hello] go";

/// An engine whose Codex thread `t` has had a turn started at `access` by
/// the engine; with none, `t` is only listed, as after a restart.
async fn codex_assigner(name: &str, access: Option<Access>) -> (Engine, std::path::PathBuf) {
    let (engine, mut wire, root) = engine(name).await;
    if let Some(access) = access {
        let codex = engine.harness_adapter(Harness::Codex).clone();
        let message = Message { text: "Go.".into(), attachments: vec![], workflow: None, threads: vec![] };
        let settings = TurnSettings { access, values: [("model".to_string(), "m".to_string())].into() };
        let sending = tokio::spawn(async move { codex.prompt(&ThreadId("t".into()), message, settings).await });
        let project = root.join("project").canonicalize().unwrap();
        wire.answer("thread/resume", json!({"thread": listed(&project), "sandbox": codex_policy("read-only", false)})).await;
        wire.answer("turn/start", json!({"turn": {"id": "turn-1", "items": [], "status": "inProgress", "error": null}})).await;
        sending.await.unwrap().unwrap();
    }
    (engine, root)
}

/// A Claude Code or Antigravity thread whose supplier reported `mode` in
/// this run; with none, one only recorded, as after a restart.
async fn native_assigner(harness: Harness, mode: Option<&str>) -> (Natives, ThreadId) {
    let natives = Natives::new();
    let option = if harness == Harness::ClaudeCode { "permissionMode" } else { "mode" };
    let Some(mode) = mode else {
        let id = ThreadId(format!("{}:00000000-0000-0000-0000-000000000077", harness.prefix()));
        let summary = ThreadSummary { harness, id: id.clone(), project: natives.project.id.clone(), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 1, settings: Some(selecting(option, "default")) };
        natives.adapter(harness).recorded(vec![summary]);
        return (natives, id);
    };
    let set = (mode != "default").then_some((mode, mode));
    let (opened, played) = natives.run(harness, set_to(harness, text_turn(harness), set), SENT, selecting(option, mode), None).await;
    played.expect("the recording replayed");
    let id = opened.expect("the assigner's thread opened");
    (natives, id)
}

/// Every level each harness's supplier reports for an assigner, and the ceiling its adapter gives.
async fn ceilings() -> Vec<(String, Access)> {
    let mut ceilings = Vec::new();
    for (level, access, expected) in [("listed", None, ReadOnly), ("readOnly", Some(ReadOnly), ReadOnly), ("ask", Some(Ask), Ask), ("full", Some(FullAccess), FullAccess)] {
        let (engine, root) = codex_assigner(&format!("ceiling-assigner-{level}"), access).await;
        let ceiling = engine.harness_adapter(Harness::Codex).access_ceiling(&ThreadId("t".into()));
        assert_eq!(ceiling, Some(expected), "a Codex assigner {level}");
        ceilings.push((format!("codex {level}"), expected));
        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
    for (harness, modes) in [(Harness::ClaudeCode, ["default", "plan", "dontAsk", "acceptEdits"].as_slice()), (Harness::Antigravity, &["default", "accept-edits", "plan"])] {
        for mode in modes.iter().copied().map(Some).chain([None]) {
            let (natives, id) = native_assigner(harness, mode).await;
            let expected = if harness == Harness::ClaudeCode { mode.map_or(Unknown, granted) } else { Unknown };
            assert_eq!(natives.adapter(harness).access_ceiling(&id), Some(expected), "{harness:?} assigner {mode:?}");
            ceilings.push((format!("{} {}", harness.name(), mode.unwrap_or("not yet reported")), expected));
        }
    }
    ceilings
}

/// The Codex sandbox kinds known to stay within `ceiling`.
fn within(kind: &Value, ceiling: Access) -> bool {
    kind.as_str().is_some_and(|kind| granted(kind).within(ceiling))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_pair_of_harnesses_starts_an_assigned_thread_within_its_assigners_access_or_refuses_it() {
    let ceilings = ceilings().await;
    assert_eq!(ceilings.len(), 4 + 5 + 4, "every level of every assigner");
    let (engine, mut wire, root) = engine("ceiling-targets").await;
    let project = root.join("project").canonicalize().unwrap();
    for (n, (assigner, ceiling)) in ceilings.into_iter().enumerate() {
        // Codex: started at a sandbox Codex reports within the ceiling, its turn at the same.
        let codex = codex_open(&engine, &mut wire, &project, &format!("child-{n}"), selecting("model", "m"), ceiling, false).await;
        codex.opened.unwrap_or_else(|e| panic!("{assigner} → Codex: {e}"));
        let turn = codex.turn.expect("a turn once Codex reports the level");
        let reported = codex_policy(codex.start["sandbox"].as_str().unwrap(), false);
        assert!(within(&reported["type"], ceiling), "{assigner} → Codex reported {reported}");
        assert_eq!((&turn["sandboxPolicy"]["type"], &turn["approvalPolicy"]), (&reported["type"], &codex.start["approvalPolicy"]), "{assigner}");
        assert_eq!((codex.start["approvalsReviewer"].as_str(), turn["approvalsReviewer"].as_str()), (Some("user"), Some("user")), "the person reviews what it asks");

        // Claude Code: started at the mode it reports, within the ceiling.
        let natives = Natives::new();
        let mode = if Ask.within(ceiling) { "acceptEdits" } else { "default" };
        let set = (mode != "default").then_some((mode, mode));
        let (opened, played) = natives.run(Harness::ClaudeCode, set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), set), SENT, selecting("model", "default"), Some(ceiling)).await;
        played.unwrap_or_else(|e| panic!("{assigner} → Claude Code: {e}"));
        let id = opened.unwrap();
        let reported = natives.hub.store.native_summary(&id).and_then(|t| t.settings).unwrap().values["permissionMode"].clone();
        assert!(granted(&reported).within(ceiling), "{assigner} → Claude Code reported {reported}");
        assert_eq!(natives.adapter(Harness::ClaudeCode).access_ceiling(&id), Some(granted(&reported)));

        // Antigravity: no mode is known to stay within a ceiling below full access.
        let natives = Natives::new();
        let (opened, played) = if ceiling == FullAccess {
            natives.run(Harness::Antigravity, text_turn(Harness::Antigravity), SENT, selecting("model", "gemini-3.1-pro"), Some(ceiling)).await
        } else {
            let opened = natives.adapter(Harness::Antigravity).open_bounded(&natives.project.id, message(SENT), selecting("model", "gemini-3.1-pro"), ceiling).await;
            (opened, Ok(()))
        };
        played.unwrap_or_else(|e| panic!("{assigner} → Antigravity: {e}"));
        match ceiling {
            FullAccess => assert!(opened.is_ok(), "{assigner} → Antigravity"),
            _ => refused(&natives, Harness::Antigravity, opened, ceiling),
        }
    }
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] }
}

/// A typed refusal with no supplier started and no thread made.
fn refused(natives: &Natives, harness: Harness, opened: Result<ThreadId>, ceiling: Access) {
    assert_eq!(opened, Err(EngineError::access_ceiling(harness, ceiling)), "{harness:?} under {ceiling:?}");
    assert_eq!(natives.given.started.load(std::sync::atomic::Ordering::SeqCst), 0, "no supplier was started");
    assert!(natives.hub.store.native_ids(&natives.project.id).is_empty(), "no thread was made");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_level_selected_above_the_ceiling_is_not_how_a_thread_starts() {
    // Claude Code: a mode above the ceiling, or not known to be within it, starts as the one within.
    for (mode, ceiling) in [("bypassPermissions", ReadOnly), ("acceptEdits", ReadOnly), ("auto", Ask), ("acceptEdits", Unknown)] {
        let natives = Natives::new();
        let expected = if Ask.within(ceiling) { "acceptEdits" } else { "default" };
        let set = (expected != "default").then_some((expected, expected));
        let (opened, played) = natives.run(Harness::ClaudeCode, set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), set), SENT, selecting("permissionMode", mode), Some(ceiling)).await;
        played.unwrap_or_else(|e| panic!("{mode} under {ceiling:?}: {e}"));
        let reported = natives.hub.store.native_summary(&opened.unwrap()).and_then(|t| t.settings).unwrap().values["permissionMode"].clone();
        assert_eq!(reported, expected, "{mode} under {ceiling:?}");
    }
    // Claude Code: a mode within the ceiling is the one it starts at.
    let natives = Natives::new();
    let (opened, played) = natives.run(Harness::ClaudeCode, set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), Some(("plan", "plan"))), SENT, selecting("permissionMode", "plan"), Some(Ask)).await;
    played.unwrap();
    assert_eq!(natives.hub.store.native_summary(&opened.unwrap()).and_then(|t| t.settings).unwrap().values["permissionMode"], "plan");
    // Antigravity: a mode its supplier offers is no way past the ceiling.
    for ceiling in [ReadOnly, Ask, Unknown] {
        let natives = Natives::new();
        let opened = natives.adapter(Harness::Antigravity).open_bounded(&natives.project.id, message(SENT), selecting("mode", "accept-edits"), ceiling).await;
        refused(&natives, Harness::Antigravity, opened, ceiling);
    }
    // Antigravity under full access: the mode selected is the one it starts at.
    let natives = Natives::new();
    let entries = set_to(Harness::Antigravity, text_turn(Harness::Antigravity), Some(("plan", "plan")));
    let (opened, played) = natives.run(Harness::Antigravity, entries, SENT, selecting("mode", "plan"), Some(FullAccess)).await;
    played.unwrap();
    assert_eq!(natives.hub.store.native_summary(&opened.unwrap()).and_then(|t| t.settings).unwrap().values["mode"], "plan");
    // Codex: an access above the ceiling starts at the ceiling, and an unknown one at it too.
    let (engine, mut wire, root) = engine("ceiling-selected").await;
    let project = root.join("project").canonicalize().unwrap();
    for (n, (asked, ceiling, mode)) in [(FullAccess, ReadOnly, "read-only"), (FullAccess, Ask, "workspace-write"), (ReadOnly, FullAccess, "read-only"), (Unknown, Ask, "workspace-write"), (FullAccess, Unknown, "read-only")].into_iter().enumerate() {
        let settings = TurnSettings { access: asked, values: [("model".to_string(), "m".to_string())].into() };
        let codex = codex_open(&engine, &mut wire, &project, &format!("asked-{n}"), settings, ceiling, false).await;
        codex.opened.unwrap();
        assert_eq!(codex.start["sandbox"], mode, "{asked:?} under {ceiling:?}");
    }
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_its_supplier_reports_above_the_ceiling_runs_no_turn() {
    // Claude Code answers its mode with a higher one: the session ends before any message is sent.
    let natives = Natives::new();
    let mut events = natives.events.subscribe();
    let entries = set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), Some(("acceptEdits", "bypassPermissions")));
    let (opened, played) = natives.start(Harness::ClaudeCode, entries, SENT, selecting("permissionMode", "acceptEdits"), Some(Ask)).await;
    assert_eq!(opened, Err(EngineError::access_ceiling(Harness::ClaudeCode, Ask)));
    let played = natives.closed(played).await;
    assert!(played.is_err_and(|e| e.contains("before sending user")), "no message reached Claude Code");
    assert!(natives.hub.store.native_ids(&natives.project.id).is_empty(), "no thread was made");
    assert!(std::iter::from_fn(|| events.try_recv().ok()).all(|e| !matches!(e.event, Event::TurnStarted { .. })), "no turn started");
    // Codex reports a sandbox with network access: no turn starts and the thread is not listed.
    let (engine, mut wire, root) = engine("ceiling-reported").await;
    let project = root.join("project").canonicalize().unwrap();
    let codex = codex_open(&engine, &mut wire, &project, "networked", selecting("model", "m"), Ask, true).await;
    assert_eq!(codex.opened, Err(EngineError::access_ceiling(Harness::Codex, Ask)));
    assert_eq!(codex.turn, None, "no turn/start reached Codex");
    assert!(engine.snapshot().threads.iter().all(|t| t.id.0 != "networked"), "the thread is not listed");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_harness_without_its_own_bounded_open_refuses_it() {
    struct Bare;
    #[async_trait::async_trait]
    impl crate::ports::HarnessAdapter for Bare {
        fn harness(&self) -> Harness {
            Harness::Codex
        }
        fn capabilities(&self) -> HarnessCapabilities {
            HarnessCapabilities { actions: vec![], settings: vec![], tool_pre_approval: false, external_mcp_auth: false }
        }
        async fn open(&self, _: &ProjectId, _: Message, _: TurnSettings) -> Result<ThreadId> {
            panic!("a bounded open never opens unbounded")
        }
        async fn prompt(&self, _: &ThreadId, _: Message, _: TurnSettings) -> Result<()> {
            Ok(())
        }
        async fn interrupt(&self, _: &ThreadId) -> Result<()> {
            Ok(())
        }
        async fn history(&self, _: &ThreadId) -> Result<crate::ports::History> {
            Ok(crate::ports::History::Turns(vec![]))
        }
        async fn answer(&self, _: &RequestId, _: Answer) -> Result<()> {
            Ok(())
        }
        fn mark_read(&self, _: &ThreadId) {}
        async fn options(&self, _: &ProjectId, _: Option<&ThreadId>, _: Option<TurnSettings>) -> Result<Vec<HarnessOption>> {
            Ok(vec![])
        }
        fn projects_changed(&self, _: &[Project]) {}
        fn recorded(&self, _: Vec<ThreadSummary>) {}
        async fn project_added(&self, _: &Project) -> Result<()> {
            Ok(())
        }
        async fn project_removed(&self, _: &ProjectId) {}
    }
    let opened = crate::ports::HarnessAdapter::open_bounded(&Bare, &ProjectId("p".into()), message("x"), selecting("model", "m"), FullAccess).await;
    assert_eq!(opened, Err(EngineError::access_ceiling(Harness::Codex, FullAccess)));
}
