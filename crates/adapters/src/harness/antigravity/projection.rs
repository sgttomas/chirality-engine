//! Projects the same ACP updates into either a replay or the running turn.
use super::super::TurnOutput;
use super::invalid;
use crate::api::*;
use crate::mcp::Endpoint;
use serde_json::Value;
use std::collections::HashMap;

pub(super) struct Catalog {
    namespaces: Vec<(String, Vec<String>)>,
}

impl Catalog {
    pub fn from_endpoint(endpoint: &Endpoint) -> Self {
        let namespaces = endpoint.servers().iter().map(|s| (s.name().to_owned(), s.tool_names().to_owned())).collect();
        Self { namespaces }
    }

    // The eager and lazy forms are supplier-reported function names, not the
    // display title. agy adds toolSummary to an eager call and strips it at MCP.
    fn call(&self, tool: &Value) -> Option<(String, String, Value)> {
        let function = tool["name"].as_str()?;
        let input = &tool["rawInput"];
        let (namespace, name, arguments) = self.namespaces.iter().find_map(|(namespace, names)| {
            let (name, arguments) = if function == "call_mcp_tool" {
                (input["ServerName"].as_str()? == namespace).then_some((input["ToolName"].as_str()?, &input["Arguments"]))?
            } else {
                (function.strip_prefix("mcp_")?.strip_prefix(namespace.as_str())?.strip_prefix('_')?, input)
            };
            names.iter().any(|n| n == name).then_some((namespace, name, arguments))
        })?;
        let mut arguments = arguments.clone();
        if function != "call_mcp_tool"
            && let Some(object) = arguments.as_object_mut()
        {
            object.remove("toolSummary");
        }
        Some((namespace.clone(), name.into(), arguments))
    }
}

#[derive(Default)]
pub(super) struct Projection<'a> {
    catalog: Option<&'a Catalog>,
    turns: Vec<Turn>,
    last: Option<(String, Option<String>, ItemId)>,
    tools: HashMap<String, Value>,
    sequence: u64,
}

impl<'a> Projection<'a> {
    pub fn new(catalog: Option<&'a Catalog>) -> Self {
        Self {
            catalog,
            ..Default::default()
        }
    }

    pub fn finish(self) -> Vec<Turn> {
        self.turns
    }

    fn next(&mut self, kind: &str) -> ItemId {
        self.sequence += 1;
        ItemId(format!("acp-{kind}-{}", self.sequence))
    }

    fn turn(&mut self) -> &mut Turn {
        if self.turns.is_empty() {
            self.new_turn();
        }
        self.turns.last_mut().expect("replay turn")
    }

    fn new_turn(&mut self) {
        self.turns.push(Turn {
            id: TurnId(format!("acp-history-{}", self.turns.len())),
            items: Vec::new(),
            state: TurnState::Completed,
        });
    }

    pub fn update(&mut self, update: &Value, live: Option<&TurnOutput>) -> Result<()> {
        let kind = update["sessionUpdate"]
            .as_str()
            .ok_or_else(|| invalid("Missing ACP session update kind"))?;
        match kind {
            "agent_message_chunk" | "agent_thought_chunk" | "user_message_chunk" => {
                let Some(text) = update.pointer("/content/text").and_then(Value::as_str) else {
                    return Ok(());
                };
                // The common engine has already admitted the person's live message.
                if live.is_some() && kind == "user_message_chunk" {
                    return Ok(());
                }
                let message = update["messageId"].as_str();
                let continuation = self.last.as_ref().filter(|(k, m, _)| k == kind && m.as_deref() == message);
                let id = if let Some((_, _, id)) = continuation {
                    id.clone()
                } else {
                    if kind == "user_message_chunk" {
                        self.new_turn();
                    }
                    let id = self.next("text");
                    self.last = Some((kind.into(), message.map(str::to_owned), id.clone()));
                    id
                };
                if let Some(out) = live {
                    let text_kind = if kind == "agent_thought_chunk" {
                        TextKind::Reasoning
                    } else {
                        TextKind::AgentMessage
                    };
                    out.delta(id, text_kind, text.into());
                } else {
                    let items = &mut self.turn().items;
                    let item = if let Some(i) = items.iter_mut().find(|i| i.id == id) {
                        i
                    } else {
                        let body = match kind {
                            "agent_thought_chunk" => ItemBody::Reasoning { summary: String::new() },
                            "user_message_chunk" => ItemBody::UserMessage {
                                text: String::new(),
                                attachments: vec![],
                                workflow: None,
                                threads: vec![],
                                from: None,
                            },
                            _ => ItemBody::AgentMessage { text: String::new(), phase: None },
                        };
                        items.push(Item { id, body, done: true });
                        items.last_mut().unwrap()
                    };
                    match &mut item.body {
                        ItemBody::UserMessage { text: buf, .. }
                        | ItemBody::AgentMessage { text: buf, .. }
                        | ItemBody::Reasoning { summary: buf } => buf.push_str(text),
                        _ => unreachable!(),
                    }
                }
            }
            "tool_call" | "tool_call_update" => {
                self.last = None;
                let key = update["toolCallId"].as_str().ok_or_else(|| invalid("ACP tool call has no ID"))?;
                let tool = self.tools.entry(key.to_owned()).or_insert_with(|| serde_json::json!({}));
                for (k, v) in update.as_object().expect("tagged update") {
                    tool[k] = v.clone();
                }
                let item = tool_item(key, tool, self.catalog);
                if let Some(out) = live {
                    out.item(item);
                } else {
                    let items = &mut self.turn().items;
                    if let Some(old) = items.iter_mut().find(|i| i.id == item.id) {
                        *old = item;
                    } else {
                        items.push(item);
                    }
                }
            }
            "plan" => {
                self.last = None;
                let steps = update["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| {
                        Some(PlanStep {
                            text: entry["content"].as_str()?.into(),
                            status: match entry["status"].as_str()? {
                                "completed" => PlanStepStatus::Completed,
                                "in_progress" => PlanStepStatus::InProgress,
                                "pending" => PlanStepStatus::Pending,
                                _ => return None,
                            },
                        })
                    })
                    .collect();
                let item = Item {
                    id: ItemId("acp-plan".into()),
                    body: ItemBody::Plan { steps },
                    done: true,
                };
                if let Some(out) = live {
                    out.item(item);
                } else {
                    let items = &mut self.turn().items;
                    if let Some(old) = items.iter_mut().find(|i| i.id == item.id) {
                        *old = item;
                    } else {
                        items.push(item);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn decode_prompts(&mut self) {
        for turn in &mut self.turns {
            for item in &mut turn.items {
                if let ItemBody::UserMessage { text, .. } = &item.body {
                    item.body = crate::harness::user_message(text);
                }
            }
        }
    }
}

fn tool_item(key: &str, tool: &Value, catalog: Option<&Catalog>) -> Item {
    let status = match tool["status"].as_str() {
        Some("completed") => ToolCallStatus::Completed,
        Some("failed") => ToolCallStatus::Failed,
        _ => ToolCallStatus::Running,
    };
    let title = tool["title"].as_str().or_else(|| tool["name"].as_str()).unwrap_or("Tool");
    let input = &tool["rawInput"];
    let output = &tool["rawOutput"];
    let text = output["output"].as_str().map(str::to_owned).or_else(|| {
        let parts: Vec<_> = tool["content"]
            .as_array()?
            .iter()
            .filter_map(|p| p.pointer("/content/text")?.as_str())
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    });
    let diffs: Vec<_> = tool["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["type"] == "diff")
        .collect();
    let application = catalog.and_then(|c| c.call(tool));
    let body = if let Some((server, name, args)) = application {
        let images = tool["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part.get("content"))
            .filter(|part| part["type"] == "image")
            .filter_map(|part| Some(format!("data:{};base64,{}", part["mimeType"].as_str()?, part["data"].as_str()?)))
            .collect();
        ItemBody::ToolCall {
            server: Some(server),
            tool: name,
            arguments: args.to_string(),
            status,
            result: text.or_else(|| output.as_str().map(str::to_owned)),
            images,
        }
    } else if tool["kind"] == "execute" {
        ItemBody::Command {
            command: input["CommandLine"]
                .as_str()
                .or_else(|| input["command"].as_str())
                .unwrap_or(title)
                .into(),
            cwd: input["Cwd"].as_str().or_else(|| input["cwd"].as_str()).unwrap_or_default().into(),
            output: text.unwrap_or_default(),
            exit_code: output["exit_code"].as_i64().and_then(|c| i32::try_from(c).ok()),
            status: None,
        }
    } else {
        // ACP diffs carry oldText/newText, not a unified patch. The tool card
        // retains that native result without manufacturing hunk coordinates.
        ItemBody::ToolCall {
            server: None,
            tool: title.into(),
            arguments: if input.is_null() { String::new() } else { input.to_string() },
            status,
            result: text.or_else(|| {
                if !diffs.is_empty() {
                    serde_json::to_string(&diffs).ok()
                } else {
                    (!output.is_null()).then(|| output.to_string())
                }
            }),
            images: vec![],
        }
    };
    Item {
        id: ItemId(format!("acp-tool-{key}")),
        body,
        done: status != ToolCallStatus::Running,
    }
}

#[cfg(test)]
#[path = "projection_tests.rs"]
mod tests;
