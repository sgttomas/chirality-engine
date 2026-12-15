//! Prompt an already prepared session only if its current choices match.
//! Ordinary sends can open a session and change its choices.

use super::adapter::NativeThread;
use super::completion::Completion;
use super::selections::{Opening, shows_bypass};
use super::{Harnesses, Open, Selections, TurnOutput, invalid};
use crate::api::*;

impl Harnesses {
    pub(super) fn try_start(
        &self,
        project: &ProjectId,
        harness: Harness,
        thread: &ThreadId,
        message: Message,
        settings: &Selections,
        input: String,
    ) -> Result<TurnAdmission> {
        let key = self.key(project, harness, Some(thread))?;
        let opening = Opening::for_settings(harness, Some(settings));
        if opening == Opening::FullAccess && self.config.get(harness).tools != ToolPolicy::Standard {
            return Err(invalid("Full access is unavailable in a restricted session."));
        }
        let registry = self.registry.lock().unwrap();
        if registry.closed {
            return Err(invalid("The engine has shut down."));
        }
        self.project(project)?;
        let Some(slot) = registry.slots.get(&key).cloned() else { return Ok(TurnAdmission::NeedsPreparation) };
        let Ok(mut entry) = slot.open.try_lock() else { return Ok(TurnAdmission::NotIdle) };
        let Some(open) = entry.as_mut() else { return Ok(TurnAdmission::NeedsPreparation) };
        if !open.session.alive() {
            return Ok(TurnAdmission::NeedsPreparation);
        }
        if open.live.lock().unwrap().running() || !open.session.can_reopen() {
            return Ok(TurnAdmission::NotIdle);
        }
        if slot.renew_session(open) || opening.reopen(open.session.as_ref()) {
            return Ok(TurnAdmission::NeedsPreparation);
        }

        if self.record(thread)?.status != ThreadStatus::Idle {
            return Ok(TurnAdmission::NotIdle);
        }
        let session = open.session.clone();
        let mut refusal = TurnAdmission::NotIdle;
        let reserved = TurnOutput::try_begin(self.store.clone(), open.live.clone(), self.replies.clone(), thread.clone(), message, |id| {
            // A supplier turn can change the choices as it ends. Compare
            // under the live view lock, immediately before reservation.
            let options = session.options();
            let matches = settings.iter().all(|(key, value)| options.iter().any(|o| o.id == *key && o.current == *value));
            if !matches || (shows_bypass(&options) && (opening != Opening::FullAccess || session.confirmed_options().is_none())) {
                refusal = TurnAdmission::NeedsPreparation;
                return None;
            }
            session.reserve(id, input)
        });
        let Some((out, prompt)) = reserved else { return Ok(refusal) };
        drop(registry);
        let turn = out.turn_id().clone();
        self.seen.record(thread, &open.session);
        open.run(out, project.clone(), prompt)?;
        Ok(TurnAdmission::Accepted { turn })
    }
}

impl Open {
    /// A native turn is admitted before writing its prompt. Its worker owns
    /// completion, including a later write failure or an abandoned caller.
    pub(super) fn run<F>(&mut self, out: TurnOutput, project: ProjectId, prompt: impl FnOnce(TurnOutput) -> F) -> Result<()>
    where
        F: Future<Output = Result<TurnState>> + Send + 'static,
    {
        let mut completion = Completion::new(out.clone(), self.session.clone());
        let caller = NativeThread { host: out.host(), tools: self.tools.clone(), project };
        if let Err(error) = completion.hosted(caller, out.turn_id()) {
            completion.end(Err(error.clone()));
            return Err(error);
        }
        let running = prompt(out);
        self.worker = Some(tokio::spawn(async move { completion.end(running.await) }));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
