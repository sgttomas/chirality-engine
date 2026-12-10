//! What a Claude Code session is offered, read from the launch itself: the
//! arguments a scripted executable was started with and the `initialize` it
//! was sent. A reopened session's offer is checked live
//! (`testkit::claude::app_tools`): reopening reads the supplier's own profile.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::lazy_codex::{Root, script};
use super::harness::harnesses;
use crate::*;

fn app() -> AppTools {
    let tool = |name: &str, approval| AppTool { name: name.into(), description: "A tool.".into(), input_schema: json!({"type": "object"}), approval };
    AppTools {
        namespaces: vec![ToolNamespace { name: "estimate".into(), description: "Estimate tools.".into(), tools: vec![tool("check", ToolApproval::PreApproved), tool("plot", ToolApproval::Ask)] }],
        handler: Arc::new(|_: ToolCall| async { ToolOutput::text("") }),
    }
}

/// Each launch's `--allowedTools` and the MCP servers its `initialize` named, with their tools.
fn launches(dir: &Path) -> Vec<(Vec<String>, Vec<String>)> {
    let mut found = Vec::new();
    for n in 0.. {
        let Ok(args) = std::fs::read_to_string(dir.join(format!("args-{n}"))) else { break };
        let args: Vec<&str> = args.lines().collect();
        let allowed = args.iter().position(|a| *a == "--allowedTools").map(|at| args[at + 1].split(',').map(String::from).collect()).unwrap_or_default();
        let init: Value = std::fs::read_to_string(dir.join(format!("init-{n}"))).ok().and_then(|line| serde_json::from_str(&line).ok()).unwrap_or(Value::Null);
        let servers = init.pointer("/request/mcpServers").or_else(|| init.pointer("/request/mcp_servers")).and_then(Value::as_object).map(|s| s.keys().cloned().collect()).unwrap_or_default();
        found.push((allowed, servers));
    }
    found
}

/// The restricted launch is offered the application's catalog alone, the
/// engine's own namespace not among it; a standard launch is offered both.
#[cfg(unix)]
#[tokio::test]
async fn a_restricted_claude_session_is_offered_the_applications_catalog_alone() {
    for policy in [ToolPolicy::ApplicationCatalog, ToolPolicy::Standard] {
        let root = Root::new(&format!("offer-{policy:?}"));
        let project = root.with_project();
        let (claude, seen) = (root.0.join("claude"), root.0.join("seen"));
        std::fs::create_dir_all(&seen).unwrap();
        let dir = seen.display();
        script(&claude, &format!("test \"$1\" = --version && {{ echo '2.1.338 (Claude Code)'; exit 0; }}\nn=$(ls '{dir}' | grep -c '^args-')\nprintf '%s\\n' \"$@\" > '{dir}/args-'$n\nhead -n 1 > '{dir}/init-'$n"));
        let mut config = harnesses(&root.0, None, None, Some(claude));
        config.each.entry(Harness::ClaudeCode).or_default().tools = policy;
        let engine = Engine::new(EngineConfig { tools: Some(app()), ..root.config(config) }).unwrap();
        engine.checked().await;
        let _ = engine.harness_options(&project.id, Harness::ClaudeCode, None, None).await;
        engine.shutdown().await;
        let launched = launches(&seen);
        assert!(!launched.is_empty(), "{policy:?}: launched");
        let (allowed, servers) = match policy {
            ToolPolicy::ApplicationCatalog => (vec!["mcp__estimate__check"], vec!["estimate"]),
            ToolPolicy::Standard => (vec!["mcp__chirality__assign", "mcp__chirality__message", "mcp__chirality__threads", "mcp__chirality__read", "mcp__chirality__close", "mcp__estimate__check"], vec!["chirality", "estimate"]),
        };
        for (n, (given, named)) in launched.iter().enumerate() {
            assert_eq!(given, &allowed, "{policy:?}, launch {n}: --allowedTools");
            assert_eq!(named, &servers, "{policy:?}, launch {n}: the MCP servers initialize names");
        }
    }
}
