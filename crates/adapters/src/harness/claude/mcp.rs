//! Claude's startup registration takes server credentials through stdin. Its
//! control replies can echo connection headers; keep those replies inside this adapter.
use super::{invalid, wire::Connection};
use crate::external::Wired;
use crate::mcp::Endpoint;
use crate::{ToolPolicy, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) async fn initialize(conn: &Connection, endpoint: Option<&Endpoint>, external: &[Wired], policy: ToolPolicy) -> Result<Value> {
    let entry = |url: &str, header: Option<(&str, &str)>| {
        let mut entry = json!({ "type": "http", "alwaysLoad": true, "url": url });
        if let Some((name, value)) = header {
            entry["headers"] = Value::Object([(name.to_owned(), Value::from(value))].into_iter().collect());
        }
        entry
    };
    let mut servers = serde_json::Map::new();
    for (e, server) in endpoint.into_iter().flat_map(|e| e.servers().iter().map(move |s| (e, s))) {
        servers.insert(server.name().to_owned(), entry(server.url(), Some(("Authorization", e.authorization()))));
    }
    for server in external {
        servers.insert(server.namespace.clone(), entry(&server.url, server.header.as_ref().map(|h| (h.name(), h.value()))));
    }
    if servers.is_empty() {
        return conn.control(json!({"subtype":"initialize"}), None).await;
    }
    let init = json!({ "subtype": "initialize", "mcpServers": servers });
    let reply = conn
        .control(init, None)
        .await
        .map_err(|_| invalid("Claude Code could not initialize the application tool server."))?;
    if reply["mcp_servers_applied"] != true {
        return Err(invalid("This Claude Code installation could not register the application's tools."));
    }
    if let Some(endpoint) = endpoint {
        tokio::time::timeout(Duration::from_secs(15), wait_for_catalog(conn, endpoint, policy))
            .await
            .map_err(|_| invalid("Claude Code did not finish loading the application's tools."))??;
    }
    Ok(reply)
}

#[derive(Deserialize)]
struct Status {
    #[serde(rename = "mcpServers")]
    servers: Vec<Server>,
}

#[derive(Deserialize)]
struct Server {
    name: String,
    status: String,
    source: Option<String>,
    tools: Option<Vec<Tool>>,
}

#[derive(Deserialize)]
struct Tool {
    name: String,
}

async fn wait_for_catalog(conn: &Connection, endpoint: &Endpoint, policy: ToolPolicy) -> Result<()> {
    let ours = |name: &str| endpoint.servers().iter().any(|s| s.name() == name);
    loop {
        let reply = conn
            .control(json!({"subtype":"mcp_status","liveReply":true}), None)
            .await
            .map_err(|_| invalid("Claude Code could not report the application's loaded tools."))?;
        let status: Status = serde_json::from_value(reply).map_err(|_| invalid("Invalid Claude Code MCP status."))?;
        if policy == ToolPolicy::ApplicationCatalog && status.servers.iter().any(|s| !ours(&s.name) && s.status != "disabled") {
            return Err(invalid("Claude Code found an additional tool server in restricted mode."));
        }
        let mut connected = 0;
        for expected in endpoint.servers() {
            let mut matching = status.servers.iter().filter(|s| s.name == expected.name());
            let Some(server) = matching.next() else { continue };
            if matching.next().is_some() || server.source.as_deref() != Some("dynamic") {
                return Err(invalid("Claude Code found a conflicting application tool server."));
            }
            match server.status.as_str() {
                "connected" => {
                    let mut actual: Vec<_> = server.tools.iter().flatten().map(|t| t.name.as_str()).collect();
                    let mut wanted: Vec<_> = expected.tool_names().iter().map(String::as_str).collect();
                    actual.sort_unstable();
                    wanted.sort_unstable();
                    if actual != wanted {
                        return Err(invalid("Claude Code loaded a different application tool catalog."));
                    }
                    connected += 1;
                }
                "pending" => {}
                _ => return Err(invalid("Claude Code could not connect to the application's tool server.")),
            }
        }
        if connected == endpoint.servers().len() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(75)).await;
    }
}
