//! Each namespace's catalog, encoded once when the endpoint starts.
use std::collections::HashSet;

use chirality_engine_core::api::{AppTool, Result, ToolNamespace};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;

use super::{RawHandler, invalid};

/// The most one namespace's encoded catalog may be.
pub(super) const CATALOG_BYTES: usize = 1024 * 1024;
const TOOLS: usize = 1024;

/// The engine accepts JSON Schemas with an implicit object type or a union
/// including object. MCP requires an explicit object type; calls always carry
/// an argument object. All the application's other constraints pass through.
struct InputSchema<'a>(&'a serde_json::Value);
impl Serialize for InputSchema<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let fields = self.0.as_object().expect("validated application schema");
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("type", "object")?;
        for (key, value) in fields {
            if key != "type" {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

/// One namespace as its MCP server offers it.
pub(super) struct Offer {
    pub name: String,
    pub description: String,
    names: HashSet<String>,
    pub list: Box<RawValue>,
}

impl Offer {
    /// Measured against `bytes` before it is encoded, so an offer over them
    /// is refused with `too_large` and nothing of it is kept.
    fn new(namespace: &ToolNamespace, bytes: usize, too_large: &'static str) -> Result<Self> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Tool<'a> {
            name: &'a str,
            description: &'a str,
            input_schema: InputSchema<'a>,
        }
        #[derive(Serialize)]
        struct List<'a> {
            tools: Vec<Tool<'a>>,
        }

        let tools: &[AppTool] = &namespace.tools;
        if tools.len() > TOOLS {
            return Err(invalid("An MCP catalog exceeds 1024 tools."));
        }
        let offer = List {
            tools: tools
                .iter()
                .map(|t| Tool {
                    name: &t.name,
                    description: &t.description,
                    input_schema: InputSchema(&t.input_schema),
                })
                .collect(),
        };
        let bytes = super::protocol::encode(&offer, bytes).map_err(|_| invalid(too_large))?;
        let list = RawValue::from_string(String::from_utf8(bytes).expect("serialized JSON is UTF-8")).map_err(invalid)?;
        Ok(Self {
            name: namespace.name.clone(),
            description: namespace.description.clone(),
            names: tools.iter().map(|t| t.name.clone()).collect(),
            list,
        })
    }

    pub fn offers(&self, tool: &str) -> bool {
        self.names.contains(tool)
    }
}

/// Every namespace of an endpoint, and the one handler answering them all.
pub(super) struct Catalog {
    pub offers: Vec<Offer>,
    pub handler: RawHandler,
}

impl Catalog {
    /// Each namespace's offer within `bytes`, or `too_large`.
    pub fn new(namespaces: &[ToolNamespace], handler: RawHandler, bytes: usize, too_large: &'static str) -> Result<Self> {
        let offers = namespaces.iter().map(|n| Offer::new(n, bytes, too_large)).collect::<Result<_>>()?;
        Ok(Self { offers, handler })
    }

    /// The index of the namespace an MCP server path names.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.offers.iter().position(|offer| offer.name == name)
    }
}
