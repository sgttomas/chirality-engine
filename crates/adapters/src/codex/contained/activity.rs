//! What a Codex item did, and what a turn's items did, read from the wire
//! without allocating: `type` as one of Codex's constants, and an MCP call's
//! `server` and `tool` unescaped into stack buffers and compared with the
//! catalog's names.

use serde_json::value::RawValue;

use super::start::{CODEX_SERVER, Names};
use crate::contained::wire::{self, IDENTITY};
use crate::contained::{BuiltInToolKind, ItemActivity, severity};

/// The catalog's server and tool an `mcpToolCall` names, unescaped on the
/// stack; a missing or `null` one names none.
fn names<'b>(server: Option<&RawValue>, tool: Option<&RawValue>, bufs: &'b mut ([u8; IDENTITY], [u8; IDENTITY])) -> (Option<&'b str>, Option<&'b str>) {
    let (server_buf, tool_buf) = bufs;
    (server.and_then(|s| wire::unescape(s, server_buf)), tool.and_then(|t| wire::unescape(t, tool_buf)))
}

/// An item's activity at Codex 0.174.0, by its `type` (a constant, without escapes).
pub(crate) fn item(kind: &str, server: Option<&RawValue>, tool: Option<&RawValue>, catalog: &Names) -> ItemActivity {
    use BuiltInToolKind as Kind;
    use ItemActivity::BuiltInTool;
    match kind {
        "userMessage" | "agentMessage" | "reasoning" => ItemActivity::Conversation,
        "mcpToolCall" => {
            let mut bufs = ([0; IDENTITY], [0; IDENTITY]);
            match names(server, tool, &mut bufs) {
                (Some(server), Some(tool)) if server == catalog.namespace() && catalog.holds(tool) => ItemActivity::CatalogToolCall,
                (Some(CODEX_SERVER), _) => BuiltInTool(Kind::McpResource),
                _ => ItemActivity::ForeignToolCall,
            }
        }
        // A contained thread is given no dynamic tools.
        "dynamicToolCall" => ItemActivity::ForeignToolCall,
        "commandExecution" => BuiltInTool(Kind::Command),
        "fileChange" => BuiltInTool(Kind::FileChange),
        "webSearch" => BuiltInTool(Kind::WebSearch),
        "imageView" => BuiltInTool(Kind::ImageView),
        "imageGeneration" => BuiltInTool(Kind::ImageGeneration),
        "collabAgentToolCall" | "subAgentActivity" => BuiltInTool(Kind::Subagent),
        "functionCallOutput" => BuiltInTool(Kind::OtherToolCall),
        "plan" | "contextCompaction" | "sleep" | "hookPrompt" | "enteredReviewMode" | "exitedReviewMode" => ItemActivity::Other,
        other if other.ends_with("ToolCall") => BuiltInTool(Kind::OtherToolCall),
        _ => ItemActivity::UnrecognizedToolCall,
    }
}

/// A turn's activity from `turn.items`: each entry read on its own, the
/// highest kept, the first in wire order among equals. `None` for an omitted
/// `items` or an empty one; `UnrecognizedToolCall` for an `items` that is not
/// an array (`null` too), an entry that is not an object, or one whose `type`
/// is missing, escaped or over 64 bytes.
pub(crate) fn turn(items: Option<&RawValue>, catalog: &Names) -> Option<ItemActivity> {
    let items = items?;
    let mut highest: Option<ItemActivity> = None;
    let read = wire::elements(items.get(), &mut |entry| {
        let activity = match wire::pick(entry.get(), ["type", "server", "tool"]) {
            Some([Some(kind), server, tool]) => match wire::constant(kind) {
                Some(kind) => item(kind, server, tool, catalog),
                None => ItemActivity::UnrecognizedToolCall,
            },
            _ => ItemActivity::UnrecognizedToolCall,
        };
        if highest.is_none_or(|kept| severity(activity) > severity(kept)) {
            highest = Some(activity);
        }
    });
    match read {
        Some(_) => highest,
        None => Some(ItemActivity::UnrecognizedToolCall),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{AppTool, ToolApproval, ToolNamespace};

    pub(crate) fn catalog() -> Names {
        let tool = AppTool { name: "solve".into(), description: "Solve.".into(), input_schema: serde_json::json!({"type": "object"}), approval: ToolApproval::PreApproved };
        super::super::start::names(&ToolNamespace { name: "contained".into(), description: "Tools.".into(), tools: vec![tool] }).ok().unwrap()
    }

    fn of(items: &str) -> Option<ItemActivity> {
        let raw: &RawValue = serde_json::from_str(items).unwrap();
        turn(Some(raw), &catalog())
    }

    #[test]
    fn every_type_at_the_tested_version_is_classified() {
        use BuiltInToolKind as K;
        use ItemActivity::*;
        let catalog = catalog();
        let raw = |text: &'static str| -> &'static RawValue { serde_json::from_str(text).unwrap() };
        let cases = [
            ("userMessage", Conversation),
            ("agentMessage", Conversation),
            ("reasoning", Conversation),
            ("dynamicToolCall", ForeignToolCall),
            ("commandExecution", BuiltInTool(K::Command)),
            ("fileChange", BuiltInTool(K::FileChange)),
            ("webSearch", BuiltInTool(K::WebSearch)),
            ("imageView", BuiltInTool(K::ImageView)),
            ("imageGeneration", BuiltInTool(K::ImageGeneration)),
            ("collabAgentToolCall", BuiltInTool(K::Subagent)),
            ("subAgentActivity", BuiltInTool(K::Subagent)),
            ("functionCallOutput", BuiltInTool(K::OtherToolCall)),
            ("futureToolCall", BuiltInTool(K::OtherToolCall)),
            ("plan", Other),
            ("contextCompaction", Other),
            ("sleep", Other),
            ("hookPrompt", Other),
            ("enteredReviewMode", Other),
            ("exitedReviewMode", Other),
            ("somethingNew", UnrecognizedToolCall),
        ];
        for (kind, activity) in cases {
            assert_eq!(item(kind, None, None, &catalog), activity, "{kind}");
        }
        let call = |server: &'static str, tool: &'static str| item("mcpToolCall", Some(raw(server)), Some(raw(tool)), &catalog);
        assert_eq!(call(r#""contained""#, r#""solve""#), CatalogToolCall);
        assert_eq!(call(r#""contain\u0065d""#, r#""solv\u0065""#), CatalogToolCall, "unescaped on the stack");
        assert_eq!(call(r#""contained""#, r#""read_mcp_resource""#), ForeignToolCall, "a resource stub on the catalog's server");
        assert_eq!(call(r#""codex""#, r#""list_mcp_resources""#), BuiltInTool(K::McpResource), "Codex's own");
        assert_eq!(call(r#""other""#, r#""solve""#), ForeignToolCall);
        assert_eq!(call("null", r#""solve""#), ForeignToolCall);
        assert_eq!(item("mcpToolCall", None, Some(raw(r#""solve""#)), &catalog), ForeignToolCall);
        assert_eq!(item("mcpToolCall", Some(raw(r#""contained""#)), None, &catalog), ForeignToolCall);
        let long = Box::leak(format!("\"{}\"", "n".repeat(300)).into_boxed_str());
        assert_eq!(call(long, r#""solve""#), ForeignToolCall, "over the stack buffer");
    }

    #[test]
    fn a_turn_keeps_its_highest_item() {
        use BuiltInToolKind as K;
        use ItemActivity::*;
        assert_eq!(of("[]"), None);
        assert_eq!(of(r#"[{"type":"agentMessage"}]"#), Some(Conversation));
        assert_eq!(of(r#"[{"type":"agentMessage"},{"type":"mcpToolCall","server":"contained","tool":"solve"}]"#), Some(CatalogToolCall));
        assert_eq!(of(r#"[{"type":"plan"},{"type":"agentMessage"}]"#), Some(Other));
        assert_eq!(of(r#"[{"type":"plan"},{"type":"commandExecution"}]"#), Some(BuiltInTool(K::Command)), "a plan followed by a command");
        assert_eq!(of(r#"[{"type":"webSearch"},{"type":"commandExecution"},{"type":"nope"}]"#), Some(BuiltInTool(K::WebSearch)), "the first boundary");
        assert_eq!(of(r#"[{"type":"agentMessage"},1]"#), Some(UnrecognizedToolCall), "a non-object entry");
        assert_eq!(of(r#"[{"id":"x"}]"#), Some(UnrecognizedToolCall), "no type");
        assert_eq!(of(r#"[{"type":"pl\u0061n"}]"#), Some(UnrecognizedToolCall), "an escaped type");
        assert_eq!(of(&format!(r#"[{{"type":"{}"}}]"#, "a".repeat(65))), Some(UnrecognizedToolCall), "an over-long type");
        assert_eq!(of(r#"[{"type":"agentMessage","type":"plan"}]"#), Some(UnrecognizedToolCall), "a repeated key");
        assert_eq!(of("null"), Some(UnrecognizedToolCall));
        assert_eq!(of("{}"), Some(UnrecognizedToolCall));
        assert_eq!(of(r#""items""#), Some(UnrecognizedToolCall));
        assert_eq!(turn(None, &catalog()), None, "an omitted items");
    }
}
