//! Turns: start one with the person's message and settings, steer the one
//! running, interrupt it; the person's answers to what Codex asks; and the
//! file search behind `@` references.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use crate::api::*;
use crate::codex_settings::CodexSettings;
use crate::mapping;
use crate::marker::Mention;
use crate::protocol as p;
use crate::session::Inner;

/// How long a Stop holds the thread for Codex to answer it and end the turn
/// it stopped (Codex answers `turn/interrupt` before it ends the turn, or,
/// in some states, only once it has).
#[cfg(not(any(test, feature = "testkit")))]
const STOP_SETTLE: Duration = Duration::from_secs(10);
#[cfg(any(test, feature = "testkit"))]
const STOP_SETTLE: Duration = Duration::from_millis(1200);

/// One admission at a time per thread: starting a turn, steering it and
/// interrupting it each wait for the one before, so two sends cannot both see
/// an idle thread, and a Stop sent while a turn is starting stops that turn.
/// Each runs as the engine's own task, so a caller that gives up does not end
/// it halfway: the thread stays admitted until Codex has answered.
#[derive(Default)]
pub struct Admission(Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<()>>>>);

impl Admission {
    fn slot(&self, thread: &ThreadId) -> Arc<tokio::sync::Mutex<()>> {
        self.0.lock().unwrap().entry(thread.clone()).or_default().clone()
    }

    async fn admit(&self, thread: &ThreadId) -> tokio::sync::OwnedMutexGuard<()> {
        self.slot(thread).lock_owned().await
    }
}

/// Runs `op` as the engine's own task; the caller only waits for it.
async fn owned<F, T: Send + 'static>(op: F) -> Result<T>
where
    F: Future<Output = Result<T>> + Send + 'static,
{
    tokio::spawn(op).await.unwrap_or_else(|e| Err(EngineError::Invalid { message: format!("the engine's task ended: {e}") }))
}

/// The reply may arrive before the start event or after the end. A
/// conflicting event or an old ID cannot confirm a fresh admission.
fn confirms(answer: &TurnId, before: Option<&TurnId>, active: Option<&TurnId>, ended: Option<&TurnId>) -> bool {
    if answer.0.is_empty() || before == Some(answer) {
        return false;
    }
    match active {
        Some(running) => running == answer,
        None => ended == before || ended == Some(answer),
    }
}

/// How a message is sent to its thread.
pub(crate) enum Sending {
    /// Starts a turn, or steers the one running.
    MaySteer,
    /// A conditional request for an existing thread in this project.
    IfIdle(ProjectId),
    /// Starts the first turn of a thread its assigner's ceiling bounds.
    Bounded(crate::ports::AssignmentCeiling),
}

impl Inner {
    /// Sends a message: starts a turn, or steers the one running.
    pub(crate) async fn send(self: &Arc<Self>, thread: &ThreadId, message: Message, settings: CodexSettings) -> Result<()> {
        self.send_as(thread, message, settings, Sending::MaySteer).await.map(|_| ())
    }

    pub(crate) async fn send_as(self: &Arc<Self>, thread: &ThreadId, message: Message, settings: CodexSettings, sending: Sending) -> Result<Option<TurnId>> {
        let (inner, thread) = (self.clone(), thread.clone());
        owned(async move {
            let _admitted = if matches!(sending, Sending::IfIdle(_)) {
                let Ok(slot) = inner.admission.slot(&thread).try_lock_owned() else { return Ok(None) };
                slot
            } else {
                inner.admission.admit(&thread).await
            };
            inner.send_admitted(&thread, message, settings, sending).await
        })
        .await
    }

    /// Stops the running turn, and holds the thread until Codex has ended it;
    /// a turn still starting is stopped once Codex has started it.
    pub(crate) async fn interrupt(self: &Arc<Self>, thread: &ThreadId) -> Result<()> {
        let (inner, thread) = (self.clone(), thread.clone());
        owned(async move {
            let _admitted = inner.admission.admit(&thread).await;
            inner.interrupt_admitted(&thread).await
        })
        .await
    }

    async fn send_admitted(self: &Arc<Self>, thread: &ThreadId, message: Message, settings: CodexSettings, sending: Sending) -> Result<Option<TurnId>> {
        let may_steer = matches!(sending, Sending::MaySteer);
        let idle_only = matches!(sending, Sending::IfIdle(_));
        let (_work, session) = if idle_only {
            // A normal connection joins a restart after the previous
            // process retires. Claim admission before it can wait there.
            let Some(request) = self.work.try_request() else { return Ok(None) };
            self.store.ready().await;
            // Use the observed connection. A source can end before the
            // recovery loop takes the restart lock. Joining recovery then
            // would deliver this message to a later process.
            let current = self.current.lock().unwrap().clone();
            let session = match current {
                Some(live) if live.client.has_ended() => return Ok(None),
                Some(live) if self.connected.ended().is_some() => live,
                _ => {
                    if self.restarting.try_lock().is_err() {
                        return Ok(None);
                    }
                    self.connect().await?;
                    self.session()?
                }
            };
            (request, session)
        } else {
            (self.work.request().await, self.session()?)
        };
        let entry = self.known_thread(thread)?;
        if entry.subagent.is_some() {
            return Err(EngineError::Invalid { message: "A subagent takes its messages from the agent that started it.".into() });
        }
        let idle = |required: &ProjectId, requested: Option<(&Arc<crate::session::Loaded>, Access)>| {
            self.work.while_idle(&thread.0, || {
                self.store.if_idle(thread, required, entry.last_ended.as_ref(), &session.client, |e| {
                    // A racing turn cannot borrow an unconfirmed increase. A
                    // previous higher ceiling is also uncertain until the reply.
                    let Some((loaded, access)) = requested else { return true };
                    session.on_load(thread, loaded, || {
                        e.access_known &= e.settings.as_ref().is_some_and(|old| old.access.within(access));
                    })
                })
            })
        };
        if let Sending::IfIdle(required) = &sending && !idle(required, None)? {
            return Ok(None);
        }
        let project = self.project(&entry.project)?;
        let workflow = match &message.workflow {
            Some(id) => Some(crate::workflows::pick(id, &self.config.workflow_roots, &project.path)?),
            None => None,
        };
        let input = mapping::message_input(&message, workflow.as_ref(), &self.mentions(&message.threads));

        // A turn a Stop could not settle may have ended unannounced: the send is
        // a start, which Codex takes as a steer if that turn still runs.
        if let Some(turn) = entry.active_turn.filter(|t| may_steer && entry.unsettled.as_ref() != Some(t)) {
            let params = p::TurnSteerParams { thread_id: thread.0.clone(), expected_turn_id: turn.0.clone(), input };
            session.call_value("turn/steer", params).await?;
            return Ok(Some(turn));
        }

        // Another thread's message (it opens with that thread's mark) runs at a saved access the
        // engine has not seen confirmed no higher than Codex resumed the thread at; the person's at their own.
        let super::threads::Load::Ready(resumed) = self.load(&session, thread, idle_only).await? else { return Ok(None) };
        let delivered = chirality_engine_core::assignment::mark::parse(&message.text).is_some();
        let settings = match (delivered && !entry.access_known, resumed.access) {
            (true, Some(at)) => CodexSettings { access: settings.access.at_most(at), ..settings },
            _ => settings,
        };
        // Another application's promotion is noticed before a turn starts.
        self.notice_codex().await;
        // Admission and loading can wait after the thread was adopted.
        if let Sending::Bounded(limit) = &sending
            && let Err(error) = limit.check(Harness::Codex)
        {
            let _ = session.call_value("thread/unsubscribe", json!({ "threadId": thread.0 })).await;
            return Err(error);
        }
        let (approval_policy, sandbox_policy) = match matches!(sending, Sending::Bounded(_)) || self.store.is_bounded(thread) {
            true => crate::codex::access::bounded_policy(settings.access),
            false => mapping::access_policy(settings.access),
        };
        let params = p::TurnStartParams {
            thread_id: thread.0.clone(),
            input,
            model: settings.model.clone(),
            effort: settings.effort.clone().map(|e| e.0),
            approval_policy,
            approvals_reviewer: "user",
            sandbox_policy,
        };
        if let Sending::IfIdle(required) = &sending {
            if !idle(required, Some((&resumed, settings.access)))? {
                return Ok(None);
            }
        } else {
            self.store.update_thread(thread, |e| e.starting = Some(settings.clone()));
        }
        let started: p::TurnResponse = match session.call("turn/start", params).await {
            Ok(started) => started,
            Err(e) => {
                self.store.update_thread(thread, |entry| entry.starting = None);
                return Err(e);
            }
        };
        let turn = TurnId(started.turn.id);
        let confirmed = self.store.update_thread(thread, |e| {
            e.starting = None;
            if idle_only {
                if !confirms(&turn, entry.last_ended.as_ref(), e.active_turn.as_ref(), e.last_ended.as_ref()) {
                    return false;
                }
                if !session.on_load(thread, &resumed, || {
                    if e.last_ended.as_ref() != Some(&turn) {
                        *resumed.awaiting_end.lock().unwrap() = Some(turn.clone());
                    }
                }) {
                    return false;
                }
            }
            e.settings = Some(settings);
            e.access_known = true;
            if idle_only && e.last_ended.as_ref() == Some(&turn) {
                return true;
            }
            e.failed = None;
            if e.active_turn.is_none() && e.last_ended.as_ref() != Some(&turn) {
                e.active_turn = Some(turn.clone());
            }
            true
        });
        if idle_only && confirmed != Some(true) {
            return Err(EngineError::Supplier { harness: Harness::Codex, message: "Codex did not confirm a new turn.".into() });
        }
        Ok(Some(turn))
    }

    async fn interrupt_admitted(&self, thread: &ThreadId) -> Result<()> {
        let _work = self.work.request().await;
        let session = self.session()?;
        let Some(turn) = self.known_thread(thread)?.active_turn else { return Ok(()) };
        // Its tool calls are refused from the Stop on, not from Codex's end of the turn.
        self.plane.end(thread);
        let mut events = self.store.subscribe();
        let running = || self.store.thread(thread).is_some_and(|e| e.active_turn.as_ref() == Some(&turn));
        let stopped = tokio::time::timeout(STOP_SETTLE, async {
            session.call_value("turn/interrupt", json!({ "threadId": thread.0, "turnId": turn.0 })).await?;
            while running() {
                if events.changed().await.is_err() {
                    break;
                }
            }
            Ok(())
        })
        .await;
        stopped.unwrap_or_else(|_| {
            // Codex has not ended the turn, which may still run: it shows as running and can be
            // stopped again, and the thread is let go for the next send.
            self.store.update_thread(thread, |e| {
                if e.active_turn.as_ref() == Some(&turn) {
                    e.unsettled = Some(turn.clone());
                }
            });
            Err(EngineError::Supplier { harness: Harness::Codex, message: "Codex did not stop the turn".into() })
        })
    }

    pub(crate) async fn answer(self: &Arc<Self>, request: &RequestId, answer: Answer) -> Result<()> {
        let pending = self.store.pending(request).ok_or_else(|| EngineError::NotFound { what: format!("request {}", request.0) })?;
        let session = self.session()?;
        if session.generation != pending.generation {
            return Err(EngineError::NotFound { what: format!("request {}", request.0) });
        }
        let (reply, stop) = mapping::reply(&pending.method, &pending.params, &answer)?;
        let gone = || EngineError::NotFound { what: format!("request {}", request.0) };
        let pending = self.store.take_pending(request).ok_or_else(gone)?;
        session.client.respond(pending.rpc_id.clone(), reply).map_err(crate::session::engine_error)?;
        // The turn of the thread that asked, whichever thread the request is shown on; for one the
        // engine has not taken in, the turn Codex named.
        if stop {
            self.plane.end(&pending.asked_by);
            match (self.store.thread(&pending.asked_by), pending.params["turnId"].as_str()) {
                (None, Some(turn)) => {
                    let _work = self.work.request().await;
                    session.call_value("turn/interrupt", json!({ "threadId": pending.asked_by.0, "turnId": turn })).await.map(|_| ())?
                }
                _ => self.interrupt(&pending.asked_by).await?,
            }
        }
        Ok(())
    }

    /// The threads a message mentions, each with its title now (the one it was mentioned with if the
    /// engine has none) and its project's name, as the agent reads them.
    fn mentions(&self, threads: &[ThreadRef]) -> Vec<Mention> {
        let projects = self.store.projects();
        threads
            .iter()
            .map(|r| {
                let entry = self.store.thread(&r.thread);
                let title = entry.as_ref().and_then(|e| e.title.clone()).or_else(|| r.title.clone());
                let project = entry.and_then(|e| projects.iter().find(|p| p.id == e.project).map(|p| p.name.clone()));
                Mention { thread: ThreadRef { thread: r.thread.clone(), title }, project }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_reply_must_be_fresh_and_consistent_with_the_observed_turn() {
        let previous = TurnId("earlier".into());
        let current = TurnId("new".into());
        let other = TurnId("different".into());
        let before = Some(&previous);
        assert!(confirms(&current, before, None, before));
        assert!(confirms(&current, before, Some(&current), before));
        assert!(confirms(&current, before, None, Some(&current)));
        assert!(!confirms(&TurnId(String::new()), before, None, before));
        assert!(!confirms(&previous, before, None, before));
        assert!(!confirms(&current, before, Some(&other), before));
        assert!(!confirms(&current, before, None, Some(&other)));
    }

    #[tokio::test]
    async fn concurrent_claims_share_only_their_threads_slot() {
        let admission = Admission::default();
        let thread = ThreadId("one".into());
        let first = admission.admit(&thread).await;
        assert!(admission.slot(&thread).try_lock_owned().is_err());
        assert!(admission.slot(&ThreadId("other".into())).try_lock_owned().is_ok());
        drop(first);
        assert!(admission.slot(&thread).try_lock_owned().is_ok());
    }
}
