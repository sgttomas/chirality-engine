use serde_json::json;

use super::*;

fn namespace(name: &str, tools: &[&str]) -> ToolNamespace {
    let tools = tools.iter().map(|t| AppTool { name: (*t).into(), description: String::new(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask }).collect();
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

#[test]
fn tools_a_supplier_would_call_by_one_name_are_refused_in_either_order() {
    for (a, b) in [(("site", "map__read"), ("site__map", "read")), (("a_b", "c"), ("a", "b_c"))] {
        for (first, second) in [(a, b), (b, a)] {
            let catalog = app(vec![namespace(first.0, &[first.1]), namespace(second.0, &[second.1])]);
            let Err(EngineError::Invalid { message }) = catalog.check() else { panic!("{first:?} and {second:?} taken") };
            assert!(message.contains("same supplier name"), "{message}");
        }
    }
    assert!(app(vec![namespace("site", &["map"]), namespace("map", &["site"])]).check().is_ok());
}

#[test]
fn an_endpoint_serves_the_engines_own_namespace_only_as_the_engine_serves_it() {
    let own = crate::assignment::Binding::new().served(None).namespaces.remove(0);
    assert!(check_served(&[own.clone(), namespace("estimate", &["read"])]).is_ok());
    let described = ToolNamespace { description: "Other tools.".into(), ..own.clone() };
    let renamed_tool = ToolNamespace { tools: own.tools.iter().cloned().map(|t| AppTool { name: format!("{}s", t.name), ..t }).collect(), ..own.clone() };
    let fewer = ToolNamespace { tools: own.tools[1..].to_vec(), ..own.clone() };
    for taken in [namespace("chirality", &["assign"]), described, renamed_tool, fewer] {
        assert!(check_served(std::slice::from_ref(&taken)).is_err(), "{taken:?}");
    }
}
