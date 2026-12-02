//! Project partial text while it streams, then replace the same item with
//! Claude's complete block. A user frame with a tool_result finishes its tool.
use super::{TurnOutput, wire::Frame};
use crate::{Item, ItemBody, ItemId, TextKind, ToolCallStatus};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Projection {
    message: String,
    latest: usize,
    tools: HashMap<String, Item>,
}

impl Projection {
    pub fn update(&mut self, frame: &Frame, out: &TurnOutput) {
        // A child agent's output is a tool result in this conversation.
        if frame.parent_tool_use_id.is_some() {
            return;
        }
        match frame.kind.as_str() {
            "stream_event" => self.stream(frame, out),
            "assistant" => self.assistant(&frame.message, out),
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

    fn assistant(&mut self, message: &Value, out: &TurnOutput) {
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
                },
                Some("thinking") => ItemBody::Reasoning {
                    summary: block["thinking"].as_str().unwrap_or_default().into(),
                },
                Some("tool_use") => {
                    let Some(tool_id) = block["id"].as_str() else { continue };
                    let Some(item) = tool_item(block) else { continue };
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
