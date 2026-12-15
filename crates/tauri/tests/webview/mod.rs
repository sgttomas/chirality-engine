//! The headless client's transport. Only the client constructs command arguments.
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response};
use tauri::webview::InvokeRequest;
use tauri::WebviewWindow;

#[derive(Deserialize)]
struct Invocation {
    command: String,
    #[serde(default)]
    args: Map<String, Value>,
}

pub struct Client {
    child: Child,
    requests: BufReader<ChildStdout>,
}

impl Client {
    pub fn new(project: &Path, mode: &str) -> Self {
        let mut child = Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/client.mts"))
            .arg(project)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("Node 24 runs the interface client");
        let requests = BufReader::new(child.stdout.take().unwrap());
        Self { child, requests }
    }

    pub fn invoke<T: DeserializeOwned>(&mut self, window: &WebviewWindow<MockRuntime>, expected: &str) -> Result<T, Value> {
        self.invoke_after(window, expected, |_| {})
    }

    /// A transport fault can remove an argument after the typed client supplied it.
    pub fn invoke_after<T: DeserializeOwned>(
        &mut self,
        window: &WebviewWindow<MockRuntime>,
        expected: &str,
        change: impl FnOnce(&mut Map<String, Value>),
    ) -> Result<T, Value> {
        let mut line = String::new();
        self.requests.read_line(&mut line).unwrap();
        let mut request: Invocation = serde_json::from_str(&line).expect("the client's invocation");
        assert_eq!(request.command, expected);
        change(&mut request.args);
        let response = get_ipc_response(window, InvokeRequest {
            cmd: request.command,
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: InvokeBody::Json(Value::Object(request.args)),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        }).map(|body| body.deserialize::<Value>().unwrap());
        writeln!(self.child.stdin.as_mut().unwrap(), "{}", serde_json::to_string(&response).unwrap()).unwrap();
        response.map(|value| serde_json::from_value(value).unwrap())
    }

    pub fn finish(mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success(), "the client received the expected response");
    }
}
