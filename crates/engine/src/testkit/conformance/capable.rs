//! The steps that read what a harness declares and hold the engine to it:
//! each declared action works, each undeclared one is refused before the
//! supplier, and a message sent while a turn runs steers it or waits for it,
//! keeping its sender.

use std::time::Duration;

use super::Runner;
use super::drive::{self, Settings};
use crate::api::*;
use crate::testkit::conformance::scenario::Arrival;

/// The setting each of a harness's options is, by the option's own name.
fn setting(option: &str) -> HarnessSetting {
    match option {
        "model" => HarnessSetting::Model,
        "effort" | "thought_level" => HarnessSetting::Effort,
        "permissionMode" => HarnessSetting::PermissionMode,
        "mode" => HarnessSetting::Mode,
        other => panic!("an option no setting names: {other}"),
    }
}

fn sorted(mut settings: Vec<HarnessSetting>) -> Vec<HarnessSetting> {
    settings.sort_by_key(|s| *s as u8);
    settings.dedup();
    settings
}

/// The thread a scenario's sender stands for.
fn sender(name: &str) -> ThreadId {
    ThreadId(format!("sender-{name}"))
}

/// The messages in a turn, each with the thread it came from.
fn sent(turn: &Turn) -> Vec<(String, Option<MessageFrom>)> {
    turn.items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::UserMessage { text, from, .. } => Some((text.clone(), from.clone())),
            _ => None,
        })
        .collect()
}

impl Runner {
    fn declared_state(&self) -> HarnessState {
        self.engine().snapshot().harnesses.into_iter().find(|h| h.harness == self.harness).expect("the harness is in the snapshot")
    }

    fn declaration(&self) -> HarnessCapabilities {
        self.declared_state().capabilities
    }

    fn settings_now(&self) -> Settings {
        self.settings.clone().unwrap_or_else(|| drive::default_settings(self.harness, self.engine()))
    }

    /// The settings the supplier offers: Codex's in its models and turn settings, the others' as their options.
    async fn offered(&self) -> Vec<HarnessSetting> {
        if self.harness == Harness::Codex {
            let models = self.declared_state().models;
            let mut offered = vec![HarnessSetting::Access];
            offered.extend((!models.is_empty()).then_some(HarnessSetting::Model));
            offered.extend(models.iter().any(|m| m.efforts.len() > 1).then_some(HarnessSetting::Effort));
            return offered;
        }
        let options = self.engine().harness_options(&self.project(), self.harness, None, None).await.expect("the harness offers its options");
        options.iter().map(|o| setting(&o.id)).collect()
    }

    pub(super) async fn declared(&mut self) {
        let declared = self.declaration();
        assert!(declared.offers(HarnessAction::Send), "{:?} declares no send: {declared:?}", self.harness);
        let offered = sorted(self.offered().await);
        assert_eq!(sorted(declared.settings.clone()), offered, "{:?} declares settings it does not offer, or offers some it does not declare", self.harness);
        self.out.keep("declared", &declared);
    }

    /// A message that attaches a file or mentions a thread, as `action` needs.
    fn needing(&self, action: HarnessAction) -> Message {
        let mut message = self.message(&format!("STUB[{}] Look at this.", action.name()), None);
        if action == HarnessAction::Attach {
            let path = self.root.join("project/notes.md");
            std::fs::write(&path, "Notes for the agent.\n").unwrap();
            message.attachments.push(Attachment::File { path });
        } else {
            message.threads.push(ThreadRef { thread: self.thread(), title: Some("This thread".into()) });
        }
        message
    }

    pub(super) async fn tries(&mut self, action: HarnessAction) {
        let (engine, thread) = (self.engine().clone(), self.thread());
        let turns = self.read().await.turns;
        let (first, last) = (turns.first().expect("a turn").id.clone(), turns.last().expect("a turn").id.clone());
        let tried = match action {
            HarnessAction::Attach | HarnessAction::Mention => drive::send(&engine, &thread, self.needing(action), &self.settings_now()).await,
            HarnessAction::Fork => engine.fork(&thread, &first).await.map(|forked| assert!(engine.snapshot().threads.iter().any(|t| t.id == forked && t.forked_from.as_ref() == Some(&thread)), "the fork is not listed")),
            HarnessAction::Rename => engine.rename(&thread, "Renamed".into()).await,
            HarnessAction::Revert => engine.revert(&thread, &last).await,
            HarnessAction::Archive => engine.archive(&thread).await,
            other => panic!("no scenario tries {other:?}"),
        };
        if !self.declaration().offers(action) {
            assert_eq!(tried, Err(EngineError::unsupported(self.harness, action)));
            // A frame sent to the supplier would depart from the recording here or at its end.
            assert_eq!(self.failure(), None, "the refused {action:?} reached the supplier");
            return;
        }
        tried.unwrap_or_else(|e| panic!("{action:?} is declared but failed: {e}"));
        match action {
            HarnessAction::Attach | HarnessAction::Mention => {
                self.ends_completed().await;
            }
            HarnessAction::Rename => self.wait("the new title", |e| matches!(e, Event::Thread { thread: t } if t.id == thread && t.title.as_deref() == Some("Renamed")).then_some(())).await,
            HarnessAction::Revert => assert_eq!(self.read().await.turns.len(), turns.len() - 1, "the last turn was not removed"),
            HarnessAction::Archive => assert!(!engine.snapshot().threads.iter().any(|t| t.id == thread), "the archived thread is still listed"),
            _ => {}
        }
    }

    /// Forks the thread through its first turn: the steps after are the
    /// fork's; where the harness does not declare fork, they are not taken.
    pub(super) async fn forks(&mut self) {
        let (engine, thread) = (self.engine().clone(), self.thread());
        let first = self.read().await.turns.first().expect("a turn").id.clone();
        let forked = engine.fork(&thread, &first).await;
        if !self.declaration().offers(HarnessAction::Fork) {
            assert_eq!(forked, Err(EngineError::unsupported(self.harness, HarnessAction::Fork)));
            assert_eq!(self.failure(), None, "the refused fork reached the supplier");
            self.ended = true;
            return;
        }
        let forked = forked.unwrap_or_else(|e| panic!("fork is declared but failed: {e}"));
        let listed = engine.snapshot().threads.into_iter().find(|t| t.id == forked).expect("the fork is listed");
        assert_eq!(listed.forked_from.as_ref(), Some(&thread));
        self.source = Some(thread);
        self.thread = Some(forked);
    }

    async fn ends_completed(&mut self) -> TurnId {
        let thread = self.thread();
        let (turn, state) = self.wait("the turn's end", |e| match e {
            Event::TurnEnded { thread: t, turn, state } if *t == thread => Some((turn.clone(), state.clone())),
            _ => None,
        }).await;
        assert_eq!(state, TurnState::Completed);
        turn
    }

    pub(super) async fn send_from(&mut self, from: &str, text: &str, report: Option<TurnEnd>) {
        let (engine, thread) = (self.engine().clone(), self.thread());
        engine.send_from(&thread, sender(from), report, self.message(text, None)).await.expect("the message is sent");
    }

    pub(super) fn sender_archived(&self, from: &str) {
        self.engine().sender_archived(&sender(from));
    }

    pub(super) fn receiver_closed(&self) {
        self.engine().receiver_closed(&self.thread());
    }

    pub(super) async fn nothing_arrives(&mut self) {
        let thread = self.thread();
        let arrived = tokio::time::timeout(Duration::from_secs(1), self.wait("a turn", |e| matches!(e, Event::TurnStarted { thread: t, .. } if *t == thread).then_some(()))).await;
        assert!(arrived.is_err(), "a dropped message started a turn");
    }

    /// The messages sent while the turn ran, from the person.
    pub(super) async fn arrives(&mut self, texts: &[String]) {
        let arrivals: Vec<Arrival> = texts.iter().map(|text| Arrival { sender: None, text: text.clone(), report: None }).collect();
        self.arrives_from(&arrivals).await;
    }

    /// The messages sent while the turn ran, which has ended: the person's,
    /// where the harness declares steer, joined that turn; otherwise, and
    /// always for another thread's, each started a turn of its own after it, in
    /// the order sent, marked with its sender, and owing that sender a report
    /// unless it is one.
    pub(super) async fn arrives_from(&mut self, arrivals: &[Arrival]) {
        let steers = self.declaration().offers(HarnessAction::Steer) && arrivals.iter().all(|a| a.sender.is_none());
        let thread = self.thread();
        if !steers {
            // A replay can finish both turns before the first end is read.
            // Exercise that order on every run.
            let mut completed = Vec::with_capacity(arrivals.len());
            for _ in arrivals {
                let started = self.wait("a queued message's turn", |e| match e {
                    Event::TurnStarted { thread: t, turn } if *t == thread => Some(turn.clone()),
                    _ => None,
                }).await;
                let ended = self.ends_completed().await;
                assert_eq!(ended, started);
                completed.push(ended);
            }
            for (arrival, turn) in arrivals.iter().zip(completed) {
                let owed = arrival.sender.as_deref().filter(|_| arrival.report.is_none()).map(sender);
                assert_eq!(self.engine().take_owed_report(&thread, &turn), owed, "the report owed for {:?}", arrival.text);
            }
        }
        let turns = self.read().await.turns;
        let ended = turns.iter().rposition(|t| t.state == TurnState::Interrupted).expect("the turn the messages were sent during");
        let after: Vec<_> = turns[ended + 1..].iter().map(sent).collect();
        if steers {
            // Each was sent as the running turn's steer, which the recording holds; Codex keeps
            // no input a Stop cut off before the model read it.
            assert!(after.is_empty(), "a steered message started a turn of its own: {after:?}");
            return;
        }
        assert!(arrivals.iter().all(|a| !sent(&turns[ended]).iter().any(|(text, _)| *text == a.text)), "a queued message joined the running turn");
        let expected: Vec<_> = arrivals
            .iter()
            .map(|a| vec![(a.text.clone(), a.sender.as_deref().map(|s| MessageFrom { thread: sender(s), title: None, report: a.report }))])
            .collect();
        assert_eq!(after, expected, "each message a turn of its own, in the order sent, with its sender");
        assert!(turns[ended + 1..].iter().all(|t| t.state == TurnState::Completed));
    }
}
