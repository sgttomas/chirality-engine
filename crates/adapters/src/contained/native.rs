//! A contained session for suppliers that run one process per thread. A
//! protocol supplies the startup exchange, prompt and Stop, and classifies
//! its frames. One reader and one writer serve the whole session.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};
use tokio::sync::Notify;

use super::budget::{Charge, Ledger, Ring, Task, class};
use super::wire::Writer;
use super::{
    BoundaryCause, Catalog, ContainedConfig, ContainedError, ContainedEvent, ContainedLimits, Fault, Finished, ItemActivity, Method, TerminationCause,
    TransportEnd, check_activity, limits, raise, wire,
};
use crate::api::{ProjectId, ThreadId, TurnId, check_namespaces};
use crate::frames::{FrameError, FrameSink, FrameSource, Frames, Supplier};
use crate::mcp::{Bridge, Contained, Endpoint, Server, TurnLease};

#[derive(PartialEq, Eq)]
pub(crate) enum LeaseStart {
    Confirmed,
    PromptWritten,
}

enum Write {
    Control,
    Prompt(TurnId),
}

pub(crate) trait Protocol: Send {
    fn lease_start(&self) -> LeaseStart {
        LeaseStart::Confirmed
    }
    fn setup(&mut self, w: &mut Writer, endpoint: &Endpoint, cwd: &str);
    fn thread(&self) -> &str;
    fn prompt(&mut self, w: &mut Writer, turn: &str, text: &str);
    fn interrupt(&mut self, w: &mut Writer);
    fn receive<'a>(&mut self, text: &'a str, server: &Server, turn: Option<&str>) -> Result<Incoming<'a>, TerminationCause>;
}

pub(crate) enum Incoming<'a> {
    Setup(Progress),
    Ignore,
    Note(Method, Option<ItemActivity>, Option<&'a str>),
}

#[derive(PartialEq, Eq)]
pub(crate) enum Progress {
    Next,
    Retry,
    Discover,
    Ready,
}

pub(crate) struct Session(Arc<Shared>);
pub struct ContainedEvents(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    ledger: Arc<Ledger>,
    changed: Notify,
}

type Read = Pin<Box<dyn Future<Output = (Box<dyn FrameSource>, Result<Vec<u8>, FrameError>)> + Send>>;

struct State {
    protocol: Box<dyn Protocol>,
    cwd: String,
    project: ProjectId,
    limits: ContainedLimits,
    frames: Option<Frames>,
    catalog: Option<Catalog>,
    plane: Option<Arc<Bridge>>,
    setup: Option<Progress>,
    ready: bool,
    turn: Option<TurnId>,
    lease: Option<TurnLease>,
    interrupted: bool,
    writer: Option<(Writer, Charge)>,
    queued: Option<Write>,
    reading: Option<Read>,
    ring: Option<Ring>,
    reader: Option<Waker>,
    cause: Option<TerminationCause>,
    terminal: Option<TerminationCause>,
    pending_close: Option<(Arc<dyn FrameSink>, Task)>,
}

pub(crate) fn invalid(reason: &'static str) -> ContainedError {
    ContainedError::Invalid { reason }
}

impl Session {
    pub(crate) fn new(config: ContainedConfig, protocol: impl Protocol + 'static) -> Result<(Self, ContainedEvents), ContainedError> {
        let ContainedConfig { frames, project, work_dir, catalog, limits } = config;
        limits.check().map_err(invalid)?;
        if !(1..=256).contains(&project.0.len()) {
            return Err(invalid("the project is empty or over 256 bytes"));
        }
        let cwd = work_dir
            .to_str()
            .filter(|p| work_dir.is_absolute() && p.len() <= 1024)
            .ok_or(invalid("work_dir is not an absolute UTF-8 path of at most 1,024 bytes"))?;
        if catalog.namespace.tools.len() > 64 || check_namespaces(std::slice::from_ref(&catalog.namespace)).is_err() {
            return Err(invalid("invalid contained catalog"));
        }
        let ledger = Ledger::new(limits.session_bytes(), limits.event_bytes as u64);
        let ring = Ring::new(&ledger, limits.ring_slots() as usize).expect("ring row");
        let reserved = ledger.charge(limits::WRITER).expect("writer row");
        let state = State {
            protocol: Box::new(protocol),
            cwd: cwd.to_owned(),
            project: ProjectId(project.0.as_str().to_owned()),
            limits,
            frames: Some(frames),
            catalog: Some(catalog),
            plane: None,
            setup: None,
            ready: false,
            turn: None,
            lease: None,
            interrupted: false,
            writer: Some((Writer::new(), reserved)),
            queued: None,
            reading: None,
            ring: Some(ring),
            reader: None,
            cause: None,
            terminal: None,
            pending_close: None,
        };
        let shared = Arc::new(Shared { state: Mutex::new(state), ledger, changed: Notify::new() });
        Ok((Self(shared.clone()), ContainedEvents(shared)))
    }

    fn registration(&self, limits: ContainedLimits) -> Contained {
        let weak = Arc::downgrade(&self.0);
        Contained {
            connections: limits.connections as usize,
            calls: limits.calls as usize,
            catalog_bytes: limits.catalog_bytes as usize,
            refused: Arc::new(move |reason| {
                if let Some(shared) = weak.upgrade() {
                    let mut st = shared.lock();
                    if st.cause.is_none() {
                        shared.close(&mut st, TerminationCause::Boundary(BoundaryCause::BridgeRefusal(reason)));
                    }
                }
            }),
        }
    }

    // A close while the bridge starts leaves no transport for the worker.
    // The startup task then owns bridge shutdown through completion.
    fn attach(&self, plane: Bridge, task: Task) -> Result<(), ContainedError> {
        let plane = Arc::new(plane);
        {
            let mut st = self.0.lock();
            let Some(Frames { source, sink, supplier }) = st.frames.take() else {
                tokio::spawn(async move {
                    plane.close().await;
                    drop(task);
                });
                return st.open();
            };
            st.plane = Some(plane.clone());
            let read_row = self.0.ledger.charge(limits::READ).expect("read row");
            st.reading = Some(read(source));
            tokio::spawn(self.0.clone().run(plane, sink, supplier, task, read_row));
        }
        Ok(())
    }

    pub(crate) async fn connect(&self) -> Result<(), ContainedError> {
        let (catalog, limits, task) = {
            let mut st = self.0.lock();
            st.open()?;
            (st.catalog.take().ok_or(invalid("connect was called"))?, st.limits, self.0.ledger.task())
        };
        let contained = self.registration(limits);
        let handler = catalog.handler;
        let plane = Bridge::start_contained(&catalog.namespace, limits.plane(), contained, move |call| handler(call))
            .await
            .map_err(|_| invalid("the tool plane did not start"))?;
        drop(catalog.namespace);
        self.attach(plane, task)?;
        loop {
            self.0
                .queue(|state, w| {
                    let plane = state.plane.as_ref().expect("startup has a bridge");
                    state.protocol.setup(w, plane.endpoint(), &state.cwd);
                    Ok(((), Write::Control))
                })
                .await?;
            let (next, plane) = loop {
                let changed = self.0.changed.notified();
                {
                    let mut st = self.0.lock();
                    st.open()?;
                    if let Some(next) = st.setup.take() {
                        break (next, st.plane.clone().expect("startup has a bridge"));
                    }
                }
                changed.await;
            };
            match next {
                Progress::Ready | Progress::Discover => {
                    if next == Progress::Discover && plane.endpoint().wait_for_discovery().await.is_err() {
                        let mut st = self.0.lock();
                        st.open()?;
                        self.0.close(&mut st, TerminationCause::StrictPolicy(super::PolicyViolation::McpServerStatus));
                        return st.open();
                    }
                    let mut st = self.0.lock();
                    st.open()?;
                    plane.hold(ThreadId(st.protocol.thread().to_owned())).map_err(|_| invalid("invalid session thread"))?;
                    st.ready = true;
                    return Ok(());
                }
                Progress::Retry => tokio::time::sleep(std::time::Duration::from_millis(75)).await,
                Progress::Next => {}
            }
        }
    }

    pub(crate) async fn send_text(&self, text: &str) -> Result<TurnId, ContainedError> {
        self.0
            .queue(|st, w| {
                if !st.ready || st.turn.is_some() {
                    return Err(invalid("no idle session"));
                }
                let turn = TurnId(uuid::Uuid::new_v4().to_string());
                st.protocol.prompt(w, &turn.0, text);
                if w.text().is_some() {
                    st.turn = Some(turn.clone());
                    st.interrupted = false;
                }
                Ok((turn.clone(), Write::Prompt(turn)))
            })
            .await
    }

    pub(crate) async fn interrupt(&self) -> Result<(), ContainedError> {
        let mut st = self.0.lock();
        st.open()?;
        if st.turn.is_none() || st.interrupted {
            return Err(invalid("no interruptible turn"));
        }
        st.lease = None;
        st.interrupted = true;
        // A prompt still in flight owns the only writer. Its successful
        // completion sends Stop instead of granting a lease.
        if st.queued.is_none() {
            st.queue_interrupt();
            self.0.changed.notify_waiters();
        }
        Ok(())
    }

    pub(crate) fn close(&self, cause: TerminationCause) {
        self.0.close(&mut self.0.lock(), cause);
    }

    pub(crate) fn terminal_cause(&self) -> Option<TerminationCause> {
        self.0.lock().cause
    }

    pub(crate) fn finished(&self) -> Finished {
        let closing =
            self.0.lock().pending_close.take().map(|(sink, task)| -> Pin<Box<dyn Future<Output = ()> + Send>> { Box::pin(end_input(sink, task)) });
        Finished::new(self.0.clone(), self.0.ledger.clone(), closing)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close(TerminationCause::HostClosed);
    }
}

impl ContainedEvents {
    pub async fn recv(&mut self) -> Option<ContainedEvent> {
        poll_fn(|cx| self.0.lock().event(Some(cx))).await
    }

    pub fn try_recv(&mut self) -> Result<Option<ContainedEvent>, ContainedError> {
        let mut st = self.0.lock();
        match st.event(None) {
            Poll::Ready(Some(event)) => Ok(Some(event)),
            Poll::Ready(None) => st.open().map(|_| None),
            Poll::Pending => Ok(None),
        }
    }
}

impl State {
    fn queue_interrupt(&mut self) {
        let (writer, _) = self.writer.as_mut().expect("idle writer");
        self.protocol.interrupt(writer.begin());
        self.queued = Some(Write::Control);
    }

    fn begin(&mut self, turn: TurnId) -> Result<(), Fault> {
        let plane = self.plane.as_ref().expect("connected bridge");
        let thread = ThreadId(self.protocol.thread().to_owned());
        self.lease = Some(plane.begin(thread, turn, self.project.clone()).map_err(|_| Fault::WrongTurn)?);
        Ok(())
    }

    fn open(&self) -> Result<(), ContainedError> {
        self.cause.map_or(Ok(()), |cause| Err(ContainedError::Closed { cause }))
    }

    fn event(&mut self, cx: Option<&mut Context<'_>>) -> Poll<Option<ContainedEvent>> {
        if let Some(event) = self.ring.as_mut().and_then(Ring::pop) {
            return Poll::Ready(Some(event));
        }
        if self.cause.is_some() {
            return Poll::Ready(self.terminal.take().map(|cause| ContainedEvent::Closed { cause }));
        }
        if let Some(cx) = cx {
            self.reader = Some(cx.waker().clone());
        }
        Poll::Pending
    }
}

async fn end_input(sink: Arc<dyn FrameSink>, task: Task) {
    sink.close().await;
    drop(task);
}

fn read(mut source: Box<dyn FrameSource>) -> Read {
    let next = async move {
        let frame = source.next().await;
        (source, frame)
    };
    debug_assert!(std::mem::size_of_val(&next) as u64 <= limits::READ);
    Box::pin(next)
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn queue<T>(&self, write: impl FnOnce(&mut State, &mut Writer) -> Result<(T, Write), ContainedError>) -> Result<T, ContainedError> {
        loop {
            let changed = self.changed.notified();
            {
                let mut st = self.lock();
                st.open()?;
                if st.queued.is_none()
                    && let Some((mut w, charge)) = st.writer.take()
                {
                    let result = write(&mut st, w.begin());
                    let fits = w.text().is_some();
                    st.writer = Some((w, charge));
                    let (result, kind) = result?;
                    if !fits {
                        return Err(invalid("the frame is over 131,071 bytes"));
                    }
                    st.queued = Some(kind);
                    self.changed.notify_waiters();
                    return Ok(result);
                }
            }
            changed.await;
        }
    }

    fn close(&self, st: &mut State, cause: TerminationCause) {
        if st.cause.is_some() {
            raise(&mut st.cause, cause);
            return;
        }
        st.lease = None;
        st.cause = Some(cause);
        if matches!(cause, TerminationCause::Transport(_)) {
            self.drain(st);
        }
        st.terminal = st.cause;
        st.reading = None;
        st.catalog = None;
        st.plane = None;
        st.ring = None;
        st.writer = None;
        if let Some(Frames { sink, .. }) = st.frames.take() {
            let task = self.ledger.task();
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => drop(runtime.spawn(end_input(sink, task))),
                Err(_) => st.pending_close = Some((sink, task)),
            }
        }
        if let Some(reader) = st.reader.take() {
            reader.wake();
        }
        self.changed.notify_waiters();
        self.ledger.mark_closed();
    }

    async fn run(self: Arc<Self>, plane: Arc<Bridge>, sink: Arc<dyn FrameSink>, supplier: Supplier, task: Task, read_row: Charge) {
        tokio::select! {
            biased;
            () = poll_fn(|cx| self.consume(cx)) => {},
            () = self.write(&sink) => {},
        }
        drop((read_row, supplier));
        tokio::join!(plane.close(), sink.close());
        drop(plane);
        drop(task);
    }

    async fn write(&self, sink: &Arc<dyn FrameSink>) {
        loop {
            let changed = self.changed.notified();
            let next = {
                let mut st = self.lock();
                if st.cause.is_some() {
                    return;
                }
                if st.queued.is_some() { st.writer.take() } else { None }
            };
            let Some(writer) = next else {
                changed.await;
                continue;
            };
            let sent = tokio::select! {
                biased;
                () = self.closing() => return,
                sent = sink.send(writer.0.text().expect("queued frame").as_bytes()) => sent,
            };
            let mut st = self.lock();
            if st.cause.is_some() {
                return;
            }
            if sent.is_err() {
                self.close(&mut st, TransportEnd::OutputClosed.into());
                return;
            }
            st.writer = Some(writer);
            if let Some(Write::Prompt(turn)) = st.queued.take()
                && st.turn.as_ref() == Some(&turn)
            {
                if st.interrupted {
                    st.queue_interrupt();
                } else if st.protocol.lease_start() == LeaseStart::PromptWritten
                    && let Err(fault) = st.begin(turn)
                {
                    self.close(&mut st, fault.into());
                    return;
                }
            }
            self.changed.notify_waiters();
        }
    }

    async fn closing(&self) {
        loop {
            let changed = self.changed.notified();
            if self.lock().cause.is_some() {
                return;
            }
            changed.await;
        }
    }

    fn consume(&self, cx: &mut Context<'_>) -> Poll<()> {
        for _ in 0..32 {
            let mut st = self.lock();
            let Some(next) = st.reading.as_mut() else { return Poll::Ready(()) };
            let (source, frame) = std::task::ready!(next.as_mut().poll(cx));
            st.reading = None;
            let result = match frame {
                Ok(frame) => self.handle(&mut st, frame),
                Err(FrameError::TooLong) => Err(Fault::OverBudget.into()),
                Err(_) => Err(TransportEnd::InputEnded.into()),
            };
            if let Err(cause) = result {
                self.close(&mut st, cause);
                return Poll::Ready(());
            }
            st.reading = Some(read(source));
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    }

    // The failed write can race a frame already waiting in the host's
    // source. Classify the ready prefix under the same lock as the reader.
    fn drain(&self, st: &mut State) {
        let drain = poll_fn(|cx| {
            let mut left = None;
            while let Some(mut next) = st.reading.take() {
                let Poll::Ready((source, frame)) = next.as_mut().poll(cx) else {
                    break;
                };
                drop(next);
                let after = left.map_or_else(|| source.ready_len().unwrap_or(1023), |n: usize| n - 1);
                match frame {
                    Ok(frame) => {
                        if let Err(cause) = self.handle(st, frame) {
                            raise(&mut st.cause, cause);
                            if cause.ends_drain() {
                                break;
                            }
                        }
                    }
                    Err(FrameError::TooLong) => {
                        raise(&mut st.cause, Fault::OverBudget.into());
                        break;
                    }
                    Err(_) => break,
                }
                if after == 0 {
                    break;
                }
                left = Some(after);
                st.reading = Some(read(source));
            }
            Poll::Ready(())
        });
        let _ = std::pin::pin!(tokio::task::coop::unconstrained(drain)).poll(&mut Context::from_waker(Waker::noop()));
    }

    fn handle(&self, st: &mut State, frame: Vec<u8>) -> Result<(), TerminationCause> {
        if frame.capacity() as u64 > limits::FRAME_HAND {
            return Err(Fault::OverBudget.into());
        }
        let _hand = self.ledger.charge(class(frame.capacity() as u64))?;
        let _decoding = self.ledger.charge(limits::DECODING)?;
        let text = String::from_utf8(frame).map_err(|_| Fault::InvalidFrame)?;
        if !wire::prescan(&text) {
            return Err(Fault::InvalidFrame.into());
        }
        let plane = st.plane.as_ref().expect("reader has a bridge");
        let incoming = st.protocol.receive(wire::trim(&text), &plane.endpoint().servers()[0], st.turn.as_ref().map(|t| t.0.as_str()))?;
        let (method, activity, status) = match incoming {
            Incoming::Ignore => return Ok(()),
            Incoming::Setup(progress) => {
                if st.ready || st.setup.is_some() {
                    return Err(Fault::InvalidFrame.into());
                }
                if st.cause.is_none() {
                    st.setup = Some(progress);
                    self.changed.notify_waiters();
                }
                return Ok(());
            }
            Incoming::Note(method, activity, status) => (method, activity, status),
        };
        check_activity(activity)?;
        if st.cause.is_some() {
            return Ok(());
        }
        if method == Method::TurnStarted && !st.interrupted && st.protocol.lease_start() == LeaseStart::Confirmed {
            st.begin(st.turn.clone().ok_or(Fault::WrongTurn)?)?;
        } else if method == Method::TurnCompleted {
            st.lease = None;
        }
        let turn = st.turn.as_ref().ok_or(Fault::WrongTurn)?;
        let ring = st.ring.as_mut().ok_or(Fault::OverBudget)?;
        if ring.is_full() {
            return Err(Fault::OverBudget.into());
        }
        let bytes = class(turn.0.len() as u64) + class(text.len() as u64) + status.map_or(0, |s| class(s.len() as u64));
        let charge = self.ledger.charge_event(bytes)?;
        let event = ContainedEvent::Notification {
            method,
            activity,
            turn: Some(turn.clone()),
            item: None,
            status: status.map(str::to_owned),
            json: text.as_str().to_owned(),
        };
        debug_assert_eq!(bytes, super::event_bytes(&event));
        ring.push(event, charge);
        if method == Method::TurnCompleted {
            st.turn = None;
        }
        if let Some(reader) = st.reader.take() {
            reader.wake();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;
