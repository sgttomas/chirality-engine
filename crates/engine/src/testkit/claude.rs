//! With CHIRALITY_TEST_CLAUDE, exercise the installed Claude CLI against a loopback Messages API.
//! Only the isolated child process runs the engine. No environment change affects other tests.

mod app_tools;

use super::harness::{Run, library, scratch};
use crate::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tokio::sync::broadcast::Receiver;

#[tokio::test]
async fn live_claude_workflow() {
    let Some(binary) = std::env::var_os("CHIRALITY_TEST_CLAUDE").map(PathBuf::from) else {
        return;
    };
    let run = Run::new(&scratch(), "claude");
    let root = run.root;
    for path in ["profile", "library/define-work"] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    let workflow = root.join("library/define-work/WORKFLOW.md");
    if let Some(library) = library() {
        std::fs::copy(library.join("define-work/WORKFLOW.md"), workflow).unwrap();
    } else {
        std::fs::write(
            workflow,
            "---\nname: define-work\ndescription: A workflow for this test.\n---\n# Define work\nUse the selected workflow.",
        )
        .unwrap();
    }
    std::fs::write(
        root.join("profile/settings.json"),
        r#"{"permissions":{"defaultMode":"default","ask":["Bash","AskUserQuestion"]}}"#,
    )
    .unwrap();
    let url = super::claude_model::start().await;
    super::claude_scratch::run(&binary, &root, &url, "testkit::claude::isolated_workflow", true).await;
    super::claude_scratch::run(&binary, &root, &url, "testkit::claude::isolated_signed_out", false).await;
    // The fixture contains only typed engine outputs from a synthetic Library. No session records or private workflows.
    if std::env::var_os("CHIRALITY_EXPORT").is_some() {
        assert!(library().is_none());
        let read = std::fs::read_to_string(root.join("engine.json"))
            .unwrap()
            .replace(binary.canonicalize().unwrap().to_str().unwrap(), "/work/claude")
            .replace(binary.to_str().unwrap(), "/work/claude")
            .replace(root.to_str().unwrap(), "/scratch/claude");
        let destination = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/ui/src/testing/engine-data/claudeCode.json");
        std::fs::write(destination, read + "\n").unwrap();
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Records one text turn of the installed Claude Code's frames, from a scratch
/// profile against the loopback model: `fixtures/claude/text_turn.ndjson`.
#[tokio::test]
#[ignore = "runs the installed Claude Code to record its frames"]
async fn record_claude_code_frames() {
    let binary = PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").expect("CHIRALITY_TEST_CLAUDE names the installed claude"));
    let root = Run::new(&scratch(), "claude-frames").root;
    std::fs::create_dir_all(root.join("profile")).unwrap();
    let url = super::claude_model::start().await;
    super::claude_scratch::run(&binary, &root, &url, "harness::recorded_tests::isolated_claude_code_recording", true).await;
    super::frames::keep(&root, "claude", &binary);
    std::fs::remove_dir_all(root).unwrap();
}

fn engine(root: &Path, binary: &Path) -> Engine {
    let config = EngineConfig {
        harnesses: super::harness::harnesses(root, Some(root.join("missing-codex")), Some(root.join("missing-agy")), Some(binary.into())),
        codex_home: Some(root.join("home")),
        state_dir: root.join("state"),
        workflow_roots: vec![root.join("library")],
        codex_settings: vec![],
        tools: None,
    };
    Engine::new(config).unwrap()
}

fn message(text: &str, workflow: Option<WorkflowId>) -> Message {
    Message {
        text: text.into(),
        attachments: vec![],
        threads: vec![],
        workflow,
    }
}

struct Tape {
    events: Vec<Event>,
    reads: Vec<Value>,
    receiver: Receiver<Numbered>,
}

impl Tape {
    async fn next(&mut self) -> Event {
        let event = tokio::time::timeout(std::time::Duration::from_secs(12), self.receiver.recv())
            .await
            .expect("Claude Code stopped reporting engine events")
            .unwrap()
            .event;
        self.events.push(event.clone());
        event
    }
    async fn expect_pending(&mut self) -> PendingRequest {
        loop {
            match self.next().await {
                Event::Pending { request } => return request,
                Event::TurnEnded { state, .. } => panic!("turn ended before asking: {state:?}"),
                _ => (),
            }
        }
    }
    async fn expect_end(&mut self, expected: TurnState) {
        loop {
            if let Event::TurnEnded { state, .. } = self.next().await {
                assert_eq!(state, expected);
                return;
            }
        }
    }
    fn read(&mut self, view: &ThreadView) {
        self.reads.push(json!({"afterEvents":self.events.len(),"view":view}));
    }
}

fn has_text(view: &ThreadView, needle: &str) -> bool {
    view.turns.iter().any(|turn| {
        turn.items
            .iter()
            .any(|item| matches!(&item.body, ItemBody::AgentMessage { text } if text.contains(needle)))
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run in an isolated environment by live_claude_workflow"]
async fn isolated_workflow() {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(PathBuf::from) else {
        return;
    };
    let binary = PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap());
    let root = root.as_path();
    let binary = binary.as_path();
    let first = engine(root, binary);
    let _ = first.connect().await;
    assert!(matches!(super::harness::codex_state(&first.snapshot()).install, InstallState::Failed { .. }));
    let project = first.add_project(root.join("project")).await.unwrap();
    let harness = Harness::ClaudeCode;
    assert!(first.harness_options(&project.id, Harness::Antigravity, None, None).await.is_err());
    let options = first.harness_options(&project.id, harness, None, None).await.unwrap();
    let mut settings = HarnessSettings::default();
    let models = options.iter().find(|opt| opt.id == "model").expect("Claude Code advertised models");
    let model = models.choices.iter().find(|m| m.id == "sonnet").expect("the CLI offered Sonnet");
    settings.values.insert(models.id.clone(), model.id.clone());
    let configured = first.harness_options(&project.id, harness, None, Some(settings.clone())).await.unwrap();
    assert_eq!(configured.iter().find(|opt| opt.id == models.id).unwrap().current, model.id);
    let effort = configured.iter().find(|o| o.id == "effort").expect("Sonnet efforts");
    assert!(effort.choices.iter().any(|c| c.id == "low"));
    settings.values.insert(effort.id.clone(), "low".into());
    let workflows = first.workflows(&project.id).await.unwrap();
    let workflow = &workflows[0];
    let doc = first.read_workflow(&project.id, &workflow.id).await.unwrap();
    let before = first.snapshot();
    let mut tape = Tape {
        events: Vec::new(),
        reads: Vec::new(),
        receiver: first.subscribe(),
    };
    let thread = first
        .start_harness_thread(&project.id, harness, message("APPROVAL", Some(workflow.id.clone())), settings.clone())
        .await
        .unwrap();
    let request = tape.expect_pending().await;
    assert_eq!(request.thread, thread);
    assert!(!root.join("project/marker.txt").exists(), "Claude Code waits for approval");
    let Request::Choice { options: answers, .. } = request.request else {
        panic!("expected approval")
    };
    let allow = answers
        .iter()
        .find(|choice| choice.id == "allow" || choice.label == "Allow")
        .expect("allow once");
    first.answer(&request.id, Answer::Choice { id: allow.id.clone() }).await.unwrap();
    tape.expect_end(TurnState::Completed).await;
    assert_eq!(std::fs::read_to_string(root.join("project/marker.txt")).unwrap(), "approved\n");
    let view = first.read_thread(&thread).await.unwrap();
    assert!(has_text(&view, "The approved command finished."));
    tape.read(&view);
    first
        .send_harness(&thread, message("QUESTION", None), HarnessSettings::default())
        .await
        .unwrap();
    let request = tape.expect_pending().await;
    let Request::Form { fields, .. } = request.request else {
        panic!("expected question")
    };
    let field = fields.iter().find(|f| f.label == "Pick a color?").unwrap();
    let FormInput::OneOrText { choices } = &field.input else {
        panic!("expected choices")
    };
    let blue = choices.iter().find(|c| c.id == "Blue").unwrap();
    first
        .answer(
            &request.id,
            Answer::Form {
                values: [(field.id.clone(), FormValue::One { id: blue.id.clone() })].into(),
            },
        )
        .await
        .unwrap();
    tape.expect_end(TurnState::Completed).await;
    let view = first.read_thread(&thread).await.unwrap();
    assert!(has_text(&view, "The person chose Blue."));
    tape.read(&view);
    first
        .send_harness(&thread, message("MULTIPLE QUESTION", None), HarnessSettings::default())
        .await
        .unwrap();
    let request = tape.expect_pending().await;
    let Request::Form { fields, .. } = request.request else {
        panic!("expected multiple-choice question")
    };
    let field = fields.iter().find(|field| field.label == "Choose colors?").unwrap();
    let FormInput::ManyOrText { choices } = &field.input else {
        panic!("expected choices with custom answer")
    };
    let red = choices.iter().find(|c| c.id == "Red").unwrap();
    first
        .answer(
            &request.id,
            Answer::Form {
                values: [(
                    field.id.clone(),
                    FormValue::ManyWithText {
                        ids: vec![red.id.clone()],
                        text: "Teal".into(),
                    },
                )]
                .into(),
            },
        )
        .await
        .unwrap();
    tape.expect_end(TurnState::Completed).await;
    let view = first.read_thread(&thread).await.unwrap();
    assert!(has_text(&view, "Both the selection and the custom answer arrived."));
    tape.read(&view);
    first
        .send_harness(&thread, message("HOLD", None), HarnessSettings::default())
        .await
        .unwrap();
    loop {
        match tape.next().await {
            Event::ItemDelta { text, .. } if text.contains("Waiting for Stop") => break,
            Event::TurnEnded { state, .. } => panic!("turn ended before Stop: {state:?}"),
            _ => (),
        }
    }
    first.interrupt(&thread).await.unwrap();
    tape.expect_end(TurnState::Interrupted).await;
    let view = first.read_thread(&thread).await.unwrap();
    tape.read(&view);
    let after = first.snapshot();
    assert_eq!(before.seq + tape.events.len() as u64, after.seq);
    std::fs::write(
        root.join("engine.json"),
        serde_json::to_vec_pretty(&json!({
            "options": options, "configuredOptions": configured, "before": before, "events": tape.events, "after": after, "reads": tape.reads,
            "workflows": workflows, "instructions": {doc.workflow.id.0: doc.body}
        }))
        .unwrap(),
    )
    .unwrap();
    first.shutdown().await;
    drop(first);

    let reopened = engine(root, binary);
    let _ = reopened.connect().await;
    let known = reopened.snapshot().threads.into_iter().find(|t| t.id == thread).unwrap();
    assert_eq!(known.harness, Some(harness));
    let restored = reopened.harness_options(&project.id, harness, Some(&thread), None).await.unwrap();
    for (id, expected) in [("model", "sonnet"), ("effort", "low")] {
        assert_eq!(restored.iter().find(|opt| opt.id == id).unwrap().current, expected);
    }
    let view = reopened.read_thread(&thread).await.unwrap();
    assert!(has_text(&view, "The approved command finished."));
    assert!(has_text(&view, "The person chose Blue."));
    assert!(
        view.turns
            .iter()
            .flat_map(|turn| &turn.items)
            .any(|item| matches!(&item.body,ItemBody::UserMessage { workflow: Some(id), .. } if id == &workflow.id))
    );
    let mut after = Tape {
        events: Vec::new(),
        reads: Vec::new(),
        receiver: reopened.subscribe(),
    };
    reopened
        .send_harness(&thread, message("CONTINUE", None), HarnessSettings::default())
        .await
        .unwrap();
    after.expect_end(TurnState::Completed).await;
    assert!(has_text(
        &reopened.read_thread(&thread).await.unwrap(),
        "The original conversation resumed."
    ));
    // Stop immediately after send is admitted, before waiting for any supplier event.
    reopened
        .send_harness(&thread, message("HOLD", None), HarnessSettings::default())
        .await
        .unwrap();
    reopened.interrupt(&thread).await.unwrap();
    after.expect_end(TurnState::Interrupted).await;
    reopened
        .send_harness(&thread, message("CONTINUE", None), HarnessSettings::default())
        .await
        .unwrap();
    after.expect_end(TurnState::Completed).await;
    // A first message stopped before its native session is created cannot be resumed.
    // Stop as soon as the engine admits it, then reopen from a fresh engine.
    let fresh = reopened
        .start_harness_thread(&project.id, harness, message("HOLD", None), HarnessSettings::default())
        .await
        .unwrap();
    reopened.interrupt(&fresh).await.unwrap();
    after.expect_end(TurnState::Interrupted).await;
    reopened.shutdown().await;
    drop(reopened);
    let again = engine(root, binary);
    again
        .read_thread(&fresh)
        .await
        .expect("the interrupted first turn left a native session");
    let mut final_tape = Tape {
        events: vec![],
        reads: vec![],
        receiver: again.subscribe(),
    };
    again
        .send_harness(&fresh, message("Start again", None), HarnessSettings::default())
        .await
        .unwrap();
    final_tape.expect_end(TurnState::Completed).await;
    again.shutdown().await;
}

#[tokio::test]
#[ignore = "run without an account in the isolated environment made by live_claude_workflow"]
async fn isolated_signed_out() {
    let Some(root) = std::env::var_os("CHIRALITY_CLAUDE_TEST_CHILD").map(PathBuf::from) else {
        return;
    };
    let binary = PathBuf::from(std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap());
    let app = engine(&root, &binary);
    let project = app.add_project(root.join("project")).await.unwrap();
    let mut tape = Tape {
        events: Vec::new(),
        reads: Vec::new(),
        receiver: app.subscribe(),
    };
    let id = app
        .start_harness_thread(
            &project.id,
            Harness::ClaudeCode,
            message("Signed-out probe", None),
            HarnessSettings::default(),
        )
        .await
        .unwrap();
    loop {
        if let Event::TurnEnded { thread, state, .. } = tape.next().await {
            assert_eq!(thread, id);
            let TurnState::Failed { message } = state else {
                panic!("expected sign-in failure, got {state:?}")
            };
            assert!(message.contains("Not logged in") || message.contains("/login"), "{message}");
            break;
        }
    }
    assert!(app.workflows(&project.id).await.is_ok());
    app.shutdown().await;
}
