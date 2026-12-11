//! A turn's frames to its end, whether the engine began it or Claude Code
//! did, and what Claude Code says between turns: its subagents' frames, and
//! its requests, which reach the person as any other.

use std::collections::HashMap;
use std::sync::Weak;
use std::sync::atomic::Ordering;

use serde_json::json;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

use super::projection::Projection;
use super::wire::{Between, Frame, TurnFrame};
use super::{Session, permissions};
use crate::harness::output::Asker;
use crate::harness::{TurnOutput, current_settings, invalid};
use crate::{Result, TurnState};

type Requests = JoinSet<(String, Result<()>)>;

impl Session {
    /// The turn `out` over its frames `rx`, to its end.
    pub(super) async fn run(&self, mut rx: mpsc::Receiver<Result<TurnFrame>>, out: &TurnOutput) -> Result<TurnState> {
        let mut projection = Projection::new(self.subagents.clone());
        let mut requests = Requests::new();
        let mut handlers = HashMap::<String, AbortHandle>::new();
        loop {
            let frame = tokio::select! {
                frame = rx.recv() => frame.ok_or_else(|| invalid("Claude Code stopped before completing the turn."))??,
                reply = requests.join_next(), if !requests.is_empty() => {
                    let Some((id, sent)) = answered(reply) else { continue };
                    handlers.remove(&id);
                    if let Err(error) = sent {
                        self.conn.close().await;
                        return Err(error);
                    }
                    continue;
                }
            };
            out.ready().await;
            let TurnFrame::Message(frame) = frame else {
                return Ok(TurnState::Interrupted);
            };
            if let Some(uuid) = cut(&frame) {
                self.cuts.lock().unwrap().insert(out.turn_id().clone(), uuid.to_owned());
            }
            match frame.kind.as_str() {
                "control_request" => {
                    if let Err(error) = self.request(frame, Asker::Turn(out.clone()), &mut requests, &mut handlers) {
                        self.conn.close().await;
                        return Err(error);
                    }
                }
                "control_cancel_request" => cancel(&frame, &mut handlers),
                "system" if matches!(frame.subtype.as_deref(), Some("init" | "status")) => {
                    if frame.subtype.as_deref() == Some("init") && self.awaiting_first_init.swap(false, Ordering::AcqRel) {
                        out.started();
                        if let Some(kept) = &self.kept {
                            kept.store(true, Ordering::Release);
                        }
                    }
                    self.options.lock().unwrap().observe(&frame);
                }
                "result" => return self.end(frame),
                _ => projection.update(&frame, out, self.catalog_names.as_ref()),
            }
        }
    }

    /// Answers Claude Code's request `frame` once `asker`'s person has; a request ID still pending is refused.
    fn request(&self, frame: Frame, asker: Asker, requests: &mut Requests, handlers: &mut HashMap<String, AbortHandle>) -> Result<()> {
        let Some(id) = frame.request_id else { return Ok(()) };
        if handlers.contains_key(&id) {
            return Err(invalid("Claude Code reused a pending request ID."));
        }
        let sender = self.conn.writer.clone();
        let key = id.clone();
        let task = requests.spawn(async move {
            let result = if frame.request["subtype"] == "can_use_tool" {
                // Refuse an unsupported or withdrawn request at the supplier boundary.
                let answer = permissions::reply(&frame.request, asker).await.unwrap_or_else(|e| json!({"behavior":"deny","message":e.to_string()}));
                Ok(answer)
            } else {
                Err(invalid("Unsupported Claude Code control request."))
            };
            let sent = sender.reply(&id, result).await;
            (id, sent)
        });
        handlers.insert(key, task);
        Ok(())
    }

    /// A turn Claude Code began by itself, on the thread the engine last sent
    /// through, with that thread's tools admitted while it runs.
    async fn own_turn(&self, rx: mpsc::Receiver<Result<TurnFrame>>) {
        let Some(thread) = self.thread.lock().unwrap().clone() else { return };
        let Ok(out) = thread.host.begin_own() else { return };
        out.started();
        let lease = thread.tools.as_ref().and_then(|tools| tools.begin(thread.host.thread().clone(), out.turn_id().clone(), thread.project.clone()).ok());
        let state = self.run(rx, &out).await.unwrap_or_else(|error| TurnState::Failed { message: error.to_string() });
        drop(lease);
        out.finish(state, current_settings(&self.options.lock().unwrap().view()));
    }

    /// Something Claude Code said between turns: a subagent's frame, or a request for the person.
    fn between(&self, frame: Frame, requests: &mut Requests, handlers: &mut HashMap<String, AbortHandle>) {
        match frame.kind.as_str() {
            "control_request" => {
                let host = self.thread.lock().unwrap().as_ref().map(|t| t.host.clone());
                match host {
                    Some(host) => {
                        let _ = self.request(frame, Asker::Between(host), requests, handlers);
                    }
                    None => {
                        let (sender, id) = (self.conn.writer.clone(), frame.request_id.unwrap_or_default());
                        requests.spawn(async move { (id.clone(), sender.reply(&id, Err(invalid("No active Claude Code turn."))).await) });
                    }
                }
            }
            "control_cancel_request" => cancel(&frame, handlers),
            _ => {
                self.subagents.lock().unwrap().frame(&frame);
            }
        }
    }
}

/// The message `frame` is when it is the agent's own, which a fork through its
/// turn ends with if it is the last; a subagent's message never is.
fn cut(frame: &Frame) -> Option<&str> {
    frame.uuid.as_deref().filter(|_| frame.kind == "assistant" && frame.parent_tool_use_id.is_none())
}

/// A request handler's end: its request's id and whether its answer was sent.
/// One withdrawn has none; one that panicked answered nothing, so its session cannot go on.
fn answered(end: Option<std::result::Result<(String, Result<()>), tokio::task::JoinError>>) -> Option<(String, Result<()>)> {
    match end? {
        Ok(done) => Some(done),
        Err(error) if error.is_cancelled() => None,
        Err(_) => Some((String::new(), Err(invalid("Could not answer the Claude Code request.")))),
    }
}

fn cancel(frame: &Frame, handlers: &mut HashMap<String, AbortHandle>) {
    if let Some(id) = &frame.request_id
        && let Some(task) = handlers.remove(id)
    {
        task.abort();
    }
}

/// What Claude Code says between turns, for as long as the session lasts.
pub(super) async fn between(session: Weak<Session>, mut rx: mpsc::UnboundedReceiver<Between>) {
    let mut requests = Requests::new();
    let mut handlers = HashMap::new();
    loop {
        let next = tokio::select! {
            next = rx.recv() => next,
            done = requests.join_next(), if !requests.is_empty() => {
                if let Some((id, _)) = answered(done) {
                    handlers.remove(&id);
                }
                continue;
            }
        };
        let (Some(next), Some(session)) = (next, session.upgrade()) else { break };
        // The turn before told whole first: a frame Claude Code sends after its result is told after it.
        let host = session.thread.lock().unwrap().as_ref().map(|t| t.host.clone());
        if let Some(host) = host {
            host.idle().await;
        }
        match next {
            Between::Turn(turn) => session.own_turn(turn).await,
            Between::Frame(frame) => session.between(frame, &mut requests, &mut handlers),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_handler_withdrawn_answered_nothing_and_one_that_panicked_ends_its_session() {
        let withdrawn = tokio::spawn(std::future::pending::<(String, Result<()>)>());
        withdrawn.abort();
        assert!(answered(Some(withdrawn.await)).is_none());
        let panicked = tokio::spawn(async { panic!("a handler failed") }).await;
        let (_, sent) = answered(Some(panicked.map(|()| (String::new(), Ok(()))))).unwrap();
        assert_eq!(sent, Err(invalid("Could not answer the Claude Code request.")));
        assert_eq!(answered(Some(Ok(("r".into(), Ok(()))))), Some(("r".into(), Ok(()))));
        assert!(answered(None).is_none());
    }

    #[test]
    fn only_the_agents_own_message_is_where_a_fork_is_cut() {
        let frame = |value: serde_json::Value| serde_json::from_value::<Frame>(value).unwrap();
        assert_eq!(cut(&frame(json!({"type":"assistant","uuid":"own","message":{}}))), Some("own"));
        assert_eq!(cut(&frame(json!({"type":"assistant","uuid":"sub","parent_tool_use_id":"toolu_agent","message":{}}))), None, "a subagent's message");
        assert_eq!(cut(&frame(json!({"type":"user","uuid":"result","message":{}}))), None);
    }
}
