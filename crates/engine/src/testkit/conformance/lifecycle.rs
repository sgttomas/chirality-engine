//! Two interface recordings per harness. The first opens an empty application,
//! installs the harness and starts a thread. The second starts a fresh engine
//! on that state and changes releases while another thread is streaming.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;

use super::interface::Data;
use super::supply::{Native, Recording};
use super::{child, drive, interface, observe, recorded, run, tested};
use crate::harness::install::{Installs, target};
use crate::testkit::harness::{Run, Tape, text};
use crate::testkit::managed::{failed, settled, until};
use crate::testkit::minimum_versions::{folder_name, offer_binary, prints};
use crate::testkit::releases::{Reply, Server, tool};
use crate::testkit::transcript::Entry;
use crate::transport::Connector;
use crate::{Engine, Reach, api::*};

mod codex;

const CASE: &str = "testkit::conformance::lifecycle::isolated_lifecycle";

pub(crate) async fn data(harness: Harness) -> [(String, String); 2] {
    let restart = recorded(harness, "restart");
    let stop = recorded(harness, "stop");
    let result = child::run_prepared(&[harness], "lifecycle", &restart, &[], Some(&stop), CASE, |root| prepare(root, harness)).await;
    assert!(result.passed && result.observed.holds(), "{harness:?}: {}\n{}", result.observed.summary(), result.log);
    let [first, fresh]: [serde_json::Value; 2] = serde_json::from_str(&result.export.unwrap()).unwrap();
    let key = child::key(harness);
    [(format!("{key}_lifecycle"), interface::stable_data(&first.to_string())), (format!("{key}_restart"), interface::stable_data(&fresh.to_string()))]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "only in a conformance child's scratch profile"]
async fn isolated_lifecycle() {
    let Some(root) = std::env::var_os("CHIRALITY_CONFORMANCE_CHILD").map(PathBuf::from) else { return };
    std::fs::write(root.join("out/pid"), std::process::id().to_string()).unwrap();
    observe::read_controls(&root);
    let harness = child::harness_from_env();
    let restart = Recording::read(&root.join("scenario.json"));
    let stop = Recording::read(&root.join("recording.ndjson"));
    for recording in [&restart, &stop] {
        assert_eq!(recording.version().as_deref(), Some(tested(harness)));
    }
    let site = Site::new(harness, root.clone()).await;
    let stop = &stop.sessions[0];
    let mut prompts = stop.iter().enumerate().filter_map(|(i, entry)| match entry {
        Entry::ExpectOutbound { label, .. } if matches!(label.as_str(), "user" | "session/prompt" | "turn/start") => Some(i),
        _ => None,
    });
    let third = prompts.nth(2).expect("the turn following Stop");
    let (first, next) = match harness {
        Harness::Codex => codex::sessions(&restart.sessions[0], &stop[..third]),
        _ => (restart.sessions[0].clone(), distinct(&stop[..third])),
    };
    let lifecycle = site.capture(first, None).await;
    let fresh = site.capture(next, Some(&lifecycle.after.threads[0])).await;
    std::fs::write(root.join("out/export.json"), serde_json::to_vec(&[lifecycle, fresh]).unwrap()).unwrap();
    crate::harness::folder::unseal(&root.join("managed")).unwrap();
}

// Each recording's scrubber starts at the same id. Give the second
// thread and its items their own range, distinct from the first.
fn distinct(entries: &[Entry]) -> Vec<Entry> {
    let text = serde_json::to_string(entries).unwrap().replace("00000000-0000-0000-0000-0", "00000000-0000-0000-0000-1");
    serde_json::from_str(&text).unwrap()
}

fn versions(harness: Harness) -> (&'static str, &'static str) {
    match harness {
        Harness::Codex => ("0.174.2", "0.173.0"),
        Harness::ClaudeCode => ("2.1.338", "2.1.336"),
        Harness::Antigravity => ("1.5.23", "1.5.21"),
    }
}

// The compiler belongs to fixture setup. Only the engine and its test
// releases run in the child with the file-access observer.
fn prepare(root: &Path, harness: Harness) -> OsString {
    let (newer, old) = versions(harness);
    let releases = root.join("releases");
    fs::create_dir(&releases).unwrap();
    for version in [old, tested(harness), newer] {
        let release = if harness != Harness::Codex && version == tested(harness) {
            crate::testkit::sign_in::executable(root, harness, version, "success")
        } else {
            tool(&prints(harness, version), "")
        };
        fs::write(releases.join(version), release).unwrap();
    }
    crate::harness::managed::install(&root.join("prior"), harness, old, &prints(harness, old), None);
    let empty = root.join("empty-bin");
    fs::create_dir(&empty).unwrap();
    empty.into_os_string()
}

struct Site {
    root: PathBuf,
    config: EngineConfig,
    server: Server,
    harness: Harness,
    version: &'static str,
    newer: &'static str,
    old: &'static str,
}

impl Site {
    async fn new(harness: Harness, root: PathBuf) -> Self {
        let (newer, old) = versions(harness);
        let mut config = Run { root: root.clone() }.config(None, None);
        config.harnesses.managed_dir = Some(root.join("managed"));
        Self { root, config, server: Server::start().await, harness, version: tested(harness), newer, old }
    }

    fn state(&self, engine: &Engine) -> HarnessState {
        engine.snapshot().harnesses[self.harness as usize].clone()
    }

    async fn capture(&self, entries: Vec<Entry>, previous: Option<&ThreadSummary>) -> Data {
        let places = run::places(&self.root);
        let fresh = previous.is_some();
        let (engine, native, mut codex) = if self.harness == Harness::Codex {
            let codex = codex::Sessions::new(entries, places, fresh);
            (self.assembled(codex.connector.clone()), None, Some(codex))
        } else {
            let engine = Engine::new(self.config.clone()).unwrap();
            let native = Native::replay(places, &Recording { sessions: vec![entries], files: vec![] });
            assert!(engine.inner().harnesses.suppliers.set(native.clone()).is_ok());
            (engine, Some(native), None)
        };
        engine.inner().installs.use_channels(self.server.channels());
        engine.checked().await;
        if fresh {
            engine.connect().await.unwrap();
        }
        let before = engine.snapshot();
        let mut tape = Tape { rx: engine.subscribe(), events: vec![], reads: vec![] };
        let project = if let Some(previous) = previous {
            assert_eq!(before.threads.len(), 1);
            let kept = &before.threads[0];
            assert_eq!((&kept.id, &kept.project, kept.harness), (&previous.id, &previous.project, self.harness));
            assert_eq!(before.projects[0].id, kept.project);
            if native.is_some() {
                assert_eq!(self.state(&engine).account, Account::Unknown);
                engine.sign_in(self.harness).await.unwrap();
            }
            kept.project.clone()
        } else {
            assert!(before.projects.is_empty() && before.harnesses.iter().all(|h| h.managed && h.install == InstallState::NotInstalled));
            self.first_install(&engine, &mut tape).await;
            if let Some(codex) = &mut codex {
                codex.apply(&engine, self).await;
            } else {
                engine.sign_in(self.harness).await.unwrap();
                assert_eq!(self.state(&engine).account, Account::SignedIn { email: None, plan: None });
            }
            engine.add_project(self.root.join("project")).await.unwrap().id
        };
        let settings = drive::default_settings(self.harness, &engine);
        let mut events = engine.subscribe();
        let thread = drive::start(self.harness, &engine, &project, text("STUB[greet] Say hello."), &settings).await.unwrap();
        ended(&mut events, TurnState::Completed).await;
        let view = engine.read_thread(&thread).await.unwrap();
        tape.drain();
        tape.reads.push((tape.events.len(), view));
        if fresh {
            drive::send(&engine, &thread, text("STUB[hold] Take your time."), &settings).await.unwrap();
            holding(&mut events).await;
            self.during_turn(&engine, &thread, &mut tape).await;
            engine.interrupt(&thread).await.unwrap();
            ended(&mut events, TurnState::Interrupted).await;
        }
        let mut after = engine.snapshot();
        tape.drain();
        // Once the run's clock is fixed, equal timestamps sort by id.
        after.threads.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(after.threads.len(), if fresh { 2 } else { 1 });
        let workflows = engine.workflows(&project).await.unwrap();
        assert!(workflows.is_empty());
        engine.shutdown().await;
        if let Some(native) = native {
            assert_eq!(native.failure(), None);
            native.finish();
        }
        if let Some(codex) = codex {
            codex.replay.finish();
        }
        Data::from_tape(before, tape, after, workflows)
    }

    // The usual recorded connector constructor assumes an installed Codex.
    // Start with the real checks instead, including an empty shared folder.
    fn assembled(&self, connector: Arc<dyn Connector>) -> Engine {
        let config = self.config.clone();
        let gate = crate::Gate::empty();
        let installs = Arc::new(Installs::new(&config.harnesses, gate.clone()));
        let make = move |config, harnesses, installed, store| crate::Inner::new(config, harnesses, installed, store, connector);
        let (engine, inner) = crate::assemble(config, gate, installs.clone(), make, &crate::Binding::new()).unwrap();
        crate::checks::check_harnesses(&installs, &inner);
        engine
    }

    async fn first_install(&self, engine: &Engine, tape: &mut Tape) {
        let h = self.harness;
        self.cancel(engine, false).await;
        self.publish(self.old);
        assert!(engine.install_harness(h).await.is_err());
        assert!(failed(&self.state(engine)).is_some());
        self.publish(self.version);
        self.promote(engine, tape, false).await;
        // An older application leaves an incompatible active release. Check
        // it first without a newer release, then with one.
        self.publish(self.old);
        let prior = self.root.join("prior").join(folder_name(h));
        let active = self.root.join("managed").join(folder_name(h));
        for file in [self.old, "active.json"] {
            fs::rename(prior.join(file), active.join(file)).unwrap();
        }
        engine.check_harness_updates().await.unwrap();
        assert!(matches!(self.state(engine).install, InstallState::Incompatible { update_available: None, .. }));
        self.publish(self.version);
        engine.check_harness_updates().await.unwrap();
        assert!(matches!(self.state(engine).install, InstallState::Incompatible { update_available: Some(v), .. } if v == self.version));
        self.promote(engine, tape, false).await;
        let installed = self.state(engine).install;
        assert!(engine.rollback_harness(h).await.is_err());
        assert_eq!(self.state(engine).install, installed);
        assert!(failed(&self.state(engine)).is_some());
        engine.check_harness_updates().await.unwrap();
    }

    async fn during_turn(&self, engine: &Engine, thread: &ThreadId, tape: &mut Tape) {
        let h = self.harness;
        let threads = engine.snapshot().threads;
        assert!(threads.iter().any(|t| &t.id == thread && t.status == ThreadStatus::Working));
        self.cancel(engine, true).await;
        let working = self.state(engine).install;
        self.channel(self.newer, Reply::Body(vec![1; 4096]));
        engine.update_harness(h).await.unwrap();
        let state = until(engine, h, |s| failed(s).is_some()).await;
        assert_eq!(state.install, working);
        self.publish(self.newer);
        self.promote(engine, tape, true).await;
        let promoted = self.state(engine);
        assert!(matches!(promoted.install, InstallState::Ready { version, rollback_version: Some(old), .. } if version == self.newer && old == self.version));
        assert_eq!(promoted.pending_restart, h == Harness::Codex);
        assert_eq!(promoted.running_version.as_deref(), (h == Harness::Codex).then_some(self.version));
        assert_eq!(engine.snapshot().threads, threads);
        engine.rollback_harness(h).await.unwrap();
        let restored = self.state(engine);
        assert!(matches!(restored.install, InstallState::Ready { version, .. } if version == self.version));
        assert!(!restored.pending_restart);
        assert_eq!(engine.snapshot().threads, threads);
    }

    fn publish(&self, version: &str) {
        let binary = fs::read(self.root.join("releases").join(version)).unwrap();
        offer_binary(&self.server, self.harness, version, &binary);
    }

    // Keep the channel's declared size independent of the local C compiler.
    fn channel(&self, version: &str, reply: Reply) {
        let platform = target(self.harness).unwrap();
        let payload = [0; 4096];
        let path = match self.harness {
            Harness::Codex => {
                self.server.codex(version, &payload);
                format!("/codex/{version}/codex-package-{platform}.tar.gz")
            }
            Harness::ClaudeCode => {
                self.server.claude(version, &payload, None);
                format!("/claude/{version}/{platform}/claude")
            }
            Harness::Antigravity => {
                self.server.antigravity(version, &payload);
                format!("/agy/{version}/agy.tar.gz")
            }
        };
        self.server.set(&path, reply);
    }

    async fn cancel(&self, engine: &Engine, update: bool) {
        let h = self.harness;
        self.channel(if update { self.newer } else { self.version }, Reply::Partial(vec![0; 4096]));
        if update {
            engine.check_harness_updates().await.unwrap();
            assert!(matches!(self.state(engine).install, InstallState::Ready { update_available: Some(v), .. } if v == self.newer));
        }
        let installed = self.state(engine).install;
        if update {
            engine.update_harness(h).await.unwrap();
        } else {
            engine.install_harness(h).await.unwrap();
        }
        until(engine, h, |s| match &s.operation {
            Some(HarnessOperation::Installing { bytes: 2048, total: Some(4096) }) => !update,
            Some(HarnessOperation::Updating { to_version, bytes: 2048, total: Some(4096) }) => update && to_version == self.newer,
            _ => false,
        }).await;
        engine.cancel_harness_install(h).await.unwrap();
        let state = self.state(engine);
        assert!(state.operation.is_none());
        assert_eq!(state.install, installed);
    }

    async fn promote(&self, engine: &Engine, tape: &mut Tape, update: bool) {
        tape.drain();
        let start = tape.events.len();
        if update {
            engine.update_harness(self.harness).await.unwrap();
        } else {
            engine.install_harness(self.harness).await.unwrap();
        }
        let state = until(engine, self.harness, settled).await;
        let expected = if update { self.newer } else { self.version };
        assert!(matches!(state.install, InstallState::Ready { version, .. } if version == expected));
        // These downloads contain native code, whose size varies by host.
        // Keep the settled state. The fixed-size downloads retain progress.
        tape.drain();
        let mut batch = tape.events.split_off(start);
        batch.retain(|e| match e {
            Event::Harness { state } => !matches!(state.operation, Some(HarnessOperation::Installing { .. } | HarnessOperation::Updating { .. })),
            _ => true,
        });
        tape.events.extend(batch);
    }
}

async fn wait(rx: &mut broadcast::Receiver<Numbered>, done: impl Fn(&Event) -> bool) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !done(&rx.recv().await.unwrap().event) {}
    }).await.expect("recorded event");
}

async fn holding(events: &mut broadcast::Receiver<Numbered>) {
    wait(events, |event| match event {
        Event::ItemDelta { kind: TextKind::AgentMessage, text, .. }
        | Event::Item { item: Item { body: ItemBody::AgentMessage { text, .. }, .. }, .. } => text.contains("Holding for Stop."),
        _ => false,
    }).await;
}

async fn ended(rx: &mut broadcast::Receiver<Numbered>, expected: TurnState) {
    wait(rx, |event| match event {
        Event::TurnEnded { state, .. } => {
            assert_eq!(state, &expected);
            true
        }
        _ => false,
    }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_in_refreshes_only_its_idle_draft_and_keeps_a_running_turn_stoppable() {
    for (h, other) in [(Harness::ClaudeCode, Harness::Antigravity), (Harness::Antigravity, Harness::ClaudeCode)] {
        let (dir, engine) = crate::testkit::sign_in::install(&[h, other], "success").await;
        let project = engine.add_project(dir.0.join("project")).await.unwrap().id;
        let first = Recording::read(&recorded(h, "stop")).sessions.remove(0);
        let prompts: Vec<_> = first.iter().enumerate().filter_map(|(i, entry)| match entry {
            Entry::ExpectOutbound { label, .. } if matches!(label.as_str(), "user" | "session/prompt") => Some(i),
            _ => None,
        }).collect();
        let sibling = Recording::read(&recorded(other, "stop")).sessions.remove(0);
        let prompt = sibling.iter().position(|entry| matches!(entry, Entry::ExpectOutbound { label, .. } if matches!(label.as_str(), "user" | "session/prompt"))).unwrap();
        // One session each, then a replacement only for the supplier the person signs in to.
        let sessions = vec![first[..prompts[0]].to_vec(), sibling[..prompt].to_vec(), first[..prompts[2]].to_vec()];
        let native = Native::replay(run::places(&dir.0), &Recording { sessions, files: vec![] });
        assert!(engine.inner().harnesses.suppliers.set(native.clone()).is_ok());
        let before = engine.harness_options(&project, h, None, None).await.unwrap();
        assert!(!before.is_empty());
        let unchanged = engine.harness_options(&project, other, None, None).await.unwrap();
        engine.sign_in(h).await.unwrap();
        assert_eq!(engine.harness_options(&project, other, None, None).await.unwrap(), unchanged);
        assert_eq!(engine.harness_options(&project, h, None, None).await.unwrap(), before);
        native.finish();
        let settings = drive::default_settings(h, &engine);
        let mut events = engine.subscribe();
        let thread = drive::start(h, &engine, &project, text("STUB[greet] Say hello."), &settings).await.unwrap();
        ended(&mut events, TurnState::Completed).await;
        drive::send(&engine, &thread, text("STUB[hold] Take your time."), &settings).await.unwrap();
        holding(&mut events).await;
        let before = engine.read_thread(&thread).await.unwrap();
        assert_eq!(before.turns.last().unwrap().state, TurnState::Running);
        engine.sign_in(h).await.unwrap();
        let after = engine.read_thread(&thread).await.unwrap();
        assert_eq!(after.turns, before.turns);
        engine.interrupt(&thread).await.unwrap();
        ended(&mut events, TurnState::Interrupted).await;
        // The scripted account change requires an explicit session refresh
        // before another conditional start can use the existing conversation.
        let outcome = engine.try_start_turn(&project, &thread, text("Hold this"), settings.sent()).await.unwrap();
        assert_eq!(outcome, TurnAdmission::NeedsPreparation);
        assert!(engine.snapshot().queued.is_none());
        engine.shutdown().await;
        assert_eq!(native.failure(), None);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_in_preserves_a_subagents_pending_request_between_turns() {
    let h = Harness::ClaudeCode;
    let (dir, engine) = crate::testkit::sign_in::install(&[h], "success").await;
    let project = engine.add_project(dir.0.join("project")).await.unwrap().id;
    let mut recording = Recording::read(&crate::testkit::transcript::fixture_of("claude", "subagent_background"));
    // Only the session before the restart. The request must stay on that process.
    recording.sessions.truncate(1);
    let native = Native::replay(run::places(&dir.0), &recording);
    assert!(engine.inner().harnesses.suppliers.set(native.clone()).is_ok());
    let mut events = engine.subscribe();
    let message = text(crate::testkit::claude_subagents_model::BACKGROUND);
    let thread = engine.start_thread(&project, h, message, crate::unset()).await.unwrap();
    ended(&mut events, TurnState::Completed).await;
    wait(&mut events, |event| matches!(event, Event::Pending { .. })).await;
    let pending = engine.snapshot().pending;
    assert_eq!(pending.len(), 1);
    engine.sign_in(h).await.unwrap();
    let view = engine.read_thread(&thread).await.unwrap();
    assert_eq!(view.turns.last().unwrap().state, TurnState::Completed);
    assert_eq!(engine.snapshot().pending, pending);
    engine.answer(&pending[0].id, Answer::Choice { id: "allow".into() }).await.unwrap();
    ended(&mut events, TurnState::Completed).await;
    engine.shutdown().await;
    assert_eq!(native.failure(), None);
    native.finish();
}
