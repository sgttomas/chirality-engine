//! The Streamable HTTP server supports JSON responses and has no server-initiated
//! RPCs. It advertises only tools. A request is decoded into what it asks,
//! owning only its arguments, so its body can be dropped before it runs.
use std::io::{self, Write};

use chirality_engine_core::api::{ToolContent, ToolOutput};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{json, value::RawValue};

use super::Refusal;
use super::dispatch::{Call, Session};

pub(super) const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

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
struct Envelope<'a> {
    jsonrpc: &'a str,
    method: &'a str,
    id: Option<Id>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
}

#[derive(Default, Deserialize)]
struct Meta {
    #[serde(rename = "threadId")]
    thread: Option<String>,
}

#[derive(Deserialize)]
struct CallParams {
    name: String,
    #[serde(default = "empty_arguments")]
    arguments: Box<RawValue>,
    #[serde(rename = "_meta", default)]
    meta: Meta,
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
    #[serde(rename = "_meta", default)]
    meta: Meta,
}

#[derive(Serialize)]
pub(super) struct RpcError {
    code: i32,
    message: &'static str,
    /// What a contained session is told of it; `None` for negotiation or a cancelled call.
    #[serde(skip)]
    refusal: Option<Refusal>,
}

impl RpcError {
    pub fn invalid(refusal: Refusal, message: &'static str) -> Self {
        Self { code: -32602, message, refusal: Some(refusal) }
    }
    pub fn refused(refusal: Refusal, message: &'static str) -> Self {
        Self { code: -32000, message, refusal: Some(refusal) }
    }
    pub fn cancelled() -> Self {
        Self { code: -32000, message: "The tool call has been cancelled.", refusal: None }
    }
    fn new(code: i32, refusal: Refusal, message: &'static str) -> Self {
        Self { code, message, refusal: Some(refusal) }
    }
}

pub(super) enum Reply {
    Json(Vec<u8>),
    /// An error answer to what the endpoint refused, and why.
    Refused(Vec<u8>, Refusal),
    Accepted,
    InvalidNotification,
}

/// What a request asks, owning nothing of its body but a call's arguments.
pub(super) enum Request {
    Initialize(Id, &'static str),
    Ping(Id),
    List(Id),
    Call(Call),
    Cancel(Option<String>, Id),
    Notification,
    Unknown(Id),
    Discover(Id),
}

fn error(id: Option<&Id>, error: RpcError) -> Reply {
    let bytes = serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"error":error})).expect("bounded static error");
    match error.refusal {
        Some(refusal) => Reply::Refused(bytes, refusal),
        None => Reply::Json(bytes),
    }
}

fn ok(id: &Id, result: impl Serialize, limit: usize) -> Reply {
    #[derive(Serialize)]
    struct Response<'a, T> {
        jsonrpc: &'static str,
        id: &'a Id,
        result: T,
    }
    match encode(&Response { jsonrpc: "2.0", id, result }, limit) {
        Ok(bytes) => Reply::Json(bytes),
        Err(_) => error(Some(id), RpcError::refused(Refusal::InvalidResponse, "The application tool response exceeds the byte limit.")),
    }
}

/// Counts the bytes written to it, refusing any past `limit`.
struct Measure {
    len: usize,
    limit: usize,
}

impl Write for Measure {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.limit - self.len {
            return Err(io::Error::other("MCP response exceeds byte limit"));
        }
        self.len += data.len();
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Encodes `value` into one buffer of exactly its length, measured first,
/// and refuses it if that is over `limit`: the buffer never grows or doubles.
pub(super) fn encode(value: &impl Serialize, limit: usize) -> serde_json::Result<Vec<u8>> {
    let mut measure = Measure { len: 0, limit };
    serde_json::to_writer(&mut measure, value)?;
    let mut bytes = Vec::with_capacity(measure.len);
    serde_json::to_writer(&mut bytes, value)?;
    Ok(bytes)
}

/// Decodes a request body; a body that is no request is answered at once.
pub(super) fn parse(bytes: &[u8], discovery: bool) -> Result<Request, Reply> {
    let request = match serde_json::from_slice::<Envelope>(bytes) {
        Ok(r) if r.jsonrpc == "2.0" && r.id.as_ref().is_none_or(Id::valid) => r,
        Err(e) if e.is_eof() || e.is_syntax() => return Err(error(None, RpcError::new(-32700, Refusal::InvalidRequest, "Parse error."))),
        _ => return Err(error(None, RpcError::new(-32600, Refusal::InvalidRequest, "Invalid JSON-RPC request."))),
    };
    let params = request.params.map(RawValue::get).unwrap_or("{}");
    let Some(id) = request.id else {
        if request.method == "server/discover" { return Err(Reply::InvalidNotification); }
        return Ok(match (request.method, serde_json::from_str::<Cancel>(params)) {
            ("notifications/cancelled", Ok(cancel)) => Request::Cancel(cancel.meta.thread, cancel.request_id),
            _ => Request::Notification,
        });
    };
    Ok(match request.method {
        "initialize" => match serde_json::from_str::<Initialize>(params) {
            Ok(init) => Request::Initialize(id, PROTOCOLS.iter().find(|v| **v == init.protocol_version).copied().unwrap_or(PROTOCOLS[0])),
            Err(_) => return Err(error(Some(&id), RpcError::invalid(Refusal::InvalidRequest, "Expected an MCP protocol version."))),
        },
        "server/discover" if discovery && super::discovery::probe(bytes) => Request::Discover(id),
        "ping" => Request::Ping(id),
        "tools/list" => Request::List(id),
        "tools/call" => match serde_json::from_str::<CallParams>(params) {
            Ok(call) => Request::Call(Call { id, named: call.meta.thread, tool: call.name, arguments: call.arguments }),
            Err(_) => return Err(error(Some(&id), RpcError::invalid(Refusal::InvalidArguments, "Invalid application tool call."))),
        },
        _ => Request::Unknown(id),
    })
}

/// Answers a decoded request to namespace `index`, its headers having
/// arrived when `issued_then` was the newest lease.
pub(super) async fn run(session: &Session, index: usize, issued_then: u64, request: Request) -> Reply {
    let offer = &session.catalog.offers[index];
    match request {
        Request::Initialize(id, version) => ok(
            &id,
            json!({"protocolVersion":version, "capabilities":{"tools":{}},
                "serverInfo":{"name":offer.name, "version":env!("CARGO_PKG_VERSION")},
                "instructions":offer.description
            }),
            16 * 1024,
        ),
        Request::Ping(id) => ok(&id, json!({}), 1024),
        Request::List(id) => {
            let reply = ok(&id, &offer.list, super::LIST_BYTES);
            session.listed(index);
            reply
        }
        Request::Call(call) => {
            let id = call.id.clone();
            match session.call(index, issued_then, call).await {
                Ok(output) => answer(&id, &output, session.limits.response_bytes),
                Err(e) => error(Some(&id), e),
            }
        }
        Request::Cancel(named, id) => {
            session.cancel(named.as_deref(), index, &id);
            Reply::Accepted
        }
        Request::Notification => Reply::Accepted,
        Request::Discover(id) => error(Some(&id), RpcError { code: -32601, message: "Method not found.", refusal: None }),
        Request::Unknown(id) => error(Some(&id), RpcError::new(-32601, Refusal::UnknownMethod, "Method not found.")),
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

fn image(url: &str) -> Option<Content<'_>> {
    let (mime, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
    (mime.starts_with("image/") && mime.len() <= 128).then_some(Content::Image { mime, data })
}

/// The output's parts, serialized one by one as they are written.
struct Parts<'a>(&'a [ToolContent]);

impl Serialize for Parts<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for part in self.0 {
            match part {
                ToolContent::Text(text) => seq.serialize_element(&Content::Text { text })?,
                ToolContent::Image(url) => seq.serialize_element(&image(url).expect("checked before encoding"))?,
            }
        }
        seq.end()
    }
}

fn answer(id: &Id, output: &ToolOutput, limit: usize) -> Reply {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Result<'a> {
        content: Parts<'a>,
        is_error: bool,
    }
    let mut remaining = limit;
    for part in &output.content {
        let len = match part {
            ToolContent::Text(text) => text.len(),
            ToolContent::Image(url) if image(url).is_some() => url.len(),
            ToolContent::Image(_) => return error(Some(id), RpcError::refused(Refusal::InvalidResponse, "The application tool returned an invalid image data URL.")),
        };
        // Even an empty content block occupies at least sixteen bytes in the wire result.
        let Some(next) = remaining.checked_sub(len.saturating_add(16)) else {
            return error(Some(id), RpcError::refused(Refusal::InvalidResponse, "The application tool response exceeds the byte limit."));
        };
        remaining = next;
    }
    ok(id, Result { content: Parts(&output.content), is_error: !output.success }, limit)
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
