//! A scratchpad asks about a particular ordered pair of accounts. The
//! person may change the visible copy while an earlier request is running.
use std::sync::{Arc, Mutex};

use crate::{Engine, Message, ProjectId, Result, ThreadId, ToolCall, TurnAdmission, TurnId, TurnSettings};

#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub accounts: [&'static str; 2],
    pub revision: u32,
}

#[derive(Clone)]
pub struct Choice {
    pub project: ProjectId,
    pub thread: ThreadId,
    pub copy: Copy,
    pub reference: &'static str,
}

pub struct Pad {
    pub visible: Copy,
    pub allowed: bool,
    pub sent: Vec<(TurnId, Choice)>,
    pub reads: Vec<Copy>,
}

#[derive(Debug, PartialEq)]
pub enum Attempt {
    Declined,
    Held,
    Sent(TurnId),
}

impl Pad {
    pub async fn ask(
        pad: &Arc<Mutex<Self>>,
        engine: &Engine,
        choice: &Choice,
        destination: (&ProjectId, &ThreadId),
        settings: TurnSettings,
    ) -> Result<Attempt> {
        {
            let pad = pad.lock().unwrap();
            if !pad.allowed || (&choice.project, &choice.thread) != destination || pad.visible != choice.copy {
                return Ok(Attempt::Declined);
            }
        }
        let text = format!("What changed?\nReference {}", choice.reference);
        let message = Message { text, attachments: vec![], workflow: None, threads: vec![] };
        let TurnAdmission::Accepted { turn } = engine.try_start_turn(&choice.project, &choice.thread, message, settings).await? else {
            return Ok(Attempt::Held);
        };
        pad.lock().unwrap().sent.push((turn.clone(), choice.clone()));
        Ok(Attempt::Sent(turn))
    }

    pub fn inspect(&mut self, call: &ToolCall) -> Option<String> {
        let (_, choice) = self.sent.iter().find(|(turn, c)| *turn == call.turn && c.project == call.project && c.thread == call.thread)?;
        if !self.allowed || call.arguments_json().ok()?["reference"] != choice.reference {
            return None;
        }
        self.reads.push(choice.copy.clone());
        let [a, b] = choice.copy.accounts;
        Some(format!("{a} then {b} (copy {})", choice.copy.revision))
    }
}
