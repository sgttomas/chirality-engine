//! The installed agy speaks ACP to the normal Engine. Its model is the only stub.
//! The child test has a fresh environment so no concurrent test or local account can be used.
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::timeout;

use super::harness::{Run, library, run_isolated as run_isolated_test, scratch};

mod app_tools;
use crate::*;

#[tokio::test]
async fn live_antigravity_workflow() {
    run_isolated("testkit::antigravity::isolated_workflow").await;
}

#[tokio::test]
async fn live_antigravity_app_tools() {
    run_isolated("testkit::antigravity::app_tools::isolated_app_tools").await;
}

/// Records one text turn of the installed Antigravity's frames, from a scratch
/// profile against the loopback model: `fixtures/antigravity/text_turn.ndjson`.
#[tokio::test]
#[ignore = "runs the installed Antigravity to record its frames"]
async fn record_antigravity_frames() {
    assert!(std::env::var_os("CHIRALITY_TEST_AGY").is_some(), "CHIRALITY_TEST_AGY names the installed agy");
    run_isolated("harness::recorded_tests::isolated_antigravity_recording").await;
}

async fn run_isolated(case: &str) {
    let Some(bin) = std::env::var_os("CHIRALITY_TEST_AGY") else {
        return;
    };
    let bin = PathBuf::from(bin)
        .canonicalize()
        .expect("CHIRALITY_TEST_AGY names the installed executable");
    let run = Run::new(&scratch(), "agy");
    let url = super::gemini::listen(run.root.clone()).await;
    let profile = run.root.join("userhome/.gemini/antigravity-cli");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("settings.json"),
        r#"{"auth":{"type":"gemini-api-key"},"modelProvider":"gemini"}"#,
    )
    .unwrap();
    let folder = |name: &str| std::ffi::OsString::from(run.root.join(name));
    let mut env: Vec<(&str, std::ffi::OsString)> = vec![
        ("CHIRALITY_AGY_TEST_ROOT", run.root.clone().into()),
        ("CHIRALITY_TEST_AGY", bin.clone().into()),
        ("HOME", folder("userhome")),
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".into()),
        ("TMPDIR", folder("tmp")),
        ("GEMINI_DIR", folder("userhome/.gemini")),
        ("CODEX_HOME", folder("home")),
        ("GEMINI_API_KEY", "localhost-test-placeholder".into()),
        ("GOOGLE_GEMINI_BASE_URL", url.into()),
        ("NO_PROXY", "127.0.0.1,localhost,::1".into()),
    ];
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        env.push((name, "http://127.0.0.1:9".into()));
    }
    if let Some(library) = library() {
        let source = run.root.join("source-library/evaluation-report");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::copy(library.join("evaluation-report/WORKFLOW.md"), source.join("WORKFLOW.md")).unwrap();
        env.push(("CHIRALITY_TEST_LIBRARY", folder("source-library")));
    }
    if std::env::var_os("CHIRALITY_EXPORT").is_some() {
        env.push(("CHIRALITY_EXPORT", "1".into()));
    }
    assert!(run_isolated_test(&bin, &run.root, case, &env, Duration::from_secs(120)).await);
    if run.root.join(crate::harness::recorded_tests::RECORDING).is_file() {
        super::frames::keep(&run.root, "antigravity", &bin);
    }
    let exported = run.root.join("engine.json");
    if exported.is_file() {
        std::fs::copy(&exported, Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/ui/src/testing/engine-data/antigravity.json")).unwrap();
    }
    std::fs::remove_dir_all(run.root).unwrap();
}

fn engine(root: &Path) -> Engine {
    engine_with(root, None, NativeHarnessOptions::default())
}

fn engine_with(root: &Path, tools: Option<AppTools>, options: NativeHarnessOptions) -> Engine {
    let config = EngineConfig {
        harnesses: super::harness::harnesses(root, Some(root.join("unavailable-codex")), std::env::var_os("CHIRALITY_TEST_AGY").map(Into::into), None),
        codex_home: Some(root.join("home")),
        state_dir: root.join("state"),
        workflow_roots: vec![root.join("library")],
        codex_settings: vec![],
        tools,
    };
    Engine::new_with_native_options(config, options).unwrap()
}

fn message(text: &str, workflow: Option<WorkflowId>) -> Message {
    Message {
        text: text.into(),
        workflow,
        attachments: vec![],
        threads: vec![],
    }
}

async fn until(rx: &mut broadcast::Receiver<Numbered>, done: impl Fn(&Event) -> bool) -> Event {
    timeout(Duration::from_secs(20), async {
        loop {
            let event = rx.recv().await.unwrap().event;
            if done(&event) {
                return event;
            }
            if let Event::TurnEnded { state, .. } = event {
                panic!("turn ended before the expected event: {state:?}")
            }
        }
    })
    .await
    .expect("expected Antigravity event")
}

async fn text_and_end(rx: &mut broadcast::Receiver<Numbered>, text: &str) {
    let mut reply = String::new();
    loop {
        match until(rx, |e| {
            matches!(
                e,
                Event::ItemDelta {
                    kind: TextKind::AgentMessage,
                    ..
                } | Event::TurnEnded { .. }
            )
        })
        .await
        {
            Event::ItemDelta { text, .. } => reply.push_str(&text),
            Event::TurnEnded { state, .. } => {
                assert_eq!(state, TurnState::Completed);
                break;
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(reply, text);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only in the isolated environment made by live_antigravity_workflow"]
async fn isolated_workflow() {
    let Some(root) = std::env::var_os("CHIRALITY_AGY_TEST_ROOT").map(PathBuf::from) else {
        return;
    };
    let folder = root.join("library/evaluation-report");
    std::fs::create_dir_all(&folder).unwrap();
    if let Some(library) = library() {
        std::fs::copy(
            library.join("evaluation-report/WORKFLOW.md"),
            folder.join("WORKFLOW.md"),
        )
        .unwrap();
    } else {
        std::fs::write(folder.join("WORKFLOW.md"), "---\nname: evaluation-report\ndescription: Evaluate the example.\n---\nFollow the evaluation-report workflow.\n").unwrap();
    }
    let app = engine(&root);
    let _ = app.connect().await;
    assert!(matches!(super::harness::codex_state(&app.snapshot()).install, InstallState::Failed { .. }));
    let project = app.add_project(root.join("project")).await.unwrap();
    let workflows = app.workflows(&project.id).await.unwrap();
    let doc = app
        .read_workflow(&project.id, &workflows[0].id)
        .await
        .unwrap();
    let harness = Harness::Antigravity;
    let options = app
        .harness_options(&project.id, harness, None, None)
        .await
        .unwrap();
    let model = options.iter().find(|o| o.id == "model").unwrap();
    assert!(model.choices.iter().any(|c| c.id == model.current));
    let choice = model
        .choices
        .iter()
        .find(|c| c.id != model.current)
        .expect("another model");
    let selected = HarnessSettings {
        values: [(model.id.clone(), choice.id.clone())].into(),
    };
    let configured = app
        .harness_options(&project.id, harness, None, Some(selected.clone()))
        .await
        .unwrap();
    assert_eq!(
        configured
            .iter()
            .find(|o| o.id == model.id)
            .unwrap()
            .current,
        choice.id
    );
    let before = app.snapshot();
    let mut tape = app.subscribe();
    let mut events = app.subscribe();
    let id = app
        .start_harness_thread(
            &project.id,
            harness,
            message("Evaluate the example", Some(doc.workflow.id.clone())),
            selected.clone(),
        )
        .await
        .unwrap();
    let Event::Pending { request } =
        until(&mut events, |e| matches!(e, Event::Pending { .. })).await
    else {
        unreachable!()
    };
    let Request::Choice {
        options: choices, ..
    } = &request.request
    else {
        panic!("expected runtime permission choices")
    };
    assert!(choices.iter().any(|c| c.id == "deny"));
    let allow = choices.iter().find(|c| c.id == "allow").unwrap();
    app.answer(
        &request.id,
        Answer::Choice {
            id: allow.id.clone(),
        },
    )
    .await
    .unwrap();
    text_and_end(&mut events, "Approved command completed.").await;
    app.send_harness(&id, message("Ask about the result", None), selected.clone())
        .await
        .unwrap();
    let Event::Pending { request } =
        until(&mut events, |e| matches!(e, Event::Pending { .. })).await
    else {
        unreachable!()
    };
    let Request::Form { fields, .. } = &request.request else {
        panic!("expected a native form")
    };
    let field = fields.iter().find(|f| f.label == "Which color?").unwrap();
    let FormInput::One { choices } = &field.input else {
        panic!("expected one choice")
    };
    let green = choices.iter().find(|c| c.label == "Green").unwrap();
    app.answer(
        &request.id,
        Answer::Form {
            values: [(
                field.id.clone(),
                FormValue::One {
                    id: green.id.clone(),
                },
            )]
            .into(),
        },
    )
    .await
    .unwrap();
    text_and_end(&mut events, "The person chose Green.").await;

    app.send_harness(&id, message("Ask for two choices", None), selected.clone())
        .await
        .unwrap();
    let Event::Pending { request } =
        until(&mut events, |e| matches!(e, Event::Pending { .. })).await
    else {
        unreachable!()
    };
    let Request::Form { fields, .. } = &request.request else {
        panic!("expected grouped form")
    };
    let field = fields.iter().find(|f| f.label == "Choose colors").unwrap();
    let FormInput::Many { choices, .. } = &field.input else {
        panic!("expected a multiple-selection field")
    };
    let ids = choices.iter().map(|choice| choice.id.clone()).collect();
    app.answer(
        &request.id,
        Answer::Form {
            values: [
                (field.id.clone(), FormValue::Many { ids }),
                (
                    "q1_other".into(),
                    FormValue::Text {
                        value: "Yellow".into(),
                    },
                ),
                (
                    "q2_other".into(),
                    FormValue::Text {
                        value: "Charlie".into(),
                    },
                ),
            ]
            .into(),
        },
    )
    .await
    .unwrap();
    text_and_end(&mut events, "Both answers reached the model.").await;
    app.send_harness(&id, message("Pause for Stop", None), selected.clone())
        .await
        .unwrap();
    timeout(Duration::from_secs(20), async {
        while !root.join("model-waiting").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    app.interrupt(&id).await.unwrap();
    let ended = until(&mut events, |e| matches!(e, Event::TurnEnded { .. })).await;
    assert!(
        matches!(
            ended,
            Event::TurnEnded {
                state: TurnState::Interrupted,
                ..
            }
        ),
        "{ended:?}"
    );
    let read = app.read_thread(&id).await.unwrap();
    let after = app.snapshot();
    let events: Vec<_> = std::iter::from_fn(|| tape.try_recv().ok())
        .map(|n| n.event)
        .collect();
    assert_eq!(before.seq + events.len() as u64, after.seq);
    if std::env::var_os("CHIRALITY_EXPORT").is_some() {
        // Export only the synthetic fixture workflow, never another library's text.
        assert!(library().is_none());
        let data = json!({"before":before,"events":events,"after":after,"reads":[{"afterEvents":events.len(),"view":read}],
            "workflows":workflows,"instructions":{(doc.workflow.id.0):doc.body},"options":options,"configuredOptions":configured});
        // The executable's own path and the scratch root are the run's, not the fixture's.
        let agy = std::env::var("CHIRALITY_TEST_AGY").unwrap();
        let text = serde_json::to_string_pretty(&data)
            .unwrap()
            .replace(&agy, "/work/agy")
            .replace(&root.display().to_string(), "/work/run");
        // Kept in the scratch root: the parent, outside the sandbox, copies it to the interface package.
        std::fs::write(root.join("engine.json"), text + "\n").unwrap();
    }
    let levels = |menu: &[HarnessOption]| menu.iter().find(|o| o.id == "thought_level").unwrap().choices.clone();
    let original_levels = levels(&options);
    let extra = levels(&configured).into_iter().find(|c| !original_levels.iter().any(|old| old.id == c.id))
        .expect("the selected model offers an additional reasoning level");
    app.harness_options(&project.id, harness, Some(&id), Some(HarnessSettings {
        values: [("thought_level".into(), extra.id.clone())].into(),
    })).await.unwrap();
    app.shutdown().await;
    drop(app);
    let reopened = engine(&root);
    assert_eq!(
        reopened
            .snapshot()
            .threads
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .harness,
        Some(harness)
    );
    let history = reopened.read_thread(&id).await.unwrap();
    assert!(history.turns.iter().flat_map(|t| &t.items).any(|i| matches!(&i.body,ItemBody::AgentMessage{text} if text.contains("Approved command completed."))));
    let restored = reopened
        .harness_options(&project.id, harness, Some(&id), None)
        .await
        .unwrap();
    assert_eq!(
        restored.iter().find(|o| o.id == "model").unwrap().current,
        choice.id
    );
    assert_eq!(restored.iter().find(|o| o.id == "thought_level").unwrap().current, extra.id);
    assert!(history.turns.iter().flat_map(|t| &t.items).any(
        |i| matches!(&i.body, ItemBody::UserMessage{text,workflow:Some(id),..}
        if text=="Evaluate the example" && *id == workflows[0].id)
    ));
    let mut events = reopened.subscribe();
    reopened
        .send_harness(
            &id,
            message("Continue the same conversation", None),
            HarnessSettings::default(),
        )
        .await
        .unwrap();
    text_and_end(
        &mut events,
        "The earlier approved command is in this conversation.",
    )
    .await;
    reopened.shutdown().await;
}
