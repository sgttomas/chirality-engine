//! The one consumer: each frame from Codex, handled before the next, gets the
//! first route that applies, and only it; with the turn rules.

use std::sync::Arc;
use std::task::{Context, Poll};

use serde_json::value::RawValue;

use super::activity::{self, Catalog, ItemActivity};
use super::budget::{FRAME_HAND, Ledger, VALIDATION_NESTING, class, event_bytes};
use super::cause::{self, PolicyViolation, TerminationCause, TransportEnd};
use super::replies::{absent, respond};
use super::types::{EmbeddedEvent, Fault, ItemRef, Method, RemoteControl, TurnId};
use super::wire::{self, Frame, IDENTITY};
use super::{Output, Shared, State, calls};

/// An identity the engine holds, inline: the held thread and the turns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Ident {
    len: u16,
    bytes: [u8; IDENTITY],
}

impl Ident {
    pub(super) fn new(id: &str) -> Ident {
        let mut bytes = [0; IDENTITY];
        bytes[..id.len()].copy_from_slice(id.as_bytes());
        Ident { len: id.len() as u16, bytes }
    }

    pub(super) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or_default()
    }
}

pub(super) struct Held {
    pub(super) id: Ident,
    pub(super) open: bool,
}

/// The turn rule: the running turn, the last ended one, or, with a
/// `turn/start` in flight, the first new one.
#[derive(Default)]
pub(super) struct Turns {
    pub(super) running: Option<Ident>,
    last_ended: Option<Ident>,
    starting: bool,
    first_new: Option<Ident>,
    first_new_ended: bool,
}

impl Turns {
    /// A `turn/start` went out.
    pub(super) fn starting(&mut self) {
        self.starting = true;
        self.first_new = None;
        self.first_new_ended = false;
    }

    /// Its reply: the turn runs unless it ended, or the thread closed, first.
    pub(super) fn started(&mut self, id: Ident, thread_open: bool) -> Result<(), Fault> {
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

    pub(super) fn refused(&mut self) {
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

/// The consumer task: polls `from_codex`, which the state owns, under both
/// locks, and handles each frame before it releases them; nothing is awaited
/// while a lock is held, and no frame is held outside them. It keeps only its
/// end signal.
pub(super) async fn consume(shared: Arc<Shared>, end: End) {
    std::future::poll_fn(|task| shared.poll_frames(task)).await;
    drop(end);
}

/// The consumer's end: dropped, even by an abort before the task first runs,
/// it signals that the consumer has ended.
pub(super) struct End(Arc<Ledger>);

impl End {
    pub(super) fn new(ledger: Arc<Ledger>) -> End {
        End(ledger)
    }
}

impl Drop for End {
    fn drop(&mut self) {
        self.0.consumer_ended();
    }
}

impl Shared {
    /// Each frame ready, one at a time under both locks; `Ready` once closed.
    fn poll_frames(&self, task: &mut Context<'_>) -> Poll<()> {
        loop {
            let (mut out, mut st) = self.lock();
            if st.closed {
                return Poll::Ready(());
            }
            let Some(from_codex) = st.from_codex.as_mut() else {
                return Poll::Ready(());
            };
            let ended = match from_codex.poll_recv(task) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => Err(TransportEnd::InputEnded.into()),
                Poll::Ready(Some(frame)) => self.handle(&mut out, &mut st, frame, false),
            };
            if let Err(cause) = ended {
                self.close_step(&mut out, &mut st, cause);
            }
        }
    }

    /// The frame is the engine's, at its capacity's class, until decoding
    /// ends; it is freed before its charge is released. Both nesting stacks a
    /// turn's scan holds at once are precharged for every frame, since its
    /// route is known only once decoding begins. `classify_only` (the drain)
    /// publishes, writes, dispatches and fills nothing.
    pub(super) fn handle(&self, out: &mut Output, st: &mut State, frame: String, classify_only: bool) -> Result<(), TerminationCause> {
        let capacity = frame.capacity() as u64;
        if capacity > FRAME_HAND {
            return Err(Fault::OverBudget.into());
        }
        let hand = self.ledger.charge(class(capacity))?;
        let nesting = self.ledger.charge(VALIDATION_NESTING)?;
        let routed = route(&mut Cx { out, st, ledger: &self.ledger, classify_only }, &frame);
        drop(frame);
        drop(nesting);
        drop(hand);
        routed
    }
}

pub(super) struct Cx<'a> {
    pub(super) out: &'a mut Output,
    pub(super) st: &'a mut State,
    pub(super) ledger: &'a Arc<Ledger>,
    pub(super) classify_only: bool,
}

impl Cx<'_> {
    pub(super) fn catalog(&self) -> Catalog<'_> {
        Catalog { namespace: &self.st.namespace, tools: &self.st.tool_names }
    }
}

fn route(cx: &mut Cx, text: &str) -> Result<(), TerminationCause> {
    match wire::frame(text).ok_or(Fault::InvalidFrame)? {
        Frame::Response { id, reply } => respond(cx, id, reply),
        Frame::Request { id, method, params } => calls::request(cx, id, method, params),
        Frame::Notification { method, params } => notification(cx, method, params),
    }
}

// ---------- notifications ----------

/// What the routing table needs of a method.
#[derive(Clone, Copy)]
enum Route {
    ThreadStarted,
    ThreadClosed,
    ThreadStatus,
    TokenUsage,
    RateLimits,
    Turn(Method),
    Item(Method),
    Delta(Method),
    Error,
    Warning(Method),
}

fn table(method: &str) -> Option<Route> {
    Some(match method {
        "thread/started" => Route::ThreadStarted,
        "thread/closed" => Route::ThreadClosed,
        "thread/status/changed" => Route::ThreadStatus,
        "thread/tokenUsage/updated" => Route::TokenUsage,
        "account/rateLimits/updated" => Route::RateLimits,
        "turn/started" => Route::Turn(Method::TurnStarted),
        "turn/completed" => Route::Turn(Method::TurnCompleted),
        "item/started" => Route::Item(Method::ItemStarted),
        "item/completed" => Route::Item(Method::ItemCompleted),
        "item/agentMessage/delta" => Route::Delta(Method::AgentMessageDelta),
        "item/reasoning/summaryTextDelta" => Route::Delta(Method::ReasoningSummaryDelta),
        "item/reasoning/summaryPartAdded" => Route::Delta(Method::ReasoningSummaryPart),
        "item/reasoning/textDelta" => Route::Delta(Method::ReasoningDelta),
        "error" => Route::Error,
        "warning" => Route::Warning(Method::Warning),
        "configWarning" => Route::Warning(Method::ConfigWarning),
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

const PARAMS: [&str; 9] = ["threadId", "thread", "conversationId", "turnId", "turn", "item", "itemId", "status", "willRetry"];

fn notification(cx: &mut Cx, method: &RawValue, params: Option<&RawValue>) -> Result<(), TerminationCause> {
    let mut name_buf = [0; IDENTITY];
    let name = wire::identity(method, &mut name_buf).ok_or(Fault::InvalidFrame)?;
    let json = params.map_or("{}", RawValue::get);
    let fields = params.and_then(|p| wire::pick(p.get(), PARAMS)).unwrap_or_default();
    let [thread_id, thread, conversation, ..] = fields;
    let thread_dot_id = thread.and_then(|t| wire::pick(t.get(), ["id"])).and_then(|[id]| id);
    let held = cx.st.thread.as_ref().map(|h| h.id);
    // 5. A thread other than the held one's, or any before one is held.
    let mut on_held = [false; 3];
    let mut buf = [0; IDENTITY];
    for (at, field) in [thread_id, thread_dot_id, conversation].into_iter().enumerate() {
        let Some(id) = field.and_then(|f| wire::identity(f, &mut buf)) else {
            continue;
        };
        if held.is_some_and(|h| h.as_str() == id) {
            on_held[at] = true;
            continue;
        }
        cause::ending(cx.st, PolicyViolation::Unheld)?;
        return publish(cx, &[name, id, json], || EmbeddedEvent::Unheld { method: name.to_owned(), thread: id.to_owned(), json: json.to_owned() });
    }
    let constant = wire::constant(method);
    // 6. Remote control.
    let status = fields[7].filter(|s| s.get().starts_with('"'));
    if let (Some("remoteControl/status/changed"), Some(status)) = (constant, status) {
        let status = match wire::constant(status) {
            Some("disabled") => RemoteControl::Disabled,
            Some("connecting") => RemoteControl::Connecting,
            Some("connected") => RemoteControl::Connected,
            Some("errored") => RemoteControl::Errored,
            _ => RemoteControl::Other,
        };
        cause::remote_control(cx.st, status)?;
        cx.st.remote = Some(status);
        return publish(cx, &[], || EmbeddedEvent::RemoteControl { status });
    }
    // 7. Any notification on the held thread naming a turn the rule forbids.
    if on_held.contains(&true) {
        let turn_dot_id = fields[4].and_then(|t| wire::pick(t.get(), ["id"])).and_then(|[id]| id);
        for raw in [fields[3], turn_dot_id].into_iter().flatten() {
            if wire::identity(raw, &mut buf).is_some_and(|id| !cx.st.turns.admits(Ident::new(id))) {
                return Err(Fault::WrongTurn.into());
            }
        }
    }
    // 8. The table.
    let (mut turn_buf, mut item_buf) = ([0; IDENTITY], [0; IDENTITY]);
    let note = match constant.and_then(table) {
        Some(route) => decode(cx, route, &fields, on_held, &mut turn_buf, &mut item_buf)?,
        None => None,
    };
    let Some(note) = note else {
        // 9. Anything else.
        cause::ending(cx.st, PolicyViolation::Unmapped)?;
        let thread = on_held.contains(&true).then_some(held).flatten();
        let thread = thread.as_ref().map(Ident::as_str);
        return publish(cx, &[name, thread.unwrap_or_default(), json], || EmbeddedEvent::Unmapped {
            method: name.to_owned(),
            thread: thread.map(str::to_owned),
            json: json.to_owned(),
        });
    };
    cause::notification(cx.st, note.method, note.status, note.activity)?;
    let (item_id, item_type) = note.item.map_or((None, None), |(id, kind)| (Some(id), kind));
    let parts = [note.turn, item_id, item_type, note.status, Some(json)].map(Option::unwrap_or_default);
    publish(cx, &parts, || EmbeddedEvent::Notification {
        method: note.method,
        turn: note.turn.map(|t| TurnId(t.to_owned())),
        item: item_id.map(|id| ItemRef { id: id.to_owned(), item_type: item_type.map(str::to_owned) }),
        activity: note.activity,
        status: note.status.map(str::to_owned),
        json: json.to_owned(),
    })
}

/// Rule 8: the method's required fields, or `None` when one does not decode.
fn decode<'a>(
    cx: &mut Cx,
    route: Route,
    fields: &[Option<&'a RawValue>; 9],
    on_held: [bool; 3],
    turn_buf: &'a mut [u8; IDENTITY],
    item_buf: &'a mut [u8; IDENTITY],
) -> Result<Option<Note<'a>>, TerminationCause> {
    let [thread_id, _, _, turn_id, turn, item, item_id, status, will_retry] = *fields;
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
    // A required turn that is a string but not an identity faults; rule 7
    // has admitted the one that is.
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
        Route::ThreadClosed => Method::ThreadClosed,
        Route::TokenUsage => Method::TokenUsage,
        Route::Warning(method) => method,
        Route::ThreadStatus => {
            let kind = status.and_then(|s| wire::pick(s.get(), ["type"])).and_then(|[kind]| kind).and_then(wire::constant);
            let Some(kind) = kind else { return Ok(None) };
            note.status = Some(kind);
            Method::ThreadStatus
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
            note.activity = activity::turn(items, cx.catalog());
            method
        }
        Route::Item(method) => {
            let [id, kind, namespace, tool] = item.and_then(|i| wire::pick(i.get(), ["id", "type", "namespace", "tool"])).unwrap_or_default();
            let (Some(id), Some(kind)) = (id.and_then(|id| wire::identity(id, item_buf)), kind.and_then(wire::constant)) else {
                return Ok(None);
            };
            note.item = Some((id, Some(kind)));
            note.activity = Some(activity::item(kind, namespace, tool, cx.catalog()));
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
            Some(false) => Method::Error,
            None => return Ok(None),
        },
    };
    if matches!(route, Route::Turn(_) | Route::TokenUsage | Route::Item(_) | Route::Delta(_) | Route::Error) && note.turn.is_none() {
        return Ok(None);
    }
    // Effects, applied before the event is published: the turn rule's, and
    // retirement (by the call's item completing in the running turn, its
    // turn's end, or the thread's).
    let running = cx.st.turns.running.filter(|r| note.turn == Some(r.as_str()));
    let record = cx.st.record.as_mut();
    match (note.method, record) {
        (Method::TurnCompleted, record) => {
            cx.st.turns.completed(Ident::new(note.turn.unwrap_or_default()));
            if let (None, Some(record)) = (cx.st.turns.running, record) {
                record.retire_all();
            }
        }
        (Method::ItemCompleted, Some(record)) => {
            if let (Some(_), Some((id, Some("dynamicToolCall")))) = (running, note.item) {
                record.retire_call(id);
            }
        }
        (Method::ThreadClosed, record) => {
            if let Some(record) = record {
                record.retire_all();
            }
            if let Some(held) = cx.st.thread.as_mut() {
                held.open = false;
            }
        }
        _ => {}
    }
    Ok(Some(note))
}

// ---------- events ----------

/// Publishes an event into the ring: its strings (`parts`) charged before
/// `make` allocates them; a full ring faults.
pub(super) fn publish(cx: &mut Cx, parts: &[&str], make: impl FnOnce() -> EmbeddedEvent) -> Result<(), TerminationCause> {
    if cx.classify_only {
        return Ok(());
    }
    let ring = cx.st.ring.as_mut().ok_or(Fault::OverBudget)?;
    if ring.is_full() {
        return Err(Fault::OverBudget.into());
    }
    let charge = cx.ledger.charge_event(parts.iter().map(|p| class(p.len() as u64)).sum())?;
    let event = make();
    debug_assert_eq!(event_bytes(&event), charge_bytes(parts));
    ring.push(event, charge);
    if let Some(reader) = cx.st.reader.take() {
        reader.wake();
    }
    Ok(())
}

fn charge_bytes(parts: &[&str]) -> u64 {
    parts.iter().map(|p| class(p.len() as u64)).sum()
}
