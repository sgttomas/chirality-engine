use super::*;
use crate::ToolPolicy;

#[test]
fn only_an_explicit_standard_launch_allows_switching_and_all_start_manual() {
    for policy in [ToolPolicy::Standard, ToolPolicy::ApplicationCatalog] {
        for selected in [true, false] {
            let args = arguments("session", Begin::New, true, "", Launch::for_policy(policy, selected)).unwrap();
            assert!(args.windows(2).any(|w| w == ["--permission-mode", "manual"]));
            assert_eq!(args.contains(&"--allow-dangerously-skip-permissions"), selected && policy == ToolPolicy::Standard);
            assert_eq!(args.contains(&"--restricted"), policy == ToolPolicy::ApplicationCatalog);
        }
    }
}

#[test]
fn only_the_started_command_and_its_first_init_can_confirm_full_access() {
    let start = json!({"type":"command_lifecycle","state":"started","command_uuid":"prompt","session_id":"session"});
    let init = json!({"type":"system","subtype":"init","permissionMode":BYPASS,"session_id":"session"});
    let full = |frames: Vec<Value>| {
        let mut grant = Grant::Waiting;
        for frame in frames {
            grant.observe(&serde_json::from_value(frame).unwrap(), "prompt");
        }
        grant == Grant::Full
    };
    assert!(full(vec![start.clone(), init.clone()]));
    assert!(!full(vec![init.clone()]));
    for (key, value) in [("command_uuid", json!("other")), ("session_id", Value::Null), ("state", json!("queued"))] {
        let mut changed = start.clone();
        changed[key] = value;
        assert!(!full(vec![changed, init.clone()]));
    }
    for (key, value) in [("permissionMode", Value::Null), ("permissionMode", json!("default")), ("session_id", Value::Null), ("parent_tool_use_id", json!("task"))] {
        let mut changed = init.clone();
        changed[key] = value;
        assert!(!full(vec![start.clone(), changed]));
    }
    let lower = json!({"type":"system","subtype":"status","permissionMode":"plan","session_id":"session"});
    assert!(!full(vec![start.clone(), init.clone(), lower, init.clone()]));
    let completed = json!({"type":"command_lifecycle","state":"completed","command_uuid":"prompt"});
    assert!(!full(vec![start, init, completed]));
}
