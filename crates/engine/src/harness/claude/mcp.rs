//! Claude's startup registration takes server credentials through stdin. Its
//! control replies can echo connection headers; keep those replies inside this adapter.
use super::{invalid, wire::Connection};
use crate::mcp::Endpoint;
use crate::{ClaudeToolPolicy, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) async fn initialize(conn: &Connection, endpoint: Option<&Endpoint>, policy: ClaudeToolPolicy) -> Result<Value> {
    let Some(endpoint) = endpoint else {
        return conn.control(json!({"subtype":"initialize"}), None).await;
    };
    let init = json!({
        "subtype": "initialize",
        "mcpServers": {(endpoint.name()): {
            "type": "http",
            "alwaysLoad": true,
            "url": endpoint.url(),
            "headers": { "Authorization": endpoint.authorization() }
        }}
    });
    let reply = conn
        .control(init, None)
        .await
        .map_err(|_| invalid("Claude Code could not initialize the application tool server."))?;
    if reply["mcp_servers_applied"] != true {
        return Err(invalid("This Claude Code installation could not register the application's tools."));
    }
    tokio::time::timeout(Duration::from_secs(15), wait_for_catalog(conn, endpoint, policy))
        .await
        .map_err(|_| invalid("Claude Code did not finish loading the application's tools."))??;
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

async fn wait_for_catalog(conn: &Connection, endpoint: &Endpoint, policy: ClaudeToolPolicy) -> Result<()> {
    let mut expected = endpoint.tool_names().to_vec();
    expected.sort();
    loop {
        let reply = conn
            .control(json!({"subtype":"mcp_status","liveReply":true}), None)
            .await
            .map_err(|_| invalid("Claude Code could not report the application's loaded tools."))?;
        let status: Status = serde_json::from_value(reply).map_err(|_| invalid("Invalid Claude Code MCP status."))?;
        if policy == ClaudeToolPolicy::ApplicationCatalog
            && status.servers.iter().any(|s| s.name != endpoint.name() && s.status != "disabled")
        {
            return Err(invalid("Claude Code found an additional tool server in restricted mode."));
        }

        let mut matching = status.servers.iter().filter(|s| s.name == endpoint.name());
        if let Some(server) = matching.next() {
            if matching.next().is_some() || server.source.as_deref() != Some("dynamic") {
                return Err(invalid("Claude Code found a conflicting application tool server."));
            }
            match server.status.as_str() {
                "connected" => {
                    let mut actual: Vec<_> = server.tools.iter().flatten().map(|t| t.name.clone()).collect();
                    actual.sort();
                    if actual == expected {
                        return Ok(());
                    }
                    return Err(invalid("Claude Code loaded a different application tool catalog."));
                }
                "pending" => {}
                _ => return Err(invalid("Claude Code could not connect to the application's tool server.")),
            }
        }
        tokio::time::sleep(Duration::from_millis(75)).await;
    }
}
