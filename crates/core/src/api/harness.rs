//! A thread's supplier and the settings offered by that supplier.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Harness {
    Codex,
    Antigravity,
    ClaudeCode,
}

/// Where the engine finds each harness (`docs/harnesses.md`, Managed harnesses).
#[derive(Clone, Debug)]
pub struct HarnessesConfig {
    /// The shared folder of managed versions; `None` is the user's
    /// `<app-data>/Chirality/harnesses`, shared by every Chirality application.
    pub managed_dir: Option<PathBuf>,
    /// `false`: install, update and roll back are refused.
    pub allow_managed_installs: bool,
    /// `false`: no update check leaves the machine.
    pub check_updates: bool,
    pub codex: HarnessOverride,
    pub antigravity: HarnessOverride,
    pub claude_code: HarnessOverride,
}

impl Default for HarnessesConfig {
    fn default() -> Self {
        HarnessesConfig {
            managed_dir: None,
            allow_managed_installs: true,
            check_updates: true,
            codex: HarnessOverride::default(),
            antigravity: HarnessOverride::default(),
            claude_code: HarnessOverride::default(),
        }
    }
}

impl HarnessesConfig {
    pub fn get(&self, harness: Harness) -> &HarnessOverride {
        match harness {
            Harness::Codex => &self.codex,
            Harness::Antigravity => &self.antigravity,
            Harness::ClaudeCode => &self.claude_code,
        }
    }
}

/// A host's own executable for a harness (Rust only: tests and specialized
/// hosts). Such a harness is not managed.
#[derive(Clone, Debug, Default)]
pub struct HarnessOverride {
    pub path_override: Option<PathBuf>,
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

/// One harness: its usable installation, an install or update in flight, and
/// its runtime. `managed`: the engine installs, updates and rolls it back (no
/// `path_override`, installs allowed, a supported platform).
/// `running_version`: Codex's, the version its `app-server` runs.
/// `pending_restart`: Codex's installed version is `Ready` and differs from the running one.
/// `minimum_version`: the oldest release the engine accepts; one below it is `Incompatible`.
/// `tested_version`: the release the engine's tests are taken at.
/// `capabilities`: what its adapter declares its threads offer.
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

/// Codex: its one `app-server`. Antigravity and Claude Code, one process per
/// open thread: `Running` while any is open, `Starting` while one opens and
/// none runs, `Failed` when none is open and the last start failed.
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

/// Launch settings for the additional native harnesses, supplied by the host.
#[derive(Clone, Debug, Default)]
pub struct NativeHarnessOptions {
    pub claude_code_tool_policy: ClaudeToolPolicy,
    /// The name of an existing Antigravity agent definition selected by the host.
    pub antigravity_agent: Option<String>,
}

/// Tool configuration to request when starting the Claude Code CLI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClaudeToolPolicy {
    /// Include application tools alongside the supplier's ordinary tools.
    #[default]
    Standard,
    /// Require the application's catalog and Claude Code's restricted launch
    /// controls. The CLI can refuse settings incompatible with its managed policy.
    ApplicationCatalog,
}

/// What a harness offers, as its adapter declares it: the actions its threads
/// take and the settings its supplier offers for a thread, only where its
/// supplier offers them at its Tested Version and the adapter carries them out
/// end to end.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HarnessCapabilities {
    pub actions: Vec<HarnessAction>,
    pub settings: Vec<HarnessSetting>,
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
/// message waits for the turn to end and starts a turn of its own.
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
    Revert,
    Rename,
    Archive,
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
            Self::Revert => "revert",
            Self::Rename => "rename",
            Self::Archive => "archive",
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HarnessSettings {
    pub values: BTreeMap<String, String>,
}

/// A native question field. Its values use the supplier's identifiers even when labels repeat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FormField {
    pub id: String,
    pub label: String,
    pub required: bool,
    pub input: FormInput,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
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
}
