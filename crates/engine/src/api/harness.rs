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
}

/// Additional user-installed harnesses. An omitted executable leaves that harness unconfigured.
#[derive(Clone, Debug, Default)]
pub struct HarnessConfig {
    pub antigravity: Option<PathBuf>,
}

impl HarnessConfig {
    pub fn is_empty(&self) -> bool {
        self.antigravity.is_none()
    }
}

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
}

/// An omitted optional field and an explicitly supplied empty value remain distinct.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FormValue {
    Text { value: String },
    One { id: String },
    Many { ids: Vec<String> },
}
