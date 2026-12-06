//! The core depends on no adapter, tool-plane, install or assembly crate and
//! on no application or UI framework, as Cargo resolves the workspace.

use std::collections::{HashMap, HashSet};
use std::process::Command;

use serde_json::Value;

/// Crates the core must never reach: the workspace's other crates, Tauri,
/// the MCP transport and the managed installs' download and archive crates.
const BARRED: &[&str] = &[
    "chirality-engine",
    "chirality-engine-adapters",
    "chirality-engine-anchor",
    "chirality-engine-embedded",
    "chirality-engine-tauri",
    "tauri",
    "hyper",
    "reqwest",
    "flate2",
    "tar",
    "zip",
];

#[test]
fn the_core_reaches_no_adapter_install_assembly_or_framework_crate() {
    let rustc = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into())).arg("-vV").output().expect("rustc runs");
    let host = String::from_utf8(rustc.stdout).unwrap().lines().find_map(|l| l.strip_prefix("host: ").map(str::to_owned)).expect("rustc names its host");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let args = ["metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", &host, "--manifest-path", manifest];
    let output = Command::new(cargo).args(args).output().expect("cargo metadata runs");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata: Value = serde_json::from_slice(&output.stdout).expect("cargo metadata is JSON");
    let names: HashMap<&str, &str> = metadata["packages"].as_array().unwrap().iter().map(|p| (p["id"].as_str().unwrap(), p["name"].as_str().unwrap())).collect();
    let nodes: HashMap<&str, &Value> = metadata["resolve"]["nodes"].as_array().unwrap().iter().map(|n| (n["id"].as_str().unwrap(), n)).collect();
    let core = names.iter().find(|(_, name)| **name == "chirality-engine-core").map(|(id, _)| *id).expect("the core is a workspace package");
    let (mut reached, mut next) = (HashSet::new(), vec![core]);
    while let Some(id) = next.pop() {
        for dep in nodes[id]["deps"].as_array().unwrap() {
            let built = dep["dep_kinds"].as_array().unwrap().iter().any(|k| k["kind"].as_str() != Some("dev"));
            let dep_id = dep["pkg"].as_str().unwrap();
            if built && reached.insert(dep_id) {
                next.push(dep_id);
            }
        }
    }
    let barred: Vec<&str> = reached.iter().map(|id| names[id]).filter(|name| BARRED.contains(name)).collect();
    assert!(barred.is_empty(), "the core reaches {barred:?}");
    assert!(reached.iter().any(|id| names[id] == "ts-rs"), "the graph read is the core's own");
}
