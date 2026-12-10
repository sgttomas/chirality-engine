//! Translate a supplier's turn into the shared event stream and the open thread view.

#![deny(clippy::await_holding_lock)]
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

use super::invalid;
use crate::api::*;
use super::native_store::NativeStore;
use crate::sink::StreamEvent;
use chirality_engine_core::now;

static NEXT: AtomicU64 = AtomicU64::new(1);
pub fn next_id(prefix: &str) -> String {
    format!("{prefix}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

type Reply = (ThreadId, Request, oneshot::Sender<Answer>);

#[derive(Default)]
pub struct Replies(Mutex<HashMap<RequestId, Reply>>);

impl Replies {
    pub fn answer(&self, id: &RequestId, answer: Answer) -> Result<()> {
        let mut replies = self.0.lock().unwrap();
        let (_, request, _) = replies.get(id).ok_or_else(|| invalid("This request has ended."))?;
        let fits = match (request, &answer) {
            (Request::Form { fields, .. }, Answer::Form { values }) => valid_form(fields, values),
            (Request::Form { .. }, Answer::Decline | Answer::Cancel) => true,
            (Request::Choice { options, .. }, Answer::Choice { id }) => options.iter().any(|o| &o.id == id),
            (Request::Question { questions }, Answer::Answers { answers }) => {
                questions.len() == answers.len()
                    && questions
                        .iter()
                        .all(|q| answers.iter().any(|(id, text)| *id == q.id && (q.free_text || q.options.contains(text))))
            }
            (Request::Question { .. }, Answer::Decline | Answer::Cancel) => true,
            _ => false,
        };
        if !fits {
            return Err(invalid("That answer does not fit this request."));
        }
        let (_, _, tx) = replies.remove(id).unwrap();
        tx.send(answer).map_err(|_| invalid("This request has ended."))
    }
}

fn offered_ids(choices: &[HarnessChoice], ids: &[String]) -> bool {
    ids.iter().collect::<HashSet<_>>().len() == ids.len() && ids.iter().all(|id| choices.iter().any(|choice| &choice.id == id))
}

pub fn valid_form(fields: &[FormField], values: &BTreeMap<String, FormValue>) -> bool {
    if values.keys().any(|key| !fields.iter().any(|f| &f.id == key)) {
        return false;
    }
    fields.iter().all(|field| {
        let Some(value) = values.get(&field.id) else { return !field.required };
        match (&field.input, value) {
            (FormInput::Text, FormValue::Text { .. }) => true,
            (FormInput::One { choices } | FormInput::OneOrText { choices }, FormValue::One { id }) => choices.iter().any(|choice| &choice.id == id),
            (FormInput::Many { choices, min, max }, FormValue::Many { ids }) => {
                ids.len() >= *min as usize && max.is_none_or(|limit| ids.len() <= limit as usize) && offered_ids(choices, ids)
            }
            (FormInput::OneOrText { .. } | FormInput::ManyOrText { .. }, FormValue::Text { value }) => !value.trim().is_empty(),
            (FormInput::ManyOrText { choices }, FormValue::Many { ids }) => !ids.is_empty() && offered_ids(choices, ids),
            (FormInput::ManyOrText { choices }, FormValue::ManyWithText { ids, text }) => {
                !ids.is_empty() && !text.trim().is_empty() && offered_ids(choices, ids)
            }
            (FormInput::Boolean, FormValue::Boolean { .. }) => true,
            (FormInput::Number { integer, min, max }, FormValue::Number { value }) => crate::elicitation::number(value).is_some_and(|n| {
                let at = n.as_f64().unwrap_or(f64::NAN);
                (!integer || !n.is_f64()) && min.is_none_or(|min| at >= min) && max.is_none_or(|max| at <= max)
            }),
            _ => false,
        }
    })
}

pub struct Live {
    pub turns: Vec<Turn>,
    pub ready: tokio::sync::watch::Sender<bool>,
}

impl Live {
    pub fn running(&self) -> bool {
        self.turns.last().is_some_and(|t| t.state == TurnState::Running)
    }
}

#[derive(Clone)]
pub struct TurnOutput {
    store: Arc<NativeStore>,
    live: Arc<Mutex<Live>>,
    replies: Arc<Replies>,
    thread: ThreadId,
    turn: TurnId,
}

impl TurnOutput {
    pub fn turn_id(&self) -> &TurnId {
        &self.turn
    }

    /// Waits while the core holds a full queue of changes: a supplier's next
    /// frame is taken in once there is room for what it says.
    pub async fn ready(&self) {
        self.store.ready(crate::ports::owner(&self.thread)).await
    }

    pub fn begin(store: Arc<NativeStore>, live: Arc<Mutex<Live>>, replies: Arc<Replies>, thread: ThreadId, message: Message) -> Result<Self> {
        let mut view = live.lock().unwrap();
        if view.running() {
            return Err(invalid("A turn is already running."));
        }
        // A resumed history may use different turn identifiers or have come from a prior engine.
        let turn = loop {
            let candidate = TurnId(next_id("turn"));
            if !view.turns.iter().any(|t| t.id == candidate) {
                break candidate;
            }
        };
        let item = Item {
            id: ItemId(next_id("user")),
            done: true,
            body: ItemBody::UserMessage {
                text: message.text,
                attachments: message.attachments,
                workflow: message.workflow,
                threads: message.threads,
                from: None,
            },
        };
        view.ready.send_replace(false);
        view.turns.push(Turn {
            id: turn.clone(),
            items: vec![item.clone()],
            state: TurnState::Running,
        });
        store.change_native(&thread, |t| {
            t.status = ThreadStatus::Working;
            t.updated_at = now();
        });
        store.emit(StreamEvent::TurnStarted {
            thread: thread.clone(),
            turn: turn.clone(),
        });
        store.emit(StreamEvent::Item {
            thread: thread.clone(),
            turn: turn.clone(),
            item,
        });
        drop(view);
        Ok(Self {
            store,
            live,
            replies,
            thread,
            turn,
        })
    }

    fn current<'a>(&self, view: &'a mut Live) -> Option<&'a mut Turn> {
        view.turns.last_mut().filter(|t| t.id == self.turn && t.state == TurnState::Running)
    }

    /// Called by a supplier after its prompt has gone to the runtime; a Stop can now target it.
    pub fn started(&self) {
        let mut live = self.live.lock().unwrap();
        if self.current(&mut live).is_some() {
            live.ready.send_replace(true);
        }
    }

    pub fn item(&self, item: Item) {
        let mut view = self.live.lock().unwrap();
        let Some(turn) = self.current(&mut view) else { return };
        if let Some(old) = turn.items.iter_mut().find(|i| i.id == item.id) {
            *old = item.clone();
        } else {
            turn.items.push(item.clone());
        }
        self.store.emit(StreamEvent::Item {
            thread: self.thread.clone(),
            turn: self.turn.clone(),
            item,
        });
    }

    pub fn delta(&self, id: ItemId, kind: TextKind, text: String) {
        let mut view = self.live.lock().unwrap();
        let Some(turn) = self.current(&mut view) else { return };
        let pos = turn.items.iter().position(|i| i.id == id).unwrap_or_else(|| {
            let body = match kind {
                TextKind::AgentMessage => ItemBody::AgentMessage { text: String::new(), phase: None },
                TextKind::Reasoning => ItemBody::Reasoning { summary: String::new() },
                TextKind::Command => ItemBody::Command {
                    command: String::new(),
                    cwd: Default::default(),
                    output: String::new(),
                    exit_code: None,
                    status: None,
                },
                TextKind::Plan => ItemBody::Plan { steps: vec![] },
            };
            turn.items.push(Item {
                id: id.clone(),
                body,
                done: false,
            });
            turn.items.len() - 1
        });
        match &mut turn.items[pos].body {
            ItemBody::AgentMessage { text: current, .. } | ItemBody::Reasoning { summary: current } | ItemBody::Command { output: current, .. } => {
                current.push_str(&text)
            }
            _ => {}
        }
        self.store.emit(StreamEvent::ItemDelta {
            thread: self.thread.clone(),
            turn: self.turn.clone(),
            item: id,
            kind,
            text,
        });
    }

    pub async fn ask(&self, request: Request) -> Result<Answer> {
        let id = RequestId(next_id("harness-request"));
        let (tx, rx) = oneshot::channel();
        {
            let mut view = self.live.lock().unwrap();
            if self.current(&mut view).is_none() {
                return Err(invalid("This turn has ended."));
            }
            self.replies
                .0
                .lock()
                .unwrap()
                .insert(id.clone(), (self.thread.clone(), request.clone(), tx));
            let question = matches!(request, Request::Form { .. } | Request::Question { .. });
            self.store.native_request(PendingRequest {
                id: id.clone(),
                thread: self.thread.clone(),
                request,
            });
            self.store.change_native(&self.thread, |t| {
                t.status = if question {
                    ThreadStatus::NeedsAnswer
                } else {
                    ThreadStatus::NeedsApproval
                }
            });
        }
        let _remove = OpenRequest { out: self, id };
        rx.await.map_err(|_| invalid("This request has ended."))
    }

    pub fn finish(&self, state: TurnState, settings: TurnSettings) {
        let mut view = self.live.lock().unwrap();
        let Some(turn) = self.current(&mut view) else { return };
        turn.state = state.clone();
        for item in turn.items.iter_mut().filter(|item| !item.done) {
            item.done = true;
            self.store.emit(StreamEvent::Item {
                thread: self.thread.clone(),
                turn: self.turn.clone(),
                item: item.clone(),
            });
        }
        view.ready.send_replace(true);
        // A process may exit before answering or withdrawing a request.
        self.replies.0.lock().unwrap().retain(|id, (thread, _, _)| {
            if *thread == self.thread {
                self.store.resolve_native(thread, id);
                false
            } else {
                true
            }
        });
        self.store.change_native(&self.thread, |t| {
            t.settings = Some(settings);
            t.status = match &state {
                TurnState::Failed { message } => ThreadStatus::Failed { message: message.clone() },
                _ => ThreadStatus::Idle,
            };
            t.unread = true;
            t.updated_at = now();
        });
        self.store.emit(StreamEvent::TurnEnded {
            thread: self.thread.clone(),
            turn: self.turn.clone(),
            state,
        });
    }
}

/// Dropping a supplier request (Stop, session close, or a withdrawn request) also withdraws it in the UI.
struct OpenRequest<'a> {
    out: &'a TurnOutput,
    id: RequestId,
}
impl Drop for OpenRequest<'_> {
    fn drop(&mut self) {
        let mut view = self.out.live.lock().unwrap();
        let mut replies = self.out.replies.0.lock().unwrap();
        replies.remove(&self.id);
        self.out.store.resolve_native(&self.out.thread, &self.id);
        if self.out.current(&mut view).is_some() {
            let status = replies
                .values()
                .filter(|(thread, _, _)| *thread == self.out.thread)
                .map(|(_, r, _)| {
                    if matches!(r, Request::Form { .. } | Request::Question { .. }) {
                        ThreadStatus::NeedsAnswer
                    } else {
                        ThreadStatus::NeedsApproval
                    }
                })
                .next()
                .unwrap_or(ThreadStatus::Working);
            self.out.store.change_native(&self.out.thread, |t| t.status = status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A delta for an item not seen yet starts it as its kind says, with no status its supplier did not give.
    #[test]
    fn a_delta_starts_the_item_its_kind_names() {
        let (_core, store) = super::super::native_store::detached();
        let live = Arc::new(Mutex::new(Live { turns: Vec::new(), ready: tokio::sync::watch::channel(false).0 }));
        let message = Message { text: "Go.".into(), attachments: Vec::new(), workflow: None, threads: Vec::new() };
        let out = TurnOutput::begin(store, live.clone(), Arc::default(), ThreadId("claudeCode:t".into()), message).unwrap();
        out.delta(ItemId("c".into()), TextKind::Command, "ok".into());
        let body = live.lock().unwrap().turns[0].items.last().unwrap().body.clone();
        assert_eq!(body, ItemBody::Command { command: String::new(), cwd: Default::default(), output: "ok".into(), exit_code: None, status: None });
    }
}
