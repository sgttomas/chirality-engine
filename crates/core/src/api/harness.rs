//! A thread's supplier and the settings offered by that supplier.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use ts_rs::TS;

use super::{Account, Model};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Harness {
    Codex,
    Antigravity,
    ClaudeCode,
}

/// Where the engine finds each harness (`docs/harnesses.md`, Managed
/// harnesses), and how each is launched.
#[derive(Clone, Debug)]
pub struct HarnessesConfig {
    /// The shared folder of managed versions; `None` is the user's
    /// `<app-data>/Chirality/harnesses`, shared by every Chirality application.
    pub managed_dir: Option<PathBuf>,
    /// `false`: install, update and roll back are refused.
    pub allow_managed_installs: bool,
    /// `false`: no update check leaves the machine.
    pub check_updates: bool,
    /// Each harness's own configuration; one not named takes the defaults.
    pub each: BTreeMap<Harness, HarnessConfig>,
}

impl Default for HarnessesConfig {
    fn default() -> Self {
        HarnessesConfig { managed_dir: None, allow_managed_installs: true, check_updates: true, each: BTreeMap::new() }
    }
}

static DEFAULT: HarnessConfig = HarnessConfig { path_override: None, home: None, settings: Vec::new(), tools: ToolPolicy::Standard, agent: None };

impl HarnessesConfig {
    /// The harness's configuration, the defaults where it has none.
    pub fn get(&self, harness: Harness) -> &HarnessConfig {
        self.each.get(&harness).unwrap_or(&DEFAULT)
    }
}

/// How the host has the engine find and launch one harness. Each field means
/// the same for every harness; which a harness carries out is its adapter's,
/// checked when the engine is made, which refuses a harness given one its
/// adapter does not carry out (`docs/harnesses.md`, Launch configuration).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HarnessConfig {
    /// A host's own executable (Rust only: tests and specialized hosts). Such
    /// a harness is not managed.
    pub path_override: Option<PathBuf>,
    /// The supplier's own home, holding its sign-in, settings and history;
    /// `None` uses the person's own.
    pub home: Option<PathBuf>,
    /// Settings passed to the supplier as it starts, each in the supplier's own form.
    pub settings: Vec<String>,
    pub tools: ToolPolicy,
    /// An agent definition of the supplier's, already in the project, by name.
    pub agent: Option<String>,
}

impl Harness {
    /// Every harness, in snapshot order.
    pub const ALL: [Harness; 3] = [Harness::Codex, Harness::Antigravity, Harness::ClaudeCode];

    /// The harness's name as the person knows it.
    pub fn name(self) -> &'static str {
        match self {
            Harness::Codex => "Codex",
            Harness::Antigravity => "Antigravity",
            Harness::ClaudeCode => "Claude Code",
        }
    }
}

/// One harness: its usable installation, an install or update in flight, its
/// runtime, and the person's account and the models it offers. `managed`: the
/// engine installs, updates and rolls it back (no `path_override`, installs
/// allowed, a supported platform).
/// `running_version`: for a supplier whose one process serves every thread, the version that process runs.
/// `pending_restart`: that process runs a version other than the installed `Ready` one.
/// `minimum_version`: the oldest release the engine accepts; one below it is `Incompatible`.
/// `tested_version`: the release the engine's tests are taken at.
/// `capabilities`: what its adapter declares its threads offer.
/// `models`: what its supplier lists before any thread, empty where it lists them per thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HarnessState {
    pub harness: Harness,
    pub managed: bool,
    pub install: InstallState,
    pub operation: Option<HarnessOperation>,
    pub runtime: HarnessRuntime,
    pub running_version: Option<String>,
    pub pending_restart: bool,
    pub capabilities: HarnessCapabilities,
    pub minimum_version: String,
    pub tested_version: String,
    pub account: Account,
    pub models: Vec<Model>,
}

/// The usable installation only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum InstallState {
    /// Being checked as the engine starts: a call for the harness waits for it.
    Checking,
    NotInstalled,
    Ready { version: String, path: PathBuf, update_available: Option<String>, rollback_version: Option<String> },
    Incompatible { version: String, minimum: String, path: PathBuf, update_available: Option<String>, rollback_version: Option<String> },
    /// No usable installation: a failed `path_override` probe, a corrupt active install.
    Failed { message: String },
}

/// An install or update in flight, or the last one's failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum HarnessOperation {
    Installing {
        #[ts(type = "number")]
        bytes: u64,
        #[ts(type = "number | null")]
        total: Option<u64>,
    },
    Updating {
        to_version: String,
        #[ts(type = "number")]
        bytes: u64,
        #[ts(type = "number | null")]
        total: Option<u64>,
    },
    Failed { message: String },
}

/// A supplier whose one process serves every thread: that process. One with a
/// process per open thread: `Running` while any is open, `Starting` while one
/// opens and none runs, `Failed` when none is open and the last start failed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum HarnessRuntime {
    #[default]
    Idle,
    Starting,
    Running,
    Failed { message: String },
}

/// Which tools a harness's threads have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolPolicy {
    /// The application's tools alongside the supplier's own.
    #[default]
    Standard,
    /// The application's catalog only, under the supplier's restricted launch
    /// controls; a session needs application tools. The supplier can refuse
    /// settings incompatible with its managed policy.
    ApplicationCatalog,
}

/// What a harness offers, as its adapter declares it: the actions its threads
/// take and the settings its supplier offers for a thread, only where its
/// supplier offers them at its Tested Version and the adapter carries them out
/// end to end. `tool_pre_approval`: the supplier offers a per-tool setting by
/// which an application tool whose approval is `ToolApproval::PreApproved`
/// runs with no prompt. `external_mcp_auth`: the supplier, at its Tested
/// Version, keeps an external server's header no longer than the session it
/// was given for, so a session can take an authenticated `ExternalServer`.
///
/// When `session_settings` is true, prepare the session's choices with
/// [`crate::Engine::harness_options`] before a conditional start. Otherwise
/// the adapter applies the selections to the requested turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HarnessCapabilities {
    pub actions: Vec<HarnessAction>,
    pub settings: Vec<HarnessSetting>,
    pub session_settings: bool,
    pub tool_pre_approval: bool,
    pub external_mcp_auth: bool,
}

impl HarnessCapabilities {
    pub fn offers(&self, action: HarnessAction) -> bool {
        self.actions.contains(&action)
    }
}

/// A setting a supplier offers for a thread, under the supplier's own name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HarnessSetting {
    Model,
    /// The model's reasoning level.
    Effort,
    /// Codex's access level.
    Access,
    /// Claude Code's permission mode.
    PermissionMode,
    /// Antigravity's mode.
    Mode,
}

/// `Steer`: a message sent while a turn runs joins that turn. Without it, the
/// message waits for the turn to end and starts a turn of its own. `SignIn`:
/// the supplier offers interactive sign-in and cancellation. Signing out is separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HarnessAction {
    Send,
    Stop,
    Approve,
    Question,
    Resume,
    Steer,
    Attach,
    Mention,
    Fork,
    /// Stops one of the harness's own subagents in a thread.
    StopSubagent,
    Revert,
    Rename,
    Archive,
    SignIn,
    SignOut,
}

impl HarnessAction {
    /// The action as the person knows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Stop => "stop",
            Self::Approve => "approve",
            Self::Question => "question",
            Self::Resume => "resume",
            Self::Steer => "steer",
            Self::Attach => "attach",
            Self::Mention => "mention",
            Self::Fork => "fork",
            Self::StopSubagent => "stop-subagent",
            Self::Revert => "revert",
            Self::Rename => "rename",
            Self::Archive => "archive",
            Self::SignIn => "sign-in",
            Self::SignOut => "sign-out",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HarnessChoice {
    pub id: String,
    pub label: String,
}

/// A model or another selector, with the values the runtime currently offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HarnessOption {
    pub id: String,
    pub label: String,
    pub current: String,
    pub choices: Vec<HarnessChoice>,
}

/// A native question field. Its values use the supplier's identifiers even
/// when labels repeat; `default` is the value the supplier proposes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FormField {
    pub id: String,
    pub label: String,
    pub required: bool,
    pub input: FormInput,
    pub default: Option<FormValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FormInput {
    Text,
    One {
        choices: Vec<HarnessChoice>,
    },
    Many {
        choices: Vec<HarnessChoice>,
        min: u32,
        max: Option<u32>,
    },
    /// A supplied choice or the person's own answer.
    OneOrText {
        choices: Vec<HarnessChoice>,
    },
    /// Offered choices, a custom answer, or both.
    ManyOrText {
        choices: Vec<HarnessChoice>,
    },
    /// Yes or no.
    Boolean,
    /// A number; with `integer`, a whole one; within `min` and `max` where given.
    Number {
        integer: bool,
        min: Option<f64>,
        max: Option<f64>,
    },
}

/// An omitted optional field and an explicitly supplied empty value remain distinct.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FormValue {
    Text { value: String },
    One { id: String },
    Many { ids: Vec<String> },
    ManyWithText { ids: Vec<String>, text: String },
    Boolean { value: bool },
    /// The number as the person wrote it, in JSON's notation.
    Number { value: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_harness_not_configured_takes_the_defaults() {
        let claude = HarnessConfig { path_override: Some("/bin/claude".into()), tools: ToolPolicy::ApplicationCatalog, ..HarnessConfig::default() };
        let config = HarnessesConfig { each: [(Harness::ClaudeCode, claude.clone())].into(), ..HarnessesConfig::default() };
        assert_eq!(config.get(Harness::ClaudeCode), &claude);
        assert_eq!(config.get(Harness::Codex), &HarnessConfig::default());
        assert!(config.allow_managed_installs && config.check_updates && config.managed_dir.is_none());
    }
}
