//! The optional 2026-07-28 discovery exchange. Recognizing a probe lets
//! the client fall back to initialize. It negotiates no protocol version,
//! registers no catalog and admits no work.

use serde::Deserialize;
use serde_json::value::RawValue;

pub(super) const VERSION: &str = "2026-07-28";

// Borrow the bounded body, including the capability objects. A derived
// struct alone would also accept a positional array for an object.
fn object<'a, T: Deserialize<'a>>(value: &'a RawValue) -> Option<T> {
    let raw = value.get();
    if !raw.starts_with('{') { return None; }
    serde_json::from_str(raw).ok()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe<'a> {
    #[serde(rename = "jsonrpc")]
    _rpc: &'a str,
    #[serde(rename = "method")]
    _method: &'a str,
    #[serde(borrow, rename = "id")]
    _id: &'a RawValue,
    #[serde(borrow)]
    params: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params<'a> {
    #[serde(borrow, rename = "_meta")]
    meta: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta<'a> {
    #[serde(rename = "io.modelcontextprotocol/protocolVersion")]
    version: &'a str,
    #[serde(borrow, rename = "io.modelcontextprotocol/clientInfo")]
    client: &'a RawValue,
    #[serde(borrow, rename = "io.modelcontextprotocol/clientCapabilities")]
    capabilities: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Client<'a> {
    name: &'a str,
    version: &'a str,
    #[serde(default, rename = "title")]
    _title: &'a str,
    #[serde(default, rename = "description")]
    _description: &'a str,
    #[serde(default, rename = "websiteUrl")]
    _website: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capabilities<'a> {
    #[serde(borrow)]
    roots: &'a RawValue,
    #[serde(borrow)]
    elicitation: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Roots {
    #[serde(rename = "listChanged")]
    _list_changed: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Elicitation<'a> {
    #[serde(borrow)]
    form: &'a RawValue,
    #[serde(borrow)]
    url: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// Only the discovery form observed on the wire, with an already validated
/// JSON-RPC version, method and request ID. Other forms remain unknown RPCs.
pub(super) fn probe(body: &[u8]) -> bool {
    let Ok(raw) = serde_json::from_slice::<&RawValue>(body) else { return false };
    let Some(probe) = object::<Probe>(raw) else { return false };
    let Some(params) = object::<Params>(probe.params) else { return false };
    let Some(meta) = object::<Meta>(params.meta) else { return false };
    let Some(client) = object::<Client>(meta.client) else { return false };
    let Some(caps) = object::<Capabilities>(meta.capabilities) else { return false };
    let Some(elicitation) = object::<Elicitation>(caps.elicitation) else { return false };
    meta.version == VERSION && !client.name.is_empty() && !client.version.is_empty()
        && object::<Roots>(caps.roots).is_some()
        && object::<Empty>(elicitation.form).is_some() && object::<Empty>(elicitation.url).is_some()
}
