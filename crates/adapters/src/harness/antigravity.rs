//! Google's unmodified ACP server. Each open native session has one stdio
//! connection. Only the agent reads its credentials and persists history.
pub mod contained;
mod options;
mod permission;
mod projection;
mod question;
#[cfg(feature = "testkit")]
pub mod wire;
#[cfg(not(feature = "testkit"))]
pub(crate) mod wire;
reached! {
    mod access;
}

use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tokio::task::JoinSet;

use super::{NativeSession, Selections, TurnOutput};
use crate::api::*;
use crate::frames::Frames;
use crate::installed::Launchable;
use super::start::{Servers, Start};
use crate::external::Wired;
use crate::mcp::Endpoint;
use options::OptionSpec;
use projection::{Catalog, Projection};
use wire::{Connection, Frame, Writer};

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::Invalid { message: message.into() }
}

struct Session {
    id: String,
    conn: Connection,
    catalog: Option<Catalog>,
    cancel_requests: watch::Sender<bool>,
    options: Mutex<Vec<OptionSpec>>,
    history: Mutex<Vec<Turn>>,
}

#[cfg(feature = "testkit")]
pub use wire::launch;

/// A separate ACP connection without a project, agent definition or tool servers.
pub(super) fn login_connection(launch: Launchable) -> Result<Connection> {
    let cwd = launch.path.parent().ok_or_else(|| invalid("Missing Antigravity directory."))?.to_owned();
    wire::launch(launch, &cwd, None).map(Connection::over)
}

/// Only the advertised browser flow. No API key, terminal challenge or
/// supplier diagnostic is relayed to the host.
pub(super) async fn authenticate(conn: &Connection) -> bool {
    let Ok(hello) = conn.setup("initialize", initialize(), |_| Ok(())).await else { return false };
    let browser = |m: &Value| m["id"] == "oauth-personal" && (m.get("type").is_none() || m["type"] == "agent");
    if hello["protocolVersion"] != 1 || !hello["authMethods"].as_array().is_some_and(|methods| methods.iter().any(browser)) {
        return false;
    }
    conn.call("authenticate", json!({"methodId": "oauth-personal"}), || {}, || std::future::ready(()), |_| Ok(()))
        .await
        .is_ok_and(|result| result.is_object())
}

fn initialize() -> Value {
    json!({
        "protocolVersion":1,
        "clientInfo":{"name":"chirality-engine","version":env!("CARGO_PKG_VERSION")},
        "clientCapabilities":{"elicitation":{"form":{}}}
    })
}

/// Its servers take no header of the application's: one that would is
/// refused before the session opens (`external_mcp_auth`).
pub async fn open(
    start: Start,
    project: &Project,
    resume: Option<&str>,
    servers: Servers<'_>,
    agent: Option<&str>,
) -> Result<Arc<dyn NativeSession>> {
    if let Some(name) = agent {
        check_agent_definition(&project.path, name)?;
    }
    crate::external::refuse(servers.external, Harness::Antigravity, super::port::capabilities(Harness::Antigravity).external_mcp_auth)?;
    let external = crate::external::issue(servers.external, Harness::Antigravity, &project.id, None, None).await?;
    over(start.frames(|launch| wire::launch(launch, &project.path, agent))?, project, resume, servers.endpoint, &external).await
}

/// A session in `project` over Antigravity's frames: a new one, or `resume` loaded.
pub async fn over(frames: Frames, project: &Project, resume: Option<&str>, endpoint: Option<&Endpoint>, external: &[Wired]) -> Result<Arc<dyn NativeSession>> {
    let conn = Connection::over(frames);
    let initialized = conn.setup("initialize", initialize(), |_| Ok(())).await?;
    if initialized["protocolVersion"].as_u64() != Some(1) {
        return Err(invalid("Antigravity does not support ACP version 1"));
    }
    // Both new and loaded native sessions receive this connection's current
    // endpoint. Never save an MCP URL or its authorization with the thread.
    let mut servers: Vec<_> = endpoint
        .into_iter()
        .flat_map(|e| e.servers().iter().map(move |s| (e, s)))
        .map(|(e, s)| {
            json!({
                "type":"http", "name":s.name(), "url":s.url(),
                "headers":[{"name":"Authorization","value":e.authorization()}]
            })
        })
        .collect();
    servers.extend(external.iter().map(|s| json!({"type":"http", "name":s.namespace, "url":s.url, "headers":[]})));
    let mut params = json!({"cwd":project.path,"mcpServers":servers});
    let method = if let Some(id) = resume {
        if initialized.pointer("/agentCapabilities/loadSession") != Some(&Value::Bool(true)) {
            return Err(invalid("This Antigravity runtime cannot load the conversation history."));
        }
        params["sessionId"] = json!(id);
        "session/load"
    } else {
        "session/new"
    };

    let catalog = endpoint.map(Catalog::from_endpoint);
    let mut replay = Projection::new(catalog.as_ref());
    let mut requests = JoinSet::new();
    let result = conn
        .setup(method, params, |frame| {
            if frame.id.is_some() {
                handle_request(frame, resume, None, None, conn.writer.clone(), &mut requests);
            } else if frame.method.as_deref() == Some("session/update")
                && let Some(id) = resume
                && frame.params["sessionId"] == id
            {
                replay.update(&frame.params["update"], None)?;
            }
            Ok(())
        })
        .await?;
    let id = match resume {
        Some(id) => {
            if result["sessionId"].as_str().is_some_and(|actual| actual != id) {
                return Err(invalid("Antigravity loaded another session"));
            }
            id
        }
        None => result["sessionId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid("Antigravity did not return a session ID"))?,
    };
    // ACP session setup can succeed even when an MCP server failed to connect.
    // This verifies discovery on the new endpoint, including on session/load.
    if let Some(endpoint) = endpoint
        && let Err(error) = endpoint.wait_for_discovery().await
    {
        conn.close().await;
        return Err(error);
    }
    replay.decode_prompts();
    Ok(Arc::new(Session {
        id: id.into(),
        conn,
        cancel_requests: watch::channel(false).0,
        options: Mutex::new(options::read(&result)?),
        history: Mutex::new(replay.finish()),
        catalog,
    }))
}

/// agy can fall back to its ordinary tools when the named agent is missing.
/// Selection refers to a definition the host already manages in this project.
fn check_agent_definition(project: &Path, name: &str) -> Result<()> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return Err(invalid("Invalid Antigravity agent name."));
    }
    let file = project.join(".agents/agents").join(format!("{name}.md"));
    let resolved = file
        .canonicalize()
        .map_err(|_| invalid(format!("Cannot find the Antigravity agent {name} in this project.")))?;
    if !resolved.starts_with(project) || !resolved.is_file() {
        return Err(invalid("The Antigravity agent definition must be a file in this project."));
    }
    Ok(())
}

#[async_trait::async_trait]
impl NativeSession for Session {
    fn id(&self) -> &str {
        &self.id
    }
    fn alive(&self) -> bool {
        self.conn.alive()
    }
    fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        self.conn.exited()
    }
    fn options(&self) -> Vec<HarnessOption> {
        self.options.lock().unwrap().iter().map(|o| o.view.clone()).collect()
    }
    fn take_history(&self) -> Vec<Turn> {
        std::mem::take(&mut *self.history.lock().unwrap())
    }

    async fn configure(&self, settings: Selections) -> Result<Vec<HarnessOption>> {
        // Setting the model may change the available thinking levels.
        let mut values: Vec<_> = settings.into_iter().collect();
        values.sort_by_key(|(k, _)| k != "model");
        for (key, value) in values {
            let option = self
                .options
                .lock()
                .unwrap()
                .iter()
                .find(|o| o.view.id == key)
                .cloned()
                .ok_or_else(|| invalid(format!("Antigravity did not offer {key}")))?;
            if option.view.current == value {
                continue;
            }
            let (method, params) = option.request(&self.id, &value)?;
            let mut tasks = JoinSet::new();
            let reply = self
                .conn
                .setup(method, params, |frame| {
                    if frame.id.is_some() {
                        handle_request(frame, Some(&self.id), None, None, self.conn.writer.clone(), &mut tasks)
                    } else {
                        self.update_settings(&frame)?;
                    }
                    Ok(())
                })
                .await?;
            if reply["configOptions"].is_array() {
                *self.options.lock().unwrap() = options::read(&reply)?;
            } else if let Some(o) = self.options.lock().unwrap().iter_mut().find(|o| o.view.id == key) {
                o.view.current = value;
            }
        }
        Ok(self.options())
    }

    async fn prompt(&self, input: String, settings: Selections, events: TurnOutput) -> Result<TurnState> {
        self.configure(settings).await?;
        self.cancel_requests.send_replace(false);
        let mut turns = Projection::new(self.catalog.as_ref());
        let mut requests = JoinSet::new();
        let response = self
            .conn
            .call(
                "session/prompt",
                json!({"sessionId":self.id,"prompt":[{"type":"text","text":input}]}),
                || events.started(),
                || events.ready(),
                |frame| {
                    if frame.id.is_some() {
                        handle_request(
                            frame,
                            Some(&self.id),
                            Some(events.clone()),
                            Some(self.cancel_requests.subscribe()),
                            self.conn.writer.clone(),
                            &mut requests,
                        );
                    } else if frame.method.as_deref() == Some("session/update") && frame.params["sessionId"] == self.id {
                        self.update_settings(&frame)?;
                        turns.update(&frame.params["update"], Some(&events))?;
                    }
                    Ok(())
                },
            )
            .await;
        // A prompt may finish before the client has delivered its outstanding
        // replies. Withdraw them before admitting a new prompt on this session.
        self.cancel_requests.send_replace(true);
        if tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while requests.join_next().await.is_some() {}
        })
        .await
        .is_err()
        {
            self.conn.close().await;
            return Err(invalid("Antigravity stopped reading its client replies."));
        }
        let response = response?;
        match response["stopReason"].as_str() {
            Some("cancelled") => Ok(TurnState::Interrupted),
            Some("end_turn" | "max_tokens" | "max_turn_requests" | "refusal") => Ok(TurnState::Completed),
            _ => Err(invalid("Antigravity returned an unknown prompt outcome")),
        }
    }

    async fn interrupt(&self) -> Result<()> {
        self.cancel_requests.send_replace(true);
        self.conn
            .writer
            .send(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.id}}))
            .await
    }

    async fn close(&self) {
        self.conn.close().await;
    }
}

impl Session {
    fn update_settings(&self, frame: &Frame) -> Result<()> {
        if frame.params["sessionId"] == self.id && frame.params.pointer("/update/sessionUpdate") == Some(&json!("config_option_update")) {
            *self.options.lock().unwrap() = options::read(&frame.params["update"])?;
        }
        Ok(())
    }
}

fn handle_request(
    frame: Frame,
    session: Option<&str>,
    events: Option<TurnOutput>,
    mut cancel: Option<watch::Receiver<bool>>,
    writer: Writer,
    requests: &mut JoinSet<()>,
) {
    let Some(id) = frame.id else { return };
    let events = events.filter(|_| session.is_some() && frame.params["sessionId"].as_str() == session);
    while requests.try_join_next().is_some() {}
    requests.spawn(async move {
        let cancelled = async {
            if let Some(rx) = &mut cancel {
                let _ = rx.wait_for(|stopped| *stopped).await;
            } else {
                std::future::pending().await
            }
        };
        match frame.method.as_deref() {
            Some("session/request_permission") => {
                let choice = match (events, serde_json::from_value::<permission::Permission>(frame.params)) {
                    (Some(out), Ok(ask)) => tokio::select! {
                        biased;
                        _ = cancelled => None,
                        answer = ask.ask(out) => answer.ok().flatten(),
                    },
                    _ => None,
                };
                if let Some(option_id) = choice {
                    let _ = writer
                        .reply(id, json!({"outcome":{"outcome":"selected","optionId":option_id}}))
                        .await;
                } else {
                    let _ = writer.cancelled(id).await;
                }
            }
            Some("elicitation/create") => {
                let result = match (events, serde_json::from_value::<crate::elicitation::Elicitation>(frame.params)) {
                    (Some(out), Ok(asked)) => tokio::select! {
                        biased;
                        _ = cancelled => None,
                        answer = question::ask(asked, out) => answer.ok(),
                    },
                    _ => None,
                };
                let _ = writer.reply(id, result.unwrap_or_else(|| json!({"action":"cancel"}))).await;
            }
            _ => {
                let _ = writer.refuse(id).await;
            }
        }
    });
}
