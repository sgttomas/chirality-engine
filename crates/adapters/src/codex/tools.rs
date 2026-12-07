//! Codex's dynamic tool calls (`item/tool/call`): the engine's own tools,
//! which Codex is given when a thread starts. The application's tools reach
//! Codex over MCP (`plane.rs`), never as dynamic tools.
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
    /// does not take; with them, any other, or a call on a thread gone from
    /// Codex, is answered as failed at once.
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
            // The application's tools come over MCP: this is a call on a thread given them as dynamic tools before.
            (Some(_), Some(call)) => Ask::Unknown([call.namespace.as_deref(), Some(call.tool.as_str())].into_iter().flatten().collect::<Vec<_>>().join(".")),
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

    #[test]
    fn answers_carry_text_images_and_success() {
        let output = ToolOutput { success: false, content: vec![ToolContent::Text("no".into()), ToolContent::Image("data:image/png;base64,AA".into())] };
        assert_eq!(
            response(output),
            json!({"contentItems": [{"type": "inputText", "text": "no"}, {"type": "inputImage", "imageUrl": "data:image/png;base64,AA"}], "success": false})
        );
    }
}
