//! A turn's frames to its end, whether the engine began it or Claude Code
//! did, and what Claude Code says between turns: its subagents' frames, and
//! its requests, which reach the person as any other.

use std::sync::Weak;
use std::sync::atomic::Ordering;

use serde_json::json;
use tokio::sync::mpsc;

use super::projection::Projection;
use super::wire::{Between, Frame, TurnFrame};
use super::{Session, permissions};
use crate::harness::output::{Asker, Host};
use crate::harness::{TurnOutput, current_settings, invalid};
use crate::{Result, TurnId, TurnState};

/// How many withdrawals of requests not taken in are remembered.
const WITHDRAWN: usize = 64;

impl Session {
    /// The turn `out` over its frames `rx`, to its end.
    pub(super) async fn run(&self, mut rx: mpsc::Receiver<Result<TurnFrame>>, out: &TurnOutput) -> Result<TurnState> {
        let mut projection = Projection::new(self.subagents.clone());
        loop {
            let frame = rx.recv().await.ok_or_else(|| invalid("Claude Code stopped before completing the turn."))??;
            out.ready().await;
            let TurnFrame::Message(frame) = frame else {
                return Ok(TurnState::Interrupted);
            };
            if let Some(uuid) = cut(&frame) {
                self.cuts.lock().unwrap().insert(out.turn_id().clone(), uuid.to_owned());
            }
            match frame.kind.as_str() {
                "control_request" => {
                    // A subagent's request outlasts the turn that started it: it is its thread's until answered or withdrawn.
                    let asker = if frame.request.get("agent_id").is_some() { Asker::Between(out.host()) } else { Asker::Turn(out.clone()) };
                    if let Err(error) = self.request(frame, asker) {
                        self.conn.close().await;
                        return Err(error);
                    }
                }
                "control_cancel_request" => self.cancel(&frame),
                "system" if matches!(frame.subtype.as_deref(), Some("init" | "status")) => {
                    if frame.subtype.as_deref() == Some("init") && self.awaiting_first_init.swap(false, Ordering::AcqRel) {
                        out.started();
                        if let Some(kept) = &self.kept {
                            kept.store(true, Ordering::Release);
                            out.made();
                        }
                    }
                    self.options.lock().unwrap().observe(&frame);
                }
                "result" => return self.end(frame),
                _ => projection.update(&frame, out, self.catalog_names.as_ref()),
            }
        }
    }

    /// Answers Claude Code's request `frame` once `asker`'s person has, in a
    /// task the session keeps until the answer is sent or Claude Code withdraws
    /// the request; a request ID still pending is refused. An answer that
    /// cannot be sent ends the session.
    fn request(&self, frame: Frame, asker: Asker) -> Result<()> {
        let Some(id) = frame.request_id else { return Ok(()) };
        let mut handlers = self.handlers.lock().unwrap();
        if handlers.contains_key(&id) {
            return Err(invalid("Claude Code reused a pending request ID."));
        }
        // Withdrawn before it was taken in: nothing to ask, nor to answer.
        let mut withdrawn = self.withdrawn.lock().unwrap();
        if let Some(at) = withdrawn.iter().position(|w| *w == id) {
            withdrawn.remove(at);
            return Ok(());
        }
        drop(withdrawn);
        let sender = self.conn.writer.clone();
        let reply_to = id.clone();
        let work = tokio::spawn(async move {
            let result = if frame.request["subtype"] == "can_use_tool" {
                // Refuse an unsupported or withdrawn request at the supplier boundary.
                let answer = permissions::reply(&frame.request, asker).await.unwrap_or_else(|e| json!({"behavior":"deny","message":e.to_string()}));
                Ok(answer)
            } else {
                Err(invalid("Unsupported Claude Code control request."))
            };
            let sent = sender.reply(&reply_to, result).await;
            (reply_to, sent)
        });
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        handlers.insert(id.clone(), (generation, work.abort_handle()));
        let session = self.me.clone();
        tokio::spawn(async move {
            let end = answered(Some(work.await));
            let Some(session) = session.upgrade() else { return };
            session.handlers.lock().unwrap().retain(|key, (at, _)| *key != id || *at != generation);
            if let Some((_, Err(error))) = end {
                session.conn.fail(error).await;
            }
        });
        Ok(())
    }

    /// Claude Code withdrew its request `frame` names, wherever it was asked;
    /// one not taken in yet is not asked when it is.
    fn cancel(&self, frame: &Frame) {
        let Some(id) = &frame.request_id else { return };
        let Some((_, task)) = self.handlers.lock().unwrap().remove(id) else {
            let mut withdrawn = self.withdrawn.lock().unwrap();
            withdrawn.push_back(id.clone());
            // A withdrawal of a request already answered leaves this; the oldest go.
            let excess = withdrawn.len().saturating_sub(WITHDRAWN);
            withdrawn.drain(..excess);
            return;
        };
        task.abort();
    }

    /// A turn Claude Code began by itself, on the thread the engine last sent
    /// through, with that thread's tools admitted while it runs. Begun as the
    /// engine's own turn begins, it runs before that command.
    async fn own_turn(&self, rx: mpsc::Receiver<Result<TurnFrame>>, source: mpsc::WeakSender<Result<TurnFrame>>, after: Option<TurnId>) {
        let Some(thread) = self.conn.thread() else {
            self.conn.published();
            return;
        };
        // Once the preceding result has been told, any running user turn
        // is the command waiting behind this one, even if the wire has
        // already received this turn's result.
        thread.host.told(after.as_ref()).await;
        self.interrupted.store(false, Ordering::Release);
        let mut changes = thread.host.changes();
        let out = loop {
            let begun = thread.host.begin_own().or_else(|_| thread.host.begin_own_beside());
            if let Ok(out) = begun {
                break out;
            }
            // A command ended between the two attempts.
            let Ok(()) = changes.changed().await else { return };
        };
        self.conn.published();
        if let Err(error) = self.conn.own_is(&source, out.turn_id().clone()) {
            drop(rx);
            out.finish(TurnState::Failed { message: error.to_string() }, current_settings(&self.options.lock().unwrap().view()));
            self.conn.fail(error).await;
            return;
        }
        out.started();
        let state = self.run(rx, &out).await.unwrap_or_else(|error| TurnState::Failed { message: error.to_string() });
        out.finish(state, current_settings(&self.options.lock().unwrap().view()));
    }

    /// Something Claude Code said between turns: a subagent's frame, or a request for the person.
    fn between(&self, frame: Frame) {
        match frame.kind.as_str() {
            "control_request" => {
                let host = self.conn.thread().map(|t| t.host);
                match host {
                    Some(host) => {
                        let _ = self.request(frame, Asker::Between(host));
                    }
                    None => {
                        let (sender, id) = (self.conn.writer.clone(), frame.request_id.unwrap_or_default());
                        tokio::spawn(async move { sender.reply(&id, Err(invalid("No active Claude Code turn."))).await });
                    }
                }
            }
            "control_cancel_request" => self.cancel(&frame),
            _ => {
                self.subagents.lock().unwrap().frame(&frame);
            }
        }
    }
}

/// The message `frame` is when it is the agent's own, which a fork through its
/// turn ends with if it is the last; a subagent's message never is, nor one Claude Code made up.
fn cut(frame: &Frame) -> Option<&str> {
    let own = frame.kind == "assistant" && frame.parent_tool_use_id.is_none() && frame.message["model"] != "<synthetic>";
    frame.uuid.as_deref().filter(|_| own)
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

/// What Claude Code says between turns, for as long as the session lasts.
pub(super) async fn between(session: Weak<Session>, mut rx: mpsc::UnboundedReceiver<Between>) {
    while let Some(next) = rx.recv().await {
        let Some(session) = session.upgrade() else { break };
        match next {
            Between::Turn { frames, source, after, published } => {
                session.own_turn(frames, source, after).await;
                let _ = published.send(());
            }
            Between::Frame(frame, after) => {
                // The turn it came after told whole first: a frame Claude Code sends after a result is told after it.
                let host: Option<Host> = session.conn.thread().map(|t| t.host);
                if let Some(host) = host {
                    host.told(after.as_ref()).await;
                }
                let held = frame.occupies_thread();
                session.between(frame);
                if held {
                    session.conn.published();
                }
            }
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
        assert_eq!(cut(&frame(json!({"type":"assistant","uuid":"made","message":{"model":"<synthetic>"}}))), None, "one Claude Code made up");
    }
}
