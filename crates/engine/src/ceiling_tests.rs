//! The access ceiling at the adapter port: for
//! every ordered pair of harnesses and every level an assigner's supplier
//! reports, a thread opened under the assigner's ceiling starts at a level
//! its own supplier reports within that ceiling, or is refused with no
//! supplier started.

use serde_json::json;

use crate::api::*;
use crate::ports::HarnessAdapter;
use crate::testkit::ceiling::*;
use crate::testkit::scripted_codex::{engine, listed};
use crate::Engine;

use Access::*;

/// The grant of each level a supplier reports, by the supplier's own names,
/// as each supplier describes it at its Tested Version: Codex's sandbox
/// kinds, Claude Code's permission modes.
pub(crate) fn granted(level: &str) -> Access {
    match level {
        "readOnly" | "default" | "plan" | "dontAsk" => ReadOnly,
        "workspaceWrite" | "acceptEdits" => Ask,
        "dangerFullAccess" | "bypassPermissions" => FullAccess,
        _ => Unknown,
    }
}

pub(crate) const SENT: &str = "STUB[hello] go";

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
        wire.answer("thread/resume", json!({"thread": listed(&project), "sandbox": codex_policy("readOnly", false)})).await;
        wire.answer("turn/start", json!({"turn": {"id": "turn-1", "items": [], "status": "inProgress", "error": null}})).await;
        sending.await.unwrap().unwrap();
    }
    (engine, root)
}

/// The ceiling a Claude Code or Antigravity thread gives while its session
/// is open, its supplier having reported `mode` in this run; with none, a
/// thread only recorded, as after a restart.
async fn native_assigner(harness: Harness, mode: Option<&str>) -> Option<Access> {
    let natives = Natives::new();
    let option = if harness == Harness::ClaudeCode { "permissionMode" } else { "mode" };
    let Some(mode) = mode else {
        let id = ThreadId(format!("{}:00000000-0000-0000-0000-000000000077", harness.prefix()));
        let summary = ThreadSummary { harness, id: id.clone(), project: natives.project.id.clone(), title: None, status: ThreadStatus::Idle, unread: false, forked_from: None, subagent: None, assigned_by: None, updated_at: 1, settings: Some(selecting(option, "default")) };
        natives.adapter(harness).recorded(vec![summary]);
        return natives.adapter(harness).access_ceiling(&id);
    };
    let set = (mode != "default").then_some((mode, mode));
    let (opened, played) = natives.turned(harness, set_to(harness, text_turn(harness), set), SENT, selecting(option, mode), None).await;
    let id = opened.expect("the assigner's thread opened");
    let ceiling = natives.adapter(harness).access_ceiling(&id);
    natives.closed(played).await.expect("the recording replayed");
    assert_eq!(natives.adapter(harness).access_ceiling(&id), Some(Unknown), "{mode}: not known once its session has gone");
    ceiling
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
    for (harness, modes) in [(Harness::ClaudeCode, ["default", "plan", "dontAsk", "acceptEdits", "auto", "bypassPermissions"].as_slice()), (Harness::Antigravity, &["default", "accept-edits", "plan"])] {
        for mode in modes.iter().copied().map(Some).chain([None]) {
            let expected = if harness == Harness::ClaudeCode { mode.map_or(Unknown, granted) } else { Unknown };
            assert_eq!(native_assigner(harness, mode).await, Some(expected), "{harness:?} assigner {mode:?}");
            ceilings.push((format!("{} {}", harness.name(), mode.unwrap_or("not yet reported")), expected));
        }
    }
    ceilings
}

/// What a Codex 0.174.0 thread started in `SandboxMode` `mode` reports: its
/// sandbox kind, and the approval policy the adapter asks it for with it.
fn codex_reports(mode: &str) -> Reports {
    match mode {
        "read-only" => Reports { sandbox: codex_policy("readOnly", false), approval: "on-request" },
        "workspace-write" => Reports { sandbox: codex_policy("workspaceWrite", false), approval: "on-request" },
        "danger-full-access" => Reports { sandbox: codex_policy("dangerFullAccess", false), approval: "never" },
        other => panic!("no sandbox mode {other}"),
    }
}

/// The `SandboxMode` a Codex thread is to start in under `ceiling`.
fn codex_mode(ceiling: Access) -> &'static str {
    match ceiling {
        FullAccess => "danger-full-access",
        Ask => "workspace-write",
        _ => "read-only",
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_pair_of_harnesses_starts_an_assigned_thread_within_its_assigners_access_or_refuses_it() {
    let ceilings = ceilings().await;
    assert_eq!(ceilings.len(), 4 + 7 + 4, "every level of every assigner");
    let (engine, mut wire, root) = engine("ceiling-targets").await;
    let project = root.join("project").canonicalize().unwrap();
    for (n, (assigner, ceiling)) in ceilings.into_iter().enumerate() {
        // Codex: asked for the sandbox within the ceiling, which it reports; its turn at the same, no temporary folder written.
        let mode = codex_mode(ceiling);
        let reports = codex_reports(mode);
        let reported = reports.sandbox["type"].as_str().unwrap().to_string();
        let codex = codex_open(&engine, &mut wire, &project, &format!("child-{n}"), selecting("model", "m"), ceiling, reports).await;
        codex.opened.unwrap_or_else(|e| panic!("{assigner} → Codex: {e}"));
        assert_eq!((codex.start["sandbox"].as_str(), codex.start["approvalsReviewer"].as_str()), (Some(mode), Some("user")), "{assigner}");
        assert!(granted(&reported).within(ceiling), "{assigner} → Codex reported {reported}");
        let turn = codex.turn.expect("a turn once Codex reports the level");
        assert_eq!((turn["sandboxPolicy"]["type"].as_str(), &turn["approvalPolicy"], turn["approvalsReviewer"].as_str()), (Some(reported.as_str()), &codex.start["approvalPolicy"], Some("user")), "{assigner}");
        let writes_tmp = turn["sandboxPolicy"]["excludeSlashTmp"] == false || turn["sandboxPolicy"]["excludeTmpdirEnvVar"] == false;
        assert!(!writes_tmp, "{assigner}: {}", turn["sandboxPolicy"]);

        // Claude Code: started at the mode it reports, within the ceiling.
        let natives = Natives::new();
        let mode = if Ask.within(ceiling) { "acceptEdits" } else { "default" };
        let set = (mode != "default").then_some((mode, mode));
        let (opened, played) = natives.turned(Harness::ClaudeCode, set_to(Harness::ClaudeCode, text_turn(Harness::ClaudeCode), set), SENT, selecting("model", "default"), Some(ceiling)).await;
        let id = opened.unwrap_or_else(|e| panic!("{assigner} → Claude Code: {e}"));
        let reported = natives.hub.store.native_summary(&id).and_then(|t| t.settings).unwrap().values["permissionMode"].clone();
        assert!(granted(&reported).within(ceiling), "{assigner} → Claude Code reported {reported}");
        assert_eq!(natives.adapter(Harness::ClaudeCode).access_ceiling(&id), Some(granted(&reported)));
        natives.closed(played).await.unwrap_or_else(|e| panic!("{assigner} → Claude Code: {e}"));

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

pub(crate) fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: vec![], workflow: None, threads: vec![] }
}

/// A typed refusal with no supplier started and no thread made.
pub(crate) fn refused(natives: &Natives, harness: Harness, opened: Result<ThreadId>, ceiling: Access) {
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
        let codex = codex_open(&engine, &mut wire, &project, &format!("asked-{n}"), settings, ceiling, codex_reports(mode)).await;
        codex.opened.unwrap();
        assert_eq!(codex.start["sandbox"], mode, "{asked:?} under {ceiling:?}");
    }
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
            HarnessCapabilities { actions: vec![], settings: vec![], tool_pre_approval: false, session_settings: false, external_mcp_auth: false }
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
