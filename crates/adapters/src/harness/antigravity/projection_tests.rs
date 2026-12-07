use serde_json::json;

use super::*;

#[test]
fn a_call_is_the_applications_in_whichever_namespace_offers_it() {
    let catalog = Catalog { namespaces: vec![("estimate".into(), vec!["read".into()]), ("survey".into(), vec!["plot".into()])] };
    let lazy = |server: &str, tool: &str| json!({"name": "call_mcp_tool", "rawInput": {"ServerName": server, "ToolName": tool, "Arguments": {"a": 1}}});
    let eager = |function: &str| json!({"name": function, "rawInput": {"a": 1, "toolSummary": "s"}});
    assert_eq!(catalog.call(&lazy("survey", "plot")), Some(("survey".into(), "plot".into(), json!({"a": 1}))));
    assert_eq!(catalog.call(&eager("mcp_estimate_read")), Some(("estimate".into(), "read".into(), json!({"a": 1}))), "toolSummary is the supplier's");
    assert_eq!(catalog.call(&eager("mcp_survey_plot")), Some(("survey".into(), "plot".into(), json!({"a": 1}))));
    for (tool, why) in [
        (lazy("survey", "read"), "a tool of another namespace"),
        (lazy("other", "plot"), "another server"),
        (eager("mcp_estimate_plot"), "a tool of another namespace"),
        (eager("mcp_other_plot"), "another server"),
        (eager("read_file"), "a supplier tool"),
        (json!({"rawInput": {}}), "no name"),
    ] {
        assert_eq!(catalog.call(&tool), None, "{why}");
    }
}
