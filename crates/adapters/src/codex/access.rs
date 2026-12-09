//! Codex's access levels at its Tested Version: a sandbox policy with an
//! approval policy, and who reviews what Codex asks. The adapter asks for one
//! of three: read only, ask (workspace write) and full access, each asked of
//! the person (`mapping::access_policy`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::Access;
use crate::ceiling::Level;

/// The levels a thread is started at, by the access each amounts to.
pub const OFFERED: [Level<Access>; 3] = [
    Level { native: Access::ReadOnly, access: Access::ReadOnly },
    Level { native: Access::Ask, access: Access::Ask },
    Level { native: Access::FullAccess, access: Access::FullAccess },
];

/// What `thread/start` takes to start a thread at `access`, and Codex
/// reports back in its answer.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bound {
    sandbox: &'static str,
    approval_policy: Value,
    approvals_reviewer: &'static str,
}

impl Bound {
    pub fn at(access: Access) -> Bound {
        Bound { sandbox: sandbox_mode(access), approval_policy: crate::mapping::access_policy(access).0, approvals_reviewer: "user" }
    }
}

/// Codex's `SandboxMode` for `access`; an unknown level runs read only.
pub fn sandbox_mode(access: Access) -> &'static str {
    match access {
        Access::ReadOnly | Access::Unknown => "read-only",
        Access::Ask => "workspace-write",
        Access::FullAccess => "danger-full-access",
    }
}

/// `thread/start`'s answer: the thread, and the level Codex started it at.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub thread: crate::protocol::Thread,
    #[serde(default)]
    pub sandbox: Value,
    #[serde(default)]
    pub approval_policy: Value,
    #[serde(default)]
    pub approvals_reviewer: Value,
}

impl Started {
    /// The access Codex reports the thread started at.
    pub fn access(&self) -> Access {
        reported(&self.sandbox, &self.approval_policy, &self.approvals_reviewer).unwrap_or(Access::Unknown)
    }
}

/// What a sandbox policy Codex reports amounts to, with its approval policy
/// and reviewer: `None` for a policy Codex 0.174.0 does not name. Network
/// access, another writable root, or a sandbox Codex does not hold itself
/// makes it unknown; so does a request for more that someone other than the
/// person may grant.
pub fn reported(sandbox: &Value, approval: &Value, reviewer: &Value) -> Option<Access> {
    let network = sandbox["networkAccess"].as_bool().unwrap_or(false);
    let extra_roots = sandbox["writableRoots"].as_array().is_some_and(|roots| !roots.is_empty());
    let level = match sandbox["type"].as_str()? {
        "dangerFullAccess" => return Some(Access::FullAccess),
        "readOnly" if !network => Access::ReadOnly,
        "workspaceWrite" if !network && !extra_roots => Access::Ask,
        "readOnly" | "workspaceWrite" | "externalSandbox" => Access::Unknown,
        _ => return None,
    };
    let asks = match approval {
        Value::String(policy) => matches!(policy.as_str(), "untrusted" | "on-request" | "never").then_some(policy != "never")?,
        Value::Object(granular) => granular.contains_key("granular").then_some(true)?,
        _ => return None,
    };
    let person = matches!(reviewer, Value::Null) || reviewer == "user";
    Some(if asks && !person { Access::Unknown } else { level })
}
