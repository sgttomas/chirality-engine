//! A Codex the test speaks for, over the engine's connector: what reaches it
//! and what it answers, frame by frame.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{Engine, Reach};
use crate::api::*;
use crate::transport::{ConnectFuture, Connection, Connector, Ended, Stopper};

/// A Codex the test speaks for: the handshake, account and models are
/// answered for it; every other frame the first connection's engine sends
/// reaches the test, and a later connection's is answered by no one.
pub(crate) struct Scripted {
    pub(crate) to_engine: Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>,
    pub(crate) from_engine: Mutex<Option<mpsc::UnboundedSender<Value>>>,
}

pub(crate) struct Stop(pub(crate) Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>, pub(crate) Ended);

impl Stopper for Stop {
    fn stop(&self) {
        self.1.mark();
        self.0.lock().unwrap().take();
    }
    fn kill(&self) {
        self.stop();
    }
    fn reaped(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::ready(()))
    }
}

impl Connector for Scripted {
    fn connect(&self, _prepared: Option<chirality_engine_adapters::installed::Launchable>) -> ConnectFuture {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (in_tx, in_rx) = mpsc::unbounded_channel::<String>();
        *self.to_engine.lock().unwrap() = Some(in_tx);
        let (to_engine, to_test) = (self.to_engine.clone(), self.from_engine.lock().unwrap().take());
        tokio::spawn(async move {
            while let Some(text) = out_rx.recv().await {
                let frame: Value = serde_json::from_str(&text).unwrap();
                let result = match frame["method"].as_str().unwrap_or_default() {
                    "initialize" => json!({ "userAgent": "chirality/0.174.0 (scripted)" }),
                    "account/read" => json!({ "account": null }),
                    "model/list" => json!({ "data": [], "nextCursor": null }),
                    // A thread's subagents, which these threads have none of.
                    "thread/list" if frame["params"]["ancestorThreadId"].is_string() => json!({ "data": [], "nextCursor": null }),
                    "initialized" => continue,
                    _ => {
                        if let Some(to_test) = &to_test {
                            let _ = to_test.send(frame);
                        }
                        continue;
                    }
                };
                if let Some(line) = to_engine.lock().unwrap().as_ref() {
                    let _ = line.send(json!({ "id": frame["id"], "result": result }).to_string());
                }
            }
        });
        let ended = Ended::default();
        let stopper = Box::new(Stop(self.to_engine.clone(), ended.clone()));
        Box::pin(async move { Ok(Connection { outgoing: out_tx, incoming: in_rx, stopper, ended }) })
    }
}

pub(crate) struct Wire {
    pub(crate) to_engine: Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>,
    pub(crate) from_engine: mpsc::UnboundedReceiver<Value>,
}

impl Wire {
    pub(crate) fn send(&self, frame: Value) {
        self.to_engine.lock().unwrap().as_ref().expect("Codex runs").send(frame.to_string()).unwrap();
    }

    pub(crate) async fn answer(&mut self, method: &str, result: Value) {
        let frame = tokio::time::timeout(Duration::from_secs(5), self.from_engine.recv()).await.expect("a frame").expect("open");
        assert_eq!(frame["method"], method, "{frame}");
        self.send(json!({ "id": frame["id"], "result": result }));
    }
}

pub(crate) fn listed(cwd: &Path) -> Value {
    json!({"id": "t", "forkedFromId": null, "parentThreadId": null, "preview": "", "model": "m", "reasoningEffort": null,
           "updatedAt": 1, "status": {"type": "idle"}, "cwd": cwd.display().to_string(), "name": null, "turns": []})
}

/// An engine on the scripted Codex with one project holding thread `t`.
pub(crate) async fn engine(name: &str) -> (Engine, Wire, std::path::PathBuf) {
    engine_over(name, |scripted| scripted).await
}

/// [`engine`], its Codex started through what `connector` makes of the scripted one.
pub(crate) async fn engine_over(name: &str, connector: impl FnOnce(Arc<Scripted>) -> Arc<dyn Connector>) -> (Engine, Wire, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("chirality-port-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("project")).unwrap();
    let config = EngineConfig {
        harnesses: crate::testkit::harness::harnesses(&root, None, None, None),
        state_dir: root.join("state"),
        workflow_roots: Vec::new(),
        tools: None,
        external: Vec::new(),
    };
    let (to_test, from_engine) = mpsc::unbounded_channel();
    let to_engine = Arc::new(Mutex::new(None));
    let connector = connector(Arc::new(Scripted { to_engine: to_engine.clone(), from_engine: Mutex::new(Some(to_test)) }));
    let engine = Engine::start_with(config, connector, None).await.expect("the engine starts");
    let mut wire = Wire { to_engine, from_engine };
    let project = root.join("project").canonicalize().unwrap();
    crate::testkit::fake::routed(&engine, &project, &[listed(&project)]);
    let adding = tokio::spawn({
        let (engine, project) = (engine.clone(), project.clone());
        async move { engine.add_project(project).await }
    });
    wire.answer("thread/list", json!({ "data": [listed(&project)], "nextCursor": null })).await;
    tokio::time::timeout(Duration::from_secs(5), adding).await.expect("the project is added").unwrap().unwrap();
    (engine, wire, root)
}
