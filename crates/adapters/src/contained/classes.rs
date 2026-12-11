//! What an item did, as a contained session classifies it: each harness maps
//! its own item types onto these.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemActivity {
    /// The person's message, the agent's message, the agent's reasoning.
    Conversation,
    /// A call naming the catalog's namespace and one of its tools.
    CatalogToolCall,
    /// A call naming another or no namespace, or a tool outside the catalog.
    ForeignToolCall,
    BuiltInTool(BuiltInToolKind),
    /// A type the harness's Tested Version does not have, or a malformed one.
    UnrecognizedToolCall,
    /// Any other known item that is no tool call: a plan, a compaction.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BuiltInToolKind {
    Command,
    FileChange,
    WebSearch,
    ImageView,
    ImageGeneration,
    Subagent,
    /// A supplier's own built-in reached through MCP, such as an MCP-resource stub.
    McpResource,
    /// Any other built-in tool call.
    OtherToolCall,
}

/// The boundary kinds first, then `Other`, then a catalog call, then
/// conversation: a turn's items are kept at the highest.
pub(crate) fn severity(activity: ItemActivity) -> u8 {
    match activity {
        ItemActivity::ForeignToolCall | ItemActivity::BuiltInTool(_) | ItemActivity::UnrecognizedToolCall => 3,
        ItemActivity::Other => 2,
        ItemActivity::CatalogToolCall => 1,
        ItemActivity::Conversation => 0,
    }
}
