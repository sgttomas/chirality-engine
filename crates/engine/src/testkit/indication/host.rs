//! A local workbook and the host's part of a conversation about it.
//! Everything the host learns about delivery comes from the public event stream.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

use crate::{
    AppTool, AppTools, Engine, EngineError, Event, ItemBody, Message, Numbered, ProjectId, ThreadId, ToolApproval, ToolCall, ToolNamespace,
    ToolOutput, TurnId, TurnSettings,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum View {
    Estimate,
    Schedule,
}

pub type Cells = BTreeMap<u16, i32>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    pub view: View,
    pub revision: usize,
    pub rows: Cells,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub view: View,
    pub revision: usize,
    pub ids: Vec<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub saved: Cells,
    pub drafts: Vec<Option<Cells>>,
    pub highlights: Vec<(usize, Vec<u16>)>,
}

impl Sheet {
    fn selection(&self, view: View) -> Result<Mark, Refusal> {
        let draft = self.drafts.last().and_then(Option::as_ref).ok_or(Refusal::Reselect)?;
        let revision = self.drafts.len() - 1;
        let ids = draft.iter().filter_map(|(&id, &value)| (value > 0).then_some(id)).collect();
        Ok(Mark { view, revision, ids })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workbook {
    pub views: BTreeMap<View, Sheet>,
    pub reads: Vec<Reading>,
}

impl Workbook {
    fn available(&self, mark: &Mark) -> bool {
        self.views.get(&mark.view).and_then(|sheet| sheet.drafts.get(mark.revision)).is_some_and(Option::is_some)
    }

    fn read_and_point(&mut self, mark: &Mark) -> Result<Reading, Refusal> {
        let sheet = self.views.get_mut(&mark.view).ok_or(Refusal::Reselect)?;
        let draft = sheet.drafts.get(mark.revision).and_then(Option::as_ref).ok_or(Refusal::Reselect)?;
        let rows = mark.ids.iter().map(|id| draft.get(id).map(|value| (*id, *value))).collect::<Option<Cells>>().ok_or(Refusal::Reselect)?;
        let result = Reading { view: mark.view, revision: mark.revision, rows };
        self.reads.push(result.clone());
        sheet.highlights.push((mark.revision, mark.ids.clone()));
        Ok(result)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub instance: u32,
    pub project: ProjectId,
    pub thread: ThreadId,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Reference(pub String);

#[derive(Clone)]
pub struct Indication {
    pub destination: Destination,
    pub mark: Mark,
    pub question: String,
    pub observed: Option<TurnId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    Reselect,
    Denied,
    WrongTurn,
    Unavailable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    reference: Reference,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub reference: Reference,
    pub read: Reading,
}

pub type SharedWorkbook = Arc<Mutex<Workbook>>;

pub struct Host {
    pub instance: u32,
    workbook: SharedWorkbook,
    pub focus: (ThreadId, View),
    pub allowed: bool,
    pub choices: BTreeMap<Reference, Indication>,
    events: Option<Receiver<Numbered>>,
    active: BTreeMap<ThreadId, TurnId>,
}

pub type Shared = Arc<Mutex<Host>>;

impl Host {
    pub fn new(instance: u32, workbook: SharedWorkbook, focus: (ThreadId, View)) -> Shared {
        Arc::new(Mutex::new(Self { instance, workbook, focus, allowed: true, choices: BTreeMap::new(), events: None, active: BTreeMap::new() }))
    }

    pub fn book(&self) -> MutexGuard<'_, Workbook> {
        self.workbook.lock().unwrap()
    }

    pub fn listen(&mut self, engine: &Engine) {
        self.events = Some(engine.subscribe());
    }

    pub fn choose(&mut self, engine: &Engine, question: &str) -> Result<Reference, Refusal> {
        self.update();
        let (thread, view) = &self.focus;
        let entry = engine.snapshot().threads.into_iter().find(|t| t.id == *thread).ok_or(Refusal::Reselect)?;
        let destination = Destination { instance: self.instance, project: entry.project, thread: entry.id };
        self.capture(destination, *view, question, None)
    }

    pub fn capture(&mut self, destination: Destination, view: View, question: &str, revision: Option<usize>) -> Result<Reference, Refusal> {
        if !self.allowed {
            return Err(Refusal::Denied);
        }
        let mark = self.book().views.get(&view).ok_or(Refusal::Reselect)?.selection(view)?;
        if revision.is_some_and(|wanted| mark.revision != wanted) {
            return Err(Refusal::Reselect);
        }
        let key = Reference(uuid::Uuid::new_v4().to_string());
        let question = format!("{question}\nReference {}", key.0);
        self.choices.insert(key.clone(), Indication { destination, mark, question, observed: None });
        Ok(key)
    }

    pub fn follow(&mut self, previous: &Reference, question: &str) -> Result<Reference, Refusal> {
        let old = self.lookup(previous)?;
        self.capture(old.destination, old.mark.view, question, None)
    }

    pub fn expire(&mut self, thread: &ThreadId) {
        self.choices.retain(|_, choice| &choice.destination.thread != thread);
    }

    fn authorized(&mut self, key: &Reference) -> Result<Indication, Refusal> {
        self.update();
        let choice = self.choices.get(key).ok_or(Refusal::Reselect)?;
        if !self.allowed || choice.destination.instance != self.instance {
            return Err(Refusal::Denied);
        }
        Ok(choice.clone())
    }

    fn lookup(&mut self, key: &Reference) -> Result<Indication, Refusal> {
        let choice = self.authorized(key)?;
        if !self.book().available(&choice.mark) {
            return Err(Refusal::Reselect);
        }
        Ok(choice)
    }

    pub async fn ask(host: &Shared, engine: &Engine, key: &Reference, settings: TurnSettings) -> Result<(), Refusal> {
        let choice = host.lock().unwrap().lookup(key)?;
        let to = choice.destination;
        if !engine.snapshot().threads.iter().any(|t| t.id == to.thread && t.project == to.project) {
            return Err(Refusal::Reselect);
        }
        let message = Message { text: choice.question, attachments: vec![], workflow: None, threads: vec![] };
        engine.send(&to.thread, message, settings).await.map_err(|error| match error {
            EngineError::NotFound { .. } => Refusal::Reselect,
            _ => Refusal::Unavailable,
        })
    }

    fn update(&mut self) {
        loop {
            match self.events.as_mut().expect("subscribed before sending").try_recv() {
                Ok(numbered) => match numbered.event {
                    Event::ThreadRemoved { thread } => {
                        self.expire(&thread);
                        self.active.remove(&thread);
                    }
                    Event::TurnStarted { thread, turn } => {
                        self.active.insert(thread, turn);
                    }
                    Event::Item { thread, turn, item } if self.active.get(&thread) == Some(&turn) => {
                        if let ItemBody::UserMessage { text, from: None, .. } = item.body
                            && let Some(choice) = self.choices.values_mut().find(|c| c.destination.thread == thread && c.question == text)
                        {
                            choice.observed = Some(turn);
                        }
                    }
                    Event::TurnEnded { thread, turn, .. } if self.active.get(&thread) == Some(&turn) => {
                        self.active.remove(&thread);
                    }
                    _ => {}
                },
                Err(TryRecvError::Empty) => return,
                Err(_) => {
                    self.choices.clear();
                    self.active.clear();
                    return;
                }
            }
        }
    }

    pub fn binding(&mut self, call: &ToolCall, reference: &Reference) -> Result<Mark, Refusal> {
        let choice = self.authorized(reference)?;
        self.for_caller(call, choice)
    }

    fn for_caller(&self, call: &ToolCall, choice: Indication) -> Result<Mark, Refusal> {
        let binding = choice.destination;
        if binding.thread != call.thread || binding.project != call.project {
            return Err(Refusal::Denied);
        }
        if self.active.get(&call.thread) != Some(&call.turn) || choice.observed.as_ref() != Some(&call.turn) {
            return Err(Refusal::WrongTurn);
        }
        Ok(choice.mark)
    }

    fn answer(&mut self, call: &ToolCall) -> Result<Reply, Refusal> {
        let Request { reference } = serde_json::from_str(&call.arguments).map_err(|_| Refusal::Reselect)?;
        let choice = self.lookup(&reference)?;
        let mark = self.for_caller(call, choice)?;
        let read = self.book().read_and_point(&mark)?;
        Ok(Reply { reference, read })
    }

    pub fn tools(host: &Shared) -> AppTools {
        let tool = AppTool {
            name: "inspect".into(),
            description: "Read the indicated draft rows and show them in their view.".into(),
            input_schema: json!({"type":"object","properties":{"reference":{"type":"string"}},"required":["reference"]}),
            approval: ToolApproval::PreApproved,
        };
        let host = host.clone();
        AppTools {
            namespaces: vec![ToolNamespace { name: "work".into(), description: "The workbook.".into(), tools: vec![tool] }],
            handler: Arc::new(move |call: ToolCall| {
                let host = host.clone();
                async move {
                    match host.lock().unwrap().answer(&call) {
                        Ok(reply) => ToolOutput::text(serde_json::to_string(&reply).unwrap()),
                        Err(reason) => ToolOutput::failure(serde_json::to_string(&reason).unwrap()),
                    }
                }
            }),
        }
    }
}
