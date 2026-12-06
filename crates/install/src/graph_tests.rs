//! The installs depend on the anchor and the core only among workspace
//! crates, and no adapter reaches the installs or their download and archive
//! crates, as Cargo resolves the workspace.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::process::Command;

use serde_json::Value;

/// The workspace's packages by id, and each resolved package's dependencies
/// built for the host (normal and build, never development).
struct Graph {
    names: HashMap<String, String>,
    workspace: HashSet<String>,
    deps: HashMap<String, Vec<String>>,
}

impl Graph {
    fn read() -> Graph {
        let rustc = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into())).arg("-vV").output().expect("rustc runs");
        let host = String::from_utf8(rustc.stdout).unwrap().lines().find_map(|l| l.strip_prefix("host: ").map(str::to_owned)).expect("rustc names its host");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let args = ["metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", &host, "--manifest-path", manifest];
        let output = Command::new(cargo).args(args).output().expect("cargo metadata runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let metadata: Value = serde_json::from_slice(&output.stdout).expect("cargo metadata is JSON");
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        let names = metadata["packages"].as_array().unwrap().iter().map(|p| (text(&p["id"]), text(&p["name"]))).collect();
        let workspace = metadata["workspace_members"].as_array().unwrap().iter().map(text).collect();
        let deps = metadata["resolve"]["nodes"].as_array().unwrap().iter().map(|n| {
            let built = n["deps"].as_array().unwrap().iter().filter(|d| d["dep_kinds"].as_array().unwrap().iter().any(|k| k["kind"].as_str() != Some("dev")));
            (text(&n["id"]), built.map(|d| text(&d["pkg"])).collect())
        });
        Graph { names, workspace, deps: deps.collect() }
    }

    fn id(&self, name: &str) -> &str {
        self.names.iter().find(|(id, n)| *n == name && self.workspace.contains(*id)).map(|(id, _)| id.as_str()).unwrap_or_else(|| panic!("{name} is a workspace package"))
    }

    /// The names of the workspace packages `name` depends on directly.
    fn workspace_deps(&self, name: &str) -> BTreeSet<&str> {
        self.deps[self.id(name)].iter().filter(|id| self.workspace.contains(*id)).map(|id| self.names[id].as_str()).collect()
    }

    /// The names of every package `name` reaches, itself excluded.
    fn reached(&self, name: &str) -> BTreeSet<&str> {
        let (mut reached, mut next) = (HashSet::new(), vec![self.id(name)]);
        while let Some(id) = next.pop() {
            for dep in &self.deps[id] {
                if reached.insert(dep.as_str()) {
                    next.push(dep);
                }
            }
        }
        reached.iter().map(|id| self.names[*id].as_str()).collect()
    }
}

#[test]
fn the_installs_depend_on_the_anchor_and_the_core_only_among_workspace_crates() {
    let graph = Graph::read();
    let expected = BTreeSet::from(["chirality-engine-anchor", "chirality-engine-core"]);
    assert_eq!(graph.workspace_deps("chirality-engine-install"), expected);
    let reached: BTreeSet<&str> = graph.reached("chirality-engine-install").into_iter().filter(|name| name.starts_with("chirality-engine")).collect();
    assert_eq!(reached, expected, "nor through another crate");
    assert!(graph.reached("chirality-engine-install").contains("reqwest"), "the graph read is the installs' own");
}

#[test]
fn the_adapters_reach_neither_the_installs_nor_their_download_and_archive_crates() {
    let graph = Graph::read();
    let reached = graph.reached("chirality-engine-adapters");
    for barred in ["chirality-engine-install", "reqwest", "rustls-platform-verifier", "flate2", "tar"] {
        assert!(!reached.contains(barred), "the adapters reach {barred}");
    }
    assert!(reached.contains("chirality-engine-anchor"), "the graph read is the adapters' own");
    assert!(graph.reached("chirality-engine").contains("chirality-engine-install"), "the assembly wires the installs");
}
