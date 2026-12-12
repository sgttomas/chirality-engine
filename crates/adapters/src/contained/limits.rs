//! A contained session's limits and the memory bound they give, computable
//! before the session starts.

use std::time::Duration;

use super::budget::class;
use crate::mcp;

const KIB: u64 = 1024;

/// A frame's text at most (128 KiB with its line ending).
pub(crate) const FRAME_TEXT: usize = 131_071;
/// The frame in hand: its capacity's class, at most this.
pub(crate) const FRAME_HAND: u64 = 128 * KIB;
/// The pending read of the next frame (the host's source's own future apart).
pub(crate) const READ: u64 = KIB;
/// Decoding: serde_json's nesting stacks and the facts read.
pub(crate) const DECODING: u64 = 4 * KIB;
/// serde_json's nesting stack while one value is read: at most 127 bytes, in
/// a buffer growing 8, 16, ... 128, its old and new blocks live together as
/// it grows: at most class(64) + class(128).
pub(crate) const NESTING: u64 = class(64) + class(128);
/// A turn's scan reads each item while the array's reader holds its stack, so
/// two are alive at once.
pub(crate) const SCAN_NESTING: u64 = class(128) + NESTING;
/// Unread events' bytes per ring slot.
pub(crate) const EVENT_BYTES_PER_SLOT: u64 = 512;
/// One reply waiting in its method's slot, and the slots.
pub(crate) const REPLY: u64 = 4 * KIB;
pub(crate) const REPLY_SLOTS: usize = 4;
/// The one buffer frames to the supplier are built in.
pub(crate) const WRITER: u64 = 128 * KIB;
/// Control block, its tasks, terminal slot, the catalog's names.
pub(crate) const FIXED: u64 = 64 * KIB;
/// The catalog's description and names as the tool plane keeps them, beside its encoded list.
pub(crate) const CATALOG_NAMES: u64 = 16 * KIB;

/// What a contained session may hold and do. The session refuses values
/// outside these ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContainedLimits {
    /// Calls running at once: 1..=16.
    pub pending_calls: u32,
    /// Calls in one turn: `pending_calls`..=1,024.
    pub calls_per_turn: u32,
    /// Calls in the session's life, the tool plane's record of their request
    /// IDs reserved at start: 1..=65,536.
    pub calls: u32,
    /// A call's raw arguments: 1..=65,536 bytes.
    pub argument_bytes: u32,
    /// A call's encoded response: 1,024..=65,536 bytes.
    pub response_bytes: u32,
    /// Unread events' strings: 256 KiB..=16 MiB.
    pub event_bytes: u32,
    /// The catalog as the tool plane encodes it: 1 KiB..=128 KiB.
    pub catalog_bytes: u32,
    /// The tool plane's connections at once: 1..=32.
    pub connections: u32,
}

impl ContainedLimits {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        let ranges = [
            (self.pending_calls, 1, 16),
            (self.calls_per_turn, self.pending_calls, 1024),
            (self.calls, 1, 65_536),
            (self.argument_bytes, 1, 65_536),
            (self.response_bytes, 1024, 65_536),
            (self.event_bytes, 256 * 1024, 16 * 1024 * 1024),
            (self.catalog_bytes, 1024, 128 * 1024),
            (self.connections, 1, mcp::CONNECTIONS as u32),
        ];
        match ranges.iter().any(|(value, low, high)| !(low..=high).contains(&value)) {
            true => Err("a limit is out of range"),
            false => Ok(()),
        }
    }

    /// The tool plane's limits for these.
    pub(crate) const fn plane(&self) -> mcp::Limits {
        mcp::Limits {
            argument_bytes: self.argument_bytes as usize,
            response_bytes: self.response_bytes as usize,
            concurrent_calls: self.pending_calls as usize,
            calls_per_turn: self.calls_per_turn as usize,
            call_timeout: Duration::from_secs(300),
        }
    }

    /// The event ring's slots.
    pub(crate) const fn ring_slots(&self) -> u64 {
        self.event_bytes as u64 / EVENT_BYTES_PER_SLOT
    }

    /// The session's own rows: what it charges to its ledger.
    pub(crate) const fn session_bytes(&self) -> u64 {
        FRAME_HAND
            + READ
            + DECODING
            + class(self.ring_slots() * super::events::EVENT_SLOT as u64)
            + self.event_bytes as u64
            + REPLY_SLOTS as u64 * REPLY
            + WRITER
            + FIXED
    }

    /// The tool plane's rows: its encoding, its catalog and its record.
    pub(crate) const fn plane_bytes(&self) -> u64 {
        (self.plane().contained_reservation(self.connections as usize, self.catalog_bytes as usize)
            + mcp::ENDPOINT_BYTES
            + mcp::record_bytes(self.calls as usize)) as u64
            + class(self.catalog_bytes as u64)
            + CATALOG_NAMES
    }

    /// The most a contained session holds with these limits, on every thread:
    /// the host reserves it before the session starts.
    pub const fn max_bytes(&self) -> u64 {
        self.session_bytes() + self.plane_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: ContainedLimits = ContainedLimits {
        pending_calls: 16,
        calls_per_turn: 1024,
        calls: 1024,
        argument_bytes: 65_536,
        response_bytes: 65_536,
        event_bytes: 256 * 1024,
        catalog_bytes: 128 * 1024,
        connections: 4,
    };

    #[test]
    fn the_bound_is_each_row_at_these_limits() {
        let session = FRAME_HAND + READ + DECODING + class(512 * 128) + 256 * KIB + 4 * REPLY + WRITER + FIXED;
        assert_eq!(LIMITS.session_bytes(), session);
        let request = (64 + 128 + 64 + 256) * KIB;
        let plane = 4 * request + 128 * KIB + mcp::ENDPOINT_BYTES as u64 + mcp::record_bytes(1024) as u64 + CATALOG_NAMES;
        assert_eq!(LIMITS.plane_bytes(), plane);
        assert_eq!(LIMITS.max_bytes(), session + plane);
        assert_eq!((NESTING, SCAN_NESTING), (192, 320));
        assert_eq!((FRAME_HAND, READ, DECODING, REPLY, WRITER, FIXED, CATALOG_NAMES), (131_072, 1024, 4096, 4096, 131_072, 65_536, 16_384));
        assert_eq!(LIMITS.max_bytes(), 3_085_312, "the bound at these limits, as measured on every thread");
        // A catalog row, and the encoding that lists it, at their classes.
        let odd = ContainedLimits { catalog_bytes: 96 * 1024 + 1, ..LIMITS };
        let plane = 4 * (64 + 128 + 64 + 128) * KIB + 128 * KIB + mcp::ENDPOINT_BYTES as u64 + mcp::record_bytes(1024) as u64 + CATALOG_NAMES;
        assert_eq!(odd.plane_bytes(), plane);
    }

    #[test]
    fn limits_out_of_range_are_refused() {
        assert_eq!(LIMITS.check(), Ok(()));
        let out = [
            ContainedLimits { pending_calls: 0, ..LIMITS },
            ContainedLimits { pending_calls: 17, ..LIMITS },
            ContainedLimits { calls_per_turn: 15, ..LIMITS },
            ContainedLimits { calls_per_turn: 1025, ..LIMITS },
            ContainedLimits { calls: 0, ..LIMITS },
            ContainedLimits { calls: 65_537, ..LIMITS },
            ContainedLimits { argument_bytes: 0, ..LIMITS },
            ContainedLimits { argument_bytes: 65_537, ..LIMITS },
            ContainedLimits { response_bytes: 1023, ..LIMITS },
            ContainedLimits { response_bytes: 65_537, ..LIMITS },
            ContainedLimits { event_bytes: 256 * 1024 - 1, ..LIMITS },
            ContainedLimits { event_bytes: 16 * 1024 * 1024 + 1, ..LIMITS },
            ContainedLimits { catalog_bytes: 1023, ..LIMITS },
            ContainedLimits { catalog_bytes: 128 * 1024 + 1, ..LIMITS },
            ContainedLimits { connections: 0, ..LIMITS },
            ContainedLimits { connections: 33, ..LIMITS },
        ];
        for limits in out {
            assert!(limits.check().is_err(), "{limits:?}");
        }
    }

    #[test]
    fn the_plane_is_given_these_limits() {
        let plane = LIMITS.plane();
        assert_eq!((plane.argument_bytes, plane.response_bytes, plane.concurrent_calls, plane.calls_per_turn), (65_536, 65_536, 16, 1024));
    }
}
