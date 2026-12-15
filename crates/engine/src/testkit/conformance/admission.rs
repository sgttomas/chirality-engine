//! A second pass over the unchanged Tested Version recordings. A refused
//! attempt must add no frames to the exchange the ordinary pass expects.
use super::super::{child, observe, recorded, scenario, tested};
use super::{Runner, Settings, Step, Supply, recording};
use crate::testkit::transcript::Entry;
use crate::{Reach, api::*};
use std::path::PathBuf;
use std::time::Duration;
use tokio::time::timeout;

const CHILD: &str = "testkit::conformance::run::admission::isolated_admission";

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn conditional_starts_and_refusals_on_every_recorded_adapter() {
    for name in ["start_and_send", "model_and_settings", "stop", "queued_send", "approval", "question", "restart", "exited"] {
        let mut runs = tokio::task::JoinSet::new();
        for harness in Harness::ALL {
            if matches!(name, "restart" | "exited") && harness == Harness::Codex {
                continue;
            }
            runs.spawn(async move {
                let source = if name == "exited" { "restart" } else { name };
                let path = scenario::folder().join("scenarios").join(format!("{source}.json"));
                let tape = recorded(harness, source);
                let outcome = child::run_on(&[harness], name, &path, &[], Some(&tape), CHILD).await;
                assert!(outcome.passed && outcome.observed.holds(), "{harness:?} {name}: {}\n{}", outcome.observed.summary(), outcome.log);
                eprintln!("conditional {name} passed on {harness:?}");
            });
        }
        runs.join_all().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "the parent starts an isolated process for each recorded exchange"]
async fn isolated_admission() {
    let Some(root) = std::env::var_os("CHIRALITY_CONFORMANCE_CHILD").map(PathBuf::from) else { return };
    std::fs::write(root.join("out/pid"), std::process::id().to_string()).unwrap();
    observe::read_controls(&root);
    let harness = child::harness_from_env();
    let name = std::env::var("CHIRALITY_CONFORMANCE_NAME").unwrap();
    let scenario = scenario::read(&root.join("scenario.json"));
    assert_eq!(recording(&root).version().as_deref(), Some(tested(harness)));
    let mut runner = Runner::new(harness, &root, None).await;
    let idle = matches!(name.as_str(), "start_and_send" | "model_and_settings" | "stop" | "restart" | "exited");
    let last = scenario.steps.iter().rposition(|s| matches!(s, Step::Send { .. }));
    let (mut accepted, mut refused) = (0, 0);
    for (index, step) in scenario.steps.iter().enumerate() {
        if matches!(step, Step::Restart) {
            if name == "restart" {
                runner.step(step).await;
            } else {
                recording(&root).restore(&runner.places, 1);
            }
            runner.prepare_after_refusal(name == "exited").await;
            continue;
        }
        if matches!(step, Step::Allow | Step::Answer(_) | Step::Stop) {
            runner.attempt(None).await;
            refused += 1;
        }
        if let Step::Send { text } = step
            && idle
            && Some(index) == last
        {
            runner.attempt(Some(text)).await;
            accepted += 1;
        } else {
            timeout(Duration::from_secs(30), runner.step(step)).await.expect("the original exchange continues");
        }
    }
    assert_eq!(accepted, usize::from(idle));
    assert_eq!(refused, usize::from(matches!(name.as_str(), "stop" | "queued_send" | "approval" | "question")));
    runner.finish(&name).await;
}

impl Runner {
    async fn prepare_after_refusal(&self, exited: bool) {
        let (engine, project, thread) = (self.engine(), self.project(), self.thread());
        let Supply::Native(supply) = &self.supply else { unreachable!() };
        let hub = &engine.inner().harnesses;
        let slot = hub.session_slot(&hub.session_key(&project, self.harness, Some(&thread)).unwrap()).unwrap();
        if exited {
            let session = slot.open().lock().await.as_ref().unwrap().session.clone();
            session.close().await;
            session.exited().await;
            assert!(!session.alive());
        } else {
            assert!(slot.open().lock().await.is_none());
        }
        let summary = || engine.snapshot().threads.into_iter().find(|t| t.id == thread).unwrap();
        let before = summary();
        assert_eq!(before.status, ThreadStatus::Idle);
        assert_eq!(supply.remaining(), 1);
        let input = self.message("Do not open the session.", None);
        let result = engine.try_start_turn(&project, &thread, input, self.settings.as_ref().unwrap().sent()).await.unwrap();
        assert_eq!(result, TurnAdmission::NeedsPreparation);
        assert_eq!(summary(), before);
        assert!(engine.snapshot().queued.is_none());
        assert_eq!(supply.remaining(), 1, "an attempt launched the supplier");
        assert!(supply.failure().is_none());
        engine.harness_options(&project, self.harness, Some(&thread), None).await.unwrap();
        assert_eq!(supply.remaining(), 0, "explicit preparation did not open the session");
    }

    async fn attempt(&self, text: Option<&str>) {
        let (engine, project, thread) = (self.engine(), self.project(), self.thread());
        let before = engine.snapshot();
        let settings = match self.settings.as_ref().unwrap() {
            Settings::Codex(settings) | Settings::Native(settings) => settings.clone(),
        };
        let input = self.message(text.unwrap_or("Keep this request with the host."), None);
        let mut events = engine.subscribe();
        let attempt = engine.try_start_turn(&project, &thread, input, settings);
        let result = timeout(Duration::from_secs(5), attempt).await.expect("admission must not wait for a busy turn").unwrap();
        assert_eq!(engine.snapshot().queued, before.queued);
        if text.is_none() {
            assert_eq!(result, TurnAdmission::NotIdle);
            assert!(!std::iter::from_fn(|| events.try_recv().ok()).any(|n| matches!(n.event, Event::Queued { .. } | Event::Dequeued { .. })));
            return;
        }
        let TurnAdmission::Accepted { turn } = result else { panic!("idle attempt: {result:?}") };
        let mut started = vec![];
        loop {
            match timeout(Duration::from_secs(15), events.recv()).await.unwrap().unwrap().event {
                Event::TurnStarted { thread: id, turn: actual } => started.push((id, actual)),
                Event::TurnEnded { thread: id, turn: actual, .. } => {
                    assert_eq!((&id, &actual), (&thread, &turn));
                    break;
                }
                Event::Queued { .. } | Event::Dequeued { .. } => panic!("a conditional message was queued"),
                _ => {}
            }
        }
        assert_eq!(started, [(thread.clone(), turn.clone())]);
        if self.harness == Harness::Codex {
            let tape = recording(&self.root);
            let id = tape
                .sessions
                .iter()
                .flatten()
                .filter_map(|entry| match entry {
                    Entry::EmitInbound { label, frame } if label == "turn/start" => frame["result"]["turn"]["id"].as_str(),
                    _ => None,
                })
                .next_back()
                .unwrap();
            assert_eq!(turn.0, id);
        } else {
            let hub = &engine.inner().harnesses;
            let slot = hub.session_slot(&hub.session_key(&project, self.harness, Some(&thread)).unwrap()).unwrap();
            let entry = slot.open().lock().await;
            let view = entry.as_ref().unwrap().live.lock().unwrap();
            assert_eq!(&view.turns.last().unwrap().id, &turn);
        }
    }
}
