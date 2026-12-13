use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{FileDiff, FormField, FormValue, HarnessChoice, RequestId, ThreadId};

/// Something a supplier waits on the person for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PendingRequest {
    pub id: RequestId,
    pub thread: ThreadId,
    pub request: Request,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    Form { title: String, fields: Vec<FormField> },
    Choice { title: String, detail: Option<String>, options: Vec<HarnessChoice> },
    Command { command: String, cwd: PathBuf, reason: Option<String> },
    FileChange { files: Vec<FileDiff>, reason: Option<String> },
    Permissions { reason: Option<String> },
    Question { questions: Vec<Question> },
    /// A web page the harness asks the person to open; Allow opens it.
    Url { title: String, url: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub header: Option<String>,
    pub text: String,
    pub options: Vec<String>,
    /// The person may write their own answer.
    pub free_text: bool,
}

/// The person's answer to a [`PendingRequest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Answer {
    Form { values: std::collections::BTreeMap<String, FormValue> },
    Choice { id: String },
    Allow,
    AllowForSession,
    Decline,
    /// Decline and stop the turn.
    Cancel,
    /// One entry per question answered, by [`Question::id`].
    Answers { answers: Vec<(String, String)> },
}
