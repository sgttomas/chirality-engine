//! One workbook connection. Each host supplies its own grant and the local
//! binding learned from public Engine events. Neither read route is a supplier.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::testkit::indication::host::{Cells, Host, Mark, Reading, Reference, Refusal, Shared, SharedWorkbook, View, Workbook};
use crate::{AppTool, AppTools, ThreadId, ToolApproval, ToolCall, ToolNamespace, ToolOutput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Indexed,
    Filtered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub objects: BTreeSet<(View, u16)>,
    pub read: bool,
    pub write: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Denied {
    Binding(Refusal),
    Host,
    Object,
    Program,
    Missing,
    Disconnected,
    Invalid,
}

impl Grant {
    pub fn check(&self, mark: &Mark, writing: bool) -> Result<(), Denied> {
        if !self.read || (writing && !self.write) {
            return Err(Denied::Host);
        }
        if mark.ids.is_empty() || !mark.ids.iter().all(|id| self.objects.contains(&(mark.view, *id))) {
            return Err(Denied::Object);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Report {
    Rows(Reading),
    Pointed(Mark),
    WouldAllow(Cells),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Read,
    Highlight,
    Probe(Cells),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    pub call: ToolCall,
    pub route: Route,
    pub selected: Option<Mark>,
    pub action: Action,
    pub result: Result<Report, Denied>,
}

pub struct Connection {
    pub work: SharedWorkbook,
    pub permits: Mutex<bool>,
    pub highlighting: Mutex<bool>,
    pub trace: Mutex<Vec<Observation>>,
    pub writes: Mutex<Vec<(View, usize, Cells)>>,
    pub visits: Mutex<Vec<(Route, Mark)>>,
}

impl Connection {
    pub fn new(workbook: Workbook) -> Arc<Self> {
        Arc::new(Self {
            work: Arc::new(Mutex::new(workbook)),
            permits: Mutex::new(true),
            highlighting: Mutex::new(true),
            trace: Mutex::new(vec![]),
            writes: Mutex::new(vec![]),
            visits: Mutex::new(vec![]),
        })
    }

    pub fn replace(&self, view: View, revision: usize, rows: Cells) {
        let mut book = self.work.lock().unwrap();
        let draft = book.views.get_mut(&view).unwrap().drafts[revision].as_mut().unwrap();
        self.writes.lock().unwrap().push((view, revision, rows.clone()));
        draft.extend(rows);
    }

    fn resolve(&self, mark: &Mark, route: Route, action: &Action) -> Result<Report, Denied> {
        if !*self.permits.lock().unwrap() {
            return Err(Denied::Program);
        }
        let mut owner = self.work.lock().unwrap();
        let sheet = owner.views.get_mut(&mark.view).ok_or(Denied::Missing)?;
        let draft = sheet.drafts.get(mark.revision).and_then(Option::as_ref).ok_or(Denied::Missing)?;
        if !mark.ids.iter().all(|id| draft.contains_key(id)) {
            return Err(Denied::Missing);
        }
        match action {
            Action::Read => {
                let (via, pairs): (_, Vec<_>) = match route {
                    Route::Indexed => (Route::Indexed, mark.ids.iter().map(|id| (*id, draft[id])).collect()),
                    Route::Filtered => (Route::Filtered, draft.keys().filter(|id| mark.ids.contains(id)).map(|id| (*id, draft[id])).collect()),
                };
                let ids = pairs.iter().map(|(id, _)| *id).collect();
                self.visits.lock().unwrap().push((via, Mark { view: mark.view, revision: mark.revision, ids }));
                let read = Reading { view: mark.view, revision: mark.revision, rows: pairs.into_iter().collect() };
                owner.reads.push(read.clone());
                Ok(Report::Rows(read))
            }
            Action::Highlight => {
                if !*self.highlighting.lock().unwrap() {
                    return Err(Denied::Disconnected);
                }
                sheet.highlights.push((mark.revision, mark.ids.clone()));
                Ok(Report::Pointed(mark.clone()))
            }
            Action::Probe(changes) => {
                if !changes.keys().eq(mark.ids.iter()) {
                    return Err(Denied::Invalid);
                }
                Ok(Report::WouldAllow(changes.clone()))
            }
        }
    }
}

#[derive(Clone)]
pub struct Client {
    pub host: Shared,
    pub link: Arc<Connection>,
    pub grant: Arc<Mutex<Grant>>,
    pub route: Arc<Mutex<Route>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    reference: Reference,
    changes: Option<Cells>,
}

impl Client {
    pub fn new(instance: u32, link: Arc<Connection>, grant: Grant) -> Self {
        let host = Host::new(instance, link.work.clone(), (ThreadId("other".into()), View::Schedule));
        Self { host, link, grant: Arc::new(Mutex::new(grant)), route: Arc::new(Mutex::new(Route::Indexed)) }
    }

    pub fn target(&self, call: &ToolCall, key: &Reference) -> Result<Mark, Denied> {
        self.host.lock().unwrap().binding(call, key).map_err(Denied::Binding)
    }

    fn handle(&self, call: ToolCall) -> Result<Report, Denied> {
        let args: Args = serde_json::from_str(&call.arguments).map_err(|_| Denied::Invalid)?;
        let action = match (call.tool.as_str(), args.changes) {
            ("inspect", None) => Action::Read,
            ("highlight", None) => Action::Highlight,
            ("check_write", Some(changes)) => Action::Probe(changes),
            _ => return Err(Denied::Invalid),
        };
        let route = *self.route.lock().unwrap();
        let selected = self.target(&call, &args.reference);
        let result = selected.as_ref().map_err(|e| *e).and_then(|mark| {
            self.grant.lock().unwrap().check(mark, matches!(action, Action::Probe(_)))?;
            self.link.resolve(mark, route, &action)
        });
        self.link.trace.lock().unwrap().push(Observation { call, route, selected: selected.ok(), action, result: result.clone() });
        result
    }

    pub fn tools(&self) -> AppTools {
        let offer = |name: &str, description: &str| {
            let schema = if name == "check_write" {
                json!({"type":"object","properties":{"reference":{"type":"string"},"changes":{"type":"object"}},"required":["reference","changes"]})
            } else {
                json!({"type":"object","properties":{"reference":{"type":"string"}},"required":["reference"]})
            };
            AppTool { name: name.into(), description: description.into(), input_schema: schema, approval: ToolApproval::PreApproved }
        };
        let tools = vec![
            offer("inspect", "Read the selected rows."),
            offer("highlight", "Point to those rows."),
            offer("check_write", "Check permission for a change without executing it."),
        ];
        let client = self.clone();
        AppTools {
            namespaces: vec![ToolNamespace { name: "work".into(), description: "Current workbook.".into(), tools }],
            handler: Arc::new(move |call: ToolCall| {
                let client = client.clone();
                async move {
                    match client.handle(call) {
                        Ok(report) => ToolOutput::text(serde_json::to_string(&report).unwrap()),
                        Err(reason) => ToolOutput::failure(serde_json::to_string(&reason).unwrap()),
                    }
                }
            }),
        }
    }
}
