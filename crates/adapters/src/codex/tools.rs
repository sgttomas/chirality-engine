//! The application's tools: given to Codex when a thread starts, and each call
//! Codex sends (`item/tool/call`) answered by the application's handler.
//!
//! Codex cancels a call when its item completes unanswered, its turn ends, its
//! thread is archived, deleted or closed, or Codex stops; the engine then
//! drops the handler's future and sends nothing (`calls.rs`).

use std::sync::Arc;

use serde_json::Value;

use crate::api::*;
use crate::calls::{Ask, Place, ReplyTo, Taken};
use crate::protocol as p;
use crate::session::{Inner, Session};

pub(crate) const TOOL_CALL: &str = "item/tool/call";

/// The engine's built-in tools (if any), and the application's, as `thread/start` takes them.
pub(crate) fn specs(builtin: Option<p::DynamicToolSpec>, tools: Option<&AppTools>) -> Vec<p::DynamicToolSpec> {
    let mut specs: Vec<p::DynamicToolSpec> = builtin.into_iter().collect();
    specs.extend(tools.into_iter().flat_map(|t| &t.namespaces).map(app_spec));
    specs
}

fn app_spec(ns: &ToolNamespace) -> p::DynamicToolSpec {
    let functions = ns
        .tools
        .iter()
        .map(|t| p::NamespaceTool::Function(p::FunctionSpec { name: t.name.clone(), description: t.description.clone(), input_schema: t.input_schema.clone() }))
        .collect();
    p::DynamicToolSpec::Namespace { name: ns.name.clone(), description: ns.description.clone(), tools: functions }
}

/// Namespaces Codex keeps: for the Responses API (0.171.0, `validate_dynamic_tools`),
/// and for its own tools (`clock`, and the multi-agent ones), whose names
/// would win over an application's.
pub(crate) const RESERVED_NAMESPACES: [&str; 17] = [
    "clock",
    "collaboration",
    "multi_agent_v1",
    "api_tool",
    "browser",
    "computer",
    "container",
    "file_search",
    "functions",
    "image_gen",
    "multi_tool_use",
    "python",
    "python_user_visible",
    "submodel_delegator",
    "terminal",
    "tool_search",
    "web",
];

/// What Codex 0.171.0 refuses at `thread/start`, refused when the engine
/// starts instead: what [`AppTools::check`] refuses, a namespace Codex keeps,
/// and the engine's built-in one. The tools are always in a namespace, so none
/// can clash with one of Codex's own (which Codex skips without saying).
pub fn validate(tools: &AppTools, builtin_namespace: Option<&str>) -> Result<()> {
    tools.check()?;
    match tools.namespaces.iter().find(|ns| RESERVED_NAMESPACES.contains(&ns.name.as_str()) || builtin_namespace == Some(ns.name.as_str())) {
        Some(ns) => Err(EngineError::Invalid { message: format!("tool namespace {:?} is one Codex or the engine keeps", ns.name) }),
        None => Ok(()),
    }
}

/// Whether a call names one of the configured tools: a thread resumed from a
/// shared Codex home can carry another application's.
fn offers(tools: &AppTools, namespace: Option<&str>, tool: &str) -> bool {
    namespace.is_some_and(|ns| tools.offers(ns, tool))
}

/// What the model sees of an answer.
fn response(output: ToolOutput) -> Value {
    let content_items = output
        .content
        .into_iter()
        .map(|c| match c {
            ToolContent::Text(text) => p::ToolContentItem::InputText { text },
            ToolContent::Image(image_url) => p::ToolContentItem::InputImage { image_url },
        })
        .collect();
    serde_json::to_value(p::DynamicToolResponse { content_items, success: output.success }).expect("a tool response serialises")
}

/// What a call from a thread in none of the engine's projects is answered.
const UNPLACED: &str = "The calling thread is in none of this engine's projects.";

impl Inner {
    /// The project of `thread`, or else of its nearest ancestor the engine has.
    pub(crate) fn project_of(&self, thread: &ThreadId) -> Option<ProjectId> {
        [thread.clone(), self.store.owner(thread.clone())].iter().find_map(|t| self.store.thread(t)).map(|e| e.project)
    }

    /// Takes each `item/tool/call` once per session, before anything is sent:
    /// a call to the engine's own tools goes to the engine; with no
    /// application tools, any other is unsupported, as any request the engine
    /// does not take; a tool the application does not have, or a call on a
    /// thread gone from Codex, is answered as failed at once; anything else
    /// goes to the application's handler.
    pub(crate) fn on_tool_call(self: &Arc<Self>, session: Arc<Session>, id: Value, params: Value, tools: Option<&AppTools>) {
        let to = ReplyTo { client: session.client.clone(), generation: session.generation, id: id.clone() };
        let call = serde_json::from_value::<p::DynamicToolCall>(params).ok();
        let thread = call.as_ref().map(|c| c.thread_id.clone());
        let ask = match (tools, call) {
            (_, Some(call)) if self.hooks.namespace().is_some_and(|ns| call.namespace.as_deref() == Some(ns)) => {
                let place = Place { thread: call.thread_id.clone(), turn: call.turn_id.clone(), item: call.call_id.clone() };
                // The thread that made the call, a subagent's own too (the engine refuses one).
                let thread = ThreadId(call.thread_id);
                match self.project_of(&thread) {
                    Some(project) => {
                        let call = ToolCall { thread, project, turn: TurnId(call.turn_id), item: ItemId(call.call_id), namespace: call.namespace, tool: call.tool, arguments: call.arguments.to_string() };
                        Ask::Call { place, call: Box::new(call), handler: self.hooks.tool_handler(self) }
                    }
                    None => Ask::Refused(UNPLACED),
                }
            }
            (None, _) => Ask::Unsupported,
            (Some(_), None) => Ask::Invalid,
            (Some(tools), Some(call)) if !offers(tools, call.namespace.as_deref(), &call.tool) => {
                Ask::Unknown([call.namespace.as_deref(), Some(call.tool.as_str())].into_iter().flatten().collect::<Vec<_>>().join("."))
            }
            (Some(tools), Some(call)) => {
                let place = Place { thread: call.thread_id.clone(), turn: call.turn_id.clone(), item: call.call_id.clone() };
                // The thread that made the call, a subagent's own too: it shows there.
                let thread = ThreadId(call.thread_id);
                match self.project_of(&thread) {
                    Some(project) => {
                        let call = ToolCall { thread, project, turn: TurnId(call.turn_id), item: ItemId(call.call_id), namespace: call.namespace, tool: call.tool, arguments: call.arguments.to_string() };
                        Ask::Call { place, call: Box::new(call), handler: tools.handler.clone() }
                    }
                    None => Ask::Refused(UNPLACED),
                }
            }
        };
        match self.tool_calls.take(to, thread.as_deref(), ask, response) {
            Taken::Nothing | Taken::Running => {}
            Taken::Unsupported => {
                let _ = session.client.respond_error(id, -32601, "not supported by this client");
            }
            Taken::Invalid => {
                let _ = session.client.respond_error(id, -32602, "invalid tool call");
            }
            Taken::Refused(text) => {
                let _ = session.client.respond(id, response(ToolOutput::failure(text)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn tools(namespace: &str, names: &[&str]) -> AppTools {
        let tools = names.iter().map(|n| AppTool { name: n.to_string(), description: "Does it.".into(), input_schema: json!({"type": "object"}) }).collect();
        AppTools { namespaces: vec![ToolNamespace { name: namespace.into(), description: "The estimate.".into(), tools }], handler: Arc::new(|_: ToolCall| async { ToolOutput::text("ok") }) }
    }

    #[test]
    fn tools_are_given_as_codex_takes_them() {
        let builtin = || p::DynamicToolSpec::Namespace { name: "builtin".into(), description: "Built-in.".into(), tools: Vec::new() };
        let spec = serde_json::to_value(specs(Some(builtin()), Some(&tools("estimate", &["check"])))).unwrap();
        let function = json!({"type": "function", "name": "check", "description": "Does it.", "inputSchema": {"type": "object"}});
        assert_eq!(spec[0]["name"], "builtin", "the engine's own come first");
        assert_eq!(spec[1], json!({"type": "namespace", "name": "estimate", "description": "The estimate.", "tools": [function]}));
        let mut two = tools("estimate", &["check"]);
        two.namespaces.extend(tools("survey", &["plot"]).namespaces);
        let spec = serde_json::to_value(specs(None, Some(&two))).unwrap();
        assert_eq!((spec[0]["name"].as_str(), spec[1]["name"].as_str()), (Some("estimate"), Some("survey")), "each namespace its own");
        assert_eq!(serde_json::to_value(specs(Some(builtin()), None)).unwrap().as_array().unwrap().len(), 1);
        assert_eq!(serde_json::to_value(specs(None, None)).unwrap().as_array().unwrap().len(), 0);
    }

    #[test]
    fn catalogs_codex_refuses_are_refused() {
        assert!(validate(&tools("estimate", &["check", "build-network"]), Some("builtin")).is_ok());
        for bad in [tools("estimate", &["check", "check"]), tools("estimate", &["check estimate"]), tools("estimate", &["mcp__x"]), tools("estimate", &[])] {
            assert!(validate(&bad, Some("builtin")).is_err(), "{bad:?}");
        }
        for namespace in ["a.b", "", "web", "functions", "clock", "mcp", "mcp__x", "builtin", &"n".repeat(65)] {
            assert!(validate(&tools(namespace, &["check"]), Some("builtin")).is_err(), "{namespace}");
        }
        let mut long = tools("estimate", &["check"]);
        long.namespaces[0].description = "d".repeat(1025);
        assert!(validate(&long, Some("builtin")).is_err());
        assert!(validate(&AppTools { namespaces: vec![], ..tools("estimate", &["check"]) }, Some("builtin")).is_ok(), "none at all");
    }

    #[test]
    fn only_the_configured_tools_are_offered() {
        let tools = tools("estimate", &["check"]);
        assert!(offers(&tools, Some("estimate"), "check"));
        assert!(!offers(&tools, Some("other"), "check"));
        assert!(!offers(&tools, None, "check"));
        assert!(!offers(&tools, Some("estimate"), "build"));
    }

    #[test]
    fn answers_carry_text_images_and_success() {
        let output = ToolOutput { success: false, content: vec![ToolContent::Text("no".into()), ToolContent::Image("data:image/png;base64,AA".into())] };
        assert_eq!(
            response(output),
            json!({"contentItems": [{"type": "inputText", "text": "no"}, {"type": "inputImage", "imageUrl": "data:image/png;base64,AA"}], "success": false})
        );
    }
}
