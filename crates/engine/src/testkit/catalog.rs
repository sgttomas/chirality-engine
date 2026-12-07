//! The engine's catalog check against Codex's own at its Tested Version. Codex
//! takes a tool if it calls it over MCP when the model asks for it. Ignored: it
//! runs Codex at its Tested Version, offline, against the stub.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::harness::{Ctx, codex_present, settings, text};
use super::stub::{Reply, message, tool_call};
use crate::api::*;

fn catalog(namespace: &str, tool: &str, schema: Value, called: Arc<AtomicUsize>) -> AppTools {
    let probe = AppTool { name: tool.into(), description: "Probe tool.".into(), input_schema: schema, approval: ToolApproval::PreApproved };
    AppTools {
        namespaces: vec![ToolNamespace { name: namespace.into(), description: "Probe.".into(), tools: vec![probe] }],
        handler: Arc::new(move |_: ToolCall| {
            called.fetch_add(1, Ordering::SeqCst);
            async { ToolOutput::text("ok") }
        }),
    }
}

/// Whether Codex calls the tool when the model asks; when it refuses the thread, Codex's message.
async fn codex_takes(namespace: &str, tool: &str, schema: Value) -> Result<bool> {
    let called = Arc::new(AtomicUsize::new(0));
    let mut ctx = Ctx::live_with("catalog", false, Some(catalog(namespace, tool, schema, called.clone()))).await;
    let call = tool_call("call_probe", &format!("mcp__{namespace}"), tool, json!({}));
    ctx.script("probe", Arc::new(move |request| match request.outputs.get("call_probe") {
        None => Reply::Items(vec![call.clone()]),
        Some(_) => Reply::Items(vec![message("msg_probe", "Done.")]),
    }));
    let project = ctx.engine.add_project(ctx.run.project()).await.unwrap();
    let taken = match ctx.engine.start_thread(&project.id, Harness::Codex, text("STUB[probe] go"), settings(Access::Ask)).await {
        Err(error) => Err(error),
        Ok(thread) => {
            ctx.turn_ended(&thread).await;
            Ok(called.load(Ordering::SeqCst) == 1)
        }
    };
    ctx.finish("catalog").await;
    taken
}

/// Catalogs, and whether the engine is to take them.
pub fn cases() -> Vec<(&'static str, &'static str, Value, bool)> {
    vec![
        ("probe", "t", json!({"type": "object"}), true),
        ("probe", "t", json!({"type": "object", "properties": {"a": {"type": ["string", "null"]}}, "required": ["a"]}), true),
        ("probe", "t", json!({"properties": {}}), true),
        ("probe", "t", json!({}), true),
        ("probe", "t", json!({"type": ["object", "null"]}), true),
        // Codex takes these and gives them to the model as it can.
        ("probe", "t", json!({"type": "object", "properties": {"a": {"type": "null"}}}), true),
        ("probe", "t", json!({"type": "object", "properties": {"a": {"type": "bogus"}}}), true),
        // Arguments are always an object: no other schema is taken.
        ("probe", "t", json!({"type": "null"}), false),
        ("probe", "t", json!({"type": "string"}), false),
        ("probe", "t", json!({"type": "array", "items": {}}), false),
        ("probe", "t", json!({"type": "integer"}), false),
        ("probe", "t", json!(true), false),
        ("probe", "t", json!([]), false),
        // Each namespace is an MCP server of its own, so none clashes with Codex's own tools.
        ("clock", "curr_time", json!({"type": "object"}), true),
        ("multi_agent_v1", "spawn_agent", json!({"type": "object"}), true),
        ("collaboration", "spawn_agent", json!({"type": "object"}), true),
        ("web", "run", json!({"type": "object"}), true),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "runs Codex at its Tested Version"]
async fn the_catalog_check_matches_codex() {
    assert!(codex_present(), "set CHIRALITY_TEST_CODEX to Codex at its Tested Version");
    let mut differ = Vec::new();
    for (namespace, tool, schema, expected) in cases() {
        let engine = catalog(namespace, tool, schema.clone(), Arc::default()).check().is_ok();
        let codex = engine && codex_takes(namespace, tool, schema.clone()).await.unwrap_or_else(|e| panic!("{namespace}.{tool}: {e:?}"));
        eprintln!("{namespace}.{tool} {schema}: codex {codex}, engine {engine}, listed {expected}");
        // A catalog the engine takes, Codex calls.
        if engine != expected || engine != codex {
            differ.push(format!("{namespace}.{tool} {schema}"));
        }
    }
    assert!(differ.is_empty(), "verdicts differ for {differ:?}");
}
