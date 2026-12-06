use super::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chirality_engine_adapters::harness::adapter::NativeSession;
use chirality_engine_adapters::harness::index::{Index, Record};
use chirality_engine_adapters::harness::output::{Live, Replies, TurnOutput};
use chirality_engine_adapters::harness::{Open, current_settings, invalid};
use chirality_engine_adapters::mcp::{Bridge, Endpoint};
use crate::api::*;
use crate::harness::install::Installs;
use crate::now;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;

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
    async fn configure(&self, _: HarnessSettings) -> Result<Vec<HarnessOption>> {
        Ok(vec![])
    }
    async fn prompt(&self, _: String, _: HarnessSettings, out: TurnOutput) -> Result<TurnState> {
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
    let hub = Arc::new(over_installs(installs(&root.0), Default::default(), None, native.clone(), &root.0).unwrap());
    let session = Arc::new(Delayed::default());
    let key = hub.key(&project.id, Harness::Antigravity, None).unwrap();
    let slot = hub.slot(&key).unwrap();
    *slot.open.lock().await = Some(Open {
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
    assert_eq!(view.summary.harness, Some(Harness::Antigravity));
    assert_eq!(
        view.summary.harness_settings.unwrap().values["mode"],
        "plan",
        "the native transition is visible by TurnEnded"
    );
    assert_eq!(view.turns.len(), 1);
    assert_eq!(view.turns[0].state, TurnState::Interrupted);
    assert!(view.turns[0].items.iter().all(|i| i.done));
    hub.close(None).await;

    let (reopened, reopened_native) = native_store::detached();
    let new_hub = over_installs(installs(&root.0), Default::default(), None, reopened_native.clone(), &root.0).unwrap();
    new_hub.list(&project.id);
    assert_eq!(reopened.snapshot().threads[0].id, id);
    assert_eq!(
        reopened_native.native_summary(&id).unwrap().harness_settings.unwrap().values["mode"],
        "plan",
        "reopen keeps the final native mode"
    );
    assert_eq!(reopened.summary(&id).and_then(|t| t.harness), Some(Harness::Antigravity), "the core keeps whose thread it is");
    let data = std::fs::read_to_string(root.0.join("harness-threads.json")).unwrap();
    assert!(!data.contains("partial text"));
}

#[tokio::test]
async fn close_cancels_an_open_or_configuration_wait_without_waiting_for_its_timeout() {
    let slot = Arc::new(Slot::default());
    let work = {
        let slot = slot.clone();
        tokio::spawn(async move { slot.during(std::future::pending::<Result<()>>()).await })
    };
    slot.closed.send_replace(true);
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
        },
        FormField {
            id: "q1_other".into(),
            label: "Other".into(),
            required: false,
            input: FormInput::Text,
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
    let (_store, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let hub = over_installs(
        overridden(&dir.0, Some(dir.0.join("no-agy")), Some(dir.0.join("no-claude"))),
        Default::default(),
        None,
        native.clone(),
        &dir.0,
    )
    .unwrap();
    let mut ids = Vec::new();
    for harness in [Harness::Antigravity, Harness::ClaudeCode] {
        let key = hub.key(&project.id, harness, None).unwrap();
        let slot = hub.slot(&key).unwrap();
        *slot.open.lock().await = Some(Open {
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
        assert_eq!(hub.read(&id).await.unwrap().summary.harness, Some(harness));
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
        &dir.0,
    )
    .unwrap();
    hub.list(&project.id);
    assert_eq!(store.snapshot().harnesses.iter().map(|s| s.harness).collect::<Vec<_>>(), Harness::ALL);
    for (id, harness) in ids.iter().zip([Harness::Antigravity, Harness::ClaudeCode]) {
        assert_eq!(native.native_summary(id).unwrap().harness, Some(harness));
        assert_eq!(store.summary(id).and_then(|t| t.harness), Some(harness));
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
fn aborting_a_worker_reports_failure_to_save_the_changed_permission_mode() {
    let root = Scratch::new();
    let project = crate::projects::project_for(&root.0).unwrap();
    let session = Arc::new(Delayed::default());
    let id = ThreadId("claudeCode:session".into());
    let record = Record {
        harness: Harness::ClaudeCode,
        native: session.id().into(),
        project: project.id,
        title: None,
        updated_at: now(),
        settings: current_settings(&session.options()),
    };
    let (_store, native) = native_store::detached();
    native.publish_native(record.summary(id.clone()));
    let index = Arc::new(Index::new(&root.0).unwrap());
    index.put(&id, record.clone()).unwrap();
    let live = Arc::new(Mutex::new(Live {
        turns: vec![],
        ready: tokio::sync::watch::channel(false).0,
    }));
    let out = TurnOutput::begin(native.clone(), live, Default::default(), id.clone(), message()).unwrap();
    let completion = completion::Completion::new(out, session.clone(), index.clone(), record, id.clone());

    session.interrupted.store(true, Ordering::Release);
    // A directory in place of the temporary file forces the write to fail, even as an administrator.
    std::fs::create_dir(root.0.join("harness-threads.tmp")).unwrap();
    drop(completion);
    let summary = native.native_summary(&id).unwrap();
    assert_eq!(summary.harness_settings.unwrap().values["mode"], "plan");
    let ThreadStatus::Failed { message } = summary.status else {
        panic!("persistence failure was lost")
    };
    assert!(message.contains("The turn stopped") && message.contains("Could not save the harness settings"));
    assert_eq!(index.get(&id).unwrap().settings.values["mode"], "manual");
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
        s.install = InstallState::Ready { version: "2.1.332".into(), path: executable, update_available: None, rollback_version: None }
    });
    let hub = over_installs(
        installs,
        NativeHarnessOptions {
            claude_code_tool_policy: ClaudeToolPolicy::ApplicationCatalog,
            ..Default::default()
        },
        None,
        native,
        &root.0,
    )
    .unwrap();
    let err = hub.options(&project.id, Harness::ClaudeCode, None, None).await.unwrap_err();
    assert!(err.to_string().contains("requires application tools"), "{err}");
}

/// The supplier may take time to read its first prompt. A Stop during this gap must
/// withdraw an admitted tool call before that supplier can acknowledge the Stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_withdraws_native_tool_authority_while_the_supplier_is_still_starting() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn call(endpoint: &Endpoint, id: u64) -> serde_json::Value {
        let addr = endpoint.url().strip_prefix("http://").unwrap().strip_suffix("/mcp").unwrap();
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let body = serde_json::json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"read","arguments":{}}}).to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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
        namespace: ToolNamespace {
            name: "estimate".into(),
            description: "Estimate tools".into(),
        },
        tools: vec![AppTool {
            name: "read".into(),
            description: "Read".into(),
            input_schema: serde_json::json!({"type":"object"}),
        }],
        handler: Arc::new(move |call: ToolCall| {
            calls_tx.send(call).unwrap();
            std::future::pending::<ToolOutput>()
        }),
    });
    let hub = Arc::new(over_installs(installs(&root.0), Default::default(), Some(app.clone()), native.clone(), &root.0).unwrap());
    let bridge = Bridge::start(app, project.id.clone()).await.unwrap();
    let endpoint = bridge.endpoint().clone();
    let key = hub.key(&project.id, Harness::ClaudeCode, None).unwrap();
    let slot = hub.slot(&key).unwrap();
    let session = Arc::new(Delayed::default());
    *slot.open.lock().await = Some(Open {
        tools: Some(bridge),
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
    assert_eq!((admitted.thread, admitted.project), (id.clone(), Some(project.id)));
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
    out.finish(TurnState::Completed, HarnessSettings::default());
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

/// A session that has ended.
#[derive(Default)]
struct Ended(AtomicBool);

#[async_trait::async_trait]
impl NativeSession for Ended {
    fn alive(&self) -> bool {
        false
    }
    fn id(&self) -> &str {
        "ended"
    }
    fn options(&self) -> Vec<HarnessOption> {
        Vec::new()
    }
    fn take_history(&self) -> Vec<Turn> {
        Vec::new()
    }
    async fn configure(&self, _: HarnessSettings) -> Result<Vec<HarnessOption>> {
        Ok(Vec::new())
    }
    async fn prompt(&self, _: String, _: HarnessSettings, _: TurnOutput) -> Result<TurnState> {
        Ok(TurnState::Completed)
    }
    async fn interrupt(&self) -> Result<()> {
        Ok(())
    }
    async fn close(&self) {
        self.0.store(true, Ordering::Release);
    }
}

/// A session that has ended, with no turn running, is closed before its
/// slot opens another.
#[tokio::test]
async fn an_ended_session_is_closed_before_its_slot_opens_another() {
    let root = Scratch::new();
    let project = crate::projects::project_for(&root.0).unwrap();
    let (_store, native) = native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = overridden(&root.0, Some(root.0.join("no-agy")), None);
    let hub = Arc::new(over_installs(installs, Default::default(), None, native, &root.0).unwrap());
    let key = hub.key(&project.id, Harness::Antigravity, None).unwrap();
    let slot = hub.slot(&key).unwrap();
    let ended = Arc::new(Ended::default());
    let live = Arc::new(Mutex::new(Live { turns: vec![], ready: tokio::sync::watch::channel(false).0 }));
    *slot.open.lock().await = Some(Open { tools: None, session: ended.clone(), live, worker: None, running: None });
    assert!(hub.options(&project.id, Harness::Antigravity, None, None).await.is_err(), "no Antigravity to open again");
    assert!(ended.0.load(Ordering::Acquire), "the ended session is closed");
    assert!(slot.open.lock().await.is_none());
}

