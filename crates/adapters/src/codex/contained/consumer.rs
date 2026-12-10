//! The one consumer: each frame from Codex, handled before the next, gets the
//! first route that applies, and only it; with the turn rules and the catalog
//! policy, which ends the session on anything outside the catalog.

use std::sync::Arc;
use std::task::{Context, Poll};

use serde_json::value::RawValue;

use super::activity;
use super::replies::{absent, respond};
use super::shared::{Output, Shared, State};
use crate::api::TurnId;
use crate::contained::budget::{Ledger, Task, class};
use crate::contained::limits::{FRAME_HAND, SCAN_NESTING};
use crate::contained::wire::{self, Frame, IDENTITY};
use crate::contained::{BoundaryCause, ContainedEvent, Fault, ItemActivity, ItemRef, Method, PolicyViolation, RemoteControl, TerminationCause, TransportEnd, event_bytes};
use crate::frames::FrameError;

/// An identity the session holds, inline: the held thread and the turns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ident {
    len: u16,
    bytes: [u8; IDENTITY],
}

impl Ident {
    pub(crate) fn new(id: &str) -> Ident {
        let mut bytes = [0; IDENTITY];
        bytes[..id.len()].copy_from_slice(id.as_bytes());
        Ident { len: id.len() as u16, bytes }
    }

    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or_default()
    }
}

pub(crate) struct Held {
    pub(crate) id: Ident,
    pub(crate) open: bool,
}

/// The turn rule: the running turn, the last ended one, or, with a
/// `turn/start` in flight, the first new one.
#[derive(Default)]
pub(crate) struct Turns {
    pub(crate) running: Option<Ident>,
    last_ended: Option<Ident>,
    starting: bool,
    first_new: Option<Ident>,
    first_new_ended: bool,
}

impl Turns {
    /// A `turn/start` went out.
    pub(crate) fn starting(&mut self) {
        self.starting = true;
        self.first_new = None;
        self.first_new_ended = false;
    }

    /// Its reply: the turn runs unless it ended, or the thread closed, first.
    pub(crate) fn started(&mut self, id: Ident, thread_open: bool) -> Result<(), Fault> {
        self.starting = false;
        let ended = std::mem::take(&mut self.first_new_ended);
        if self.first_new.take().is_some_and(|first| first != id) {
            return Err(Fault::WrongTurn);
        }
        if !ended && thread_open {
            self.running = Some(id);
        }
        Ok(())
    }

    pub(crate) fn refused(&mut self) {
        self.starting = false;
        self.first_new = None;
        self.first_new_ended = false;
    }

    fn admits(&mut self, id: Ident) -> bool {
        if self.running == Some(id) || self.last_ended == Some(id) {
            return true;
        }
        match self.first_new {
            _ if !self.starting => false,
            None => {
                self.first_new = Some(id);
                true
            }
            Some(first) => first == id,
        }
    }

    fn completed(&mut self, id: Ident) {
        if self.running == Some(id) {
            self.running = None;
            self.last_ended = Some(id);
        } else if self.starting && self.first_new == Some(id) {
            self.first_new_ended = true;
            self.last_ended = Some(id);
        }
    }
}

/// The frames one poll of the consumer handles at most: well within the
/// runtime's cooperative budget, so the consumer yields before the runtime
/// makes it.
const FRAMES_PER_POLL: usize = 32;

/// The consumer task: polls the pending read, which the state owns, under
/// both locks, and handles each frame before it releases them; nothing is
/// awaited while a lock is held.
pub(crate) async fn consume(shared: Arc<Shared>, task: Task) {
    std::future::poll_fn(|cx| shared.poll_frames(cx)).await;
    drop(task);
}

impl Shared {
    /// Each frame ready, one at a time under both locks; `Ready` once closed.
    /// After [`FRAMES_PER_POLL`] it hands the worker back, woken to go on.
    fn poll_frames(&self, cx: &mut Context<'_>) -> Poll<()> {
        for _ in 0..FRAMES_PER_POLL {
            let (mut out, mut st) = self.lock();
            if st.closed {
                return Poll::Ready(());
            }
            let Some((read, _)) = st.reading.as_mut() else {
                return Poll::Ready(());
            };
            let Poll::Ready((source, frame)) = read.as_mut().poll(cx) else {
                return Poll::Pending;
            };
            st.reading = None;
            let ended = match frame {
                Err(FrameError::TooLong) => Err(Fault::OverBudget.into()),
                Err(FrameError::Ended | FrameError::Io(_)) => Err(TransportEnd::InputEnded.into()),
                Ok(frame) => self.handle(&mut out, &mut st, frame, false).and_then(|()| {
                    st.reading = Some(self.read(source)?);
                    Ok(())
                }),
            };
            if let Err(cause) = ended {
                self.close_step(&mut out, &mut st, cause);
            }
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    }

    /// The frame is the session's, at its capacity's class, until decoding
    /// ends; it is freed before its charge is released. Both nesting stacks a
    /// turn's scan holds at once are charged for every frame, since its route
    /// is known only once decoding begins. `classify_only` (the drain)
    /// publishes, writes and fills nothing.
    pub(crate) fn handle(&self, out: &mut Output, st: &mut State, frame: Vec<u8>, classify_only: bool) -> Result<(), TerminationCause> {
        let capacity = frame.capacity() as u64;
        if capacity > FRAME_HAND {
            return Err(Fault::OverBudget.into());
        }
        let hand = self.ledger.charge(class(capacity))?;
        let nesting = self.ledger.charge(SCAN_NESTING)?;
        let routed = match String::from_utf8(frame) {
            Ok(text) => route(&mut Cx { out, st, ledger: &self.ledger, queued: &self.queued, classify_only }, &text),
            Err(_) => Err(Fault::InvalidFrame.into()),
        };
        drop(nesting);
        drop(hand);
        routed
    }
}

pub(crate) struct Cx<'a> {
    pub(crate) out: &'a mut Output,
    pub(crate) st: &'a mut State,
    pub(crate) ledger: &'a Arc<Ledger>,
    /// Wakes the writer task for a frame the reply queued.
    pub(crate) queued: &'a tokio::sync::Notify,
    pub(crate) classify_only: bool,
}

fn route(cx: &mut Cx, text: &str) -> Result<(), TerminationCause> {
    match wire::frame(text).ok_or(Fault::InvalidFrame)? {
        Frame::Response { id, reply } => respond(cx, id, reply),
        // Calls go through the tool plane: a request to the client is a built-in's.
        Frame::Request => Err(TerminationCause::Boundary(BoundaryCause::SupplierRequest)),
        Frame::Notification { method, params } => notification(cx, method, params),
    }
}

// ---------- notifications ----------

#[derive(Clone, Copy)]
enum Route {
    ThreadStarted,
    ThreadClosed,
    ThreadStatus,
    TokenUsage,
    RateLimits,
    McpServer,
    Turn(Method),
    Item(Method),
    Delta(Method),
    Error,
    Warning(PolicyViolation),
}

fn table(method: &str) -> Option<Route> {
    Some(match method {
        "thread/started" => Route::ThreadStarted,
        "thread/closed" => Route::ThreadClosed,
        "thread/status/changed" => Route::ThreadStatus,
        "thread/tokenUsage/updated" => Route::TokenUsage,
        "account/rateLimits/updated" => Route::RateLimits,
        "mcpServer/startupStatus/updated" => Route::McpServer,
        "turn/started" => Route::Turn(Method::TurnStarted),
        "turn/completed" => Route::Turn(Method::TurnCompleted),
        "item/started" => Route::Item(Method::ItemStarted),
        "item/completed" => Route::Item(Method::ItemCompleted),
        "item/agentMessage/delta" => Route::Delta(Method::AgentMessageDelta),
        "item/reasoning/summaryTextDelta" => Route::Delta(Method::ReasoningSummaryDelta),
        "item/reasoning/summaryPartAdded" => Route::Delta(Method::ReasoningSummaryPart),
        "item/reasoning/textDelta" => Route::Delta(Method::ReasoningDelta),
        "error" => Route::Error,
        "warning" => Route::Warning(PolicyViolation::Warning),
        "configWarning" => Route::Warning(PolicyViolation::ConfigWarning),
        _ => return None,
    })
}

/// A notification's fields, still borrowed.
struct Note<'a> {
    method: Method,
    turn: Option<&'a str>,
    item: Option<(&'a str, Option<&'a str>)>,
    activity: Option<ItemActivity>,
    status: Option<&'a str>,
}

const PARAMS: [&str; 10] = ["threadId", "thread", "conversationId", "turnId", "turn", "item", "itemId", "status", "willRetry", "name"];

fn notification(cx: &mut Cx, method: &RawValue, params: Option<&RawValue>) -> Result<(), TerminationCause> {
    let json = params.map_or("{}", RawValue::get);
    let fields = params.and_then(|p| wire::pick(p.get(), PARAMS)).unwrap_or_default();
    let [thread_id, thread, conversation, ..] = fields;
    let thread_dot_id = thread.and_then(|t| wire::pick(t.get(), ["id"])).and_then(|[id]| id);
    let held = cx.st.thread.as_ref().map(|h| h.id);
    // A thread other than the held one's, or any before one is held.
    let mut on_held = [false; 3];
    let mut buf = [0; IDENTITY];
    for (at, field) in [thread_id, thread_dot_id, conversation].into_iter().enumerate() {
        let Some(id) = field.and_then(|f| wire::identity(f, &mut buf)) else {
            continue;
        };
        if !held.is_some_and(|h| h.as_str() == id) {
            return Err(TerminationCause::StrictPolicy(PolicyViolation::Unheld));
        }
        on_held[at] = true;
    }
    let constant = wire::constant(method);
    // Remote control: anything but `disabled` crosses the boundary.
    let status = fields[7].filter(|s| s.get().starts_with('"'));
    if let (Some("remoteControl/status/changed"), Some(status)) = (constant, status) {
        if wire::constant(status) != Some("disabled") {
            return Err(TerminationCause::Boundary(BoundaryCause::RemoteControlNotDisabled));
        }
        cx.st.remote = Some(RemoteControl::Disabled);
        return publish(cx, &[], || ContainedEvent::RemoteControl { status: RemoteControl::Disabled });
    }
    // Any notification on the held thread naming a turn the rule forbids.
    if on_held.contains(&true) {
        let turn_dot_id = fields[4].and_then(|t| wire::pick(t.get(), ["id"])).and_then(|[id]| id);
        for raw in [fields[3], turn_dot_id].into_iter().flatten() {
            if wire::identity(raw, &mut buf).is_some_and(|id| !cx.st.turns.admits(Ident::new(id))) {
                return Err(Fault::WrongTurn.into());
            }
        }
    }
    let (mut turn_buf, mut item_buf) = ([0; IDENTITY], [0; IDENTITY]);
    let route = constant.and_then(table).ok_or(TerminationCause::StrictPolicy(PolicyViolation::Unmapped))?;
    let note = decode(cx, route, &fields, on_held, &mut turn_buf, &mut item_buf)?.ok_or(TerminationCause::StrictPolicy(PolicyViolation::Unmapped))?;
    let (item_id, item_type) = note.item.map_or((None, None), |(id, kind)| (Some(id), kind));
    let parts = [note.turn, item_id, item_type, note.status, Some(json)].map(Option::unwrap_or_default);
    publish(cx, &parts, || ContainedEvent::Notification {
        method: note.method,
        turn: note.turn.map(|t| TurnId(t.to_owned())),
        item: item_id.map(|id| ItemRef { id: id.to_owned(), item_type: item_type.map(str::to_owned) }),
        activity: note.activity,
        status: note.status.map(str::to_owned),
        json: json.to_owned(),
    })
}

/// The method's required fields, `None` when one does not decode; the
/// catalog policy's cause for one that ends the session.
fn decode<'a>(
    cx: &mut Cx,
    route: Route,
    fields: &[Option<&'a RawValue>; 10],
    on_held: [bool; 3],
    turn_buf: &'a mut [u8; IDENTITY],
    item_buf: &'a mut [u8; IDENTITY],
) -> Result<Option<Note<'a>>, TerminationCause> {
    let [thread_id, _, _, turn_id, turn, item, item_id, status, will_retry, name] = *fields;
    let turn_fields = turn.and_then(|t| wire::pick(t.get(), ["id", "status", "items"]));
    let thread_ok = match route {
        Route::RateLimits => true,
        Route::ThreadStarted => on_held[1],
        Route::Warning(_) => on_held[0] || absent(thread_id),
        _ => on_held[0],
    };
    let turn_raw = match route {
        Route::Turn(_) => turn_fields.and_then(|[id, ..]| id),
        Route::TokenUsage | Route::Item(_) | Route::Delta(_) | Route::Error => turn_id,
        _ => None,
    };
    // A required turn that is a string but not an identity faults; the turn
    // rule has admitted the one that is.
    let mut turn_name = None;
    if let Some(raw) = turn_raw.filter(|r| r.get().starts_with('"'))
        && on_held[0]
    {
        turn_name = Some(wire::identity(raw, turn_buf).ok_or(Fault::InvalidFrame)?);
    }
    if !thread_ok || (turn_raw.is_some() && turn_name.is_none()) {
        return Ok(None);
    }
    let mut note = Note { method: Method::RateLimits, turn: turn_name, item: None, activity: None, status: None };
    note.method = match route {
        Route::RateLimits => Method::RateLimits,
        Route::ThreadStarted => Method::ThreadStarted,
        Route::TokenUsage => Method::TokenUsage,
        Route::ThreadClosed => return Err(TerminationCause::StrictPolicy(PolicyViolation::ThreadClosed)),
        Route::Warning(violation) => return Err(TerminationCause::StrictPolicy(violation)),
        Route::ThreadStatus => {
            let kind = status.and_then(|s| wire::pick(s.get(), ["type"])).and_then(|[kind]| kind).and_then(wire::constant);
            let Some(kind) = kind else { return Ok(None) };
            if !matches!(kind, "active" | "idle") {
                return Err(TerminationCause::StrictPolicy(PolicyViolation::ThreadStatus));
            }
            note.status = Some(kind);
            Method::ThreadStatus
        }
        Route::McpServer => {
            let (mut name_buf, kind) = ([0; IDENTITY], status.and_then(wire::constant));
            let Some(server) = name.and_then(|n| wire::identity(n, &mut name_buf)) else { return Ok(None) };
            if server != cx.st.names.namespace() || !matches!(kind, Some("starting" | "ready")) {
                return Err(TerminationCause::StrictPolicy(PolicyViolation::McpServerStatus));
            }
            note.status = kind;
            Method::McpServerStatus
        }
        Route::Turn(method) => {
            let Some([_, Some(status), items]) = turn_fields else {
                return Ok(None);
            };
            let Some(status) = wire::constant(status) else {
                return Ok(None);
            };
            if method == Method::TurnCompleted && status == "inProgress" {
                return Err(Fault::InvalidFrame.into());
            }
            note.status = Some(status);
            note.activity = activity::turn(items, &cx.st.names);
            method
        }
        Route::Item(method) => {
            let [id, kind, server, tool] = item.and_then(|i| wire::pick(i.get(), ["id", "type", "server", "tool"])).unwrap_or_default();
            let (Some(id), Some(kind)) = (id.and_then(|id| wire::identity(id, item_buf)), kind.and_then(wire::constant)) else {
                return Ok(None);
            };
            note.item = Some((id, Some(kind)));
            note.activity = Some(activity::item(kind, server, tool, &cx.st.names));
            method
        }
        Route::Delta(method) => {
            let Some(id) = item_id.and_then(|id| wire::identity(id, item_buf)) else {
                return Ok(None);
            };
            note.item = Some((id, None));
            method
        }
        Route::Error => match will_retry.and_then(wire::boolean) {
            Some(true) => Method::Retrying,
            Some(false) => return Err(TerminationCause::StrictPolicy(PolicyViolation::Error)),
            None => return Ok(None),
        },
    };
    if matches!(route, Route::Turn(_) | Route::TokenUsage | Route::Item(_) | Route::Delta(_) | Route::Error) && note.turn.is_none() {
        return Ok(None);
    }
    crate::contained::check_activity(note.activity)?;
    // The turn's end, applied before the event is published: its lease ends.
    if note.method == Method::TurnCompleted {
        cx.st.turns.completed(Ident::new(note.turn.unwrap_or_default()));
        if cx.st.turns.running.is_none() {
            cx.st.lease = None;
        }
    }
    Ok(Some(note))
}

// ---------- events ----------

/// Publishes an event into the ring: its strings (`parts`) charged before
/// `make` allocates them; a full ring ends the session.
pub(crate) fn publish(cx: &mut Cx, parts: &[&str], make: impl FnOnce() -> ContainedEvent) -> Result<(), TerminationCause> {
    if cx.classify_only {
        return Ok(());
    }
    let ring = cx.st.ring.as_mut().ok_or(Fault::OverBudget)?;
    if ring.is_full() {
        return Err(Fault::OverBudget.into());
    }
    let charge = cx.ledger.charge_event(parts.iter().map(|p| class(p.len() as u64)).sum())?;
    let event = make();
    debug_assert_eq!(event_bytes(&event), parts.iter().map(|p| class(p.len() as u64)).sum::<u64>());
    ring.push(event, charge);
    if let Some(reader) = cx.st.reader.take() {
        reader.wake();
    }
    Ok(())
}
