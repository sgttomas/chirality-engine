//! A host using only `IF-14` builds without the managed installs and the
//! desktop assembly, and its session reaches none of the desktop parts: no
//! store, no event sink or its numbering, no `chirality` namespace.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// The packages the adapters crate is built with, for this host: its normal
/// and build dependencies, transitively, by name.
fn built_with() -> BTreeSet<String> {
    let rustc = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into())).arg("-vV").output().expect("rustc runs");
    let host = String::from_utf8(rustc.stdout).unwrap().lines().find_map(|l| l.strip_prefix("host: ").map(str::to_owned)).expect("rustc names its host");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let args = ["metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", &host, "--manifest-path", manifest];
    let output = Command::new(cargo).args(args).output().expect("cargo metadata runs");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let names: HashMap<String, String> = metadata["packages"].as_array().unwrap().iter().map(|p| (text(&p["id"]), text(&p["name"]))).collect();
    let deps: HashMap<String, Vec<String>> = metadata["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let built = n["deps"].as_array().unwrap().iter().filter(|d| d["dep_kinds"].as_array().unwrap().iter().any(|k| k["kind"].as_str() != Some("dev")));
            (text(&n["id"]), built.map(|d| text(&d["pkg"])).collect())
        })
        .collect();
    let root = names.iter().find(|(_, name)| *name == "chirality-engine-adapters").map(|(id, _)| id.clone()).unwrap();
    let (mut seen, mut next) = (HashSet::new(), vec![root]);
    while let Some(id) = next.pop() {
        if seen.insert(id.clone()) {
            next.extend(deps.get(&id).cloned().unwrap_or_default());
        }
    }
    seen.iter().map(|id| names[id].clone()).collect()
}

#[test]
fn a_contained_host_builds_without_the_installs_or_the_assembly() {
    let built = built_with();
    for workspace in ["chirality-engine-core", "chirality-engine-mcp", "chirality-engine-anchor"] {
        assert!(built.contains(workspace), "{workspace} is the shared stack: {built:?}");
    }
    for desktop in ["chirality-engine-install", "chirality-engine", "chirality-engine-tauri"] {
        assert!(!built.contains(desktop), "{desktop} is in a contained host's build: {built:?}");
    }
}

/// The contained contract and each supplier's contained lane.
fn contained_sources() -> Vec<(String, String)> {
    let mut files = Vec::new();
    for dir in ["src/contained", "src/codex/contained"] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "rs") {
                files.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let claude = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/harness/claude/contained.rs");
    files.push((claude.display().to_string(), std::fs::read_to_string(claude).unwrap()));
    assert!(files.len() >= 14, "{files:?}");
    files
}

/// The session's code names none of the desktop parts: it constructs no
/// `Store` (only a `Gate` or an assembled engine makes one), commits to no
/// event sink, numbers nothing, and serves no `chirality` namespace.
#[test]
fn the_contained_session_reaches_none_of_the_desktop_parts() {
    let desktop = ["Gate", "EventSink", "Store", "sink::", "Numbered", "Snapshot", "Served", "RESERVED_NAMESPACE", "assignment", "chirality_engine_core::engine", "Engine"];
    for (path, text) in contained_sources() {
        let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for name in desktop {
            assert!(!code.contains(name), "{path} names {name}");
        }
    }
}
