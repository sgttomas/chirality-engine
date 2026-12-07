//! Every recorded standard-session Codex `thread/start`, `thread/resume` and
//! `thread/fork`: the application's tools named in `config.mcp_servers`
//! whenever the scenario has them, and never in `dynamicTools`, which carries
//! the engine's own namespace alone.

use std::path::Path;

use super::apptools::{NAMESPACE, for_scenario};
use super::transcript::{Entry, read_at};

#[test]
fn recorded_codex_threads_reach_the_applications_tools_over_mcp_alone() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let mut checked = 0;
    for folder in [fixtures.join("codex"), fixtures.join("conformance/recorded/codex")] {
        for file in std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()) {
            let scenario = file.file_stem().unwrap().to_str().unwrap().to_owned();
            let tooled = folder.ends_with("fixtures/codex") && for_scenario(&scenario).is_some();
            for entry in read_at(&file) {
                let Entry::ExpectOutbound { frame, .. } = entry else { continue };
                if !["thread/start", "thread/resume", "thread/fork"].contains(&frame["method"].as_str().unwrap_or_default()) {
                    continue;
                }
                let params = &frame["params"];
                let dynamic: Vec<_> = params["dynamicTools"].as_array().into_iter().flatten().map(|t| t["name"].as_str().unwrap()).collect();
                assert!(dynamic.iter().all(|name| *name == crate::assignment::NAMESPACE), "{scenario}: {dynamic:?}");
                let server = &params["config"]["mcp_servers"][NAMESPACE];
                assert_eq!(server.is_object(), tooled, "{scenario}: {params}");
                if tooled {
                    assert_eq!((server["url"].as_str(), server["http_headers"]["Authorization"].as_str()), (Some("http://<mcp>/mcp/estimate"), Some("Bearer <bearer>")));
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 20, "{checked} frames");
}
