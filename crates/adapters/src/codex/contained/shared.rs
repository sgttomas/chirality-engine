//! The session's state under its two locks (always the writer's first, then
//! the state's), the close step, and the frames each way: one pending read of
//! the host's source, polled only under the locks, and one writer whose
//! frames a task of their own hands to the host's sink.

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::consumer::{Held, Turns};
use super::slots::{Slot, Wait};
use super::start::Names;
use crate::api::{ProjectId, ThreadId, TurnId};
use crate::contained::budget::{Charge, Ledger, Ring, Task, class};
use crate::contained::wire::Writer;
use crate::contained::{Catalog, ContainedError, ContainedEvent, ContainedLimits, Fault, RemoteControl, TerminationCause, TransportEnd, raise};
use crate::frames::{FrameError, FrameSink, FrameSource, Supplier};
use crate::mcp::{Bridge, TurnLease};

/// How many of the frames already sent a drain reads at most.
const DRAIN_FRAMES: usize = 256;

/// The next frame of the host's source, owning the source while it waits.
pub(crate) type Read = Pin<Box<dyn Future<Output = (Box<dyn FrameSource>, Result<Vec<u8>, FrameError>)> + Send>>;

/// The control block: the ledger, then the two locks.
pub(crate) struct Shared {
    pub(crate) ledger: Arc<Ledger>,
    pub(crate) output: Mutex<Output>,
    pub(crate) state: Mutex<State>,
    /// Wakes the writer task: a frame queued, or the session closed.
    pub(crate) queued: Notify,
    /// Wakes a caller waiting for the writer to come back.
    pub(crate) returned: Notify,
}

/// The writer and what waits to be written, under the writer lock.
pub(crate) struct Output {
    /// Here while none of its frames is being sent.
    pub(crate) writer: Option<Writer>,
    /// The writer holds a frame to send.
    pub(crate) frame: bool,
    /// `initialized` waits to be sent, before the writer's frame.
    pub(crate) initialized: bool,
    pub(crate) sink: Option<Arc<dyn FrameSink>>,
    pub(crate) closed: bool,
    /// The tool plane, once the session has closed, for the writer task to close.
    pub(crate) plane: Option<Bridge>,
    writer_charge: Option<Charge>,
}

impl Output {
    /// Frees the writer, once it is home or back from the sink.
    fn release_writer(&mut self) {
        self.writer = None;
        self.writer_charge = None;
    }
}

pub(crate) struct State {
    pub(crate) closed: bool,
    /// Latched once, only ever raised.
    pub(crate) cause: Option<TerminationCause>,
    pub(crate) source: Option<Box<dyn FrameSource>>,
    /// The pending read of the next frame, from `connect` on.
    pub(crate) reading: Option<(Read, Charge)>,
    pub(crate) supplier: Option<Supplier>,
    /// The catalog until `connect` gives it to the tool plane.
    pub(crate) catalog: Option<Catalog>,
    pub(crate) names: Names,
    pub(crate) work_dir: String,
    pub(crate) limits: ContainedLimits,
    pub(crate) plane: Option<Bridge>,
    /// The running turn's lease on the tool plane.
    pub(crate) lease: Option<TurnLease>,
    pub(crate) connect_called: bool,
    pub(crate) open_called: bool,
    pub(crate) initialized: bool,
    pub(crate) next_id: i64,
    pub(crate) slots: [Slot; crate::contained::limits::REPLY_SLOTS],
    pub(crate) remote: Option<RemoteControl>,
    pub(crate) thread: Option<Held>,
    pub(crate) turns: Turns,
    pub(crate) ring: Option<Ring>,
    pub(crate) reader: Option<Waker>,
    pub(crate) terminal: Terminal,
    pub(crate) consumer: Option<JoinHandle<()>>,
}

/// The terminal slot: `Closed` once closed, until it is read.
#[derive(Clone, Copy)]
pub(crate) enum Terminal {
    Open,
    Closed(TerminationCause),
    Read,
}

impl Shared {
    pub(crate) fn new(state: State, ledger: Arc<Ledger>, sink: Arc<dyn FrameSink>) -> Result<Shared, Fault> {
        let charge = ledger.charge(class(crate::contained::limits::FRAME_TEXT as u64))?;
        let output = Output { writer: Some(Writer::new()), frame: false, initialized: false, sink: Some(sink), closed: false, plane: None, writer_charge: Some(charge) };
        Ok(Shared { ledger, output: Mutex::new(output), state: Mutex::new(state), queued: Notify::new(), returned: Notify::new() })
    }

    pub(crate) fn lock(&self) -> (MutexGuard<'_, Output>, MutexGuard<'_, State>) {
        let out = self.output.lock().unwrap_or_else(|e| e.into_inner());
        (out, self.lock_state())
    }

    pub(crate) fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits for the writer to come back, then checks and queues a method's
    /// request under both locks, and waits in its slot.
    pub(crate) async fn call(
        &self,
        slot: usize,
        write: impl FnOnce(&mut Writer, &mut State, i64) -> Result<(), ContainedError>,
    ) -> Result<Wait<'_>, ContainedError> {
        let mut write = Some(write);
        loop {
            let returned = self.returned.notified();
            {
                let (mut out, mut st) = self.lock();
                if st.closed {
                    return Err(closed(&st));
                }
                if !matches!(st.slots[slot], Slot::Free) {
                    return Err(invalid("already in flight"));
                }
                let busy = out.frame;
                if let Some(writer) = out.writer.as_mut().filter(|_| !busy) {
                    let id = st.next_id;
                    (write.take().expect("written once"))(writer.begin(), &mut st, id)?;
                    if writer.text().is_none() {
                        return Err(invalid("the frame is over 131,071 bytes"));
                    }
                    out.frame = true;
                    self.queued.notify_one();
                    st.next_id += 1;
                    st.slots[slot] = Slot::waiting(id);
                    return Ok(Wait { shared: self, slot, done: false });
                }
            }
            returned.await;
        }
    }

    /// The close step, with both locks held: synchronous, awaiting nothing.
    /// Once closed, it only raises the latched cause.
    pub(crate) fn close_step(&self, out: &mut Output, st: &mut State, cause: TerminationCause) {
        if st.closed {
            raise(&mut st.cause, cause);
            return;
        }
        // Nothing more is admitted, published or written.
        st.closed = true;
        out.closed = true;
        // Frames the supplier sent before its transport ended still count,
        // classified while the thread, turn and names are held.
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
        st.lease = None;
        out.plane = st.plane.take();
        out.sink = None;
        // The writer task frees it when it comes back from the sink.
        if out.writer.is_some() {
            out.release_writer();
        }
        st.catalog = None;
        st.ring = None;
        st.reading = None;
        st.source = None;
        st.supplier = None;
        if let Some(consumer) = st.consumer.take() {
            consumer.abort();
        }
        st.terminal = Terminal::Closed(cause);
        if let Some(reader) = st.reader.take() {
            reader.wake();
        }
        self.queued.notify_one();
        self.returned.notify_waiters();
        self.ledger.mark_closed();
    }

    /// The next event; `Closed` once closed, then `None`.
    pub(crate) fn next_event(&self, cx: Option<&mut Context<'_>>) -> Poll<Option<ContainedEvent>> {
        let mut st = self.lock_state();
        if let Some(event) = st.ring.as_mut().and_then(Ring::pop) {
            return Poll::Ready(Some(event));
        }
        match st.terminal {
            Terminal::Closed(cause) => {
                st.terminal = Terminal::Read;
                Poll::Ready(Some(ContainedEvent::Closed { cause }))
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

    /// The next frame's read, charged; it owns `source` while it waits.
    pub(crate) fn read(&self, mut source: Box<dyn FrameSource>) -> Result<(Read, Charge), Fault> {
        let next = async move {
            let frame = source.next().await;
            (source, frame)
        };
        debug_assert!(std::mem::size_of_val(&next) as u64 <= crate::contained::limits::READ);
        let charge = self.ledger.charge(class(std::mem::size_of_val(&next) as u64))?;
        Ok((Box::pin(next), charge))
    }

    /// Classifies, inside the close step, the frames the source has ready,
    /// never waiting: at most [`DRAIN_FRAMES`] polls with a no-op waker and
    /// Tokio's cooperative budget off, stopping at the first that is not
    /// ready. Each frame is charged and freed before the next; nothing is
    /// published, written or filled. Raises `latched` to the highest cause
    /// found, and stops at one nothing from the supplier outranks.
    fn drain(&self, out: &mut Output, st: &mut State, latched: &mut Option<TerminationCause>) {
        let drained = pin!(tokio::task::coop::unconstrained(poll_fn(|cx| {
            for _ in 0..DRAIN_FRAMES {
                let Some((mut read, charge)) = st.reading.take() else { break };
                let Poll::Ready((source, frame)) = read.as_mut().poll(cx) else {
                    st.reading = Some((read, charge));
                    break;
                };
                drop((read, charge));
                let Ok(frame) = frame else { break };
                let handled = self.handle(out, st, frame, true);
                match self.read(source) {
                    Ok(next) => st.reading = Some(next),
                    Err(fault) => raise(latched, fault.into()),
                }
                if let Err(cause) = handled {
                    raise(latched, cause);
                    if cause.ends_drain() {
                        break;
                    }
                }
            }
            Poll::Ready(())
        })));
        // Always ready: the closure never returns `Pending`.
        let _ready = drained.poll(&mut Context::from_waker(Waker::noop()));
    }

    /// Hands the tool plane a turn's lease: its calls are admitted until it ends.
    pub(crate) fn begin(st: &mut State, thread: &str, turn: &str) {
        st.lease = st.plane.as_ref().and_then(|plane| plane.begin(ThreadId(thread.to_owned()), TurnId(turn.to_owned()), ProjectId(String::new())).ok());
    }
}

/// The writer task: sends `initialized`, then the writer's frame, as each is
/// queued, holding no lock while it awaits the sink; a send that fails ends
/// the session, and a close ends a send still waiting. Once the session has
/// closed it ends the supplier's input and closes the tool plane.
pub(crate) async fn write(shared: Arc<Shared>, task: Task) {
    const INITIALIZED: &[u8] = b"{\"method\":\"initialized\"}";
    let sink = shared.output.lock().unwrap_or_else(|e| e.into_inner()).sink.clone();
    while let Some(sink) = sink.as_ref() {
        let queued = shared.queued.notified();
        let next = {
            let mut out = shared.output.lock().unwrap_or_else(|e| e.into_inner());
            if out.closed {
                break;
            }
            if std::mem::take(&mut out.initialized) {
                Some(None)
            } else if out.frame {
                out.writer.take().map(Some)
            } else {
                None
            }
        };
        let Some(next) = next else {
            queued.await;
            continue;
        };
        let send = async {
            match &next {
                None => sink.send(INITIALIZED).await,
                Some(writer) => sink.send(writer.text().unwrap_or_default().as_bytes()).await,
            }
        };
        let sent = tokio::select! {
            biased;
            () = shared.closing() => None,
            sent = send => Some(sent),
        };
        let (mut out, mut st) = shared.lock();
        if let Some(writer) = next {
            out.writer = Some(writer);
            out.frame = false;
            shared.returned.notify_waiters();
        }
        if let Some(Err(_)) = sent {
            shared.close_step(&mut out, &mut st, TransportEnd::OutputClosed.into());
        }
    }
    let plane = {
        let mut out = shared.output.lock().unwrap_or_else(|e| e.into_inner());
        out.release_writer();
        out.sink = None;
        out.plane.take()
    };
    if let Some(sink) = sink {
        sink.close().await;
    }
    if let Some(plane) = plane {
        plane.close().await;
    }
    drop(task);
}

impl Shared {
    /// Resolves once the session has closed.
    async fn closing(&self) {
        loop {
            let queued = self.queued.notified();
            if self.output.lock().unwrap_or_else(|e| e.into_inner()).closed {
                return;
            }
            queued.await;
        }
    }
}

pub(crate) fn invalid(reason: &'static str) -> ContainedError {
    ContainedError::Invalid { reason }
}

pub(crate) fn closed(st: &State) -> ContainedError {
    ContainedError::Closed { cause: st.cause.unwrap_or(TerminationCause::HostClosed) }
}
