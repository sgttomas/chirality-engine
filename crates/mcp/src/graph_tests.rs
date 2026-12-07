//! The tool plane depends on the core alone among workspace crates; the
//! adapters depend on it, the assembly re-exports it, and nothing cycles, as
//! Cargo resolves the workspace.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::process::Command;

use serde_json::Value;

/// The workspace's packages by name, and each one's workspace dependencies
/// built for the host (normal and build, never development).
fn workspace_graph() -> HashMap<String, BTreeSet<String>> {
    let rustc = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into())).arg("-vV").output().expect("rustc runs");
    let host = String::from_utf8(rustc.stdout).unwrap().lines().find_map(|l| l.strip_prefix("host: ").map(str::to_owned)).expect("rustc names its host");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let args = ["metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", &host, "--manifest-path", manifest];
    let output = Command::new(cargo).args(args).output().expect("cargo metadata runs");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata: Value = serde_json::from_slice(&output.stdout).expect("cargo metadata is JSON");
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let members: HashSet<String> = metadata["workspace_members"].as_array().unwrap().iter().map(text).collect();
    let names: HashMap<String, String> = metadata["packages"].as_array().unwrap().iter().map(|p| (text(&p["id"]), text(&p["name"]))).collect();
    metadata["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| members.contains(&text(&n["id"])))
        .map(|n| {
            let built = n["deps"].as_array().unwrap().iter().filter(|d| d["dep_kinds"].as_array().unwrap().iter().any(|k| k["kind"].as_str() != Some("dev")));
            let deps = built.map(|d| text(&d["pkg"])).filter(|id| members.contains(id)).map(|id| names[&id].clone()).collect();
            (names[&text(&n["id"])].clone(), deps)
        })
        .collect()
}

/// Every workspace crate `from` reaches, itself included when it cycles.
fn reached(graph: &HashMap<String, BTreeSet<String>>, from: &str) -> BTreeSet<String> {
    let (mut seen, mut next) = (BTreeSet::new(), vec![from.to_owned()]);
    while let Some(name) = next.pop() {
        for dep in &graph[&name] {
            if seen.insert(dep.clone()) {
                next.push(dep.clone());
            }
        }
    }
    seen
}

#[test]
fn the_tool_plane_depends_on_the_core_alone_and_the_adapters_on_it() {
    let graph = workspace_graph();
    assert_eq!(graph["chirality-engine-mcp"], BTreeSet::from(["chirality-engine-core".to_owned()]));
    assert_eq!(reached(&graph, "chirality-engine-mcp"), BTreeSet::from(["chirality-engine-core".to_owned()]), "nor through another crate");
    assert!(graph["chirality-engine-adapters"].contains("chirality-engine-mcp"));
    assert!(graph["chirality-engine"].contains("chirality-engine-mcp"));
    for name in graph.keys() {
        assert!(!reached(&graph, name).contains(name), "{name} depends on itself");
    }
    assert!(!reached(&graph, "chirality-engine-core").contains("chirality-engine-mcp"), "the core reaches no tool plane");
}

#[test]
fn no_mcp_module_remains_in_the_adapters() {
    let adapters = concat!(env!("CARGO_MANIFEST_DIR"), "/../adapters/src");
    assert!(std::path::Path::new(adapters).join("lib.rs").exists(), "the adapters' source is where it was");
    for gone in ["mcp", "mcp.rs"] {
        assert!(!std::path::Path::new(adapters).join(gone).exists(), "{gone}");
    }
    let lib = std::fs::read_to_string(format!("{adapters}/lib.rs")).unwrap();
    assert!(!lib.contains("mod mcp"), "the adapters declare no mcp module of their own");
}
