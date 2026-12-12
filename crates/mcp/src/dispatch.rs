//! One endpoint's catalog, leases and running calls.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use chirality_engine_core::api::{ItemId, ProjectId, Result, ThreadId, ToolOutput, TurnId};
use futures_util::FutureExt;
use serde_json::value::RawValue;
use tokio::sync::watch;

use super::catalog::Catalog;
use super::leases::Leases;
use super::protocol::{Id, RpcError};
use super::{Attribution, Limits, RawToolCall, Refusal, Registration, Reporter};

/// A `tools/call` as its request said it, once its body has been dropped.
pub(super) struct Call {
    pub id: Id,
    /// The thread named in `_meta.threadId`.
    pub named: Option<String>,
    pub tool: String,
    pub arguments: Box<RawValue>,
}

pub(super) struct Session {
    pub registration: watch::Sender<Registration>,
    listed: Vec<AtomicBool>,
    pub catalog: Catalog,
    pub limits: Limits,
    /// Connections served at once.
    pub connections: usize,
    leases: Mutex<Leases>,
    /// Told each refusal of an authenticated request (a contained endpoint's).
    refused: Option<Reporter>,
}

impl Session {
    pub fn new(catalog: Catalog, limits: Limits, attribution: Attribution) -> Self {
        Self::with(catalog, limits, super::CONNECTIONS, Leases::new(attribution), None)
    }

    /// A contained endpoint's session: its connections, its reserved record and its reporter.
    pub fn contained(catalog: Catalog, limits: Limits, connections: usize, calls: usize, refused: Reporter) -> Self {
        Self::with(catalog, limits, connections, Leases::reserved(Attribution::SessionBound, calls, limits.concurrent_calls), Some(refused))
    }

    fn with(catalog: Catalog, limits: Limits, connections: usize, leases: Leases, refused: Option<Reporter>) -> Self {
        let listed = catalog.offers.iter().map(|_| AtomicBool::new(false)).collect();
        let first = if catalog.offers.is_empty() { Registration::Discovered } else { Registration::Waiting };
        Self {
            registration: watch::channel(first).0,
            listed,
            catalog,
            limits,
            connections,
            leases: Mutex::new(leases),
            refused,
        }
    }

    /// Tells the reporter, if there is one, holding no lock of the session's.
    pub fn report(&self, refusal: Refusal) {
        if let Some(report) = &self.refused {
            report(refusal);
        }
    }

    pub fn hold(&self, thread: ThreadId) -> Result<()> {
        self.leases.lock().unwrap().hold(thread)
    }

    pub fn attribution(&self) -> Attribution {
        self.leases.lock().unwrap().attribution()
    }

    pub fn begin(&self, thread: ThreadId, turn: TurnId, project: ProjectId) -> Result<u64> {
        self.leases.lock().unwrap().begin(thread, turn, project)
    }

    pub fn withdraw(&self, thread: &ThreadId, generation: u64) {
        self.leases.lock().unwrap().withdraw(thread, generation);
    }

    pub fn active(&self, thread: &ThreadId, turn: &TurnId, project: &ProjectId) -> bool {
        self.leases.lock().unwrap().active(thread, turn, project)
    }

    pub fn deactivate(&self) {
        self.leases.lock().unwrap().deactivate();
    }

    pub fn shutdown(&self) {
        let mut leases = self.leases.lock().unwrap();
        leases.shutdown();
        self.registration.send_replace(Registration::Closed);
    }

    /// The newest lease issued, read when a request's headers arrive.
    pub fn issued(&self) -> u64 {
        self.leases.lock().unwrap().issued()
    }

    pub fn cancel(&self, named: Option<&str>, index: usize, id: &Id) {
        self.leases.lock().unwrap().cancel(named, index, id);
    }

    /// Namespace `index` has been listed; once every one has, discovery is done.
    pub fn listed(&self, index: usize) {
        self.listed[index].store(true, Ordering::SeqCst);
        if self.listed.iter().all(|listed| listed.load(Ordering::SeqCst)) {
            self.registration.send_if_modified(|r| {
                let first = *r == Registration::Waiting;
                if first {
                    *r = Registration::Discovered;
                }
                first
            });
        }
    }

    pub async fn call(&self, index: usize, issued_then: u64, call: Call) -> std::result::Result<ToolOutput, RpcError> {
        let offer = &self.catalog.offers[index];
        if !offer.offers(&call.tool) {
            return Err(RpcError::invalid(Refusal::UnknownTool, "Unknown application tool."));
        }
        if call.arguments.get().len() > self.limits.argument_bytes || !call.arguments.get().starts_with('{') {
            return Err(RpcError::invalid(Refusal::InvalidArguments, "Expected an argument object within the byte limit."));
        }
        let admitted = self.leases.lock().unwrap().admit(call.named.as_deref(), index, &call.id, issued_then, &self.limits)?;
        let _running = Running {
            session: self,
            thread: &admitted.thread,
            generation: admitted.generation,
            server: index,
            id: &call.id,
        };
        let mut stop = admitted.cancelled;
        let raw = RawToolCall {
            project: admitted.project,
            thread: admitted.thread.clone(),
            turn: admitted.turn,
            item: ItemId(format!("mcp-{}", uuid::Uuid::new_v4())),
            namespace: offer.name.clone(),
            tool: call.tool,
            arguments: call.arguments,
        };
        // The handler is called inside the guarded future: one that panics before returning its future is caught too.
        let work = std::panic::AssertUnwindSafe(async { (self.catalog.handler)(raw).await }).catch_unwind();
        tokio::select! {
            biased;
            _ = stop.wait_for(|cancelled| *cancelled) => Err(RpcError::cancelled()),
            output = tokio::time::timeout(self.limits.call_timeout, work) => Ok(match output {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => ToolOutput::failure("The application tool handler panicked."),
                Err(_) => ToolOutput::failure("The application tool did not answer in time."),
            }),
        }
    }
}

/// Counts a call as running until it ends, however it ends.
struct Running<'a> {
    session: &'a Session,
    thread: &'a ThreadId,
    generation: u64,
    server: usize,
    id: &'a Id,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.session.leases.lock().unwrap().finish(self.thread, self.generation, self.server, self.id);
    }
}
