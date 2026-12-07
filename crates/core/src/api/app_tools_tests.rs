use serde_json::json;

use super::*;

fn namespace(name: &str, tools: &[&str]) -> ToolNamespace {
    let tools = tools.iter().map(|t| AppTool { name: (*t).into(), description: String::new(), input_schema: json!({"type": "object"}) }).collect();
    ToolNamespace { name: name.into(), description: "Tools.".into(), tools }
}

fn app(namespaces: Vec<ToolNamespace>) -> AppTools {
    AppTools { namespaces, handler: Arc::new(|_: ToolCall| async { ToolOutput::text("") }) }
}

#[test]
fn a_catalog_takes_none_one_or_several_namespaces_and_never_the_engines() {
    assert!(app(vec![]).check().is_ok());
    assert!(app(vec![namespace("estimate", &["read"])]).check().is_ok());
    let two = app(vec![namespace("estimate", &["read"]), namespace("survey", &["read", "plot"])]);
    assert!(two.check().is_ok());
    assert!(two.offers("survey", "plot") && two.offers("estimate", "read"));
    assert!(!two.offers("estimate", "plot") && !two.offers("other", "read"));
    for reserved in ["chirality", "Chirality"] {
        let Err(EngineError::Invalid { message }) = app(vec![namespace("estimate", &["read"]), namespace(reserved, &["assign"])]).check() else { panic!("{reserved} taken") };
        assert!(message.contains("engine's own"), "{message}");
    }
    let Err(EngineError::Invalid { message }) = app(vec![namespace("estimate", &["a"]), namespace("estimate", &["b"])]).check() else { panic!() };
    assert!(message.contains("twice"), "{message}");
    assert!(format!("{two:?}").contains("survey"));
}

#[test]
fn a_namespace_needs_identifiers_a_short_description_tools_once_and_object_schemas() {
    let refused = |ns: ToolNamespace| check_namespaces(&[ns]).is_err();
    for name in ["", "a.b", "mcp", "mcp__x", &"n".repeat(65)] {
        assert!(refused(namespace(name, &["t"])), "{name:?}");
    }
    let mut long = namespace("n", &["t"]);
    long.description = "d".repeat(1025);
    assert!(refused(long));
    assert!(refused(namespace("n", &[])));
    for tool in ["", "a b", "mcp", "mcp__t", &"t".repeat(129)] {
        assert!(refused(namespace("n", &[tool])), "{tool:?}");
    }
    assert!(refused(namespace("n", &["t", "t"])));
    for (schema, ok) in [(json!({}), true), (json!({"type": ["object", "null"]}), true), (json!({"type": "string"}), false), (json!({"type": ["null"]}), false), (json!({"type": 1}), false), (json!(true), false)] {
        let mut ns = namespace("n", &["t"]);
        ns.tools[0].input_schema = schema.clone();
        assert_eq!(!refused(ns), ok, "{schema}");
    }
}
