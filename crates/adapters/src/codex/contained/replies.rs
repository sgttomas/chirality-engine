//! Responses: each fills its method's slot, its effect applied first (the
//! thread held, the turn started), with the facts Codex reported.

use serde_json::value::RawValue;

use super::consumer::{Cx, Held, Ident};
use super::shared::Shared;
use super::slots::Reply;
use super::start::{OpenedThread, Reported};
use super::{INITIALIZE, THREAD_START, TURN_START};
use crate::api::{ThreadId, TurnId};
use crate::contained::budget::{Charge, class};
use crate::contained::wire::{self, IDENTITY, LONG_TEXT, RpcError};
use crate::contained::{Fault, TerminationCause};

pub(super) fn respond(cx: &mut Cx, id: i64, reply: Result<&RawValue, RpcError>) -> Result<(), TerminationCause> {
    let slot = cx.st.slots.iter().position(|s| s.waits_for(id)).ok_or(Fault::InvalidFrame)?;
    // Taken first: a second reply with this id faults, in the drain too.
    cx.st.slots[slot].take_id();
    let (reply, charge) = match reply {
        Err(error) => {
            if slot == TURN_START {
                cx.st.turns.refused();
            }
            let mut buf = [0; LONG_TEXT];
            let message = wire::unescape(error.message, &mut buf).ok_or(Fault::InvalidFrame)?;
            let charge = cx.ledger.charge(class(message.len() as u64))?;
            (Reply::Supplier { code: error.code, message: message.to_owned() }, Some(charge))
        }
        Ok(_) if slot == INITIALIZE => {
            cx.st.initialized = true;
            if !cx.classify_only {
                cx.out.initialized = true;
                cx.queued.notify_one();
            }
            (Reply::Done { opened: None, started: None }, None)
        }
        Ok(result) if slot == THREAD_START => {
            let (opened, charge) = opened(cx, result)?;
            (Reply::Done { opened: Some(opened), started: None }, Some(charge))
        }
        Ok(result) if slot == TURN_START => {
            let (turn, charge) = started(cx, result)?;
            (Reply::Done { opened: None, started: Some(turn) }, Some(charge))
        }
        Ok(_) => (Reply::Done { opened: None, started: None }, None),
    };
    // Drained frames fill no slot: the close step fails every caller. The
    // reply is freed before its charge is released.
    if cx.classify_only {
        drop(reply);
        drop(charge);
    } else {
        cx.st.slots[slot].fill(reply, charge);
    }
    Ok(())
}

/// A fact as reported, still borrowed.
enum Fact<'a> {
    Absent,
    Value(&'a str),
    Other,
}

impl Fact<'_> {
    fn bytes(&self) -> u64 {
        match self {
            Fact::Value(text) => class(text.len() as u64),
            _ => 0,
        }
    }

    fn owned(&self) -> Reported<String> {
        match self {
            Fact::Absent => Reported::Absent,
            Fact::Value(text) => Reported::Value((*text).to_owned()),
            Fact::Other => Reported::Other,
        }
    }
}

/// A value neither missing nor `null`.
fn present(raw: Option<&RawValue>) -> Option<&RawValue> {
    raw.filter(|raw| !wire::is_null(raw))
}

pub(super) fn absent(raw: Option<&RawValue>) -> bool {
    present(raw).is_none()
}

/// The policies Codex reports (0.174.0): any other, or one with an escape, is `Other`.
const APPROVALS: [&str; 3] = ["untrusted", "on-request", "never"];
const SANDBOXES: [&str; 4] = ["readOnly", "workspaceWrite", "dangerFullAccess", "externalSandbox"];

/// One of Codex's `known` constants, taken only without escapes.
fn constant_fact<'a>(raw: Option<&'a RawValue>, known: &[&str]) -> Fact<'a> {
    match present(raw) {
        Some(raw) => wire::constant(raw).filter(|c| known.contains(c)).map_or(Fact::Other, Fact::Value),
        None => Fact::Absent,
    }
}

/// A text fact, unescaped into `buf`.
fn text_fact<'b>(raw: Option<&RawValue>, buf: &'b mut [u8]) -> Fact<'b> {
    match present(raw) {
        Some(raw) => wire::unescape(raw, buf).map_or(Fact::Other, Fact::Value),
        None => Fact::Absent,
    }
}

fn reported<T>(raw: Option<&RawValue>, read: impl FnOnce(&RawValue) -> Option<T>) -> Reported<T> {
    match present(raw) {
        Some(raw) => read(raw).map_or(Reported::Other, Reported::Value),
        None => Reported::Absent,
    }
}

/// The `thread/start` reply: the thread is held, and its facts are kept.
fn opened(cx: &mut Cx, result: &RawValue) -> Result<(OpenedThread, Charge), TerminationCause> {
    let [thread, approval, sandbox, model, provider, cwd] =
        wire::pick(result.get(), ["thread", "approvalPolicy", "sandbox", "model", "modelProvider", "cwd"]).unwrap_or_default();
    let [id, ephemeral, environments] = thread.and_then(|t| wire::pick(t.get(), ["id", "ephemeral", "environments"])).ok_or(Fault::InvalidFrame)?;
    let mut id_buf = [0; IDENTITY];
    let id = id.and_then(|id| wire::identity(id, &mut id_buf)).ok_or(Fault::InvalidFrame)?;
    let (sandbox_type, network_access) = match present(sandbox).map(|s| wire::pick(s.get(), ["type", "networkAccess"])) {
        None => (Fact::Absent, Reported::Absent),
        Some(Some([kind, network])) => (constant_fact(kind, &SANDBOXES), reported(network, wire::boolean)),
        Some(None) => (Fact::Other, Reported::Other),
    };
    let approval = constant_fact(approval, &APPROVALS);
    let (mut model_buf, mut provider_buf, mut cwd_buf) = ([0; IDENTITY], [0; IDENTITY], [0; LONG_TEXT]);
    let model = text_fact(model, &mut model_buf);
    let provider = text_fact(provider, &mut provider_buf);
    let cwd = text_fact(cwd, &mut cwd_buf);
    let facts = [&approval, &sandbox_type, &model, &provider, &cwd];
    let charge = cx.ledger.charge(class(id.len() as u64) + facts.iter().map(|f| f.bytes()).sum::<u64>())?;
    let opened = OpenedThread {
        thread: ThreadId(id.to_owned()),
        approval_policy: approval.owned(),
        sandbox_type: sandbox_type.owned(),
        network_access,
        ephemeral: reported(ephemeral, wire::boolean),
        environments: reported(environments, |e| wire::elements(e.get(), &mut |_| {}).and_then(|n| u32::try_from(n).ok())),
        model: model.owned(),
        model_provider: provider.owned(),
        cwd: cwd.owned(),
    };
    cx.st.thread = Some(Held { id: Ident::new(id), open: true });
    // The tool plane serves this thread alone, named now so its turns allocate nothing for it.
    if let Some(plane) = cx.st.plane.as_ref().filter(|_| !cx.classify_only) {
        plane.hold(ThreadId(id.to_owned())).map_err(|_| Fault::InvalidFrame)?;
    }
    Ok((opened, charge))
}

/// The `turn/start` reply: an identity `turn.id` and `status: "inProgress"`.
fn started(cx: &mut Cx, result: &RawValue) -> Result<(TurnId, Charge), TerminationCause> {
    let turn = wire::pick(result.get(), ["turn"]).and_then(|[turn]| turn).ok_or(Fault::InvalidFrame)?;
    let [id, status] = wire::pick(turn.get(), ["id", "status"]).ok_or(Fault::InvalidFrame)?;
    let mut buf = [0; IDENTITY];
    let id = id.and_then(|id| wire::identity(id, &mut buf)).ok_or(Fault::InvalidFrame)?;
    if status.and_then(wire::constant) != Some("inProgress") {
        return Err(Fault::InvalidFrame.into());
    }
    let open = cx.st.thread.as_ref().is_some_and(|t| t.open);
    cx.st.turns.started(Ident::new(id), open)?;
    // A running turn's calls are admitted until it ends.
    if cx.st.turns.running.is_some_and(|running| running.as_str() == id) && !cx.classify_only {
        let thread = cx.st.thread.as_ref().map(|t| t.id).unwrap_or(Ident::new(""));
        Shared::begin(cx.st, thread.as_str(), id);
    }
    let charge = cx.ledger.charge(class(id.len() as u64))?;
    Ok((TurnId(id.to_owned()), charge))
}
