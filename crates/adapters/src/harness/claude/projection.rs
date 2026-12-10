//! Project partial text while it streams, then replace the same item with
//! Claude's complete block. A user frame with a tool_result finishes its tool.
use super::{TurnOutput, wire::Frame};
use crate::mcp::Endpoint;
use crate::{Item, ItemBody, ItemId, TextKind, ToolCallStatus};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Claude records MCP tool names as mcp__{server}__{tool}. Only a tool in
/// the active application catalog gets the app's short name and namespace.
/// Removed tools retain their native names when an older transcript is read.
pub(super) struct CatalogNames {
    namespaces: Vec<(String, HashSet<String>)>,
}

impl CatalogNames {
    pub fn from_endpoint(endpoint: &Endpoint) -> Self {
        let namespaces = endpoint.servers().iter().map(|s| (s.name().to_owned(), s.tool_names().iter().cloned().collect())).collect();
        Self { namespaces }
    }

    pub fn apply(&self, item: &mut Item) {
        let ItemBody::ToolCall { server, tool, .. } = &mut item.body else {
            return;
        };
        let Some(named) = tool.strip_prefix("mcp__") else { return };
        let found = self.namespaces.iter().find_map(|(namespace, tools)| {
            let name = named.strip_prefix(namespace.as_str())?.strip_prefix("__")?;
            tools.get(name).map(|name| (namespace, name))
        });
        if let Some((namespace, name)) = found {
            *server = Some(namespace.clone());
            tool.clone_from(name);
        }
    }
}

#[derive(Default)]
pub(super) struct Projection {
    message: String,
    latest: usize,
    tools: HashMap<String, Item>,
}

impl Projection {
    pub fn update(&mut self, frame: &Frame, out: &TurnOutput, catalog: Option<&CatalogNames>) {
        // A child agent's output is a tool result in this conversation.
        if frame.parent_tool_use_id.is_some() {
            return;
        }
        match frame.kind.as_str() {
            "stream_event" => self.stream(frame, out),
            "assistant" => self.assistant(&frame.message, out, catalog),
            "user" => self.results(&frame.message, out),
            _ => {}
        }
    }

    fn stream(&mut self, frame: &Frame, out: &TurnOutput) {
        let e = &frame.event;
        if e["type"] == "message_start" {
            self.message = e["message"]["id"].as_str().unwrap_or_default().to_owned();
            self.latest = 0;
        }
        let Some(index) = e["index"].as_u64().map(|i| i as usize) else {
            return;
        };
        if e["type"] == "content_block_start" {
            self.latest = index;
        }
        if e["type"] != "content_block_delta" {
            return;
        }
        let id = frame.api_message_id.as_deref().unwrap_or(&self.message);
        if id.is_empty() {
            return;
        }
        let delta = &e["delta"];
        let (kind, text) = match delta["type"].as_str() {
            Some("text_delta") => (TextKind::AgentMessage, delta["text"].as_str()),
            Some("thinking_delta") => (TextKind::Reasoning, delta["thinking"].as_str()),
            _ => return,
        };
        if let Some(text) = text {
            out.delta(block_id(id, index), kind, text.into());
        }
    }

    fn assistant(&mut self, message: &Value, out: &TurnOutput, catalog: Option<&CatalogNames>) {
        let Some(blocks) = message["content"].as_array() else { return };
        let id = message["id"].as_str().unwrap_or(&self.message);
        for (pos, block) in blocks.iter().enumerate() {
            let index = if blocks.len() == 1 && self.message == id {
                self.latest
            } else {
                pos
            };
            let body = match block["type"].as_str() {
                Some("text") => ItemBody::AgentMessage {
                    text: block["text"].as_str().unwrap_or_default().into(),
                    phase: None,
                },
                Some("thinking") => ItemBody::Reasoning {
                    summary: block["thinking"].as_str().unwrap_or_default().into(),
                },
                Some("tool_use") => {
                    let Some(tool_id) = block["id"].as_str() else { continue };
                    let Some(mut item) = tool_item(block) else { continue };
                    if let Some(names) = catalog {
                        names.apply(&mut item);
                    }
                    out.item(item.clone());
                    self.tools.insert(tool_id.into(), item);
                    continue;
                }
                _ => continue,
            };
            out.item(Item {
                id: block_id(id, index),
                body,
                done: true,
            });
        }
    }
    fn results(&mut self, message: &Value, out: &TurnOutput) {
        for block in message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "tool_result")
        {
            let Some(id) = block["tool_use_id"].as_str() else { continue };
            let Some(mut item) = self.tools.remove(id) else { continue };
            finish_tool(&mut item, block);
            out.item(item);
        }
    }
}
fn block_id(message: &str, index: usize) -> ItemId {
    ItemId(format!("claude-{message}-{index}"))
}

pub(super) fn tool_item(block: &Value) -> Option<Item> {
    let tool_id = block["id"].as_str()?;
    Some(Item {
        id: ItemId(format!("claude-tool-{tool_id}")),
        done: false,
        body: ItemBody::ToolCall {
            server: None,
            tool: block["name"].as_str().unwrap_or("Tool").into(),
            arguments: block["input"].to_string(),
            status: ToolCallStatus::Running,
            result: None,
            images: vec![],
        },
    })
}

pub(super) fn finish_tool(item: &mut Item, block: &Value) {
    if let ItemBody::ToolCall { status, result, .. } = &mut item.body {
        *status = if block["is_error"] == true {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        };
        *result = block["content"].as_str().map(str::to_owned).or_else(|| {
            block["content"]
                .as_array()
                .map(|v| v.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n"))
        });
    }
    item.done = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_catalog_names_get_the_app_namespace_whatever_their_order() {
        let mut namespaces = vec![
            ("my__app".to_owned(), ["read__label".to_owned()].into_iter().collect::<HashSet<_>>()),
            ("my".to_owned(), ["app".to_owned()].into_iter().collect()),
            ("survey".to_owned(), ["plot".to_owned()].into_iter().collect()),
        ];
        for _ in 0..2 {
            namespaces.reverse();
            projects_each(&CatalogNames { namespaces: namespaces.clone() });
        }
    }

    fn projects_each(names: &CatalogNames) {
        for (native, expected) in [
            ("mcp__my__app", Some(("my", "app"))),
            ("mcp__my__app__read__label", Some(("my__app", "read__label"))),
            ("mcp__survey__plot", Some(("survey", "plot"))),
            ("mcp__my__app__removed", None),
            ("mcp__my__app2__read__label", None),
            ("Bash", None),
        ] {
            let mut item = tool_item(&serde_json::json!({"id":"t","name":native,"input":{}})).unwrap();
            names.apply(&mut item);
            let ItemBody::ToolCall { server, tool, .. } = item.body else {
                panic!("expected tool item")
            };
            assert_eq!(server.as_deref(), expected.map(|(namespace, _)| namespace));
            assert_eq!(tool, expected.map_or(native, |(_, name)| name));
        }
    }
}
