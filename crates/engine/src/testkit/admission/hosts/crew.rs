//! A planner can retire an arrangement while another participant is
//! returning an answer. Older replies still belong to their original use.
use crate::{Engine, Event, ItemBody, Message, ProjectId, Result, ThreadId, ToolCall, TurnAdmission, TurnId, TurnSettings};

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub project: ProjectId,
    pub thread: ThreadId,
    pub number: u32,
    pub revision: u32,
    pub audience: &'static str,
}

#[derive(Default)]
pub struct Planner {
    pub revision: u32,
    pub held: Vec<Offer>,
    pub sent: Vec<(TurnId, Offer)>,
    pub reads: Vec<u32>,
    pub replies: Vec<(u32, u32, String)>,
}

impl Planner {
    pub async fn dispatch(&mut self, engine: &Engine, settings: TurnSettings) -> Result<Option<TurnId>> {
        let Some(offer) = self.held.first().filter(|o| o.revision == self.revision) else { return Ok(None) };
        let text = format!("When can the crew be held?\nReference {}", offer.number);
        let message = Message { text, attachments: vec![], workflow: None, threads: vec![] };
        let TurnAdmission::Accepted { turn } = engine.try_start_turn(&offer.project, &offer.thread, message, settings).await? else {
            return Ok(None);
        };
        self.sent.push((turn.clone(), self.held.remove(0)));
        Ok(Some(turn))
    }

    pub fn withdraw(&mut self) {
        self.revision += 1;
        self.held.clear();
    }

    pub fn respond(&mut self, call: &ToolCall) -> Option<String> {
        let (_, sent) = self.sent.iter().find(|(turn, o)| *turn == call.turn && o.thread == call.thread && o.project == call.project)?;
        let reference = sent.number.to_string();
        if sent.revision != self.revision || call.arguments_json().ok()?["reference"].as_str()? != reference {
            return None;
        }
        self.reads.push(sent.number);
        Some(format!("{} · crew held", sent.audience))
    }

    pub fn hear(&mut self, event: &Event) {
        let Event::Item { thread, turn, item } = event else { return };
        let ItemBody::AgentMessage { text, .. } = &item.body else { return };
        if item.done
            && let Some((_, offer)) = self.sent.iter().find(|(id, o)| id == turn && &o.thread == thread)
        {
            self.replies.push((offer.number, offer.revision, text.clone()));
        }
    }
}
