//! Where a thread an assigner bounds starts on its own harness. Each adapter
//! names the levels its harness offers at its Tested Version and what each
//! amounts to in the neutral [`Access`]; a level whose grants rest on a
//! setting the adapter neither sets nor is told amounts to `Access::Unknown`,
//! which stays within no ceiling below `FullAccess`.

use crate::api::Access;

/// A level of a harness's own, and what it amounts to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level<T> {
    pub native: T,
    pub access: Access,
}

/// Grants more than an unknown level, which only `FullAccess` holds.
fn grants(access: Access) -> u8 {
    match access {
        Access::Unknown => 0,
        Access::ReadOnly => 1,
        Access::Ask => 2,
        Access::FullAccess => 3,
    }
}

/// The level a thread asking for `requested` starts at under `ceiling`:
/// that one where it is offered and stays within `ceiling`; otherwise the
/// offered level within `ceiling` that grants the most, the earlier of two
/// alike. `None` where no offered level stays within `ceiling`.
pub fn start<T: Copy + PartialEq>(offered: &[Level<T>], requested: Option<T>, ceiling: Access) -> Option<T> {
    let within = |level: &&Level<T>| level.access.within(ceiling);
    if let Some(level) = offered.iter().filter(within).find(|l| Some(l.native) == requested) {
        return Some(level.native);
    }
    offered.iter().filter(within).rev().max_by_key(|l| grants(l.access)).map(|l| l.native)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Access::*;

    const LEVELS: [Level<char>; 4] = [
        Level { native: 'r', access: ReadOnly },
        Level { native: 'p', access: ReadOnly },
        Level { native: 'a', access: Ask },
        Level { native: 'u', access: Unknown },
    ];

    #[test]
    fn a_requested_level_within_the_ceiling_is_kept_and_any_other_gives_the_most_within_it() {
        assert_eq!(start(&LEVELS, Some('p'), Ask), Some('p'));
        assert_eq!(start(&LEVELS, Some('a'), ReadOnly), Some('r'), "a level above the ceiling is not taken");
        assert_eq!(start(&LEVELS, Some('u'), Ask), Some('a'), "nor one not known to be within it");
        assert_eq!(start(&LEVELS, Some('u'), FullAccess), Some('u'), "every level is within full access");
        assert_eq!(start(&LEVELS, None, FullAccess), Some('a'), "a known level before an unknown one");
        assert_eq!(start(&LEVELS, Some('x'), Unknown), Some('r'), "only read only is within an unknown ceiling, the earlier of two");
        assert_eq!(start(&LEVELS[3..], None, Ask), None, "no level within the ceiling");
        assert_eq!(start(&LEVELS[3..], None, FullAccess), Some('u'));
    }
}
