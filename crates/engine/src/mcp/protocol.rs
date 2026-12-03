//! The Streamable HTTP server supports JSON responses and has no server-initiated
//! RPCs. It advertises only tools. Nothing in a client's metadata grants authority.
use std::io::{self, Write};

use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue};

use super::dispatch::Session;
use crate::{ToolContent, ToolOutput};

const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(untagged)]
pub(super) enum Id {
    Number(i64),
    Text(String),
}

impl Id {
    fn valid(&self) -> bool {
        match self {
            Self::Number(_) => true,
            Self::Text(text) => text.len() <= 256,
        }
    }
}

#[derive(Deserialize)]
struct Request<'a> {
    jsonrpc: &'a str,
    method: &'a str,
    id: Option<Id>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Call {
    name: String,
    #[serde(default = "empty_arguments")]
    arguments: Box<RawValue>,
}

fn empty_arguments() -> Box<RawValue> {
    RawValue::from_string("{}".into()).expect("literal argument object")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Initialize {
    protocol_version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cancel {
    request_id: Id,
}

#[derive(Serialize)]
pub(super) struct RpcError {
    code: i32,
    message: &'static str,
}

impl RpcError {
    pub fn invalid(message: &'static str) -> Self {
        Self { code: -32602, message }
    }
    pub fn refused(message: &'static str) -> Self {
        Self { code: -32000, message }
    }
}

pub(super) enum Reply {
    Json(Vec<u8>),
    Accepted,
}

fn error(id: Option<&Id>, error: RpcError) -> Reply {
    Reply::Json(serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"error":error})).expect("bounded static error"))
}

fn ok(id: &Id, result: impl Serialize, limit: usize) -> Reply {
    #[derive(Serialize)]
    struct Response<'a, T> {
        jsonrpc: &'static str,
        id: &'a Id,
        result: T,
    }
    match encode(
        &Response {
            jsonrpc: "2.0",
            id,
            result,
        },
        limit,
    ) {
        Ok(bytes) => Reply::Json(bytes),
        Err(_) => error(Some(id), RpcError::refused("The application tool response exceeds the byte limit.")),
    }
}

pub(super) fn encode(value: &impl Serialize, limit: usize) -> serde_json::Result<Vec<u8>> {
    struct Bounded {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl Write for Bounded {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if data.len() > self.limit - self.bytes.len() {
                return Err(io::Error::other("MCP response exceeds byte limit"));
            }
            self.bytes.extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Bounded { bytes: Vec::new(), limit };
    serde_json::to_writer(&mut writer, value)?;
    Ok(writer.bytes)
}

/// `generation` was captured when the authenticated HTTP headers arrived,
/// before awaiting the (possibly incomplete) request body.
pub(super) async fn handle(session: &Session, generation: Option<u64>, bytes: &[u8]) -> Reply {
    let request = match serde_json::from_slice::<Request>(bytes) {
        Ok(r) if r.jsonrpc == "2.0" && r.id.as_ref().is_none_or(Id::valid) => r,
        Err(e) if e.is_eof() || e.is_syntax() => {
            return error(
                None,
                RpcError {
                    code: -32700,
                    message: "Parse error.",
                },
            );
        }
        _ => {
            return error(
                None,
                RpcError {
                    code: -32600,
                    message: "Invalid JSON-RPC request.",
                },
            );
        }
    };
    let params = request.params.map(RawValue::get).unwrap_or("{}");
    let Some(id) = request.id else {
        if request.method == "notifications/cancelled"
            && let Ok(cancel) = serde_json::from_str::<Cancel>(params)
        {
            session.cancel(generation, &cancel.request_id);
        }
        return Reply::Accepted;
    };
    match request.method {
        "initialize" => {
            let Ok(init) = serde_json::from_str::<Initialize>(params) else {
                return error(Some(&id), RpcError::invalid("Expected an MCP protocol version."));
            };
            let version = PROTOCOLS
                .iter()
                .find(|v| **v == init.protocol_version)
                .copied()
                .unwrap_or(PROTOCOLS[0]);
            ok(
                &id,
                json!({"protocolVersion":version, "capabilities":{"tools":{}},
                    "serverInfo":{"name":session.catalog.namespace.name, "version":env!("CARGO_PKG_VERSION")},
                    "instructions":session.catalog.namespace.description
                }),
                16 * 1024,
            )
        }
        "ping" => ok(&id, json!({}), 1024),
        // Includes at most a 1 MiB catalog and a bounded request ID.
        "tools/list" => {
            let reply = ok(&id, &session.catalog.list, 1024 * 1024 + 2048);
            session.discovered();
            reply
        }
        "tools/call" => {
            let Ok(call) = serde_json::from_str::<Call>(params) else {
                return error(Some(&id), RpcError::invalid("Invalid application tool call."));
            };
            match session.call(&id, generation, call.name, call.arguments).await {
                Ok(output) => answer(&id, &output, session.limits.response_bytes),
                Err(e) => error(Some(&id), e),
            }
        }
        _ => error(
            Some(&id),
            RpcError {
                code: -32601,
                message: "Method not found.",
            },
        ),
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Content<'a> {
    Text {
        text: &'a str,
    },
    Image {
        #[serde(rename = "mimeType")]
        mime: &'a str,
        data: &'a str,
    },
}

fn answer(id: &Id, output: &ToolOutput, limit: usize) -> Reply {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Result<'a> {
        content: Vec<Content<'a>>,
        is_error: bool,
    }
    let mut content = Vec::new();
    let mut remaining = limit;
    for part in &output.content {
        let (entry, len) = match part {
            ToolContent::Text(text) => (Content::Text { text }, text.len()),
            ToolContent::Image(url) => {
                let parts = url.strip_prefix("data:").and_then(|s| s.split_once(";base64,"));
                let Some((mime, data)) = parts.filter(|(mime, _)| mime.starts_with("image/") && mime.len() <= 128) else {
                    return error(
                        Some(id),
                        RpcError::refused("The application tool returned an invalid image data URL."),
                    );
                };
                (Content::Image { mime, data }, url.len())
            }
        };
        // Even an empty content block occupies at least sixteen bytes in the wire result.
        let Some(next) = remaining.checked_sub(len.saturating_add(16)) else {
            return error(Some(id), RpcError::refused("The application tool response exceeds the byte limit."));
        };
        remaining = next;
        content.push(entry);
    }
    ok(
        id,
        Result {
            content,
            is_error: !output.success,
        },
        limit,
    )
}
