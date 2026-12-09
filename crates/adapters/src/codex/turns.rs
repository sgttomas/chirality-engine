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
use crate::marker::{Marker, Mention};
use crate::protocol as p;
use crate::session::Inner;
use crate::codex_store::ThreadEntry;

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
    async fn admit(&self, thread: &ThreadId) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = self.0.lock().unwrap().entry(thread.clone()).or_default().clone();
        lock.lock_owned().await
    }
}

/// What became of a start with another thread's message.
#[derive(Debug)]
pub(crate) enum Start {
    Started,
    /// A turn runs there.
    Busy,
    /// The turn's preparation declined to start it.
    Dropped,
}

/// A start with another thread's message that failed.
#[derive(Debug)]
pub(crate) struct NotStarted {
    pub error: EngineError,
    /// Set when `turn/start` went to Codex, which may have taken it.
    pub sent: Option<Sent>,
}

/// A `turn/start` sent: the thread's latest turn before it, if it had one.
#[derive(Clone, Debug)]
pub(crate) struct Sent {
    pub after: Option<TurnId>,
}

/// A turn prepared under a thread's admission lock, ready to send to Codex.
pub(crate) struct PreparedTurn {
    pub message: Message,
    pub settings: CodexSettings,
    pub from: Option<Marker>,
    /// The thread's latest turn before `turn/start`, carried back in [`NotStarted::sent`] on failure.
    pub after: Option<TurnId>,
}

/// Runs `op` as the engine's own task; the caller only waits for it.
async fn owned<F>(op: F) -> Result<()>
where
    F: Future<Output = Result<()>> + Send + 'static,
{
    tokio::spawn(op).await.unwrap_or_else(|e| Err(EngineError::Invalid { message: format!("the engine's task ended: {e}") }))
}

/// How a message is sent to its thread.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Sending {
    /// Starts a turn, or steers the one running.
    MaySteer,
    /// Starts a turn only.
    Start,
    /// Starts the first turn of a thread its assigner's ceiling bounds.
    Bounded,
}

impl Inner {
    /// Sends a message: starts a turn, or steers the one running.
    pub(crate) async fn send(self: &Arc<Self>, thread: &ThreadId, message: Message, settings: CodexSettings) -> Result<()> {
        self.send_from(thread, message, settings, None, Sending::MaySteer).await
    }

    /// Sends a message, marked as from another thread when `from` is set.
    pub(crate) async fn send_from(self: &Arc<Self>, thread: &ThreadId, message: Message, settings: CodexSettings, from: Option<Marker>, sending: Sending) -> Result<()> {
        let (inner, thread) = (self.clone(), thread.clone());
        owned(async move {
            let _admitted = inner.admission.admit(&thread).await;
            inner.send_admitted(&thread, message, settings, from.as_ref(), sending, &mut false).await
        })
        .await
    }

    /// Starts a turn on `thread` if the engine has seen no turn run there since
    /// the last ended (never steering). `prepare` runs under the thread's
    /// admission lock once it is confirmed idle: `Ok(None)` drops the start;
    /// `Ok(Some(turn))` sends `turn/start`.
    pub(crate) async fn start_if_idle<F, Fut>(self: &Arc<Self>, thread: &ThreadId, prepare: F) -> std::result::Result<Start, NotStarted>
    where
        F: FnOnce(Arc<Self>, ThreadEntry) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Option<PreparedTurn>>> + Send + 'static,
    {
        let (inner, thread) = (self.clone(), thread.clone());
        let (tx, rx) = tokio::sync::oneshot::channel();
        let ran = owned(async move {
            let _admitted = inner.admission.admit(&thread).await;
            let _ = tx.send(inner.start_admitted(&thread, prepare).await);
            Ok(())
        })
        .await;
        rx.await.unwrap_or_else(|_| Err(NotStarted { error: ran.err().unwrap_or(EngineError::Invalid { message: "the engine's task ended".into() }), sent: None }))
    }

    async fn start_admitted<F, Fut>(self: &Arc<Self>, thread: &ThreadId, prepare: F) -> std::result::Result<Start, NotStarted>
    where
        F: FnOnce(Arc<Self>, ThreadEntry) -> Fut,
        Fut: Future<Output = Result<Option<PreparedTurn>>>,
    {
        let unsent = |error| NotStarted { error, sent: None };
        let entry = self.known_thread(thread).map_err(unsent)?;
        if !crate::codex_store::is_idle(&entry) {
            return Ok(Start::Busy);
        }
        let Some(prepared) = prepare(self.clone(), entry).await.map_err(unsent)? else {
            return Ok(Start::Dropped);
        };
        let mut sent = false;
        match self.send_admitted(thread, prepared.message, prepared.settings, prepared.from.as_ref(), Sending::Start, &mut sent).await {
            Ok(()) => Ok(Start::Started),
            Err(error) => Err(NotStarted { error, sent: sent.then_some(Sent { after: prepared.after }) }),
        }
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

    /// `sent` is set once `turn/start` goes to Codex.
    async fn send_admitted(self: &Arc<Self>, thread: &ThreadId, message: Message, settings: CodexSettings, from: Option<&Marker>, sending: Sending, sent: &mut bool) -> Result<()> {
        let may_steer = sending == Sending::MaySteer;
        // Counted as Codex work until Codex answers; waits while Codex moves to another version.
        let _work = self.work.request().await;
        let session = self.session()?;
        let entry = self.known_thread(thread)?;
        if entry.subagent.is_some() {
            return Err(EngineError::Invalid { message: "A subagent takes its messages from the agent that started it.".into() });
        }
        let project = self.project(&entry.project)?;
        let workflow = match &message.workflow {
            Some(id) => Some(crate::workflows::pick(id, &self.config.workflow_roots, &project.path)?),
            None => None,
        };
        let input = mapping::message_input(&message, workflow.as_ref(), from, &self.mentions(&message.threads));

        // A turn a Stop could not settle may have ended unannounced: the send is
        // a start, which Codex takes as a steer if that turn still runs.
        if let Some(turn) = entry.active_turn.filter(|t| may_steer && entry.unsettled.as_ref() != Some(t)) {
            let params = p::TurnSteerParams { thread_id: thread.0.clone(), expected_turn_id: turn.0, input };
            session.call_value("turn/steer", params).await?;
            return Ok(());
        }

        self.ensure_loaded(&session, thread).await?;
        // Another application's promotion is noticed before a turn starts.
        self.notice_codex().await;
        let (approval_policy, sandbox_policy) = match sending {
            Sending::Bounded => crate::codex::access::bounded_policy(settings.access),
            _ => mapping::access_policy(settings.access),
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
        // The summary shows the turn's settings from before Codex hears of it, so
        // every summary the turn causes has them; they are kept only once Codex
        // has taken the turn.
        self.store.update_thread(thread, |e| e.starting = Some(settings));
        *sent = true;
        // A turn started with another thread's message (not a report) reports back to it.
        let reports = from.filter(|m| m.report.is_none());
        if let Some(sender) = reports {
            self.hooks.turn_starting(thread, &sender.from);
        }
        let started: p::TurnResponse = match session.call("turn/start", params).await {
            Ok(started) => started,
            Err(e) => {
                if reports.is_some() {
                    self.hooks.turn_started(thread, None);
                }
                self.store.update_thread(thread, |entry| entry.starting = None);
                return Err(e);
            }
        };
        let turn = TurnId(started.turn.id);
        if reports.is_some() {
            // Unless Codex has told of the turn's end already.
            let ended = self.store.thread(thread).is_some_and(|e| e.last_ended.as_ref() == Some(&turn));
            self.hooks.turn_started(thread, (!ended).then_some(&turn));
        }
        self.store.update_thread(thread, |e| {
            if let Some(settings) = e.starting.take() {
                e.settings = Some(settings);
                e.access_known = true;
            }
            e.failed = None;
            if e.active_turn.is_none() && e.last_ended.as_ref() != Some(&turn) {
                e.active_turn = Some(turn);
            }
        });
        Ok(())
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
