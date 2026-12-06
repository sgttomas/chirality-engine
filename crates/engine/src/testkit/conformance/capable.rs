//! The steps that read what a harness declares and hold the engine to it:
//! each declared action works, each undeclared one is refused before the
//! supplier, and a message sent while a turn runs steers it or waits for it.

use super::Runner;
use crate::api::*;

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

impl Runner {
    fn declaration(&self) -> HarnessCapabilities {
        self.engine().snapshot().harnesses.into_iter().find(|h| h.harness == self.harness).expect("the harness is in the snapshot").capabilities
    }

    /// The settings the supplier offers: Codex's in its models and turn settings, the others' as their options.
    async fn offered(&self) -> Vec<HarnessSetting> {
        if self.harness == Harness::Codex {
            let models = self.engine().snapshot().models;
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

    pub(super) async fn tries(&mut self, action: HarnessAction) {
        let (engine, thread) = (self.engine().clone(), self.thread());
        let turns = self.read().await.turns;
        let (first, last) = (turns.first().expect("a turn").id.clone(), turns.last().expect("a turn").id.clone());
        let tried = match action {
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
            HarnessAction::Rename => self.wait("the new title", |e| matches!(e, Event::Thread { thread: t } if t.id == thread && t.title.as_deref() == Some("Renamed")).then_some(())).await,
            HarnessAction::Revert => assert_eq!(self.read().await.turns.len(), turns.len() - 1, "the last turn was not removed"),
            HarnessAction::Archive => assert!(!engine.snapshot().threads.iter().any(|t| t.id == thread), "the archived thread is still listed"),
            _ => {}
        }
    }

    pub(super) async fn arrives(&mut self, texts: &[String]) {
        let steers = self.declaration().offers(HarnessAction::Steer);
        let thread = self.thread();
        if !steers {
            for _ in texts {
                self.wait("a queued message's turn", |e| matches!(e, Event::TurnStarted { thread: t, .. } if *t == thread).then_some(())).await;
                let state = self.wait("its end", |e| match e {
                    Event::TurnEnded { thread: t, state, .. } if *t == thread => Some(state.clone()),
                    _ => None,
                }).await;
                assert_eq!(state, TurnState::Completed);
            }
        }
        let turns = self.read().await.turns;
        let sent = |turn: &Turn| -> Vec<String> {
            turn.items
                .iter()
                .filter_map(|i| match &i.body {
                    ItemBody::UserMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let ended = turns.iter().rposition(|t| t.state == TurnState::Interrupted).expect("the turn the messages were sent during");
        let after: Vec<Vec<String>> = turns[ended + 1..].iter().map(sent).collect();
        if steers {
            // Each was sent as the running turn's steer, which the recording holds; Codex keeps
            // no input a Stop cut off before the model read it.
            assert!(after.is_empty(), "a steered message started a turn of its own: {after:?}");
            return;
        }
        assert!(texts.iter().all(|text| !sent(&turns[ended]).contains(text)), "a queued message joined the running turn");
        assert_eq!(after, texts.iter().map(|t| vec![t.clone()]).collect::<Vec<_>>(), "each message a turn of its own, in the order sent");
        assert!(turns[ended + 1..].iter().all(|t| t.state == TurnState::Completed));
    }
}
