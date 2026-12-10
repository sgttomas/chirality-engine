//! Codex in contained mode (`IF-14`, [`crate::contained`]): one ephemeral
//! thread over the host's launch and frame transport, the host's catalog
//! alone through the tool plane, bounded memory, and one terminal cause.
//!
//! It reads Codex's frames with the contained session's bounded wire, not
//! the standard session's client, whose decoding is not bounded by a frame.

mod activity;
mod consumer;
mod replies;
mod shared;
mod slots;
mod start;

use std::sync::Arc;
use std::task::Poll;

use crate::contained::budget::Ledger;
use crate::contained::{ContainedError, ContainedEvent, ContainedLimits, Finished, RemoteControl, TerminationCause};
use crate::frames::Frames;
use crate::mcp::{Bridge, Contained, RawToolCall};
use crate::api::TurnId;

pub use start::{ApprovalPolicy, ContainedConfig, OpenedThread, Reported, SandboxMode, ThreadOptions, ThreadPolicy};

use shared::{Shared, State, Terminal, closed, invalid};
use slots::{Reply, Slot};
use start::Plane;

/// Each method's slot.
const INITIALIZE: usize = 0;
const THREAD_START: usize = 1;
const TURN_START: usize = 2;
const TURN_INTERRUPT: usize = 3;

/// The session. Not `Clone`; dropping it closes.
pub struct ContainedCodex {
    shared: Arc<Shared>,
}

/// The session's events, in wire order; `None` after `Closed`.
pub struct ContainedEvents {
    shared: Arc<Shared>,
}

impl ContainedCodex {
    /// The session over the host's transport, once its input is valid;
    /// nothing refused is kept. Its ring and writer are reserved now.
    pub fn new(config: ContainedConfig) -> Result<(ContainedCodex, ContainedEvents), ContainedError> {
        let ContainedConfig { frames, work_dir, catalog, limits } = config;
        limits.check().map_err(invalid)?;
        let names = start::names(&catalog.namespace).map_err(invalid)?;
        let work_dir = start::work_dir(&work_dir).map_err(invalid)?.to_owned();
        let ledger = Ledger::new(limits.session_bytes(), limits.event_bytes as u64);
        let over = |_| invalid("limits exceed the budget");
        let ring = crate::contained::budget::Ring::new(&ledger, limits.ring_slots() as usize).map_err(over)?;
        let read_row = ledger.charge(crate::contained::budget::class(crate::contained::limits::READ)).map_err(over)?;
        let Frames { source, sink, supplier } = frames;
        let state = State {
            closed: false,
            cause: None,
            source: Some(source),
            reading: None,
            read_row: Some(read_row),
            supplier: Some(supplier),
            catalog: Some(catalog),
            names,
            work_dir,
            limits,
            plane: None,
            lease: None,
            connect_called: false,
            open_called: false,
            initialized: false,
            next_id: 1,
            slots: [const { Slot::Free }; crate::contained::limits::REPLY_SLOTS],
            remote: None,
            thread: None,
            turns: Default::default(),
            ring: Some(ring),
            reader: None,
            terminal: Terminal::Open,
            consumer: None,
        };
        let shared = Arc::new(Shared::new(state, ledger, sink).map_err(over)?);
        Ok((ContainedCodex { shared: shared.clone() }, ContainedEvents { shared }))
    }

    /// The most a session holds with `limits`, on every thread; the host
    /// reserves it before `new`.
    pub const fn max_bytes(limits: &ContainedLimits) -> u64 {
        limits.max_bytes()
    }

    /// Starts the tool plane for the catalog, writes `initialize` and starts
    /// reading; once only, even after a cancelled first call.
    pub async fn connect(&self) -> Result<(), ContainedError> {
        let (catalog, limits) = {
            let mut st = self.shared.lock_state();
            if st.closed {
                return Err(closed(&st));
            }
            if st.connect_called {
                return Err(invalid("connect was called"));
            }
            st.connect_called = true;
            (st.catalog.take().ok_or(invalid("no catalog"))?, st.limits)
        };
        let reported = Arc::downgrade(&self.shared);
        let contained = Contained {
            connections: limits.connections as usize,
            calls: limits.calls as usize,
            catalog_bytes: limits.catalog_bytes as usize,
            refused: Arc::new(move |refusal| {
                if let Some(shared) = reported.upgrade() {
                    shared.refused(refusal);
                }
            }),
        };
        let handler = catalog.handler.clone();
        // The plane's task, from its start until a task closes it.
        let task = self.shared.ledger.task();
        let plane = Bridge::start_contained(&catalog.namespace, limits.plane(), contained, move |call: RawToolCall| handler(call)).await;
        drop(catalog);
        let plane = plane.map_err(|_| invalid("the tool plane did not start"))?;
        let wait = {
            let (out, mut st) = self.shared.lock();
            // Closed while the plane started: no writer task will close it.
            if st.closed {
                tokio::spawn(async move { plane.close().await; drop(task) });
                return Err(closed(&st));
            }
            st.plane = Some(plane);
            // The writer task closes the plane however the session ends.
            tokio::spawn(shared::write(self.shared.clone(), task));
            let source = st.source.take().ok_or(invalid("no transport"))?;
            st.reading = Some(Shared::read(source));
            st.consumer = Some(tokio::spawn(consumer::consume(self.shared.clone(), self.shared.ledger.task())));
            drop((out, st));
            self.shared.call(INITIALIZE, |w, _, id| {
                w.raw("{\"id\":").integer(id).raw(",\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"chirality-contained\",\"version\":");
                w.string(env!("CARGO_PKG_VERSION")).raw("},\"capabilities\":{\"experimentalApi\":true}}}");
                Ok(())
            })
        };
        match wait.await?.await? {
            Reply::Supplier { code, message } => Err(ContainedError::Supplier { code, message }),
            _ => Ok(()),
        }
    }

    /// Starts the one ephemeral thread with the policy given, the tool plane
    /// its one MCP server; once only.
    pub async fn open_thread(&self, options: &ThreadOptions) -> Result<OpenedThread, ContainedError> {
        let wait = self.shared.call(THREAD_START, |w, st, id| {
            if st.open_called {
                return Err(invalid("open_thread was called"));
            }
            if !st.initialized {
                return Err(invalid("not connected"));
            }
            let endpoint = st.plane.as_ref().ok_or(invalid("no tool plane"))?.endpoint();
            let plane = Plane { url: endpoint.servers()[0].url(), authorization: endpoint.authorization() };
            start::thread_start(w, id, &st.names, &st.work_dir, &plane, options);
            st.open_called = w.text().is_some();
            Ok(())
        });
        match wait.await?.await? {
            Reply::Opened(opened) => Ok(opened),
            reply => Err(supplier(reply)),
        }
    }

    /// Starts a turn with `text`, only while remote control is `Disabled`, a
    /// thread is held and open, and nothing runs or is in flight.
    pub async fn send_text(&self, text: &str) -> Result<TurnId, ContainedError> {
        let wait = self.shared.call(TURN_START, |w, st, id| {
            if st.remote != Some(RemoteControl::Disabled) {
                return Err(invalid("remote control is not disabled"));
            }
            let thread = st.thread.as_ref().filter(|t| t.open).ok_or(invalid("no open thread"))?;
            if st.turns.running.is_some() {
                return Err(invalid("a turn runs"));
            }
            if st.slots.iter().any(|s| !matches!(s, Slot::Free)) {
                return Err(invalid("a request is in flight"));
            }
            w.raw("{\"id\":").integer(id).raw(",\"method\":\"turn/start\",\"params\":{\"threadId\":").string(thread.id.as_str());
            w.raw(",\"input\":[{\"type\":\"text\",\"text\":").string(text).raw(",\"text_elements\":[]}]}}");
            if w.text().is_some() {
                st.turns.starting();
            }
            Ok(())
        });
        match wait.await?.await? {
            Reply::Started(turn) => Ok(turn),
            reply => Err(supplier(reply)),
        }
    }

    /// Asks Codex to stop the running turn; returns on Codex's reply.
    pub async fn interrupt(&self) -> Result<(), ContainedError> {
        let wait = self.shared.call(TURN_INTERRUPT, |w, st, id| {
            let thread = st.thread.as_ref().filter(|t| t.open).ok_or(invalid("no open thread"))?;
            let turn = st.turns.running.as_ref().ok_or(invalid("no turn runs"))?;
            w.raw("{\"id\":").integer(id).raw(",\"method\":\"turn/interrupt\",\"params\":{\"threadId\":").string(thread.id.as_str());
            w.raw(",\"turnId\":").string(turn.as_str()).raw("}}");
            Ok(())
        });
        match wait.await?.await? {
            Reply::Interrupted => Ok(()),
            reply => Err(supplier(reply)),
        }
    }

    /// The latest remote-control status Codex reported.
    pub fn remote_control(&self) -> Option<RemoteControl> {
        self.shared.lock_state().remote
    }

    /// Resolves once the session's tasks have ended, the supplier's input and
    /// the tool plane are closed, and every charge outside the fixed row is
    /// released.
    pub fn finished(&self) -> Finished {
        Finished::new(self.shared.clone(), self.shared.ledger.clone())
    }

    /// Closes: ends the supplier's input and the tool plane, fails pending
    /// callers, and frees every buffer but the fixed row. Idempotent;
    /// `HostClosed` never lowers a cause.
    pub fn close(&self) {
        let (mut out, mut st) = self.shared.lock();
        self.shared.close_step(&mut out, &mut st, TerminationCause::HostClosed);
    }

    /// Closes with the host's own refusal, or raises the latched cause to it
    /// once closed: it outranks every other, so a later `close()` never lowers it.
    pub fn close_with_cause(&self, code: u32) {
        let (mut out, mut st) = self.shared.lock();
        self.shared.close_step(&mut out, &mut st, TerminationCause::External(code));
    }

    /// The latched cause: `None` while open, then readable for as long as the
    /// handle lives, including a cause raised after `Closed` was read.
    pub fn terminal_cause(&self) -> Option<TerminationCause> {
        let st = self.shared.lock_state();
        if st.closed { st.cause } else { None }
    }
}

impl Drop for ContainedCodex {
    fn drop(&mut self) {
        self.close();
    }
}

impl ContainedEvents {
    pub async fn recv(&mut self) -> Option<ContainedEvent> {
        std::future::poll_fn(|cx| self.shared.next_event(Some(cx))).await
    }

    /// The next event if one is ready: `Ok(None)` when none is yet, `Err`
    /// once `Closed` has been read.
    pub fn try_recv(&mut self) -> Result<Option<ContainedEvent>, ContainedError> {
        match self.shared.next_event(None) {
            Poll::Ready(Some(event)) => Ok(Some(event)),
            Poll::Ready(None) => Err(closed(&self.shared.lock_state())),
            Poll::Pending => Ok(None),
        }
    }
}

impl Shared {
    /// The tool plane refused one of the session's own requests: it ends the
    /// session, unless it has already closed.
    fn refused(&self, refusal: crate::mcp::Refusal) {
        let (mut out, mut st) = self.lock();
        if !st.closed {
            self.close_step(&mut out, &mut st, TerminationCause::Boundary(crate::contained::BoundaryCause::BridgeRefusal(refusal)));
        }
    }
}

/// A slot holds its own reply or the supplier's error; any other is a fault.
fn supplier(reply: Reply) -> ContainedError {
    let Reply::Supplier { code, message } = reply else { return ContainedError::Closed { cause: crate::contained::Fault::InvalidFrame.into() } };
    ContainedError::Supplier { code, message }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
