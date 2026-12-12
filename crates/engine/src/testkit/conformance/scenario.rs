//! A scenario file: what the stub model does for each `STUB[key]` a message
//! carries, and the steps the person takes with what each must show. It
//! names no harness; the runner gives each step to whichever it runs on.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    #[serde(default)]
    pub model: BTreeMap<String, Script>,
    pub steps: Vec<Step>,
}

/// What the stub model does with a turn whose message carries its key. With
/// no call to make, it says `say`; with one, it says `say` once the call's
/// output holds everything `heard` names.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// Text the request must hold: the turn's workflow, or earlier messages.
    #[serde(default)]
    pub needs: Vec<String>,
    /// Text the request must not hold: what the conversation no longer has.
    #[serde(default)]
    pub lacks: Vec<String>,
    pub say: Option<String>,
    /// A command for the harness to run.
    pub run: Option<String>,
    /// Questions for the person.
    pub ask: Option<Vec<Ask>>,
    #[serde(default)]
    pub heard: Vec<String>,
    /// Streams this text and waits until the turn is stopped.
    pub hold: Option<String>,
    /// Calls of the engine's own tools, one after another, each once the one
    /// before has its output; then `say`.
    #[serde(default)]
    pub calls: Vec<Call>,
}

/// A call of one of the engine's own tools. In `arguments`, the text
/// `$assigned` stands for the thread the conversation lists as the one this
/// thread assigned (from an earlier `threads` answer).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub tool: String,
    #[serde(default = "no_arguments")]
    pub arguments: serde_json::Value,
}

fn no_arguments() -> serde_json::Value {
    serde_json::json!({})
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub question: String,
    #[serde(default = "header")]
    pub header: String,
    pub options: Vec<String>,
    #[serde(default)]
    pub many: bool,
}

fn header() -> String {
    "Choice".into()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// A workflow of the project's own.
    Workflow { name: String, description: String, body: String },
    /// Settings for the next thread: another of the choices offered, or these.
    Configure(Configure),
    /// A new thread; `configured` with the settings chosen, `workflow` picked into its message.
    Start {
        text: String,
        #[serde(default)]
        workflow: Option<String>,
        #[serde(default)]
        configured: bool,
    },
    /// A message on the thread.
    Send { text: String },
    TurnEnds(Ending),
    /// The thread's last turn says this.
    Says(String),
    /// The turn waits for the person to allow what the harness is to do.
    AsksApproval,
    /// Allows it, once.
    Allow,
    /// The turn waits for the person to answer this question.
    Asks { question: String, options: Vec<String> },
    Answer(Vec<Reply>),
    /// The running turn streams this text.
    Streams(String),
    Stop,
    /// The engine shuts down and starts again over the same state.
    Restart,
    /// The thread holds these texts, in order.
    Remembers(Vec<String>),
    /// The thread holds none of these texts yet.
    Lacks(Vec<String>),
    /// The thread kept the settings chosen.
    SettingsKept,
    /// The thread's first message has this workflow picked.
    WorkflowChosen(String),
    /// A thread on a harness that cannot start fails, and changes nothing here.
    ElsewhereFails { text: String },
    /// Events and the thread views read from here on are kept for the interface's replay.
    Tape,
    /// The thread is read, the view kept when taping.
    Read,
    /// Taping ends; what was kept is written out.
    Export,
    /// The harness declares what it offers, and offers each setting it declares, no other.
    Declared,
    /// The action works on the thread where the harness declares it; where it
    /// does not, the engine refuses it and nothing reaches the supplier.
    Tries(crate::api::HarnessAction),
    /// The messages sent while the turn ran, which has ended: where the harness
    /// declares steer, they joined that turn; where it does not, each started a
    /// turn of its own after it, in the order sent.
    Arrives(Vec<String>),
    /// A message on the thread from another thread, which the scenario names,
    /// or that thread's report of how a turn the thread gave it ended.
    SendFrom {
        sender: String,
        text: String,
        #[serde(default)]
        report: Option<crate::api::TurnEnd>,
    },
    /// The named sender is archived: what it sent that waits is dropped.
    SenderArchived(String),
    /// The thread is closed: what waits for it is dropped.
    ReceiverClosed,
    /// As `arrives`, each message also marked with its sender, and the turn it
    /// started owing that sender a report unless it is one.
    ArrivesFrom(Vec<Arrival>),
    /// No turn starts on the thread.
    NothingArrives,
    /// The thread is forked through its first turn, and the steps after are
    /// the fork's. Where the harness does not declare fork, the engine refuses
    /// it, nothing reaches the supplier, and the scenario ends there.
    Forks,
    /// The steps after are the forked thread's again.
    Source,
}

/// A message that arrives, and the sender it came from, if not the person.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arrival {
    #[serde(default)]
    pub sender: Option<String>,
    pub text: String,
    #[serde(default)]
    pub report: Option<crate::api::TurnEnd>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Configure {
    /// `model`, and `setting`: one more option with a choice to make.
    Another(Vec<String>),
    /// These choices, by option.
    Set(BTreeMap<String, String>),
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Completed,
    Interrupted,
}

/// An answer to one question: its choices by label, and the person's own text.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub question: String,
    #[serde(default)]
    pub choose: Vec<String>,
    pub text: Option<String>,
}

/// The conformance folder: scenarios every harness runs, and each harness's recordings.
pub fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/conformance")
}

/// Every scenario file in the folder, by name, in name order.
pub fn all() -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(folder().join("scenarios"))
        .expect("the scenario folder")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .map(|path| (path.file_stem().unwrap().to_string_lossy().into_owned(), path))
        .collect();
    found.sort();
    found
}

pub fn read(path: &Path) -> Scenario {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scenario_file_reads_and_names_no_harness() {
        let found = all();
        assert!(!found.is_empty());
        for (name, path) in found {
            let scenario = read(&path);
            assert!(!scenario.steps.is_empty(), "{name} has no steps");
            let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
            for harness in ["codex", "claude", "antigravity", "agy"] {
                assert!(!text.contains(harness), "{name} names {harness}");
            }
        }
    }
}
