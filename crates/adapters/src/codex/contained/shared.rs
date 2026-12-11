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

/// The most frames a drain reads from a source that cannot tell how many it has ready.
pub(crate) const DRAIN_FRAMES: usize = 1024;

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
    writer_charge: Option<Charge>,
    /// A sink closed outside a runtime, and its task, for `finished` to close.
    pub(crate) pending_close: Option<(Arc<dyn FrameSink>, Task)>,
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
    pub(crate) reading: Option<Read>,
    /// The pending read's row, charged at `new` and released at close.
    pub(crate) read_row: Option<Charge>,
    pub(crate) supplier: Option<Supplier>,
    /// The catalog until `connect` gives it to the tool plane.
    pub(crate) catalog: Option<Catalog>,
    pub(crate) names: Names,
    pub(crate) work_dir: String,
    pub(crate) project: ProjectId,
    pub(crate) limits: ContainedLimits,
    pub(crate) plane: Option<Arc<Bridge>>,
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
        let output = Output { writer: Some(Writer::new()), frame: false, initialized: false, sink: Some(sink), closed: false, writer_charge: Some(charge), pending_close: None };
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
        // The writer task, which holds the plane too, closes it.
        st.plane = None;
        // A sink no writer task has taken: the session ends the supplier's input itself.
        if let Some(sink) = out.sink.take() {
            let task = self.ledger.task();
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => drop(runtime.spawn(close(sink, task))),
                // Outside a runtime, as from a drop on a thread of the host's:
                // `finished` closes it, and its task holds the session unfinished.
                Err(_) => out.pending_close = Some((sink, task)),
            }
        }
        // The writer task frees it when it comes back from the sink.
        if out.writer.is_some() {
            out.release_writer();
        }
        st.catalog = None;
        st.project = ProjectId(String::new());
        st.ring = None;
        st.reading = None;
        st.read_row = None;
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
    pub(crate) fn read(mut source: Box<dyn FrameSource>) -> Read {
        let next = async move {
            let frame = source.next().await;
            (source, frame)
        };
        debug_assert!(std::mem::size_of_val(&next) as u64 <= crate::contained::limits::READ);
        Box::pin(next)
    }

    /// Classifies, inside the close step, the frames the source has ready,
    /// never waiting: polls with a no-op waker and Tokio's cooperative
    /// budget off, until a frame is not ready or the input has ended. Each frame is charged and freed before the next; nothing is
    /// published, written or filled. Raises `latched` to the highest cause
    /// found, and stops at one nothing from the supplier outranks.
    fn drain(&self, out: &mut Output, st: &mut State, latched: &mut Option<TerminationCause>) {
        let drained = pin!(tokio::task::coop::unconstrained(poll_fn(|cx| {
            // The frames after the first that the source had ready then: those
            // that come while the drain reads are not read.
            let mut left: Option<usize> = None;
            loop {
                let Some(mut read) = st.reading.take() else { break };
                let Poll::Ready((source, frame)) = read.as_mut().poll(cx) else {
                    st.reading = Some(read);
                    break;
                };
                drop(read);
                let after = left.map_or_else(|| source.ready_len().unwrap_or(DRAIN_FRAMES - 1), |n| n - 1);
                left = Some(after);
                let frame = match frame {
                    Ok(frame) => frame,
                    Err(FrameError::TooLong) => {
                        raise(latched, Fault::OverBudget.into());
                        break;
                    }
                    Err(FrameError::Ended | FrameError::Io(_)) => break,
                };
                let handled = self.handle(out, st, frame, true);
                st.reading = Some(Shared::read(source));
                if let Err(cause) = handled {
                    raise(latched, cause);
                    if cause.ends_drain() {
                        break;
                    }
                }
                if after == 0 {
                    break;
                }
            }
            Poll::Ready(())
        })));
        // Always ready: the closure never returns `Pending`.
        let _ready = drained.poll(&mut Context::from_waker(Waker::noop()));
    }

    /// Hands the tool plane a turn's lease: its calls are admitted until it ends.
    pub(crate) fn begin(st: &mut State, thread: &str, turn: &str) {
        st.lease = st.plane.as_ref().and_then(|plane| plane.begin(ThreadId(thread.to_owned()), TurnId(turn.to_owned()), st.project.clone()).ok());
    }
}

/// The writer task: sends `initialized`, then the writer's frame, as each is
/// queued, holding no lock while it awaits the sink; a send that fails ends
/// the session, and a close ends a send still waiting. Once the session has
/// closed it ends the supplier's input and closes the tool plane.
pub(crate) async fn write(shared: Arc<Shared>, task: Task, plane: Arc<Bridge>) {
    const INITIALIZED: &[u8] = b"{\"method\":\"initialized\"}";
    // Taken, it is this task's to close; a session closed before this task ran has closed it.
    let sink = shared.output.lock().unwrap_or_else(|e| e.into_inner()).sink.take();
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
    shared.output.lock().unwrap_or_else(|e| e.into_inner()).release_writer();
    if let Some(sink) = sink {
        sink.close().await;
    }
    plane.close().await;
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

/// Ends the supplier's input, then the task that held the session unfinished.
pub(crate) async fn close(sink: Arc<dyn FrameSink>, task: Task) {
    sink.close().await;
    drop(task);
}
