//! The application tool catalogs checked against Codex at its Tested Version are
//! refused, or taken, before Codex is asked.

use std::sync::Arc;

use crate::*;

#[test]
fn catalogs_codex_refuses_at_its_tested_version_are_refused() {
    for (namespace, name, schema, ok) in crate::testkit::catalog::cases() {
        let tool = AppTool { name: name.to_string(), description: "Does it.".into(), input_schema: schema.clone(), approval: ToolApproval::Ask };
        let tools = AppTools { namespaces: vec![ToolNamespace { name: namespace.into(), description: "The estimate.".into(), tools: vec![tool] }], handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }) };
        assert_eq!(tools.check().is_ok(), ok, "{namespace}.{name} {schema}");
    }
}

/// Each adapter declares per-tool pre-approval as its harness offers it at its
/// Tested Version: Codex and Claude Code do, Antigravity 1.5.22 does not.
#[tokio::test]
async fn each_harness_declares_the_per_tool_pre_approval_it_offers() {
    let root = std::env::temp_dir().join(format!("chirality-pre-approval-{}", std::process::id()));
    let harnesses = crate::testkit::harness::harnesses(&root, Some(root.join("no-codex")), None, None);
    let engine = Engine::new(EngineConfig { harnesses, state_dir: root.join("state"), workflow_roots: vec![], tools: None, external: Vec::new() }).unwrap();
    let declared: Vec<_> = engine.snapshot().harnesses.iter().map(|h| (h.harness, h.capabilities.tool_pre_approval)).collect();
    assert_eq!(declared, [(Harness::Codex, true), (Harness::Antigravity, false), (Harness::ClaudeCode, true)]);
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}
