//! Admission belongs to the host's turn lease. No field supplied by an MCP
//! client selects a project, thread, turn, handler or destination address.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;
use tokio::sync::watch;

use super::protocol::{Id, RpcError};
use super::{Limits, RawHandler, RawToolCall, TurnLease, invalid};
use crate::{AppTool, ItemId, ProjectId, Result, ThreadId, ToolNamespace, ToolOutput, TurnId};

const CATALOG_BYTES: usize = 1024 * 1024;
/// MCP request IDs are unique for a client session. Keep a bounded set of
/// used tool request IDs; evicting an ID would permit a retry to change state twice.
const CALLS_PER_PROCESS: usize = 65_536;

/// The engine accepts JSON Schemas with an implicit object type or a union
/// including object. MCP requires an explicit object type; calls always carry
/// an argument object. All the application's other constraints pass through.
struct InputSchema<'a>(&'a serde_json::Value);
impl Serialize for InputSchema<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let fields = self.0.as_object().expect("validated application schema");
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("type", "object")?;
        for (key, value) in fields {
            if key != "type" {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

pub(super) struct Catalog {
    pub namespace: ToolNamespace,
    names: HashSet<String>,
    pub list: Box<RawValue>,
    handler: RawHandler,
}

impl Catalog {
    pub fn new(namespace: &ToolNamespace, tools: &[AppTool], handler: RawHandler) -> Result<Self> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Tool<'a> {
            name: &'a str,
            description: &'a str,
            input_schema: InputSchema<'a>,
        }
        #[derive(Serialize)]
        struct List<'a> {
            tools: Vec<Tool<'a>>,
        }

        if tools.len() > 1024 {
            return Err(invalid("The MCP catalog exceeds 1024 tools."));
        }
        let offer = List {
            tools: tools
                .iter()
                .map(|t| Tool {
                    name: &t.name,
                    description: &t.description,
                    input_schema: InputSchema(&t.input_schema),
                })
                .collect(),
        };
        let bytes = super::protocol::encode(&offer, CATALOG_BYTES).map_err(|_| invalid("The MCP catalog exceeds 1 MiB."))?;
        let list = RawValue::from_string(String::from_utf8(bytes).expect("serialized JSON is UTF-8")).map_err(invalid)?;
        Ok(Self {
            namespace: namespace.clone(),
            names: tools.iter().map(|t| t.name.clone()).collect(),
            list,
            handler,
        })
    }
}

struct Active {
    generation: u64,
    thread: ThreadId,
    turn: TurnId,
    calls: usize,
    pending: HashMap<Id, watch::Sender<bool>>,
}

#[derive(Default)]
struct State {
    closed: bool,
    next_generation: u64,
    thread: Option<ThreadId>,
    current: Option<Active>,
    taken: HashSet<Id>,
}

pub(super) struct Session {
    pub registration: watch::Sender<super::Registration>,
    pub project: ProjectId,
    pub catalog: Catalog,
    pub limits: Limits,
    state: Mutex<State>,
}

impl Session {
    pub fn new(project: ProjectId, catalog: Catalog, limits: Limits) -> Self {
        Self {
            project,
            catalog,
            limits,
            state: Mutex::default(),
            registration: watch::channel(super::Registration::Waiting).0,
        }
    }

    pub fn begin(self: &Arc<Self>, thread: ThreadId, turn: TurnId) -> Result<TurnLease> {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return Err(invalid("The MCP bridge has closed."));
        }
        if state.current.is_some() {
            return Err(invalid("An MCP turn is already active."));
        }
        if state.thread.as_ref().is_some_and(|original| original != &thread) {
            return Err(invalid("The MCP bridge belongs to another thread."));
        }
        state.thread.get_or_insert_with(|| thread.clone());
        state.next_generation += 1;
        let generation = state.next_generation;
        state.current = Some(Active {
            generation,
            thread,
            turn,
            calls: 0,
            pending: HashMap::new(),
        });
        Ok(TurnLease {
            session: self.clone(),
            generation,
        })
    }

    pub fn discovered(&self) {
        self.registration.send_if_modified(|r| {
            if *r != super::Registration::Waiting {
                return false;
            }
            *r = super::Registration::Discovered;
            true
        });
    }

    pub fn generation(&self) -> Option<u64> {
        self.state.lock().unwrap().current.as_ref().map(|active| active.generation)
    }

    pub fn deactivate(&self, generation: Option<u64>) {
        let mut state = self.state.lock().unwrap();
        if let Some(active) = state.current.as_ref() {
            if generation.is_none_or(|g| active.generation == g) {
                state.current.take(); // Closes all the outstanding cancellation channels.
            }
        }
    }

    pub fn shutdown(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        self.registration.send_replace(super::Registration::Closed);
        state.current.take();
    }

    pub fn cancel(&self, generation: Option<u64>, id: &Id) {
        let mut state = self.state.lock().unwrap();
        if let Some(active) = state.current.as_mut().filter(|a| Some(a.generation) == generation)
            && let Some(stop) = active.pending.get(id)
        {
            stop.send_replace(true);
        }
    }

    fn admit(&self, id: &Id, generation: Option<u64>) -> std::result::Result<(ThreadId, TurnId, watch::Receiver<bool>), RpcError> {
        let mut state = self.state.lock().unwrap();
        let active = state
            .current
            .as_ref()
            .filter(|a| Some(a.generation) == generation)
            .ok_or_else(|| RpcError::refused("There is no active turn for this call."))?;
        if active.calls >= self.limits.calls_per_turn || active.pending.len() >= self.limits.concurrent_calls {
            return Err(RpcError::refused("The turn's application tool call limit has been reached."));
        }
        if state.taken.len() >= CALLS_PER_PROCESS {
            return Err(RpcError::refused("The process's application tool call limit has been reached."));
        }
        if !state.taken.insert(id.clone()) {
            return Err(RpcError::invalid("The tool request ID was already used."));
        }
        let (stop, cancelled) = watch::channel(false);
        let active = state.current.as_mut().expect("admitted under the same lock");
        active.calls += 1;
        active.pending.insert(id.clone(), stop);
        Ok((active.thread.clone(), active.turn.clone(), cancelled))
    }

    pub async fn call(
        &self,
        id: &Id,
        generation: Option<u64>,
        tool: String,
        args: Box<RawValue>,
    ) -> std::result::Result<ToolOutput, RpcError> {
        if !self.catalog.names.contains(&tool) {
            return Err(RpcError::invalid("Unknown application tool."));
        }
        if args.get().len() > self.limits.argument_bytes || !args.get().starts_with('{') {
            return Err(RpcError::invalid("Expected an argument object within the byte limit."));
        }
        let (thread, turn, mut stop) = self.admit(id, generation)?;
        let _running = Running {
            session: self,
            id,
            generation,
        };
        let call = RawToolCall {
            project: self.project.clone(),
            thread,
            turn,
            item: ItemId(format!("mcp-{}", uuid::Uuid::new_v4())),
            namespace: self.catalog.namespace.name.clone(),
            tool,
            arguments: args,
        };
        let work = std::panic::AssertUnwindSafe(async { (self.catalog.handler)(call).await }).catch_unwind();
        tokio::select! {
            biased;
            _ = stop.wait_for(|cancelled| *cancelled) => Err(RpcError::refused("The tool call has been cancelled.")),
            output = tokio::time::timeout(self.limits.call_timeout, work) => Ok(match output {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => ToolOutput::failure("The application tool handler panicked."),
                Err(_) => ToolOutput::failure("The application tool did not answer in time."),
            }),
        }
    }
}

struct Running<'a> {
    session: &'a Session,
    id: &'a Id,
    generation: Option<u64>,
}
impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut state = self.session.state.lock().unwrap();
        if let Some(active) = state.current.as_mut().filter(|a| Some(a.generation) == self.generation) {
            active.pending.remove(self.id);
        }
    }
}
