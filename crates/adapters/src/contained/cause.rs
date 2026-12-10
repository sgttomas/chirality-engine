//! The one terminal cause: latched once, replaced only by a cause of higher
//! rank, readable after close.

use serde::Serialize;

use super::classes::ItemActivity;
use crate::mcp::Refusal;

/// Why a contained session ended, highest first. Fixed codes only, never
/// supplier text.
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

/// What crossed the session's boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BoundaryCause {
    RemoteControlNotDisabled,
    /// An item outside the catalog: another tool, or a built-in.
    ForeignOrBuiltInTool,
    UnrecognizedToolActivity,
    /// A request from the supplier to its client: an approval, a question
    /// (`request_user_input`), or any other. A contained session answers none.
    SupplierRequest,
    /// The tool plane refused one of the session's own requests.
    BridgeRefusal(Refusal),
}

/// Which other ending event the catalog policy closed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PolicyViolation {
    OtherItem,
    Unheld,
    Unmapped,
    ThreadClosed,
    ThreadStatus,
    Error,
    Warning,
    ConfigWarning,
    /// The tool plane's server failed, or the supplier named another.
    McpServerStatus,
}

/// What the supplier sent that broke the protocol, or what the session could
/// not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fault {
    InvalidFrame,
    WrongTurn,
    /// The memory-exhaustion cause: a charge past the bound, or a full event ring.
    OverBudget,
}

/// How the host's frame transport ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransportEnd {
    /// The supplier's frames ended.
    InputEnded,
    /// The supplier's input refused a frame.
    OutputClosed,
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

    /// Whether nothing the supplier sends can outrank it, so a drain may stop.
    pub(crate) fn ends_drain(self) -> bool {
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

/// The catalog policy for an item or a turn's items: anything outside the
/// catalog ends the session.
pub(crate) fn activity(activity: Option<ItemActivity>) -> Result<(), TerminationCause> {
    match activity {
        Some(ItemActivity::ForeignToolCall | ItemActivity::BuiltInTool(_)) => Err(TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool)),
        Some(ItemActivity::UnrecognizedToolCall) => Err(TerminationCause::Boundary(BoundaryCause::UnrecognizedToolActivity)),
        Some(ItemActivity::Other) => Err(TerminationCause::StrictPolicy(PolicyViolation::OtherItem)),
        Some(ItemActivity::Conversation | ItemActivity::CatalogToolCall) | None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cause_is_replaced_only_by_a_higher_one() {
        use TerminationCause::*;
        let order = [
            External(7),
            Boundary(BoundaryCause::SupplierRequest),
            Protocol(Fault::OverBudget),
            StrictPolicy(PolicyViolation::Error),
            Transport(TransportEnd::InputEnded),
            HostClosed,
        ];
        for (at, first) in order.into_iter().enumerate() {
            for (other, later) in order.into_iter().enumerate() {
                let mut latched = None;
                raise(&mut latched, first);
                raise(&mut latched, later);
                let higher = later.rank() > first.rank();
                assert_eq!(latched, Some(if higher { later } else { first }), "{first:?} then {later:?}");
                assert_eq!(higher, other < at && !(at == 3 && other == 2), "{first:?} then {later:?}");
            }
        }
        let mut latched = Some(External(1));
        raise(&mut latched, External(2));
        assert_eq!(latched, Some(External(1)), "the first of equal rank stays");
    }

    #[test]
    fn only_what_nothing_from_the_supplier_outranks_ends_a_drain() {
        use TerminationCause::*;
        assert!(External(0).ends_drain() && Boundary(BoundaryCause::ForeignOrBuiltInTool).ends_drain() && Protocol(Fault::OverBudget).ends_drain());
        assert!(![Protocol(Fault::InvalidFrame), StrictPolicy(PolicyViolation::Unmapped), Transport(TransportEnd::OutputClosed), HostClosed].iter().any(|c| c.ends_drain()));
    }

    #[test]
    fn the_catalog_policy_ends_on_anything_outside_the_catalog() {
        use super::super::classes::BuiltInToolKind;
        use ItemActivity::*;
        let ends = |a| activity(Some(a)).err();
        assert_eq!(ends(ForeignToolCall), Some(TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool)));
        assert_eq!(ends(BuiltInTool(BuiltInToolKind::Command)), Some(TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool)));
        assert_eq!(ends(UnrecognizedToolCall), Some(TerminationCause::Boundary(BoundaryCause::UnrecognizedToolActivity)));
        assert_eq!(ends(Other), Some(TerminationCause::StrictPolicy(PolicyViolation::OtherItem)));
        assert_eq!([ends(Conversation), ends(CatalogToolCall), activity(None).err()], [None, None, None]);
    }
}
