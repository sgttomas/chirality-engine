use super::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::Duration;
use tokio::sync::Notify;

use chirality_engine_adapters::harness::{Open, adapter::NativeSession, current_settings, invalid};
use chirality_engine_adapters::harness::output::{Live, Replies, TurnOutput};
use chirality_engine_adapters::mcp::{Bridge, Endpoint};
use crate::{api::*, harness::install::Installs, now};

/// The thread as its open session and the store hold it.
trait Read {
    async fn read(&self, id: &ThreadId) -> Result<ThreadView>;
}

impl Read for Harnesses {
    async fn read(&self, id: &ThreadId) -> Result<ThreadView> {
        let (turns, _) = self.history(id).await?;
        let summary = self.store.native_summary(id).ok_or_else(|| invalid("The thread is no longer available."))?;
        Ok(ThreadView { summary, turns, seq: 0 })
    }
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("chirality-native-{}-{}", std::process::id(), output::next_id("test")));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The admission test controls the gap between a caller getting its thread and the supplier receiving its prompt.
#[derive(Default)]
struct Delayed {
    release: Notify,
    stop: Notify,
    interrupted: AtomicBool,
}

#[async_trait::async_trait]
impl NativeSession for Delayed {
    fn alive(&self) -> bool {
        true
    }
    fn id(&self) -> &str {
        "same-native-id"
    }
    fn options(&self) -> Vec<HarnessOption> {
        let mode = if self.interrupted.load(Ordering::Acquire) { "plan" } else { "manual" };
        vec![HarnessOption {
            id: "mode".into(),
            label: "Permission mode".into(),
            current: mode.into(),
            choices: ["manual", "plan"]
                .iter()
                .map(|id| HarnessChoice {
                    id: (*id).into(),
                    label: (*id).into(),
                })
                .collect(),
        }]
    }
    fn take_history(&self) -> Vec<Turn> {
        vec![]
    }
    async fn configure(&self, _: Selections) -> Result<Vec<HarnessOption>> {
        Ok(vec![])
    }
    async fn prompt(&self, _: String, _: Selections, out: TurnOutput) -> Result<TurnState> {
        self.release.notified().await;
        out.started();
        out.delta(ItemId("assistant".into()), TextKind::AgentMessage, "partial text".into());
        self.stop.notified().await;
        Ok(TurnState::Interrupted)
    }
    async fn interrupt(&self) -> Result<()> {
        self.interrupted.store(true, Ordering::Release);
        self.stop.notify_one();
        Ok(())
    }
    async fn close(&self) {
        self.stop.notify_waiters();
    }
}

fn installs(root: &std::path::Path) -> Arc<Installs> {
    overridden(root, None, None)
}

fn overridden(root: &std::path::Path, antigravity: Option<std::path::PathBuf>, claude_code: Option<std::path::PathBuf>) -> Arc<Installs> {
    Installs::alone(&crate::testkit::harness::harnesses(root, None, antigravity, claude_code))
}

fn message() -> Message {
    Message {
        text: "visible".into(),
        attachments: vec![],
        workflow: None,
        threads: vec![],
    }
}

#[tokio::test]
async fn early_stop_waits_for_the_wire_and_native_reads_match_streamed_items() {
    let root = Scratch::new();
    let project = crate::projects::project_for(&root.0).unwrap();
    let (store, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let hub = Arc::new(over_installs(installs(&root.0), Default::default(), None, native.clone()));
    let session = Arc::new(Delayed::default());
    let key = hub.session_key(&project.id, Harness::Antigravity, None).unwrap();
    let slot = hub.session_slot(&key).unwrap();
    *slot.open().lock().await = Some(Open {
        session: session.clone(),
        tools: None,
        live: Arc::new(Mutex::new(Live {
            turns: vec![],
            ready: tokio::sync::watch::channel(false).0,
        })),
        worker: None,
        running: None,
    });
    let mut events = store.subscribe();
    let id = hub
        .send(
            project.id.clone(),
            Harness::Antigravity,
            None,
            message(),
            Default::default(),
            "visible".into(),
        )
        .await
        .unwrap();
    assert!(
        hub.send(
            project.id.clone(),
            Harness::Antigravity,
            Some(id.clone()),
            message(),
            Default::default(),
            "second".into()
        )
        .await
        .is_err()
    );
    let stop = tokio::spawn({
        let (hub, id) = (hub.clone(), id.clone());
        async move { hub.interrupt(&id).await }
    });
    tokio::task::yield_now().await;
    assert!(!session.interrupted.load(Ordering::Acquire));
    session.release.notify_one();
    stop.await.unwrap().unwrap();
    let mut completed_item = false;
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match events.recv().await.unwrap().event {
                Event::Item {
                    item: Item { id, done: true, .. },
                    ..
                } if id.0 == "assistant" => completed_item = true,
                Event::TurnEnded {
                    state: TurnState::Interrupted,
                    ..
                } => break,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert!(completed_item);
    let view = hub.read(&id).await.unwrap();
    assert_eq!(view.summary.harness, Harness::Antigravity);
    assert_eq!(
        view.summary.settings.unwrap().values["mode"],
        "plan",
        "the native transition is visible by TurnEnded"
    );
    assert_eq!(view.turns.len(), 1);
    assert_eq!(view.turns[0].state, TurnState::Interrupted);
    assert!(view.turns[0].items.iter().all(|i| i.done));
    hub.close(None).await;

    let (reopened, reopened_native) = native_store::detached();
    let new_hub = over_installs(installs(&root.0), Default::default(), None, reopened_native.clone());
    // Told the thread the core recorded, as it tells it after a restart.
    new_hub.take(store.snapshot().threads);
    assert_eq!(reopened.snapshot().threads[0].id, id);
    assert_eq!(
        reopened_native.native_summary(&id).unwrap().settings.unwrap().values["mode"],
        "plan",
        "reopen keeps the final native mode"
    );
    assert_eq!(reopened.summary(&id).map(|t| t.harness), Some(Harness::Antigravity), "the core keeps whose thread it is");
}

#[tokio::test]
async fn close_cancels_an_open_or_configuration_wait_without_waiting_for_its_timeout() {
    let slot = Arc::new(Slot::default());
    let work = {
        let slot = slot.clone();
        tokio::spawn(async move { slot.during(std::future::pending::<Result<()>>()).await })
    };
    slot.closed().send_replace(true);
    let result = tokio::time::timeout(Duration::from_secs(1), work).await.unwrap().unwrap();
    assert!(result.is_err());
}

#[tokio::test]
async fn native_permission_answers_must_name_one_offered_choice_and_can_only_be_sent_once() {
    let replies = Arc::new(Replies::default());
    let (store, native) = native_store::detached();
    let live = Arc::new(Mutex::new(Live {
        turns: vec![],
        ready: tokio::sync::watch::channel(false).0,
    }));
    let out = TurnOutput::begin(native.clone(), live, replies.clone(), ThreadId("antigravity:session".into()), message()).unwrap();
    let mut events = store.subscribe();
    let ask = tokio::spawn(async move {
        out.ask(Request::Choice {
            title: "Edit".into(),
            detail: None,
            options: vec![HarnessChoice {
                id: "once".into(),
                label: "Allow once".into(),
            }],
        })
        .await
    });
    let id = match events.recv().await.unwrap().event {
        Event::Pending { request } => request.id,
        other => panic!("{other:?}"),
    };
    assert!(replies.answer(&id, Answer::AllowForSession).is_err());
    assert!(replies.answer(&id, Answer::Choice { id: "always".into() }).is_err());
    let answer = Answer::Choice { id: "once".into() };
    replies.answer(&id, answer.clone()).unwrap();
    assert!(replies.answer(&id, answer.clone()).is_err());
    assert_eq!(ask.await.unwrap().unwrap(), answer);
    assert!(store.snapshot().pending.is_empty());
}

#[test]
fn form_values_preserve_multiple_ids_and_free_text_and_validate_optional_and_required_fields() {
    let choices = ["1", "2"]
        .into_iter()
        .map(|id| HarnessChoice {
            id: id.into(),
            label: "Same label".into(),
        })
        .collect();
    let fields = vec![
        FormField {
            id: "q1".into(),
            label: "Colors".into(),
            required: true,
            input: FormInput::Many {
                choices,
                min: 1,
                max: Some(2),
            },
            default: None,
        },
        FormField {
            id: "q1_other".into(),
            label: "Other".into(),
            required: false,
            input: FormInput::Text,
            default: None,
        },
    ];
    let mut values = BTreeMap::new();
    assert!(!output::valid_form(&fields, &values));
    for invalid_ids in [vec![], vec!["2", "2"], vec!["Same label"], vec!["1", "2", "3"]] {
        values.insert(
            "q1".into(),
            FormValue::Many {
                ids: invalid_ids.into_iter().map(String::from).collect(),
            },
        );
        assert!(!output::valid_form(&fields, &values));
    }
    values.insert(
        "q1".into(),
        FormValue::Many {
            ids: vec!["2".into(), "1".into()],
        },
    );
    assert!(output::valid_form(&fields, &values));
    values.insert("q1_other".into(), FormValue::Text { value: "Yellow".into() });
    assert!(output::valid_form(&fields, &values));
    values.insert("q2".into(), FormValue::Text { value: "unknown".into() });
    assert!(!output::valid_form(&fields, &values));
}

#[tokio::test]
async fn identical_supplier_session_ids_stay_on_their_original_harness_after_restart() {
    let dir = Scratch::new();
    let project = crate::projects::project_for(&dir.0).unwrap();
    let (first, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let hub = over_installs(
        overridden(&dir.0, Some(dir.0.join("no-agy")), Some(dir.0.join("no-claude"))),
        Default::default(),
        None,
        native.clone(),
    );
    let mut ids = Vec::new();
    for harness in [Harness::Antigravity, Harness::ClaudeCode] {
        let key = hub.session_key(&project.id, harness, None).unwrap();
        let slot = hub.session_slot(&key).unwrap();
        *slot.open().lock().await = Some(Open {
            // Both suppliers choose the same native ID.
            session: Arc::new(Delayed::default()),
            tools: None,
            live: Arc::new(Mutex::new(Live {
                turns: vec![],
                ready: tokio::sync::watch::channel(false).0,
            })),
            worker: None,
            running: None,
        });
        let id = hub
            .send(project.id.clone(), harness, None, message(), Default::default(), "visible".into())
            .await
            .unwrap();
        assert_eq!(hub.read(&id).await.unwrap().summary.harness, harness);
        ids.push(id);
    }
    assert_ne!(ids[0], ids[1]);
    assert!(crate::ports::owner(&ids[0]) != Harness::Codex && crate::ports::owner(&ids[1]) != Harness::Codex);
    assert_eq!(crate::ports::owner(&ThreadId("019acfad-3684-723a-8f73-181fd1019951".into())), Harness::Codex);
    hub.close(None).await;

    let (store, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let hub = over_installs(
        overridden(&dir.0, None, Some(dir.0.join("no-claude"))),
        Default::default(),
        None,
        native.clone(),
    );
    // Told the threads the core recorded, as it tells them after a restart.
    hub.take(first.snapshot().threads);
    assert_eq!(store.snapshot().harnesses.iter().map(|s| s.harness).collect::<Vec<_>>(), Harness::ALL);
    for (id, harness) in ids.iter().zip([Harness::Antigravity, Harness::ClaudeCode]) {
        assert_eq!(native.native_summary(id).unwrap().harness, harness);
        assert_eq!(store.summary(id).map(|t| t.harness), Some(harness));
    }
    assert!(hub.options(&project.id, Harness::ClaudeCode, Some(&ids[0]), None).await.is_err());
    assert!(hub.read(&ids[0]).await.unwrap_err().to_string().contains("Antigravity is not installed"));
    assert!(hub.read(&ids[1]).await.unwrap_err().to_string().contains("no-claude cannot be used"), "the named executable is missing");
    assert_eq!(store.snapshot().threads.len(), 2);
}

#[test]
fn a_custom_answer_can_accompany_only_offered_choices_on_a_question_that_allows_both() {
    let choice = HarnessChoice {
        id: "a".into(),
        label: "First option".into(),
    };
    let mut field = FormField {
        id: "q".into(),
        required: true,
        label: "Pick an option".into(),
        input: FormInput::ManyOrText {
            choices: vec![choice.clone()],
        },
        default: None,
    };
    let answer = |id: &str, custom: &str| {
        BTreeMap::from([(
            "q".into(),
            FormValue::ManyWithText {
                ids: vec![id.into()],
                text: custom.into(),
            },
        )])
    };
    assert!(output::valid_form(std::slice::from_ref(&field), &answer("a", "Something else")));
    assert!(!output::valid_form(std::slice::from_ref(&field), &answer("new", "Something else")));
    assert!(!output::valid_form(std::slice::from_ref(&field), &answer("a", "")));
    field.input = FormInput::OneOrText { choices: vec![choice] };
    assert!(!output::valid_form(std::slice::from_ref(&field), &answer("a", "Something else")));
    assert!(output::valid_form(
        &[field],
        &BTreeMap::from([(
            "q".into(),
            FormValue::Text {
                value: "Something else".into()
            }
        )])
    ));
}

#[test]
fn aborting_a_worker_tells_the_changed_permission_mode_with_the_stopped_turn() {
    let root = Scratch::new();
    let project = crate::projects::project_for(&root.0).unwrap();
    let session = Arc::new(Delayed::default());
    let id = ThreadId("claudeCode:session".into());
    let (_store, native) = native_store::detached();
    native.publish_native(ThreadSummary {
        harness: Harness::ClaudeCode,
        id: id.clone(),
        project: project.id,
        title: None,
        status: ThreadStatus::Idle,
        unread: false,
        forked_from: None,
        subagent: None,
        assigned_by: None,
        updated_at: now(),
        settings: Some(current_settings(&session.options())),
    });
    let live = Arc::new(Mutex::new(Live {
        turns: vec![],
        ready: tokio::sync::watch::channel(false).0,
    }));
    let out = TurnOutput::begin(native.clone(), live, Default::default(), id.clone(), message()).unwrap();
    let completion = completion::Completion::new(out, session.clone(), id.clone());

    session.interrupted.store(true, Ordering::Release);
    drop(completion);
    let summary = native.native_summary(&id).unwrap();
    assert_eq!(summary.settings.unwrap().values["mode"], "plan");
    assert_eq!(summary.status, ThreadStatus::Idle, "stopped, with nothing failed");
}

#[tokio::test]
async fn restricted_native_launch_requires_a_host_catalog() {
    let root = Scratch::new();
    let project = crate::projects::project_for(&root.0).unwrap();
    let (_store, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = overridden(&root.0, None, Some(root.0.join("unexpected-executable")));
    let executable = root.0.join("unexpected-executable");
    installs.store().change_harness(Harness::ClaudeCode, move |s| {
        s.install = InstallState::Ready { version: "2.1.338".into(), path: executable, update_available: None, rollback_version: None }
    });
    let hub = over_installs(
        installs,
        HarnessesConfig { each: [(Harness::ClaudeCode, HarnessConfig { tools: ToolPolicy::ApplicationCatalog, ..HarnessConfig::default() })].into(), ..HarnessesConfig::default() },
        None,
        native,
    );
    let full = Selections::from([("permissionMode".into(), "bypassPermissions".into())]);
    let err = hub.options(&project.id, Harness::ClaudeCode, None, Some(full)).await.unwrap_err();
    assert_eq!(err, invalid("Full access is unavailable in a restricted session."));
    let err = hub.options(&project.id, Harness::ClaudeCode, None, None).await.unwrap_err();
    assert!(err.to_string().contains("requires application tools"), "{err}");
}

/// The supplier may take time to read its first prompt. A Stop during this gap must
/// withdraw an admitted tool call before that supplier can acknowledge the Stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_withdraws_native_tool_authority_while_the_supplier_is_still_starting() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn call(endpoint: &Endpoint, id: u64) -> serde_json::Value {
        let url = endpoint.servers()[0].url().strip_prefix("http://").unwrap();
        let (addr, path) = url.split_at(url.find('/').unwrap());
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let body = serde_json::json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"read","arguments":{}}}).to_string();
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            endpoint.authorization(),
            body.len()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    let root = Scratch::new();
    let project = crate::projects::project_for(&root.0).unwrap();
    let (store, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let (calls_tx, mut calls) = tokio::sync::mpsc::unbounded_channel();
    let app = Arc::new(AppTools {
        namespaces: vec![ToolNamespace {
            name: "estimate".into(),
            description: "Estimate tools".into(),
            tools: vec![AppTool {
                name: "read".into(),
                description: "Read".into(),
                input_schema: serde_json::json!({"type":"object"}),
                approval: ToolApproval::Ask,
            }],
        }],
        handler: Arc::new(move |call: ToolCall| {
            calls_tx.send(call).unwrap();
            std::future::pending::<ToolOutput>()
        }),
    });
    let hub = Arc::new(over_installs(installs(&root.0), Default::default(), Some(app.clone()), native.clone()));
    let bridge = Bridge::start(app, chirality_engine_adapters::mcp::Attribution::SessionBound).await.unwrap();
    let endpoint = bridge.endpoint().clone();
    let key = hub.session_key(&project.id, Harness::ClaudeCode, None).unwrap();
    let slot = hub.session_slot(&key).unwrap();
    let session = Arc::new(Delayed::default());
    *slot.open().lock().await = Some(Open {
        tools: Some(Arc::new(bridge)),
        session: session.clone(),
        live: Arc::new(Mutex::new(Live {
            turns: vec![],
            ready: tokio::sync::watch::channel(false).0,
        })),
        worker: None,
        running: None,
    });
    assert!(
        call(&endpoint, 1).await.get("error").is_some(),
        "draft discovery has no authority to dispatch"
    );
    let mut events = store.subscribe();
    let id = hub
        .send(
            project.id.clone(),
            Harness::ClaudeCode,
            None,
            message(),
            Default::default(),
            "Go".into(),
        )
        .await
        .unwrap();
    let pending = {
        let endpoint = endpoint.clone();
        tokio::spawn(async move { call(&endpoint, 2).await })
    };
    let admitted = tokio::time::timeout(Duration::from_secs(3), calls.recv()).await.unwrap().unwrap();
    assert_eq!((admitted.thread, admitted.project), (id.clone(), project.id));
    let turn = loop {
        if let Event::TurnStarted { turn, .. } = events.recv().await.unwrap().event {
            break turn;
        }
    };
    assert_eq!(admitted.turn, turn);
    let stopping = tokio::spawn({
        let (hub, id) = (hub.clone(), id.clone());
        async move { hub.interrupt(&id).await }
    });
    let refused = tokio::time::timeout(Duration::from_secs(3), pending).await.unwrap().unwrap();
    assert!(refused.get("error").is_some());
    assert!(call(&endpoint, 3).await.get("error").is_some(), "Stop already withdrew the grant");
    assert!(calls.try_recv().is_err());
    assert!(
        !session.interrupted.load(Ordering::Acquire),
        "the supplier has not accepted a prompt yet"
    );
    session.release.notify_one();
    stopping.await.unwrap().unwrap();
    hub.close(None).await;
}

/// A turn that ends with a request still open withdraws it, once.
#[tokio::test]
async fn a_turn_that_ends_withdraws_its_open_requests_once() {
    let replies = Arc::new(Replies::default());
    let (store, native) = native_store::detached();
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    let out = TurnOutput::begin(native, live, replies, ThreadId("antigravity:session".into()), message()).unwrap();
    let mut events = store.subscribe();
    let asking = tokio::spawn({
        let out = out.clone();
        async move { out.ask(Request::Permissions { reason: None }).await }
    });
    let asked = loop {
        if let Event::Pending { request } = events.recv().await.unwrap().event {
            break request.id;
        }
    };
    out.finish(TurnState::Completed, crate::unset());
    assert!(asking.await.unwrap().is_err(), "the request has ended");
    let resolved: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|n| match n.event {
            Event::Resolved { request } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(resolved, vec![asked]);
    assert!(store.snapshot().pending.is_empty());
}
