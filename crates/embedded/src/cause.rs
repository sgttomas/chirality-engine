//! The terminal cause: latched once, only ever raised; the strict policy's
//! causes; and the drain at the end of the pipe (`docs/embedding.md`, Step 3).

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use serde::Serialize;

use super::activity::ItemActivity;
use super::types::{EmbeddedPolicy, Fault, Method, RefusalReason, RemoteControl};
use super::{EmbeddedEngine, Output, Shared, State};

/// Why the engine closed, highest first. Fixed codes only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminationCause {
    /// The host's own refusal, by its own code.
    External(u32),
    Boundary(BoundaryCause),
    /// Ranks equal with `StrictPolicy`; the first stays.
    Protocol(Fault),
    StrictPolicy(PolicyViolation),
    Transport(TransportEnd),
    /// `close()` or drop.
    HostClosed,
}

/// What crossed the contained session's boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BoundaryCause {
    RemoteControlNotDisabled,
    ForeignOrBuiltInTool,
    UnrecognizedToolActivity,
    ArgumentTooLarge,
}

/// Which other ending event `StrictCatalogOnly` closed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PolicyViolation {
    Refused(RefusalReason),
    OtherItem,
    Unheld,
    Unmapped,
    ThreadClosed,
    ThreadStatus,
    Error,
    Warning,
    ConfigWarning,
}

/// How the host's transport ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransportEnd {
    InputEnded,
    OutputClosed,
    OutputFull,
}

impl TerminationCause {
    const fn rank(self) -> u8 {
        match self {
            TerminationCause::External(_) => 5,
            TerminationCause::Boundary(_) => 4,
            TerminationCause::Protocol(_) | TerminationCause::StrictPolicy(_) => 3,
            TerminationCause::Transport(_) => 2,
            TerminationCause::HostClosed => 1,
        }
    }

    /// Whether nothing Codex sends can outrank it, so a drain may stop.
    fn ends_drain(self) -> bool {
        matches!(self, TerminationCause::External(_) | TerminationCause::Boundary(_) | TerminationCause::Protocol(Fault::OverBudget))
    }
}

impl From<Fault> for TerminationCause {
    fn from(fault: Fault) -> Self {
        TerminationCause::Protocol(fault)
    }
}

impl From<TransportEnd> for TerminationCause {
    fn from(end: TransportEnd) -> Self {
        TerminationCause::Transport(end)
    }
}

/// Replaces the latched cause only with one that ranks higher.
pub(crate) fn raise(latched: &mut Option<TerminationCause>, cause: TerminationCause) {
    if latched.is_none_or(|old| cause.rank() > old.rank()) {
        *latched = Some(cause);
    }
}

impl EmbeddedEngine {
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

// ---------- the strict policy ----------

fn strict(st: &State) -> bool {
    matches!(st.policy, EmbeddedPolicy::StrictCatalogOnly { .. })
}

/// Under `StrictCatalogOnly`, `violation` closes the engine.
pub(crate) fn ending(st: &State, violation: PolicyViolation) -> Result<(), TerminationCause> {
    if strict(st) { Err(TerminationCause::StrictPolicy(violation)) } else { Ok(()) }
}

pub(crate) fn remote_control(st: &State, status: RemoteControl) -> Result<(), TerminationCause> {
    match st.policy {
        EmbeddedPolicy::StrictCatalogOnly { require_remote_control_disabled: true } if status != RemoteControl::Disabled => {
            Err(TerminationCause::Boundary(BoundaryCause::RemoteControlNotDisabled))
        }
        _ => Ok(()),
    }
}

pub(crate) fn refused(st: &State, reason: RefusalReason) -> Result<(), TerminationCause> {
    match reason {
        RefusalReason::ArgumentTooLarge if strict(st) => Err(TerminationCause::Boundary(BoundaryCause::ArgumentTooLarge)),
        reason => ending(st, PolicyViolation::Refused(reason)),
    }
}

/// A notification the table decoded: its item or turn activity first, then
/// the methods and statuses SWBPIPE's rule ends on.
pub(crate) fn notification(st: &State, method: Method, status: Option<&str>, activity: Option<ItemActivity>) -> Result<(), TerminationCause> {
    if !strict(st) {
        return Ok(());
    }
    match activity {
        Some(ItemActivity::ForeignToolCall | ItemActivity::BuiltInTool(_)) => {
            return Err(TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool));
        }
        Some(ItemActivity::UnrecognizedToolCall) => {
            return Err(TerminationCause::Boundary(BoundaryCause::UnrecognizedToolActivity));
        }
        Some(ItemActivity::Other) => {
            return Err(TerminationCause::StrictPolicy(PolicyViolation::OtherItem));
        }
        Some(ItemActivity::Conversation | ItemActivity::CatalogToolCall) | None => {}
    }
    let violation = match method {
        Method::ThreadClosed => PolicyViolation::ThreadClosed,
        Method::ThreadStatus if !matches!(status, Some("active" | "idle")) => PolicyViolation::ThreadStatus,
        Method::Error => PolicyViolation::Error,
        Method::Warning => PolicyViolation::Warning,
        Method::ConfigWarning => PolicyViolation::ConfigWarning,
        _ => return Ok(()),
    };
    Err(TerminationCause::StrictPolicy(violation))
}

// ---------- the drain ----------

impl Shared {
    /// Classifies the ready prefix of `from_codex` inside the close step, with
    /// both locks held and the engine already marked closed, never waiting:
    /// at most `min(len, max_capacity)` polls with a no-op waker and Tokio's
    /// cooperative budget off, stopping at the first `Pending` (an empty queue,
    /// or a head slot a sender is still publishing) or `Ready(None)`. Each
    /// frame is charged and freed before the next; nothing is published,
    /// written, dispatched or filled. Raises `latched` to the highest cause
    /// found, and stops early at one nothing from Codex outranks.
    pub(crate) fn drain(&self, out: &mut Output, st: &mut State, latched: &mut Option<TerminationCause>) {
        let Some(mut from_codex) = st.from_codex.take() else {
            return;
        };
        // `capacity()` is the free slots, 0 on a full channel; `len()` the queued.
        let set = from_codex.len().min(from_codex.max_capacity());
        self.drain_ready(out, st, latched, set, |cx| from_codex.poll_recv(cx));
        // Freed with any frame left once the close step drops the guards.
        st.from_codex = Some(from_codex);
    }

    /// The drain's loop: at most `set` polls of `next`, stopping at the first
    /// frame not ready, or at a frame whose own cause nothing from Codex
    /// outranks (even when an earlier cause of equal rank stays latched).
    pub(crate) fn drain_ready(
        &self,
        out: &mut Output,
        st: &mut State,
        latched: &mut Option<TerminationCause>,
        set: usize,
        mut next: impl FnMut(&mut Context<'_>) -> Poll<Option<String>>,
    ) {
        let drained = pin!(tokio::task::coop::unconstrained(poll_fn(|cx| {
            for _ in 0..set {
                let Poll::Ready(Some(frame)) = next(cx) else {
                    break;
                };
                if let Err(cause) = self.handle(out, st, frame, true) {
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
}
