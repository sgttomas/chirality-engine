//! The embedded engine (`docs/embedding.md`): one thread over the host's
//! transport, the host's tools only, calls through the event stream, and
//! bounded memory. It shares none of the ordinary engine's structure.

mod activity;
mod budget;
mod calls;
mod cause;
mod consumer;
pub mod probe;
mod replies;
mod slots;
mod types;
mod wire;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use tokio::sync::mpsc::{self, error::TryRecvError, error::TrySendError};
use tokio::task::JoinHandle;

pub use activity::{BuiltInToolKind, ItemActivity};
pub use budget::Finished;
pub use cause::{BoundaryCause, PolicyViolation, TerminationCause, TransportEnd};
pub use types::*;

use budget::{Charge, FRAME_TEXT, Ledger, REPLY_SLOTS, Ring, class};
use consumer::{Held, Turns};
use slots::{Reply, Slot, Wait};
use types::ToolNames;
use wire::Writer;

/// Each method's slot.
const INITIALIZE: usize = 0;
const THREAD_START: usize = 1;
const TURN_START: usize = 2;
const TURN_INTERRUPT: usize = 3;

/// The most the engine holds with these limits ([`EmbeddedEngine::max_bytes`]).
pub const fn embedded_max_bytes(limits: &EmbeddedLimits) -> u64 {
    budget::max_bytes(limits)
}

/// The engine. Not `Clone`; dropping it closes.
pub struct EmbeddedEngine {
    shared: Arc<Shared>,
}

/// The engine's events, in wire order; `None` after `Closed`.
pub struct EmbeddedEvents {
    shared: Arc<Shared>,
}

impl EmbeddedEngine {
    /// The engine over the host's transport, once its input is valid; nothing
    /// refused is kept.
    pub fn new(config: EmbeddedConfig) -> Result<(EmbeddedEngine, EmbeddedEvents), EmbeddedError> {
        config.check_limits().map_err(|reason| EmbeddedError::Invalid { reason })?;
        // The ledger first, so validation's one allocation, its nesting stack,
        // is charged; the names are checked on the stack.
        let ledger = Ledger::new(&config.limits);
        let names = {
            let _nesting = ledger.charge(budget::VALIDATION_NESTING).map_err(|_| invalid("limits exceed the budget"))?;
            config.validate().map_err(|reason| EmbeddedError::Invalid { reason })?
        };
        let shared = Arc::new(Shared::new(config, ledger, &names).map_err(|_| invalid("limits exceed the budget"))?);
        Ok((EmbeddedEngine { shared: shared.clone() }, EmbeddedEvents { shared }))
    }

    /// The most the engine holds with these limits; the host reserves it
    /// before `new`.
    pub const fn max_bytes(limits: &EmbeddedLimits) -> u64 {
        budget::max_bytes(limits)
    }

    /// Writes `initialize` and starts the consumer; once only, even after a
    /// cancelled first call.
    pub async fn connect(&self) -> Result<(), EmbeddedError> {
        let wait = {
            let (mut out, mut st) = self.shared.lock();
            if st.closed {
                return Err(closed(&st));
            }
            if st.connect_called {
                return Err(invalid("connect was called"));
            }
            let Some(HostTransport { from_codex, to_codex }) = st.transport.take() else {
                return Err(invalid("no transport"));
            };
            st.connect_called = true;
            out.to_codex = Some(to_codex);
            // The consumer's input from now on: one owner, polled under the locks.
            st.from_codex = Some(from_codex);
            let id = st.next_id;
            let sent = out.send(&self.shared.ledger, |w| {
                w.raw("{\"id\":").integer(id).raw(",\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"chirality-embedded\",\"version\":");
                w.string(env!("CARGO_PKG_VERSION")).raw("},\"capabilities\":{\"experimentalApi\":true}}}");
            });
            if let Err(unsent) = sent {
                return Err(self.shared.unsent(&mut out, &mut st, unsent));
            }
            st.next_id += 1;
            st.slots[INITIALIZE] = Slot::waiting(id);
            self.shared.ledger.consumer_started();
            let end = consumer::End::new(self.shared.ledger.clone());
            st.consumer = Some(tokio::spawn(consumer::consume(self.shared.clone(), end)));
            Wait { shared: &self.shared, slot: INITIALIZE, done: false }
        };
        match wait.await? {
            Reply::Codex { code, message } => Err(EmbeddedError::Codex { code, message }),
            _ => Ok(()),
        }
    }

    /// Starts the one ephemeral thread with the policy given; once only.
    pub async fn open_thread(&self, options: &ThreadOptions) -> Result<OpenedThread, EmbeddedError> {
        let wait = self.shared.call(THREAD_START, |out, st, ledger, id| {
            if st.open_called {
                return Err(invalid("open_thread was called"));
            }
            if !st.initialized {
                return Err(invalid("not connected"));
            }
            let config = st.config.as_ref().ok_or(invalid("no configuration"))?;
            let offer = types::Offer {
                namespace: &st.namespace,
                description: &config.description,
                tools: &config.tools,
                work_dir: config.work_dir.to_str().unwrap_or_default(),
            };
            debug_assert_eq!(id, types::OPEN_THREAD_ID, "the size new checked");
            let sent = out.send(ledger, |w| types::thread_start(w, id, &offer, options));
            if sent.is_ok() {
                st.open_called = true;
                st.config = None;
            }
            Ok(sent)
        })?;
        match wait.await? {
            Reply::Opened(opened) => Ok(opened),
            reply => Err(codex(reply)),
        }
    }

    /// Starts a turn with `text`, only while remote control is `Disabled`, a
    /// thread is held and open, and nothing runs, waits or is in flight.
    pub async fn send_text(&self, text: &str) -> Result<TurnId, EmbeddedError> {
        let wait = self.shared.call(TURN_START, |out, st, ledger, id| {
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
            debug_assert!(st.record.as_ref().is_none_or(|r| r.pending().is_empty()), "no call pending without a turn");
            let sent = out.send(ledger, |w| {
                w.raw("{\"id\":").integer(id).raw(",\"method\":\"turn/start\",\"params\":{\"threadId\":").string(thread.id.as_str());
                w.raw(",\"input\":[{\"type\":\"text\",\"text\":").string(text).raw(",\"text_elements\":[]}]}}");
            });
            if sent.is_ok() {
                st.turns.starting();
            }
            Ok(sent)
        })?;
        match wait.await? {
            Reply::Started(turn) => Ok(turn),
            reply => Err(codex(reply)),
        }
    }

    /// Asks Codex to stop the running turn; returns on Codex's reply.
    pub async fn interrupt(&self) -> Result<(), EmbeddedError> {
        let wait = self.shared.call(TURN_INTERRUPT, |out, st, ledger, id| {
            let Some(thread) = st.thread.as_ref().filter(|t| t.open) else {
                return Err(invalid("no open thread"));
            };
            let Some(turn) = st.turns.running.as_ref() else {
                return Err(invalid("no turn runs"));
            };
            Ok(out.send(ledger, |w| {
                w.raw("{\"id\":").integer(id).raw(",\"method\":\"turn/interrupt\",\"params\":{\"threadId\":").string(thread.id.as_str());
                w.raw(",\"turnId\":").string(turn.as_str()).raw("}}");
            }))
        })?;
        match wait.await? {
            Reply::Interrupted => Ok(()),
            reply => Err(codex(reply)),
        }
    }

    /// Whether `call` is still pending: the host checks when it dequeues a
    /// `Call`, before it starts work.
    pub fn call_live(&self, call: &CallRef) -> bool {
        self.shared.call_live(call)
    }

    /// Answers a pending call. `Invalid` for a call retired, by close too
    /// (nothing is written), or over `result_bytes` or a frame (the call
    /// stays pending); after close, `Closed` for a call never issued.
    pub fn answer(&self, call: &CallRef, success: bool, text: &str) -> Result<(), EmbeddedError> {
        self.shared.answer(call, success, text)
    }

    /// The latest remote-control status Codex reported.
    pub fn remote_control(&self) -> Option<RemoteControl> {
        self.shared.lock_state().remote
    }

    /// Resolves once the consumer has ended and every charge outside the
    /// fixed row is released.
    pub fn finished(&self) -> Finished {
        Finished::new(self.shared.clone())
    }

    /// Closes: ends `to_codex`, fails pending callers, and frees every buffer
    /// but the fixed row. Idempotent; `HostClosed` never lowers a cause.
    pub fn close(&self) {
        let (mut out, mut st) = self.shared.lock();
        self.shared.close_step(&mut out, &mut st, TerminationCause::HostClosed);
    }
}

impl Drop for EmbeddedEngine {
    fn drop(&mut self) {
        self.close();
    }
}

impl EmbeddedEvents {
    pub async fn recv(&mut self) -> Option<EmbeddedEvent> {
        std::future::poll_fn(|cx| self.shared.next_event(Some(cx))).await
    }

    pub fn try_recv(&mut self) -> Result<EmbeddedEvent, TryRecvError> {
        match self.shared.next_event(None) {
            Poll::Ready(Some(event)) => Ok(event),
            Poll::Ready(None) => Err(TryRecvError::Disconnected),
            Poll::Pending => Err(TryRecvError::Empty),
        }
    }
}

impl Shared {
    fn lock(&self) -> (MutexGuard<'_, Output>, MutexGuard<'_, State>) {
        let out = self.output.lock().unwrap_or_else(|e| e.into_inner());
        (out, self.lock_state())
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Checks and writes a method's request under both locks, then waits in
    /// its slot. `write` returns whether its frame went out.
    fn call(
        &self,
        slot: usize,
        write: impl FnOnce(&mut Output, &mut State, &Arc<Ledger>, i64) -> Result<Result<(), Unsent>, EmbeddedError>,
    ) -> Result<Wait<'_>, EmbeddedError> {
        let (mut out, mut st) = self.lock();
        if st.closed {
            return Err(closed(&st));
        }
        if st.in_flight(slot) {
            return Err(invalid("already in flight"));
        }
        let id = st.next_id;
        if let Err(unsent) = write(&mut out, &mut st, &self.ledger, id)? {
            return Err(self.unsent(&mut out, &mut st, unsent));
        }
        st.next_id += 1;
        st.slots[slot] = Slot::waiting(id);
        Ok(Wait { shared: self, slot, done: false })
    }

    /// A frame not sent: too long is `Invalid`; a fault closes.
    fn unsent(&self, out: &mut Output, st: &mut State, unsent: Unsent) -> EmbeddedError {
        match unsent {
            Unsent::TooLong => invalid("the frame is over 131,071 bytes"),
            Unsent::Cause(cause) => {
                self.close_step(out, st, cause);
                closed(st)
            }
        }
    }

    /// The close step, with both locks held: synchronous, awaiting nothing.
    /// Once closed, it only raises the latched cause.
    fn close_step(&self, out: &mut Output, st: &mut State, cause: TerminationCause) {
        if st.closed {
            cause::raise(&mut st.cause, cause);
            return;
        }
        // Nothing more is admitted, published or written.
        st.closed = true;
        out.to_codex = None;
        st.transport = None;
        // Frames Codex sent before its output ended still count, classified
        // while the record, thread, turn and names are held.
        let mut latched = Some(cause);
        if let TerminationCause::Transport(_) = cause {
            self.drain(out, st, &mut latched);
        }
        st.cause = latched;
        let cause = latched.unwrap_or(cause);
        for slot in &mut st.slots {
            if let Slot::Waiting { waker: Some(waker), .. } = std::mem::replace(slot, Slot::Free) {
                waker.wake();
            }
        }
        st.config = None;
        out.writer = None;
        st.record = None;
        st.ring = None;
        st.from_codex = None;
        if let Some(consumer) = st.consumer.take() {
            consumer.abort();
        }
        st.terminal = Terminal::Closed(cause);
        if let Some(reader) = st.reader.take() {
            reader.wake();
        }
        self.ledger.mark_closed();
    }

    /// The next event; `Closed` once closed, then `None`.
    fn next_event(&self, cx: Option<&mut Context<'_>>) -> Poll<Option<EmbeddedEvent>> {
        let mut st = self.lock_state();
        if let Some(event) = st.ring.as_mut().and_then(Ring::pop) {
            return Poll::Ready(Some(event));
        }
        match st.terminal {
            Terminal::Closed(cause) => {
                st.terminal = Terminal::Read;
                Poll::Ready(Some(EmbeddedEvent::Closed { cause }))
            }
            Terminal::Read => Poll::Ready(None),
            Terminal::Open => {
                if let Some(cx) = cx {
                    st.reader = Some(cx.waker().clone());
                }
                Poll::Pending
            }
        }
    }
}

// ---------- the engine's state ----------

/// The control block: the ledger, then the two locks, always taken writer
/// first, then state.
struct Shared {
    ledger: Arc<Ledger>,
    output: Mutex<Output>,
    state: Mutex<State>,
}

/// The writer and the host's `to_codex`, under the writer lock.
struct Output {
    writer: Option<(Writer, Charge)>,
    to_codex: Option<mpsc::Sender<String>>,
}

/// Why a frame was not sent.
enum Unsent {
    TooLong,
    Cause(TerminationCause),
}

struct State {
    closed: bool,
    /// Latched once, only ever raised.
    cause: Option<TerminationCause>,
    policy: EmbeddedPolicy,
    /// The whole transport, until `connect`.
    transport: Option<HostTransport>,
    /// Codex's frames from `connect`, polled only under the locks.
    from_codex: Option<mpsc::Receiver<String>>,
    /// Tools, description and `work_dir`, until `open_thread` writes them.
    config: Option<Config>,
    namespace: String,
    /// The namespace's tools, for admission.
    tool_names: Vec<String>,
    limits: EmbeddedLimits,
    /// The turn's requests and the calls pending.
    record: Option<calls::Record>,
    /// Calls admitted in the session: the next call's generation.
    calls_issued: u64,
    connect_called: bool,
    open_called: bool,
    initialized: bool,
    next_id: i64,
    slots: [Slot; REPLY_SLOTS],
    remote: Option<RemoteControl>,
    thread: Option<Held>,
    turns: Turns,
    ring: Option<Ring>,
    reader: Option<Waker>,
    terminal: Terminal,
    consumer: Option<JoinHandle<()>>,
}

struct Config {
    tools: String,
    description: String,
    work_dir: PathBuf,
    _charge: Charge,
}

/// The terminal slot: `Closed` once closed, until it is read.
#[derive(Clone, Copy)]
enum Terminal {
    Open,
    Closed(TerminationCause),
    Read,
}

impl Shared {
    fn new(config: EmbeddedConfig, ledger: Arc<Ledger>, names: &ToolNames) -> Result<Shared, Fault> {
        let EmbeddedConfig { transport, work_dir, namespace, namespace_description, tools, limits, policy } = config;
        // In the fixed row.
        let tool_names = names.iter().map(str::to_owned).collect();
        let held = class(tools.capacity() as u64) + class(namespace_description.capacity() as u64) + class(work_dir.capacity() as u64);
        let config = Config { tools, description: namespace_description, work_dir, _charge: ledger.charge(held)? };
        let writer_charge = ledger.charge(class(FRAME_TEXT as u64))?;
        let writer = Writer::new();
        let ring = Ring::new(&ledger, budget::ring_slots(&limits) as usize)?;
        let record = calls::Record::new(&ledger, limits.calls_per_turn)?;
        let state = State {
            closed: false,
            cause: None,
            policy,
            transport: Some(transport),
            from_codex: None,
            config: Some(config),
            namespace,
            tool_names,
            limits,
            record: Some(record),
            calls_issued: 0,
            connect_called: false,
            open_called: false,
            initialized: false,
            next_id: 1,
            slots: [const { Slot::Free }; REPLY_SLOTS],
            remote: None,
            thread: None,
            turns: Turns::default(),
            ring: Some(ring),
            reader: None,
            terminal: Terminal::Open,
            consumer: None,
        };
        let output = Output { writer: Some((writer, writer_charge)), to_codex: None };
        Ok(Shared { ledger, output: Mutex::new(output), state: Mutex::new(state) })
    }
}

impl Output {
    /// Builds a frame in the writer buffer and sends a copy, charged until
    /// `try_send` takes it.
    fn send(&mut self, ledger: &Arc<Ledger>, build: impl FnOnce(&mut Writer)) -> Result<(), Unsent> {
        let (Some((writer, _)), Some(to_codex)) = (self.writer.as_mut(), self.to_codex.as_ref()) else {
            return Err(Unsent::Cause(TransportEnd::OutputClosed.into()));
        };
        build(writer.begin());
        let text = writer.text().ok_or(Unsent::TooLong)?;
        let charge = ledger.charge(class(text.len() as u64)).map_err(|fault| Unsent::Cause(fault.into()))?;
        // The copy is freed before its charge is released.
        let (end, copy) = match to_codex.try_send(text.to_owned()) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Full(copy)) => (TransportEnd::OutputFull, copy),
            Err(TrySendError::Closed(copy)) => (TransportEnd::OutputClosed, copy),
        };
        drop(copy);
        drop(charge);
        Err(Unsent::Cause(end.into()))
    }
}

impl State {
    fn in_flight(&self, slot: usize) -> bool {
        !matches!(self.slots[slot], Slot::Free)
    }
}

fn invalid(reason: &'static str) -> EmbeddedError {
    EmbeddedError::Invalid { reason }
}

fn closed(st: &State) -> EmbeddedError {
    EmbeddedError::Closed { cause: st.cause.unwrap_or(TerminationCause::HostClosed) }
}

fn codex(reply: Reply) -> EmbeddedError {
    match reply {
        Reply::Codex { code, message } => EmbeddedError::Codex { code, message },
        _ => EmbeddedError::Closed { cause: TerminationCause::Protocol(Fault::InvalidFrame) },
    }
}

#[cfg(test)]
mod bounds_tests;
#[cfg(test)]
mod calls_tests;
#[cfg(test)]
mod close_tests;
#[cfg(test)]
mod drain_tests;
#[cfg(test)]
mod offer_tests;
#[cfg(test)]
mod strict_tests;
#[cfg(test)]
mod tests;
