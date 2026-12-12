//! One pair inside its isolated run: the engine over both suppliers, live
//! (taped) or from their recording; the person's steps on the assigning
//! thread, and what each must show.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::broadcast;

use super::super::child::{harnesses_from_env, live_vars};
use super::super::drive;
use super::super::run::places;
use super::super::supply::{Native, Recording};
use crate::Engine;
use crate::Reach;
use crate::api::*;
use chirality_engine_core::assignment::Binding;
use crate::testkit::record::{Recorder, Replay};
use crate::testkit::transcript::{Entry, Scrubber};
use crate::transport::{Launch, ProcessConnector};

const CODEX: &str = "codex.app-server";

/// What the run's suppliers are: live executables, or the recording.
struct Supplies {
    live: bool,
    recorder: Option<Recorder>,
    replay: Option<Arc<Replay>>,
    native: Option<Arc<Native>>,
}

fn live(harness: Harness) -> Option<(PathBuf, String)> {
    let (binary, model) = live_vars(harness);
    Some((std::env::var_os(binary)?.into(), std::env::var(model).ok()?))
}

fn config(root: &Path, pair: &[Harness]) -> EngineConfig {
    let own = |h: Harness| {
        let path_override = match (pair.contains(&h), live(h)) {
            (true, Some((binary, _))) => Some(binary),
            _ => Some(root.join(format!("absent-{}", h.name().replace(' ', "-")))),
        };
        let home = (h == Harness::Codex).then(|| root.join("home"));
        (h, HarnessConfig { path_override, home, ..HarnessConfig::default() })
    };
    EngineConfig {
        harnesses: HarnessesConfig { managed_dir: Some(root.join("managed")), allow_managed_installs: false, check_updates: false, each: Harness::ALL.map(own).into() },
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    }
}

/// The engine over both suppliers, connected, with what records or replays them.
async fn engine(root: &Path, pair: &[Harness], tools: &Binding) -> (Engine, Supplies) {
    let places = places(root);
    let recording = (!pair.iter().any(|h| live(*h).is_some())).then(|| Recording::read(&root.join("recording.ndjson")));
    let config = config(root, pair);
    // Known before the engine starts, the project's threads are listed as it connects, never beside a turn.
    let project = crate::projects::project_for(&root.join("project")).expect("the project's folder");
    crate::projects::save(&config.state_dir, &[project]).expect("the project is kept");
    let mut supplies = Supplies { live: recording.is_none(), recorder: None, replay: None, native: None };
    let engine = match (pair.contains(&Harness::Codex), &recording) {
        (true, None) => {
            let (_, model) = live(Harness::Codex).expect("Codex runs live");
            let mut settings = vec!["analytics.enabled=false".to_string(), "model_provider=\"openai\"".to_string(), format!("openai_base_url=\"{model}\"")];
            settings.extend(crate::transport::settings(&config));
            let launch = Launch { home: config.harnesses.get(Harness::Codex).home.clone(), settings, env: Some(codex_environment(root)), cwd: Some(root.join("project")) };
            let recorder = Recorder::new();
            let installs = crate::harness::install::Installs::alone(&config.harnesses);
            let connector = recorder.connector(Arc::new(ProcessConnector { launch, installs: crate::managed::Managed::over(&installs) }));
            let engine = Engine::made_with_tools(config, connector, Some(recorder.tap()), tools).expect("the engine is made over Codex");
            supplies.recorder = Some(recorder);
            engine
        }
        (true, Some(recording)) => {
            let codex: Vec<Entry> = recording.sessions.iter().filter(|s| protocol(s) == CODEX).flatten().cloned().collect();
            let replay = Replay::ending(codex, places.clone(), true);
            supplies.replay = Some(replay.clone());
            let engine = Engine::made_with_tools(config, replay.clone(), None, tools).expect("the engine is made over the recording");
            let assembly = Arc::downgrade(engine.inner());
            replay.settle_with(move || {
                let session = assembly.upgrade().and_then(|a| a.live_session());
                Box::pin(async move {
                    if let Some(session) = session {
                        session.client.drained().await;
                    }
                })
            });
            engine
        }
        (false, _) => Engine::new_with_tools(config, tools).expect("the engine is made"),
    };
    if pair.iter().any(|h| *h != Harness::Codex) {
        let native = match &recording {
            None => Native::live(places),
            Some(recording) => Native::replay(places, &Recording { sessions: recording.sessions.iter().filter(|s| protocol(s) != CODEX).cloned().collect(), files: Vec::new() }),
        };
        let _ = engine.inner().harnesses.suppliers.set(native.clone());
        engine.checked().await;
        if let Some(recording) = &recording {
            for harness in pair.iter().filter(|h| **h != Harness::Codex) {
                let version = version(recording, *harness);
                engine.inner().installs.publish(*harness, InstallState::Ready { version, path: "/work/supplier".into(), update_available: None, rollback_version: None });
            }
        }
        supplies.native = Some(native);
    }
    engine.connect().await.expect("the engine starts");
    (engine, supplies)
}

fn protocol(session: &[Entry]) -> &str {
    match session.first() {
        Some(Entry::TranscriptStart { protocol, .. }) => protocol,
        _ => "",
    }
}

fn protocol_of(harness: Harness) -> &'static str {
    match harness {
        Harness::Codex => CODEX,
        Harness::ClaudeCode => "claude-code.stream-json",
        Harness::Antigravity => "antigravity.acp",
    }
}

/// The harness's version as its recording names it; its Tested Version where it never ran.
fn version(recording: &Recording, harness: Harness) -> String {
    recording.sessions.iter().find(|s| protocol(s) == protocol_of(harness)).and_then(|s| match s.first() {
        Some(Entry::TranscriptStart { version, .. }) => Some(version.clone()),
        _ => None,
    }).unwrap_or_else(|| super::super::tested(harness).to_string())
}

/// Codex's environment: nothing inherited; the network goes nowhere but loopback.
fn codex_environment(root: &Path) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = [("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".to_string()), ("HOME", root.join("userhome").display().to_string()), ("TMPDIR", format!("{}/", root.join("tmp").display())), ("TZ", "UTC".into()), ("LANG", "en_US.UTF-8".into()), ("NO_PROXY", "127.0.0.1,localhost,::1".into())]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    env.extend(["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"].map(|name| (name.to_string(), "http://127.0.0.1:9".to_string())));
    env
}

/// How long the person takes to answer a request: anything else answering it would do so first.
const ANSWERING: Duration = Duration::from_millis(200);

/// Each thread's count, or list, of what the person has seen of it.
type PerThread<T> = Arc<Mutex<HashMap<ThreadId, T>>>;

/// The first message of a turn, with the thread it came from and the turn end it reports.
type Opening = (String, Option<(ThreadId, Option<TurnEnd>)>);

/// What the person sees and does: each thread's turns as they end, and each
/// request answered as the person allowing it (a harness asking before a
/// pre-approved tool asks the person, never the engine).
struct Person {
    engine: Engine,
    /// Each thread's turns ended so far, and how many of them the run has looked at.
    ends: PerThread<Vec<TurnState>>,
    seen: HashMap<ThreadId, usize>,
    /// Requests the person was asked, by thread.
    asked: PerThread<usize>,
    /// Requests resolved before the person answered them.
    unanswered: Arc<Mutex<Vec<RequestId>>>,
    /// What the engine and each replayed supplier are waiting on, for a turn that never ended.
    told: Told,
}

/// What the engine holds of a thread and where each replay stands, with this run's folders as placeholders.
type Told = Box<dyn Fn(&ThreadId) -> String + Send + Sync>;

fn told(root: &Path, engine: &Engine, supplies: &Supplies) -> Told {
    let (root, engine, replay, native) = (root.to_path_buf(), engine.clone(), supplies.replay.clone(), supplies.native.clone());
    Box::new(move |thread| {
        let codex = replay.as_ref().map_or("none".into(), |r| r.state());
        let natives = native.as_ref().map_or("none".into(), |n| n.state());
        placed(&root, &format!("the engine: {}; the Codex replay: {codex}; the native replays: {natives}", engine.delivery_state(thread)))
    })
}

/// `text` with this run's folders as placeholders, however a path to them is spelled.
fn placed(root: &Path, text: &str) -> String {
    let text = match std::fs::canonicalize(root) {
        Ok(real) => text.replace(&real.display().to_string(), &root.display().to_string()),
        Err(_) => text.to_string(),
    };
    places(root).to_placeholders(&text)
}

impl Person {
    fn new(engine: &Engine, told: Told) -> Person {
        let (asked, ends): (PerThread<usize>, PerThread<Vec<TurnState>>) = Default::default();
        let unanswered: Arc<Mutex<Vec<RequestId>>> = Arc::default();
        let answered: Arc<Mutex<HashSet<RequestId>>> = Arc::default();
        let (mut events, answering, counted, ended, early) = (engine.subscribe(), engine.clone(), asked.clone(), ends.clone(), unanswered.clone());
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(Numbered { event: Event::Pending { request }, .. }) => {
                        *counted.lock().unwrap().entry(request.thread.clone()).or_default() += 1;
                        let (answering, answered) = (answering.clone(), answered.clone());
                        tokio::spawn(async move {
                            tokio::time::sleep(ANSWERING).await;
                            answered.lock().unwrap().insert(request.id.clone());
                            answering.answer(&request.id, drive::allow(&request.request)).await
                        });
                    }
                    Ok(Numbered { event: Event::Resolved { request }, .. }) if !answered.lock().unwrap().contains(&request) => early.lock().unwrap().push(request),
                    Ok(Numbered { event: Event::TurnEnded { thread, state, .. }, .. }) => ended.lock().unwrap().entry(thread).or_default().push(state),
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(missed)) => panic!("{missed} events were missed"),
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
        Person { engine: engine.clone(), ends, seen: HashMap::new(), asked, unanswered, told }
    }

    /// How the thread's next turn not yet looked at ended, once it has.
    async fn ended(&mut self, thread: &ThreadId) -> TurnState {
        let at = *self.seen.entry(thread.clone()).or_default();
        let found = tokio::time::timeout(Duration::from_secs(40), async {
            loop {
                if let Some(state) = self.ends.lock().unwrap().get(thread).and_then(|ends| ends.get(at).cloned()) {
                    return state;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        let state = found.await.unwrap_or_else(|_| panic!("{} did not end a turn; {}", thread.0, (self.told)(thread)));
        self.seen.insert(thread.clone(), at + 1);
        state
    }

    async fn turns(&self, thread: &ThreadId) -> Vec<Turn> {
        self.engine.read_thread(thread).await.expect("the thread reads").turns
    }

    /// The report and the person read the same history. In the Codex pair
    /// the recording answers the second read only after the report starts.
    async fn reported_turns(&self, worker: &ThreadId) -> Vec<Turn> {
        while !self.engine.reports_settled() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.turns(worker).await
    }

    async fn send(&self, thread: &ThreadId, text: &str, settings: &TurnSettings) {
        self.engine.send(thread, message(text), settings.clone()).await.expect("the message is sent");
    }
}

/// The thread's next turn ended completed; otherwise the run fails with
/// what the replay found the engine did differently, which a supplier's end
/// ("has stopped") hides.
async fn completed(person: &mut Person, thread: &ThreadId) {
    let state = person.ended(thread).await;
    if state != TurnState::Completed {
        // The replay tells what departed once it has ended the supplier, a moment after.
        tokio::time::sleep(Duration::from_millis(500)).await;
        panic!("{} ended {state:?}; {}", thread.0, (person.told)(thread));
    }
}

fn message(text: &str) -> Message {
    Message { text: text.into(), attachments: Vec::new(), workflow: None, threads: Vec::new() }
}

/// The first message of each turn, with the thread it came from and the turn end it reports.
fn opened(turns: &[Turn]) -> Vec<Opening> {
    turns.iter().filter_map(|t| t.items.iter().find_map(|i| match &i.body {
        ItemBody::UserMessage { text, from, .. } => Some((text.clone(), from.as_ref().map(|f| (f.thread.clone(), f.report)))),
        _ => None,
    })).collect()
}

fn thread_tools(turns: &[Turn]) -> Vec<(ThreadTool, Option<ThreadId>, ToolCallStatus)> {
    turns.iter().flat_map(|t| &t.items).filter_map(|i| match &i.body {
        ItemBody::ThreadTool { tool, thread, status, .. } => Some((*tool, thread.clone(), *status)),
        _ => None,
    }).collect()
}

/// The settings the assigning thread starts with: full access where an
/// assignment to Antigravity needs it; a Codex thread otherwise asks, so the
/// thread it assigns starts below full access.
fn assigner_settings((from, to): (Harness, Harness), engine: &Engine) -> TurnSettings {
    let settings = match drive::default_settings(from, engine) {
        drive::Settings::Codex(settings) | drive::Settings::Native(settings) => settings,
    };
    let access = if from == Harness::Codex && to != Harness::Antigravity { Access::Ask } else { Access::FullAccess };
    TurnSettings { access, ..settings }
}

/// A tool of the engine's that asks before each call (the namespace's
/// `threads`, here): the harness asks the person, who allows it, and the call
/// goes on; nothing else answers for them.
pub async fn asked(root: &Path, harness: Harness) {
    let (engine, supplies) = engine(root, &[harness], &Binding::asking(&["threads"])).await;
    let project = engine.snapshot().projects[0].id.clone();
    let mut person = Person::new(&engine, told(root, &engine, &supplies));
    let settings = match drive::default_settings(harness, &engine) {
        drive::Settings::Codex(settings) | drive::Settings::Native(settings) => settings,
    };
    let thread = engine.start_thread(&project, harness, message("STUB[look] Look at the threads."), settings).await.expect("the thread starts");
    completed(&mut person, &thread).await;
    assert_eq!(thread_tools(&person.turns(&thread).await), [(ThreadTool::Threads, None, ToolCallStatus::Completed)]);
    assert_eq!(person.asked.lock().unwrap().get(&thread).copied(), Some(1), "the person is asked before the call");
    assert_eq!(*person.unanswered.lock().unwrap(), Vec::<RequestId>::new(), "only the person answers");
    finish(root, engine, supplies, &format!("asked-{}", super::super::child::key(harness))).await;
}

pub async fn run(root: &Path, (from, to): (Harness, Harness)) {
    let pair = harnesses_from_env();
    let (engine, supplies) = engine(root, &pair, &Binding::new()).await;
    let capture = (!supplies.live && (from, to) == super::export::PAIR).then(|| super::export::Capture::start(&engine));
    let project = engine.snapshot().projects[0].id.clone();
    let mut person = Person::new(&engine, told(root, &engine, &supplies));
    let settings = assigner_settings((from, to), &engine);
    let mut first = settings.clone();
    let explicit = (from, to) == (Harness::ClaudeCode, Harness::Antigravity);
    if explicit {
        first.values.insert("permissionMode".into(), "bypassPermissions".into());
    }
    let lead = lead(&engine, &project, from, &first, &supplies).await;
    completed(&mut person, &lead).await;
    let worker = engine.snapshot().threads.into_iter().find(|t| t.assigned_by.as_ref() == Some(&lead)).unwrap_or_else(|| panic!("{from:?} assigned no {to:?} thread"));
    // The title the call gave, on every harness; its brief is never kept.
    assert_eq!((worker.harness, worker.title.as_deref()), (to, Some("Piles")));
    index_holds_title_alone(root, "as the thread is made");
    let started = engine.harness_adapter(to).access_ceiling(&worker.id).unwrap_or(Access::Unknown);
    if !explicit {
        let ceiling = engine.harness_adapter(from).access_ceiling(&lead).unwrap_or(Access::Unknown);
        assert!(started.within(ceiling), "started at {started:?} under {ceiling:?}");
    }
    let worker = worker.id;
    let by_lead = |report| Some((lead.clone(), report));
    let from_worker = |report| Some((worker.clone(), report));
    // The brief is the worker's first message, from the lead; its turn reports back.
    completed(&mut person, &worker).await;
    assert_eq!(opened(&person.reported_turns(&worker).await)[0], ("STUB[brief] Check the piles.".into(), by_lead(None)));
    completed(&mut person, &lead).await;
    assert_eq!(opened(&person.turns(&lead).await).last(), Some(&("The piles are fine. STUB[heard]".to_string(), from_worker(Some(TurnEnd::Completed)))));

    // Found among the threads, then read.
    person.send(&lead, "STUB[find] Find the thread you assigned and read it.", &settings).await;
    completed(&mut person, &lead).await;
    let tools = thread_tools(&person.turns(&lead).await);
    assert!(tools.ends_with(&[(ThreadTool::Threads, None, ToolCallStatus::Completed), (ThreadTool::Read, Some(worker.clone()), ToolCallStatus::Completed)]), "{tools:?}");

    // A message, whose turn reports back.
    person.send(&lead, "STUB[ask] Ask it about the deck.", &settings).await;
    completed(&mut person, &lead).await;
    completed(&mut person, &worker).await;
    assert_eq!(opened(&person.reported_turns(&worker).await).last(), Some(&("STUB[deck] And the deck?".to_string(), by_lead(None))));
    completed(&mut person, &lead).await;
    assert_eq!(opened(&person.turns(&lead).await).last(), Some(&("The deck is fine. STUB[again]".to_string(), from_worker(Some(TurnEnd::Completed)))));

    // Closed: a message's turn reports no more.
    person.send(&lead, "STUB[close] Close it and ask once more.", &settings).await;
    completed(&mut person, &lead).await;
    let closing = thread_tools(&person.turns(&lead).await);
    assert!(closing.ends_with(&[(ThreadTool::Close, Some(worker.clone()), ToolCallStatus::Completed), (ThreadTool::Message, Some(worker.clone()), ToolCallStatus::Completed)]), "{closing:?}");
    completed(&mut person, &worker).await;
    let heard = person.turns(&lead).await.len();
    let reported = tokio::time::timeout(Duration::from_secs(3), person.ended(&lead)).await;
    assert!(reported.is_err() && person.turns(&lead).await.len() == heard, "a report came after the close");

    // A pre-approved tool runs with no prompt where its harness can pre-approve; on Antigravity the person is asked.
    let asked = person.asked.lock().unwrap().get(&lead).copied().unwrap_or_default();
    let view = engine.read_thread(&lead).await.expect("the thread reads");
    let calls = thread_tools(&view.turns).len();
    match engine.snapshot().harnesses.into_iter().find(|h| h.harness == from).unwrap().capabilities.tool_pre_approval {
        true => assert_eq!(asked, 0, "the engine's tools are pre-approved"),
        false => assert_eq!(asked, calls, "Antigravity asks the person before each call"),
    }
    assert_eq!(*person.unanswered.lock().unwrap(), Vec::<RequestId>::new(), "only the person answers");
    if explicit {
        // A report can start a later turn before the test sees the assigning turn end.
        let recording = if supplies.live {
            supplies.native.as_ref().unwrap().sessions(&mut Scrubber::new(places(root)), |h| (protocol_of(h).into(), super::super::tested(h).into()), "assign")
        } else {
            Recording::read(&root.join("recording.ndjson"))
        };
        let sessions = |h| recording.sessions.iter().filter(move |s| protocol(s) == protocol_of(h)).flatten();
        let modes: Vec<_> = sessions(from).filter_map(|e| match e {
            Entry::EmitInbound { frame, .. } if frame["type"] == "system" && frame["subtype"] == "init" => Some(&frame["permissionMode"]),
            _ => None,
        }).collect();
        assert_eq!(modes.len(), heard, "Claude Code initialized each turn");
        assert_eq!(modes[0], "bypassPermissions", "the assigning turn was explicitly authorized");
        assert_eq!(started, Access::Unknown, "Antigravity does not attest its preset");
        assert!(started.within(Access::FullAccess), "worker at {started:?} exceeded the confirmed grant");
        assert!(modes[1..].iter().all(|mode| **mode == "default"), "a later turn inherited full access");
        assert!(sessions(to).any(|e| matches!(e, Entry::EmitInbound { frame, .. } if frame["result"]["modes"]["currentModeId"] == "default")));
    }
    index_holds_title_alone(root, "after the close");
    if let Some(capture) = capture {
        supplies.replay.as_ref().unwrap().finish();
        capture.write(root, &engine, view, &worker).await;
    }
    let scenario = format!("{}-{}", super::super::child::key(from), super::super::child::key(to));
    finish(root, engine, supplies, &scenario).await;
}

/// The assigning thread, started with its first message.
async fn lead(engine: &Engine, project: &ProjectId, from: Harness, settings: &TurnSettings, supplies: &Supplies) -> ThreadId {
    let starting = engine.start_thread(project, from, message("STUB[assign] Assign the piles."), settings.clone());
    let Ok(lead) = tokio::time::timeout(Duration::from_secs(30), starting).await else {
        panic!("the lead did not start: Codex {:?}; natives {:?}", supplies.replay.as_ref().map(|r| r.stands()), supplies.native.as_ref().and_then(|n| n.failure()));
    };
    lead.expect("the lead starts")
}

/// An assignment to a harness with no access level known to stay within the
/// assigning thread's: the call fails with the typed refusal and nothing
/// starts. Over the recording, the call's recorded result is the refusal the
/// engine gives the same call now.
pub async fn refused(root: &Path, (from, to): (Harness, Harness)) {
    let tools = Binding::new();
    let (engine, supplies) = engine(root, &harnesses_from_env(), &tools).await;
    let project = engine.snapshot().projects[0].id.clone();
    let mut person = Person::new(&engine, told(root, &engine, &supplies));
    let lead = lead(&engine, &project, from, &assigner_settings((from, to), &engine), &supplies).await;
    completed(&mut person, &lead).await;
    assert_eq!(thread_tools(&person.turns(&lead).await), [(ThreadTool::Assign, None, ToolCallStatus::Failed)]);
    assert_eq!(engine.snapshot().threads.len(), 1, "nothing started");
    let ceiling = engine.harness_adapter(from).access_ceiling(&lead).unwrap_or(Access::Unknown);
    assert_ne!(ceiling, Access::FullAccess, "{from:?} reports full access");
    let refusal = EngineError::access_ceiling(to, ceiling).to_string();
    let call = ToolCall {
        thread: lead.clone(),
        project,
        turn: TurnId("again".into()),
        item: ItemId("again".into()),
        namespace: Some(chirality_engine_core::assignment::NAMESPACE.into()),
        tool: "assign".into(),
        arguments: json!({"title": "Piles", "brief": "STUB[brief] Check the piles.", "harness": to}).to_string(),
    };
    let output = tools.served(None).tools().handler.call(call).await;
    assert!(!output.success && matches!(output.content.as_slice(), [ToolContent::Text(text)] if *text == refusal), "{output:?}");
    assert_eq!(engine.snapshot().threads.len(), 1, "asked again, nothing started");
    if !supplies.live {
        let recording = Recording::read(&root.join("recording.ndjson"));
        let inbound = recording.sessions.iter().flatten().filter_map(|e| match e {
            Entry::EmitInbound { frame, .. } => Some(frame),
            _ => None,
        });
        assert!(inbound.into_iter().any(|frame| holds(frame, &refusal)), "no recorded call failed with {refusal:?}");
    }
    assert_eq!(*person.unanswered.lock().unwrap(), Vec::<RequestId>::new(), "only the person answers");
    let scenario = format!("refused-{}-{}", super::super::child::key(from), super::super::child::key(to));
    finish(root, engine, supplies, &scenario).await;
}

/// Whether `text` is one of the frame's strings, whole.
fn holds(frame: &serde_json::Value, text: &str) -> bool {
    match frame {
        serde_json::Value::String(s) => s == text,
        serde_json::Value::Array(items) => items.iter().any(|v| holds(v, text)),
        serde_json::Value::Object(fields) => fields.values().any(|v| holds(v, text)),
        _ => false,
    }
}

/// The routing index's bytes hold the assigned thread's title and none of its brief.
fn index_holds_title_alone(root: &Path, when: &str) {
    let index = std::fs::read(root.join("state/routing.json")).unwrap();
    let has = |word: &[u8]| index.windows(word.len()).any(|w| w == word);
    assert!(has(b"\"title\": \"Piles\"") && !has(b"Check the piles"), "{when}: {}", String::from_utf8_lossy(&index));
}

/// Shuts the engine down; live, writes the recording of every supplier, scrubbed together.
async fn finish(root: &Path, engine: Engine, supplies: Supplies, scenario: &str) {
    let versions: BTreeMap<Harness, String> = engine.snapshot().harnesses.into_iter().filter_map(|h| Some((h.harness, h.running_version.or(match h.install {
        InstallState::Ready { version, .. } => Some(version),
        _ => None,
    })?))).collect();
    if let Some(recorder) = &supplies.recorder {
        recorder.stop();
    }
    engine.shutdown().await;
    drop(engine);
    tokio::time::sleep(Duration::from_millis(300)).await;
    if !supplies.live {
        if let Some(native) = &supplies.native {
            if let Some(failure) = native.failure() {
                panic!("the replay departed from its recording: {failure}");
            }
            native.finish();
        }
        return;
    }
    let mut scrubber = Scrubber::new(places(root));
    let mut recording = Recording::default();
    if let Some(recorder) = &supplies.recorder {
        recording.sessions.push(recorder.finish_with(scenario, &mut scrubber));
    }
    if let Some(native) = &supplies.native {
        let version = |h: Harness| (protocol_of(h).to_string(), versions.get(&h).cloned().expect("the harness reported its version"));
        recording.sessions.extend(native.sessions(&mut scrubber, version, scenario).sessions);
    }
    std::fs::write(root.join("recorded.ndjson"), recording.text()).unwrap();
}

#[tokio::test]
async fn the_person_reads_the_worker_only_after_the_reporter() {
    use crate::testkit::fake::{add_listing, start_engine, thread, turn};

    let (engine, _wires, mut wire, codex, folder) = start_engine("pair-report-read", None).await;
    codex.hold("thread/list");
    let worker = ThreadId("worker".into());
    let row = thread(&worker.0, &folder.display().to_string(), r#"<thread-message from="lead"/>Check the piles."#);
    add_listing(&engine, &mut wire, &folder, vec![thread("lead", "", "Lead"), row.clone()]).await;
    let mut person = Person::new(&engine, Box::new(|_| String::new()));
    for (method, status) in [("turn/started", "inProgress"), ("turn/completed", "completed")] {
        wire.send(json!({"method": method, "params": {"threadId": worker.0, "turn": turn("t", status, json!([]))}}));
    }
    completed(&mut person, &worker).await;
    let report = wire.next().await;
    assert_eq!(report["method"], "thread/read");

    // Hold the reporter's answer while the person tries to read the same thread.
    tokio::time::pause();
    let reading = person.reported_turns(&worker);
    tokio::pin!(reading);
    tokio::select! {
        _ = &mut reading => panic!("the person read before the reporter"),
        () = wire.quiet() => {}
    }
    wire.send(json!({"id": report["id"], "result": {"thread": row}}));
    wire.answer("thread/turns/list", json!({"data": [], "nextCursor": null})).await;
    let observer = async {
        wire.answer("thread/read", json!({"thread": row})).await;
        wire.answer("thread/turns/list", json!({"data": [], "nextCursor": null})).await;
    };
    let (turns, ()) = tokio::join!(reading, observer);
    assert!(turns.is_empty());
    engine.shutdown().await;
}
