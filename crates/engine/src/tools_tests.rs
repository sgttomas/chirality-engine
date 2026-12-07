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
