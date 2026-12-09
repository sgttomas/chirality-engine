//! Each harness's access levels at its Tested Version, as its supplier lists
//! them, mapped to the neutral access and back. The lists
//! are the supplier's: Codex's protocol schema, Claude Code's `--help` and
//! the mode its recorded sessions report, and the modes Antigravity's
//! recorded `session/new` offers. What each level grants is stated here by
//! the supplier's own name for it, apart from the adapters' tables.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::api::Access::*;
use crate::testkit::transcript::{self, Entry};
use chirality_engine_adapters::codex::{access as codex, mapping};
use chirality_engine_adapters::harness::{antigravity::access as antigravity, claude::access as claude};

fn strings(value: &Value) -> Vec<String> {
    value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

fn fixtures(path: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(path)
}

#[test]
fn every_codex_level_maps_to_the_neutral_access_and_back() {
    let schema: Value = serde_json::from_str(include_str!("protocol/codex_app_server_protocol.schemas.json")).unwrap();
    let v2 = &schema["definitions"]["v2"];
    let kinds: BTreeSet<String> = v2["SandboxPolicy"]["oneOf"].as_array().unwrap().iter().map(|k| k["properties"]["type"]["enum"][0].as_str().unwrap().to_string()).collect();
    let mut approvals: Vec<Value> = strings(&v2["AskForApproval"]["oneOf"][0]["enum"]).into_iter().map(Value::from).collect();
    let granular = &v2["AskForApproval"]["oneOf"][1];
    let flags = strings(&granular["properties"]["granular"]["required"]);
    approvals.push(json!({ "granular": flags.iter().map(|f| (f.clone(), json!(true))).collect::<serde_json::Map<_, _>>() }));
    let reviewers = strings(&v2["ApprovalsReviewer"]["enum"]);
    let modes: BTreeSet<String> = strings(&v2["SandboxMode"]["enum"]).into_iter().collect();

    // What each sandbox kind grants with no network and no other root: read
    // only and a workspace only while the person is asked for more (under
    // `never` Codex runs a tool call no one approved ahead), full access only
    // under `never`; anything else is unknown.
    let kinds_named = ["dangerFullAccess", "readOnly", "workspaceWrite", "externalSandbox"];
    assert_eq!(kinds, kinds_named.iter().map(|k| k.to_string()).collect(), "every sandbox kind Codex 0.174.0 names, and no other");
    let grant = |kind: &str, approval: &Value, reviewer: &str| {
        let person_asked = (approval == "on-request" || approval == "untrusted") && reviewer == "user";
        match kind {
            "dangerFullAccess" if approval == "never" && reviewer == "user" => FullAccess,
            "readOnly" if person_asked => ReadOnly,
            "workspaceWrite" if person_asked => Ask,
            _ => Unknown,
        }
    };
    for kind in kinds_named {
        let sandbox = json!({ "type": kind, "networkAccess": false, "writableRoots": [] });
        for approval in &approvals {
            for reviewer in &reviewers {
                assert_eq!(codex::reported(&sandbox, approval, &json!(reviewer)), Some(grant(kind, approval, reviewer)), "{kind} {approval} {reviewer}");
            }
        }
        // Network access, or a root to write besides the project (only a workspace takes one), grants more.
        let network = json!({ "type": kind, "networkAccess": true });
        let roots = json!({ "type": kind, "writableRoots": ["/elsewhere"] });
        let wider = [Some(network), (kind == "workspaceWrite").then_some(roots)];
        for sandbox in wider.iter().flatten().filter(|_| kind != "dangerFullAccess") {
            assert_eq!(codex::reported(sandbox, &json!("on-request"), &json!("user")), Some(Unknown), "{sandbox}");
        }
    }
    for (kind, approval, expected) in [("readOnly", "never", Unknown), ("workspaceWrite", "never", Unknown), ("dangerFullAccess", "untrusted", Unknown), ("dangerFullAccess", "on-request", Unknown)] {
        assert_eq!(codex::reported(&json!({ "type": kind }), &json!(approval), &json!("user")), Some(expected), "{kind} {approval}");
    }
    assert_eq!(codex::reported(&json!({ "type": "elsewhere" }), &json!("never"), &json!("user")), None, "a kind Codex does not name is not mapped");
    assert_eq!(codex::reported(&json!({ "type": "readOnly" }), &json!("sometimes"), &json!("user")), None);
    assert_eq!(codex::reported(&json!({ "type": "readOnly" }), &json!({ "other": {} }), &json!("user")), None);
    assert_eq!(codex::reported(&json!({ "type": "readOnly" }), &json!(1), &json!("user")), None);
    assert_eq!(codex::reported(&json!({ "type": "readOnly" }), &json!("on-request"), &Value::Null), Some(ReadOnly), "Codex's reviewer is the person unless it says");

    // Back: each level the adapter asks for is one of Codex's own, and Codex's report of it maps to it.
    let asked: BTreeSet<String> = codex::OFFERED.iter().map(|l| codex::sandbox_mode(l.access).to_string()).collect();
    assert_eq!(asked, modes, "every sandbox mode Codex 0.174.0 names is one a thread starts in");
    for level in codex::OFFERED {
        let (approval, sandbox) = mapping::access_policy(level.access);
        assert!(approvals.contains(&approval), "{approval}");
        assert_eq!(codex::reported(&sandbox, &approval, &json!("user")), Some(level.access), "{:?}", level.access);
        let bound = serde_json::to_value(codex::Bound::at(level.access)).unwrap();
        assert!(modes.contains(bound["sandbox"].as_str().unwrap()) && reviewers.contains(&bound["approvalsReviewer"].as_str().unwrap().to_string()), "{bound}");
    }
    assert_eq!(codex::sandbox_mode(Unknown), "read-only", "an unknown level runs read only");
    // A bounded thread's workspace writes no temporary folder besides the project; read only and full access are as asked.
    let (_, ask) = codex::bounded_policy(Ask);
    assert_eq!((ask["type"].as_str(), ask["excludeSlashTmp"].as_bool(), ask["excludeTmpdirEnvVar"].as_bool()), (Some("workspaceWrite"), Some(true), Some(true)));
    assert_eq!(codex::reported(&ask, &json!("on-request"), &json!("user")), Some(Ask));
    for level in [ReadOnly, FullAccess] {
        assert_eq!(codex::bounded_policy(level), mapping::access_policy(level), "{level:?}");
    }
}

/// Every value of `key` the frames recorded under `dir` at `version` hold.
fn recorded(dir: &str, key: &str, version: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for file in std::fs::read_dir(fixtures(dir)).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "ndjson")) {
        for line in std::fs::read_to_string(&file).unwrap().lines().filter(|l| !l.trim().is_empty()) {
            let line: Value = serde_json::from_str(line).unwrap();
            match line["type"].as_str() {
                Some("transcript_start") => assert_eq!(line["version"], version, "{}", file.display()),
                Some("emit_inbound") => found.extend(line["frame"][key].as_str().map(String::from)),
                _ => {}
            }
        }
    }
    found
}

#[test]
fn every_claude_code_mode_maps_to_the_neutral_access_and_back() {
    let help = std::fs::read_to_string(fixtures("claude/permission_modes.txt")).unwrap();
    assert!(help.starts_with("claude 2.1.337 --help"), "taken at the Tested Version");
    let choices = help.split_once("choices:").unwrap().1;
    let mut supplier: BTreeSet<String> = choices.split('"').skip(1).step_by(2).map(String::from).collect();
    let reported = recorded("claude", "permissionMode", "2.1.337");
    assert_eq!(reported, BTreeSet::from(["default".to_string()]), "a session launched in manual reports default");
    supplier.extend(reported);
    supplier.extend(recorded("conformance/recorded/claudeCode", "permissionMode", "2.1.337"));
    assert_eq!(supplier, claude::MODES.iter().map(|m| m.native.to_string()).collect(), "every mode Claude Code 2.1.337 offers or reports, and no other");

    // What each mode grants, as Claude Code describes it and a session at 2.1.337 showed.
    let grants = |mode: &str| match mode {
        "manual" | "default" | "plan" | "dontAsk" => ReadOnly,
        "acceptEdits" => Ask,
        "bypassPermissions" => FullAccess,
        "auto" => Unknown,
        other => panic!("no grant stated for {other}"),
    };
    for mode in &supplier {
        assert_eq!(claude::access(mode), grants(mode), "{mode}");
        match claude::mode_at(claude::access(mode)) {
            Some(back) => assert!(supplier.contains(back) && claude::access(back) == claude::access(mode), "{mode} back as {back}"),
            None => assert_eq!(claude::access(mode), Unknown, "{mode}"),
        }
    }
    assert_eq!(claude::access("elsewhere"), Unknown, "a mode Claude Code does not offer is unknown");
    let offered: Vec<&str> = claude::OFFERED.iter().map(|m| m.native).collect();
    assert!(offered.iter().all(|m| supplier.contains(*m)), "a session starts only in a mode Claude Code offers");
}

#[test]
fn every_antigravity_mode_is_unknown_and_maps_back_to_its_default() {
    let entries = transcript::read_at(&transcript::fixture_of("antigravity", "text_turn"));
    assert!(matches!(&entries[0], Entry::TranscriptStart { version, .. } if version == "1.5.22"), "recorded at the Tested Version");
    let started = crate::testkit::ceiling::session_new(&entries);
    let modes: BTreeSet<String> = started["modes"]["availableModes"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
    let option = started["configOptions"].as_array().unwrap().iter().find(|o| o["category"] == "mode").unwrap();
    let selectable: BTreeSet<String> = option["options"].as_array().unwrap().iter().map(|m| m["value"].as_str().unwrap().to_string()).collect();
    assert_eq!(modes, selectable);
    assert_eq!(modes, antigravity::MODES.iter().map(|m| m.native.to_string()).collect(), "every mode Antigravity 1.5.22 offers, and no other");
    assert_eq!(option["id"], antigravity::OPTION);
    // Its default asks only as the person's saved permission settings say, which `agy acp` neither takes nor reports.
    let default = started["modes"]["availableModes"].as_array().unwrap().iter().find(|m| m["id"] == "default").unwrap();
    assert!(default["description"].as_str().unwrap().contains("per your permission settings"), "{default}");
    for mode in &modes {
        assert_eq!(antigravity::access(mode), Unknown, "{mode}");
        assert!(modes.contains(antigravity::mode_at(antigravity::access(mode)).unwrap()), "{mode} maps back");
    }
    for access in [ReadOnly, Ask, FullAccess] {
        assert_eq!(antigravity::mode_at(access), None, "no Antigravity mode is known to be {access:?}");
    }
}
