//! What a contained session tells its host, in wire order. Only what the
//! catalog policy lets through is told: the frame that ends a session is not
//! published, and `Closed` comes last.

use serde::Serialize;

use super::cause::TerminationCause;
use super::classes::ItemActivity;
use crate::api::TurnId;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ContainedEvent {
    RemoteControl {
        status: RemoteControl,
    },
    /// `activity` is the item's on `ItemStarted` and `ItemCompleted`, the
    /// highest of the turn's items on `TurnStarted` and `TurnCompleted`.
    /// `json` is the notification's parameters as the supplier sent them.
    Notification {
        method: Method,
        turn: Option<TurnId>,
        item: Option<ItemRef>,
        activity: Option<ItemActivity>,
        status: Option<String>,
        json: String,
    },
    Closed {
        cause: TerminationCause,
    },
}

/// The most one event takes of the ring, its strings apart.
pub const EVENT_SLOT: usize = 128;

const _: () = assert!(std::mem::size_of::<ContainedEvent>() <= EVENT_SLOT);

/// An item a notification names; deltas carry no type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRef {
    pub id: String,
    pub item_type: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteControl {
    Disabled,
    Connecting,
    Connected,
    Errored,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    ThreadStarted,
    ThreadStatus,
    TokenUsage,
    RateLimits,
    TurnStarted,
    TurnCompleted,
    ItemStarted,
    ItemCompleted,
    AgentMessageDelta,
    ReasoningSummaryDelta,
    ReasoningSummaryPart,
    ReasoningDelta,
    Retrying,
    /// The tool plane's server came up or changed state for the thread.
    McpServerStatus,
}

/// An event's strings at their classes, as charged when it was published.
pub(crate) fn event_bytes(event: &ContainedEvent) -> u64 {
    use super::budget::class;
    let size = |s: &String| class(s.capacity() as u64);
    let maybe = |s: &Option<String>| s.as_ref().map_or(0, size);
    match event {
        ContainedEvent::RemoteControl { .. } | ContainedEvent::Closed { .. } => 0,
        ContainedEvent::Notification { turn, item, status, json, .. } => {
            turn.as_ref().map_or(0, |t| size(&t.0)) + item.as_ref().map_or(0, |i| size(&i.id) + maybe(&i.item_type)) + maybe(status) + size(json)
        }
    }
}
