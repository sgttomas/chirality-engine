//! What an item did, and what a turn's items did, read from the wire without
//! allocating (`docs/embedding.md`, Step 3): `type` as one of Codex's
//! constants, and a tool call's `namespace` and `tool` unescaped into stack
//! buffers and compared with the configured names.

use serde::Serialize;
use serde_json::value::RawValue;

use super::wire::{self, IDENTITY};

/// What an item is, by its `type` at Codex 0.174.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemActivity {
    /// `userMessage`, `agentMessage`, `reasoning`.
    Conversation,
    /// A `dynamicToolCall` naming the configured namespace and one of its tools.
    CatalogToolCall,
    /// A `dynamicToolCall` naming another or no namespace, or another tool.
    ForeignToolCall,
    BuiltInTool(BuiltInToolKind),
    /// A type Codex 0.174.0 does not have, or a malformed one.
    UnrecognizedToolCall,
    /// `plan`, `contextCompaction`, `sleep`, `hookPrompt`, `enteredReviewMode`, `exitedReviewMode`.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BuiltInToolKind {
    Command,
    FileChange,
    Mcp,
    WebSearch,
    ImageView,
    ImageGeneration,
    Subagent,
    /// `functionCallOutput`, or an unknown type ending in `ToolCall`.
    OtherToolCall,
}

/// The configured namespace and its tools' names.
#[derive(Clone, Copy)]
pub(crate) struct Catalog<'a> {
    pub namespace: &'a str,
    pub tools: &'a [String],
}

impl Catalog<'_> {
    /// Whether `namespace` and `tool`, unescaped on the stack, name the
    /// namespace and one of its tools; a `null` or missing one does not.
    fn holds(&self, namespace: Option<&RawValue>, tool: Option<&RawValue>) -> bool {
        let (mut ns_buf, mut tool_buf) = ([0; IDENTITY], [0; IDENTITY]);
        let namespace = namespace.and_then(|n| wire::unescape(n, &mut ns_buf));
        let tool = tool.and_then(|t| wire::unescape(t, &mut tool_buf));
        namespace == Some(self.namespace) && tool.is_some_and(|tool| self.tools.iter().any(|name| name == tool))
    }
}

/// An item's activity, by its `type` (a constant, without escapes).
pub(crate) fn item(kind: &str, namespace: Option<&RawValue>, tool: Option<&RawValue>, catalog: Catalog) -> ItemActivity {
    use BuiltInToolKind as Kind;
    use ItemActivity::BuiltInTool;
    match kind {
        "userMessage" | "agentMessage" | "reasoning" => ItemActivity::Conversation,
        "dynamicToolCall" if catalog.holds(namespace, tool) => ItemActivity::CatalogToolCall,
        "dynamicToolCall" => ItemActivity::ForeignToolCall,
        "commandExecution" => BuiltInTool(Kind::Command),
        "fileChange" => BuiltInTool(Kind::FileChange),
        "mcpToolCall" => BuiltInTool(Kind::Mcp),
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

/// The boundary kinds first, then `Other`, then a catalogue call, then
/// conversation.
fn severity(activity: ItemActivity) -> u8 {
    match activity {
        ItemActivity::ForeignToolCall | ItemActivity::BuiltInTool(_) | ItemActivity::UnrecognizedToolCall => 3,
        ItemActivity::Other => 2,
        ItemActivity::CatalogToolCall => 1,
        ItemActivity::Conversation => 0,
    }
}

/// A turn's activity from `turn.items`: each entry read on its own, the
/// highest kept, the first in wire order among equals. `None` for an omitted
/// `items` or an empty one; `UnrecognizedToolCall` for an `items` that is not
/// an array (`null` too), an entry that is not an object, or one whose `type`
/// is missing, escaped or over 64 bytes.
pub(crate) fn turn(items: Option<&RawValue>, catalog: Catalog) -> Option<ItemActivity> {
    let items = items?;
    let mut highest: Option<ItemActivity> = None;
    let read = wire::elements(items.get(), &mut |entry| {
        let activity = match wire::pick(entry.get(), ["type", "namespace", "tool"]) {
            Some([Some(kind), namespace, tool]) => match wire::constant(kind) {
                Some(kind) => item(kind, namespace, tool, catalog),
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

    fn tools() -> Vec<String> {
        vec!["swbpipe_solve".into()]
    }

    fn of(items: &str) -> Option<ItemActivity> {
        let tools = tools();
        let raw: &RawValue = serde_json::from_str(items).unwrap();
        turn(Some(raw), Catalog { namespace: "swbpipe", tools: &tools })
    }

    #[test]
    fn every_type_at_the_tested_version_is_classified() {
        use BuiltInToolKind as K;
        use ItemActivity::*;
        let tools = tools();
        let catalog = Catalog { namespace: "swbpipe", tools: &tools };
        let raw = |text: &'static str| -> &'static RawValue { serde_json::from_str(text).unwrap() };
        let cases = [
            ("userMessage", Conversation),
            ("agentMessage", Conversation),
            ("reasoning", Conversation),
            ("commandExecution", BuiltInTool(K::Command)),
            ("fileChange", BuiltInTool(K::FileChange)),
            ("mcpToolCall", BuiltInTool(K::Mcp)),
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
            assert_eq!(item(kind, None, None, catalog), activity, "{kind}");
        }
        let call = |namespace: &'static str, tool: &'static str| item("dynamicToolCall", Some(raw(namespace)), Some(raw(tool)), catalog);
        assert_eq!(call(r#""swbpipe""#, r#""swbpipe_solve""#), CatalogToolCall);
        assert_eq!(call(r#""swbpip\u0065""#, r#""swbpipe_solv\u0065""#), CatalogToolCall, "unescaped on the stack");
        assert_eq!(call("null", r#""swbpipe_solve""#), ForeignToolCall);
        assert_eq!(call(r#""other""#, r#""swbpipe_solve""#), ForeignToolCall);
        assert_eq!(call(r#""swbpipe""#, r#""swbpipe_other""#), ForeignToolCall);
        assert_eq!(item("dynamicToolCall", None, Some(raw(r#""swbpipe_solve""#)), catalog), ForeignToolCall);
        let long = Box::leak(format!("\"{}\"", "n".repeat(300)).into_boxed_str());
        assert_eq!(call(long, r#""swbpipe_solve""#), ForeignToolCall, "over the stack buffer");
    }

    #[test]
    fn a_turn_keeps_its_highest_item() {
        use BuiltInToolKind as K;
        use ItemActivity::*;
        assert_eq!(of("[]"), None);
        assert_eq!(of(r#"[{"type":"agentMessage"}]"#), Some(Conversation));
        assert_eq!(of(r#"[{"type":"agentMessage"},{"type":"dynamicToolCall","namespace":"swbpipe","tool":"swbpipe_solve"}]"#), Some(CatalogToolCall));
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
        let tools = tools();
        assert_eq!(turn(None, Catalog { namespace: "swbpipe", tools: &tools }), None, "an omitted items");
    }
}
