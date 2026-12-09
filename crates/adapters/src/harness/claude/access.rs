//! Claude Code's permission modes at its Tested Version, by the access each
//! amounts to. The adapter launches a session in `manual`, which Claude Code
//! reports as `default`, and sets another with `set_permission_mode`, whose
//! answer and `system/init` report the mode. The person's own saved allow
//! rules apply in every mode, `plan` included.

use crate::api::Access;
use crate::ceiling::Level;

/// The selection that holds a session's mode.
pub const OPTION: &str = "permissionMode";

/// Every mode Claude Code 2.1.337 offers: those that ask before edits and
/// commands, or refuse them (`dontAsk`); `acceptEdits`, which makes changes
/// in the project unasked; `bypassPermissions`, which asks nothing; and
/// `auto`, whose requests a classifier, not the person, may grant.
pub const MODES: [Level<&str>; 7] = [
    Level { native: "default", access: Access::ReadOnly },
    Level { native: "manual", access: Access::ReadOnly },
    Level { native: "plan", access: Access::ReadOnly },
    Level { native: "dontAsk", access: Access::ReadOnly },
    Level { native: "acceptEdits", access: Access::Ask },
    Level { native: "bypassPermissions", access: Access::FullAccess },
    Level { native: "auto", access: Access::Unknown },
];

/// The modes a session is started at: those the adapter offers whatever the model.
pub const OFFERED: [Level<&str>; 4] = [MODES[0], MODES[2], MODES[3], MODES[4]];

/// What `mode` amounts to; a mode Claude Code 2.1.337 does not offer is unknown.
pub fn access(mode: &str) -> Access {
    MODES.iter().find(|m| m.native == mode).map_or(Access::Unknown, |m| m.access)
}

/// The mode the adapter asks for at `access`.
pub fn mode_at(access: Access) -> Option<&'static str> {
    MODES.iter().find(|m| m.access == access && access != Access::Unknown).map(|m| m.native)
}
