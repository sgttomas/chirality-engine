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

/// The policies a bounded thread's turns run at: `mapping::access_policy`'s,
/// with a workspace that writes no temporary folder besides the project.
pub fn bounded_policy(access: Access) -> (Value, Value) {
    let (approval, mut sandbox) = crate::mapping::access_policy(access);
    if sandbox["type"] == "workspaceWrite" {
        sandbox["excludeSlashTmp"] = Value::Bool(true);
        sandbox["excludeTmpdirEnvVar"] = Value::Bool(true);
    }
    (approval, sandbox)
}

/// Who answers what Codex's sandbox does not grant.
enum Asked {
    /// The person, asked by `untrusted` or `on-request`.
    Person,
    /// No one: `never` runs what it would ask about, a tool call not approved ahead included.
    Never,
    /// Anyone else: a granular policy, or a reviewer other than the person.
    Other,
}

/// What a sandbox policy Codex reports amounts to, with its approval policy
/// and reviewer: `None` for a policy Codex 0.174.0 does not name. Read only
/// and workspace write are known only while the person is asked for more,
/// with no network access and no other writable root; full access only
/// under `never`. Anything else, an external sandbox included, is unknown.
pub fn reported(sandbox: &Value, approval: &Value, reviewer: &Value) -> Option<Access> {
    let network = sandbox["networkAccess"].as_bool().unwrap_or(false);
    let extra_roots = sandbox["writableRoots"].as_array().is_some_and(|roots| !roots.is_empty());
    let person = matches!(reviewer, Value::Null) || reviewer == "user";
    let asked = match approval {
        Value::String(policy) if matches!(policy.as_str(), "untrusted" | "on-request") => if person { Asked::Person } else { Asked::Other },
        Value::String(policy) if policy == "never" => Asked::Never,
        Value::Object(granular) if granular.contains_key("granular") => Asked::Other,
        _ => return None,
    };
    Some(match (sandbox["type"].as_str()?, asked) {
        ("dangerFullAccess", Asked::Never) if person => Access::FullAccess,
        ("readOnly", Asked::Person) if !network => Access::ReadOnly,
        ("workspaceWrite", Asked::Person) if !network && !extra_roots => Access::Ask,
        ("dangerFullAccess" | "readOnly" | "workspaceWrite" | "externalSandbox", _) => Access::Unknown,
        _ => return None,
    })
}
