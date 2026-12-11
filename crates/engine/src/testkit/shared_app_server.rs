//! Two threads on one recorded Codex app-server: a Stop on one thread's turn
//! ends that turn only. The app-server stands at the frame transport seam,
//! saying the frames recorded in `interrupt` (the thread that is stopped) and
//! `text_turn` (the one that goes on), and its process is none: had anything
//! asked its supervisor to stop it, its output would end as a process's does,
//! and the other thread's turn could not complete.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;

use super::frames::{StandIn, stand_in};
use super::harness::{Run, settings, text};
use super::transcript::{self, Entry, Places};
use crate::Reach;
use crate::api::*;
use crate::transport::{ConnectFuture, Connection, Connector};
use crate::Engine;

/// Each connection the engine makes, as the app-server's side of it.
struct AppServers(mpsc::UnboundedSender<StandIn>);

impl Connector for AppServers {
    fn connect(&self, _prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        let (frames, app_server) = stand_in();
        let _ = self.0.send(app_server);
        Box::pin(async move { Ok(Connection::over(frames)) })
    }
}

/// One recorded Codex session, said again a request at a time.
struct Recorded {
    entries: Vec<Entry>,
    used: HashSet<usize>,
}

impl Recorded {
    /// The recording of `scenario`. With `apart`, its thread's ids are moved
    /// apart from another recording's, so two can share one app-server.
    fn read(scenario: &str, apart: bool) -> Recorded {
        let entries = transcript::read(scenario).into_iter().enumerate().map(|(n, entry)| if apart && n > 10 { moved_apart(entry) } else { entry });
        Recorded { entries: entries.collect(), used: HashSet::new() }
    }

    /// The engine's next `method` request as recorded, and what Codex sent before the engine's frame after it.
    fn after(&mut self, method: &str) -> Option<(Value, Vec<Value>)> {
        let at = (0..self.entries.len()).find(|n| !self.used.contains(n) && matches!(&self.entries[*n], Entry::ExpectOutbound { label, .. } if label == method))?;
        self.used.insert(at);
        let Entry::ExpectOutbound { frame, .. } = &self.entries[at] else { return None };
        let said = self.entries[at + 1..].iter().map_while(|entry| match entry {
            Entry::EmitInbound { frame, .. } => Some(frame.clone()),
            _ => None,
        });
        Some((frame.clone(), said.collect()))
    }
}

/// The recording's placeholder ids, each moved a hundred on.
fn moved_apart(entry: Entry) -> Entry {
    let text = serde_json::to_string(&entry).unwrap().replace("00000000-0000-0000-0000-0000000000", "00000000-0000-0000-0000-0000000001");
    serde_json::from_str(&text).unwrap()
}

fn without_id(frame: &Value) -> Value {
    let mut frame = frame.clone();
    frame.as_object_mut().map(|frame| frame.remove("id"));
    frame
}

/// Serves the engine as the recorded app-server until the engine closes its
/// input: each request is the one recorded, and is answered as recorded. The
/// going-on thread's turn is held once it has started, and let go once the
/// other thread's turn has been interrupted.
async fn serve(mut app_server: StandIn, places: Places, mut stopped: Recorded, mut goes_on: Recorded) -> std::result::Result<(), String> {
    let going_on = "00000000-0000-0000-0000-000000000102";
    let (mut thread_starts, mut held) = (0, Vec::new());
    loop {
        let sent = tokio::select! {
            sent = app_server.sent.recv() => sent,
            _ = app_server.supervised.exited() => return Err("the app-server's process was stopped".into()),
        };
        let Some(sent) = sent else { return Ok(()) };
        let request: Value = serde_json::from_slice(&sent).map_err(|e| e.to_string())?;
        let request = places.map_strings(request, &|places, text| places.to_placeholders(text));
        let (Some(method), Some(id)) = (request["method"].as_str(), request.get("id")) else { continue };
        thread_starts += usize::from(method == "thread/start");
        let second_thread = method == "thread/start" && thread_starts == 2;
        let recorded = if second_thread || request["params"]["threadId"] == going_on { &mut goes_on } else { &mut stopped };
        let Some((expected, mut said)) = recorded.after(method) else { return Err(format!("no recorded {method}: {request}")) };
        if without_id(&expected) != without_id(&request) {
            return Err(format!("{method} differs\nexpected: {expected}\n  actual: {request}"));
        }
        if method == "turn/start" && request["params"]["threadId"] == going_on {
            let started = said.iter().position(|frame| frame["method"] == "turn/started").ok_or("no recorded turn/started")?;
            held = said.split_off(started + 1);
        }
        if method == "turn/interrupt" {
            said.append(&mut held);
        }
        for mut frame in said {
            if frame.get("method").is_none() {
                frame["id"] = id.clone();
            }
            app_server.say(&places.map_strings(frame, &|places, text| places.to_real(text)));
        }
    }
}

async fn turn_event<T>(events: &mut tokio::sync::broadcast::Receiver<Numbered>, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
    let found = async {
        loop {
            if let Some(found) = pick(&events.recv().await.expect("the engine's events").event) {
                return found;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), found).await.unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_on_one_thread_s_turn_leaves_the_other_running_on_the_shared_app_server() {
    let run = Run::new(&std::env::temp_dir().join("chirality-engine-replay"), "shared_app_server");
    let (servers, mut app_servers) = mpsc::unbounded_channel::<StandIn>();
    let supervised = Arc::new(Mutex::new(None));
    let serving = tokio::spawn({
        let (places, supervised) = (run.places(0), supervised.clone());
        async move {
            let app_server = app_servers.recv().await.expect("one app-server");
            *supervised.lock().unwrap() = Some(app_server.supervised.clone());
            let served = serve(app_server, places, Recorded::read("interrupt", false), Recorded::read("text_turn", true)).await;
            assert!(app_servers.try_recv().is_err(), "the engine made one app-server only");
            served
        }
    });
    let engine = Engine::start_with(run.config(None, None), Arc::new(AppServers(servers)), None).await.expect("the engine starts");
    let mut events = engine.subscribe();
    let project = engine.add_project(run.project()).await.unwrap();
    let started = |thread: &ThreadId| {
        let thread = thread.clone();
        move |event: &Event| matches!(event, Event::TurnStarted { thread: t, .. } if t == &thread).then_some(())
    };
    let ended = |thread: &ThreadId| {
        let thread = thread.clone();
        move |event: &Event| match event {
            Event::TurnEnded { thread: t, state, .. } if t == &thread => Some(state.clone()),
            _ => None,
        }
    };

    let stopped = engine.start_thread(&project.id, Harness::Codex, text("STUB[wait] take your time"), settings(Access::Ask)).await.unwrap();
    turn_event(&mut events, "the first thread's turn to start", started(&stopped)).await;
    let goes_on = engine.start_thread(&project.id, Harness::Codex, text("STUB[hello] go"), settings(Access::Ask)).await.unwrap();
    turn_event(&mut events, "the second thread's turn to start", started(&goes_on)).await;
    let working = |thread: &ThreadId| engine.snapshot().threads.into_iter().find(|t| &t.id == thread).map(|t| t.status);
    assert_eq!((working(&stopped), working(&goes_on)), (Some(ThreadStatus::Working), Some(ThreadStatus::Working)), "both turns run on the one app-server");

    engine.interrupt(&stopped).await.unwrap();
    assert_eq!(turn_event(&mut events, "the stopped turn to end", ended(&stopped)).await, TurnState::Interrupted);
    assert_eq!(turn_event(&mut events, "the other turn to end", ended(&goes_on)).await, TurnState::Completed, "the other thread's turn ran to completion");
    let said = engine.read_thread(&goes_on).await.unwrap().turns[0].items.iter().any(|item| matches!(&item.body, ItemBody::AgentMessage { text, .. } if text == "Hello from the stub."));
    assert!(said, "with everything it said");
    let supervised = supervised.lock().unwrap().clone().expect("the app-server");
    assert_eq!(supervised.exit(), None, "the app-server's process is still running: nothing asked its supervisor to stop it");

    engine.shutdown().await;
    serving.await.unwrap().expect("each request was the one recorded");
    let _ = std::fs::remove_dir_all(&run.root);
}
