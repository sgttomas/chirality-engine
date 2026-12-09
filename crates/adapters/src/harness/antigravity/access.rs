//! Antigravity's modes at its Tested Version. Each asks "per your permission
//! settings": the person's saved preset (always proceed, request review,
//! strict), for which `agy acp` 1.5.22 takes no session setting and which it
//! does not report. So what any mode grants is unknown, and none is known to
//! stay within a ceiling below full access.

use crate::api::Access;
use crate::ceiling::Level;

/// The selection that holds a session's mode.
pub const OPTION: &str = "mode";

/// Every mode Antigravity 1.5.22 offers in `session/new`.
pub const MODES: [Level<&str>; 3] = [
    Level { native: "default", access: Access::Unknown },
    Level { native: "accept-edits", access: Access::Unknown },
    Level { native: "plan", access: Access::Unknown },
];

pub fn access(_mode: &str) -> Access {
    Access::Unknown
}

/// The mode the adapter asks for at `access`: its default, for an unknown level.
pub fn mode_at(access: Access) -> Option<&'static str> {
    (access == Access::Unknown).then_some(MODES[0].native)
}
