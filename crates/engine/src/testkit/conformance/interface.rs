//! The interface's replay data for Claude Code and Antigravity: each one's
//! flows (`fixtures/conformance/interface/<harness>.json` and
//! `<harness>_<flow>.json`, scenarios that run on that harness alone) replayed
//! over their recorded frames, and what the engine said written as the
//! interface's tests take it.

use std::collections::HashMap;
use std::path::PathBuf;

use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use super::child::{self, Mode};
use crate::api::{Event, Harness, Snapshot, ThreadView, Workflow, WorkflowId};
use crate::testkit::harness::Tape;

#[derive(Serialize)]
pub(super) struct Data {
    before: Snapshot,
    events: Vec<Event>,
    pub(super) after: Snapshot,
    reads: Vec<Read>,
    workflows: Vec<Workflow>,
    instructions: std::collections::BTreeMap<WorkflowId, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    after_events: usize,
    view: ThreadView,
}

impl Data {
    pub(super) fn from_tape(before: Snapshot, tape: Tape, after: Snapshot, workflows: Vec<Workflow>) -> Self {
        let (events, reads) = crate::testkit::export::collapse(tape.events, tape.reads, 0);
        let reads = reads.into_iter().map(|(after_events, view)| Read { after_events, view }).collect();
        Data { before, events, reads, after, workflows, instructions: Default::default() }
    }
}

/// The name a harness's first flow's recording is kept under; another's is this, `_` and the flow's.
const NAME: &str = "interface";

/// One of a harness's flows: the name its recording is kept under, its file and its data's name.
pub struct Flow {
    pub name: String,
    pub path: PathBuf,
    data: String,
}

/// `harness`'s flows, in name order.
pub fn flows(harness: Harness) -> Vec<Flow> {
    let key = child::key(harness);
    let mut flows: Vec<Flow> = std::fs::read_dir(super::scenario::folder().join("interface"))
        .expect("the interface flows' folder")
        .map(|entry| entry.unwrap().path())
        .filter_map(|path| {
            let stem = path.file_stem()?.to_str()?.to_owned();
            let own = path.extension().is_some_and(|e| e == "json") && (stem == key || stem.strip_prefix(key)?.starts_with('_'));
            own.then(|| Flow { name: format!("{NAME}{}", &stem[key.len()..]), path, data: stem })
        })
        .collect();
    flows.sort_by(|a, b| a.name.cmp(&b.name));
    flows
}

/// Replay the shared queued-send scenario from its own recording alongside
/// the interface-only flows, without recording the scenario a second time.
pub fn exports(harness: Harness) -> impl Iterator<Item = Flow> {
    let name = "queued_send";
    let path = super::scenario::folder().join("scenarios").join(format!("{name}.json"));
    let data = format!("{}_{name}", child::key(harness));
    flows(harness).into_iter().chain([Flow { name: name.into(), path, data }])
}

/// Where the interface package keeps the data of `flow`.
pub fn data_path(flow: &Flow) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../packages/ui/src/testing/engine-data/{}.json", flow.data))
}

/// The data the current adapters give from `harness`'s recorded `flow`.
pub async fn data(harness: Harness, flow: &Flow) -> String {
    let outcome = child::run(harness, &flow.name, &flow.path, Mode::Replay(&super::recorded(harness, &flow.name))).await;
    assert!(outcome.passed && outcome.observed.holds(), "the {harness:?} interface flow {} did not replay: {}\n{}", flow.name, outcome.observed.summary(), outcome.log);
    let exported = outcome.export.expect("the flow exported its data");
    stable_data(&exported)
}

/// `text`, the interface's data, with what differs from run to run made fixed, as it is written.
pub fn stable_data(text: &str) -> String {
    serde_json::to_string_pretty(&stable(text)).unwrap() + "\n"
}

/// The data with what differs from run to run made fixed: the project's id,
/// the engine's own counters in its ids, its times and its numbering.
fn stable(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    let mut text = text.to_string();
    for (n, project) in value["after"]["projects"].as_array().into_iter().flatten().enumerate() {
        text = text.replace(&format!("\"{}\"", project["id"].as_str().unwrap()), &format!("\"project-{}\"", n + 1));
    }
    let mut counters: HashMap<String, usize> = HashMap::new();
    let mut seen: HashMap<String, String> = HashMap::new();
    let text = Regex::new(r#""(turn|user|harness-request)-(\d+)""#).unwrap().replace_all(&text, |found: &regex::Captures| {
        let renamed = seen.entry(found[0].to_string()).or_insert_with(|| {
            let count = counters.entry(found[1].to_string()).or_default();
            *count += 1;
            format!("\"{}-{}\"", &found[1], count)
        });
        renamed.clone()
    });
    let mut value: Value = serde_json::from_str(&text).unwrap();
    crate::testkit::export::fix_times(&mut value, 0);
    crate::testkit::export::number(&mut value);
    value
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_harness_has_its_own_flow_first_and_its_others_by_name() {
        let names = |h| flows(h).into_iter().map(|f| (f.name.clone(), data_path(&f).file_name().unwrap().to_string_lossy().into_owned())).collect::<Vec<_>>();
        assert_eq!(names(Harness::ClaudeCode), [("interface".into(), "claudeCode.json".into()), ("interface_fork".into(), "claudeCode_fork.json".into())]);
        assert_eq!(names(Harness::Antigravity), [("interface".to_string(), "antigravity.json".to_string())]);
        assert!(flows(Harness::Codex).is_empty());
    }

    #[test]
    fn what_differs_from_run_to_run_is_made_fixed() {
        let data = json!({
            "before": {"seq": 7, "threads": []}, "after": {"seq": 12, "projects": [{"id": "a1b2"}], "threads": [{"project": "a1b2", "updatedAt": 1_796_000_000}]},
            "events": [{"turn": "turn-41"}, {"item": "user-42"}, {"turn": "turn-43"}, {"turn": "turn-41"}],
            "reads": [{"afterEvents": 3, "view": {"seq": 11}}],
        });
        let fixed = stable(&data.to_string());
        assert_eq!(fixed["after"]["threads"][0], json!({"project": "project-1", "updatedAt": 1_795_000_000}));
        assert_eq!(fixed["events"], json!([{"turn": "turn-1"}, {"item": "user-1"}, {"turn": "turn-2"}, {"turn": "turn-1"}]));
        assert_eq!((fixed["before"]["seq"].clone(), fixed["after"]["seq"].clone(), fixed["reads"][0]["view"]["seq"].clone()), (json!(0), json!(4), json!(3)));
    }
}
