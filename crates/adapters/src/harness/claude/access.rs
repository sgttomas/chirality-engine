//! Claude Code's permission modes at its Tested Version, by the access each
//! amounts to. The adapter launches a session in `manual`, which Claude Code
//! reports as `default`, and sets another with `set_permission_mode`, whose
//! answer and `system/init` report the mode. The person's own saved allow
//! rules apply in every mode, `plan` included.

use crate::api::Access;
use crate::ceiling::Level;

/// The selection that holds a session's mode.
pub const OPTION: &str = "permissionMode";

pub const BYPASS: &str = "bypassPermissions";

/// Only the person's explicit selection in a standard session can enable
/// the supplier's control for switching to bypass.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Manual,
    AllowBypass,
    Restricted,
}

impl From<crate::ToolPolicy> for Launch {
    fn from(policy: crate::ToolPolicy) -> Self {
        Self::for_policy(policy, false)
    }
}

impl Launch {
    pub fn policy(self) -> crate::ToolPolicy {
        match self {
            Self::Restricted => crate::ToolPolicy::ApplicationCatalog,
            _ => crate::ToolPolicy::Standard,
        }
    }

    pub fn for_policy(policy: crate::ToolPolicy, bypass: bool) -> Self {
        match policy {
            crate::ToolPolicy::ApplicationCatalog => Self::Restricted,
            crate::ToolPolicy::Standard if bypass => Self::AllowBypass,
            crate::ToolPolicy::Standard => Self::Manual,
        }
    }
}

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
    Level { native: BYPASS, access: Access::FullAccess },
    Level { native: "auto", access: Access::Unknown },
];

/// Modes available to an assignment. A worker cannot select bypass.
pub const OFFERED: [Level<&str>; 4] = [MODES[0], MODES[2], MODES[3], MODES[4]];

/// What `mode` amounts to; a mode Claude Code 2.1.337 does not offer is unknown.
pub fn access(mode: &str) -> Access {
    MODES.iter().find(|m| m.native == mode).map_or(Access::Unknown, |m| m.access)
}

/// The mode the adapter asks for at `access`.
pub fn mode_at(access: Access) -> Option<&'static str> {
    MODES.iter().find(|m| m.access == access && access != Access::Unknown).map(|m| m.native)
}
