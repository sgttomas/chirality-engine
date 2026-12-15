//! What a thread runs with, in one form for every harness: the access it has
//! and the supplier's own selections.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The access a thread runs with, from least to most: what it may change and
/// what it asks the person first. `Unknown` where the engine does not know
/// the level a supplier runs a thread at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    /// Reads; asks before any change.
    ReadOnly,
    /// Changes the project; asks before going further.
    Ask,
    /// Changes anything, without asking.
    FullAccess,
    Unknown,
}

impl Access {
    /// Its place among the known levels, lowest first.
    fn rank(self) -> Option<u8> {
        match self {
            Access::ReadOnly => Some(0),
            Access::Ask => Some(1),
            Access::FullAccess => Some(2),
            Access::Unknown => None,
        }
    }

    /// Whether a thread at this level is known to stay within `ceiling`:
    /// `ReadOnly` is within every ceiling and every level within `FullAccess`;
    /// otherwise both are known and this one is no higher.
    pub fn within(self, ceiling: Access) -> bool {
        match (self.rank(), ceiling.rank()) {
            (Some(0), _) | (_, Some(2)) => true,
            (Some(level), Some(ceiling)) => level <= ceiling,
            _ => false,
        }
    }

    /// This level where it is within `ceiling`; otherwise the highest level
    /// known to be: `ceiling` where it is known, else `ReadOnly`.
    pub fn at_most(self, ceiling: Access) -> Access {
        match (self.within(ceiling), ceiling) {
            (true, _) => self,
            (false, Access::Unknown) => Access::ReadOnly,
            (false, known) => known,
        }
    }
}

/// The outcome of [`crate::Engine::try_start_turn`]. The two refusals leave the
/// message with the host. An error can mean that the supplier received it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TurnAdmission {
    /// Engine admitted the message to this turn. The turn can still fail or
    /// receive later instructions. Reloaded history can use different IDs.
    Accepted { turn: super::TurnId },
    /// Work already holds the thread or the thread is not idle.
    NotIdle,
    /// Prepare the session and its settings with [`crate::Engine::harness_options`].
    NeedsPreparation,
}

/// What a thread's turns run with, sent with every message so a thread can
/// change them. `values` holds the supplier's own selections by the ids of
/// [`crate::Engine::harness_options`] (a model, a reasoning level, a mode).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TurnSettings {
    pub access: Access,
    pub values: BTreeMap<String, String>,
}

impl TurnSettings {
    /// The selection `id`, where one is made.
    pub fn value(&self, id: &str) -> Option<&str> {
        self.values.get(id).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::Access::{self, *};

    const ALL: [Access; 4] = [ReadOnly, Ask, FullAccess, Unknown];

    #[test]
    fn a_known_level_is_within_a_ceiling_no_lower_and_an_unknown_one_only_at_the_bounds() {
        let within = |ceiling: Access| ALL.into_iter().filter(|level| level.within(ceiling)).collect::<Vec<_>>();
        assert_eq!(within(ReadOnly), [ReadOnly]);
        assert_eq!(within(Ask), [ReadOnly, Ask]);
        assert_eq!(within(FullAccess), ALL);
        assert_eq!(within(Unknown), [ReadOnly], "only the lowest level is known to be within an unknown ceiling");
    }

    #[test]
    fn at_most_never_leaves_the_ceiling_and_keeps_a_level_within_it() {
        for level in ALL {
            for ceiling in ALL {
                let lowered = level.at_most(ceiling);
                assert!(lowered.within(ceiling), "{level:?} at most {ceiling:?} gave {lowered:?}");
                assert_eq!(lowered == level, level.within(ceiling), "{level:?} at most {ceiling:?}");
            }
        }
        assert_eq!((FullAccess.at_most(Ask), Unknown.at_most(Ask), Ask.at_most(Unknown)), (Ask, Ask, ReadOnly));
    }
}
