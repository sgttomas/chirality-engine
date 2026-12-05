//! The interface's replay data for Claude Code and Antigravity: each one's
//! flow (`fixtures/conformance/interface/<harness>.json`, a scenario that
//! runs on that harness alone) replayed over its recorded frames, and what the
//! engine said written as the interface's tests take it.

use std::collections::HashMap;
use std::path::PathBuf;

use regex::Regex;
use serde_json::Value;

use super::child::{self, Mode};
use crate::api::Harness;

/// The name a flow's recording is kept under.
pub const NAME: &str = "interface";

/// `harness`'s flow, if it has one.
pub fn flow(harness: Harness) -> Option<PathBuf> {
    Some(super::scenario::folder().join("interface").join(format!("{}.json", child::key(harness)))).filter(|p| p.is_file())
}

/// Where the interface package keeps `harness`'s data.
pub fn data_path(harness: Harness) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../packages/ui/src/testing/engine-data/{}.json", child::key(harness)))
}

/// The data the current adapters give from `harness`'s recorded flow.
pub async fn data(harness: Harness) -> String {
    let path = flow(harness).expect("the harness has an interface flow");
    let outcome = child::run(harness, NAME, &path, Mode::Replay(&super::recorded(harness, NAME))).await;
    assert!(outcome.passed && outcome.observed.holds(), "the {harness:?} interface flow did not replay: {}\n{}", outcome.observed.summary(), outcome.log);
    let exported = outcome.export.expect("the flow exported its data");
    serde_json::to_string_pretty(&stable(&exported)).unwrap() + "\n"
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
