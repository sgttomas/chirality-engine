use super::live::{self, Shared};
use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec, SupervisedChild};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::Path;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

pub const ID: &str = "01234567-89ab-4def-89ab-0123456789ab";

pub async fn model(tape: Shared, name: &'static str) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            let tape = tape.clone();
            tokio::spawn(async move {
                let _ = respond(conn, tape, name).await;
            });
        }
    });
    (url, task)
}
async fn respond(mut stream: TcpStream, tape: Shared, name: &'static str) -> std::io::Result<()> {
    let Some((head, bytes)) = live::read_http(&mut stream).await else { return Ok(()) };
    if !head.starts_with("POST /v1/messages?") && !head.starts_with("POST /v1/messages ") {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}").await;
    }
    let body: Value = serde_json::from_slice(&bytes)?;
    let content = &body["messages"].as_array().unwrap().last().unwrap()["content"];
    let result = content.as_array().and_then(|a| a.iter().find(|x| x["type"] == "tool_result"));
    let content = if result.is_some() {
        json!({"type":"text","text":"Done."})
    } else {
        json!({"type":"tool_use","id":"toolu_stub","name":name,"input":{"value":7}})
    };
    tape.lock().unwrap().entries.push(json!({"type":"model_request","tools":body["tools"],"result":result}));
    let stream = &mut stream;
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n").await?;
    static MESSAGE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = format!("msg_{}", MESSAGE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let model = &body["model"];
    event(stream, json!({"type":"message_start","message":{"id":id,"role":"assistant","type":"message","model":model,"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":30,"output_tokens":0}}})).await?;
    let tool = content["type"] == "tool_use";
    let (block, delta) = if tool {
        (
            json!({"type":"tool_use","id":content["id"],"name":content["name"],"input":{}}),
            json!({"type":"input_json_delta","partial_json":content["input"].to_string()}),
        )
    } else {
        (json!({"type":"text","text":""}), json!({"type":"text_delta","text":content["text"]}))
    };
    event(stream, json!({"type":"content_block_start","index":0,"content_block":block})).await?;
    event(stream, json!({"type":"content_block_delta","index":0,"delta":delta})).await?;
    event(stream, json!({"type":"content_block_stop","index":0})).await?;
    event(
        stream,
        json!({"type":"message_delta","delta":{"stop_reason":if tool {"tool_use"} else {"end_turn"},"stop_sequence":null},"usage":{"output_tokens":8}}),
    )
    .await?;
    event(stream, json!({"type":"message_stop"})).await
}

async fn event(stream: &mut TcpStream, body: Value) -> std::io::Result<()> {
    let kind = body["type"].as_str().unwrap();
    stream.write_all(format!("event: {kind}\ndata: {body}\n\n").as_bytes()).await
}

pub fn launch(root: &Path, base: &str, tape: Shared, args: &[String]) -> SupervisedChild {
    let binary = std::env::var_os("CHIRALITY_TEST_CLAUDE").unwrap();
    let anchor = Anchor::open(Path::new(&binary), None).unwrap();
    let home = root.join("home");
    let profile = root.join("profile");
    let tmp = root.join("tmp");
    for dir in [&profile, &tmp] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut env = vec![("HOME", home.as_os_str()), ("TMPDIR", tmp.as_os_str()), ("CLAUDE_CONFIG_DIR", profile.as_os_str())];
    env.extend(
        [
            ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
            ("HTTP_PROXY", "http://127.0.0.1:1"),
            ("HTTPS_PROXY", "http://127.0.0.1:1"),
            ("NO_PROXY", "127.0.0.1,localhost"),
            ("ANTHROPIC_BASE_URL", base),
            ("ANTHROPIC_API_KEY", "loopback-only"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
            ("DISABLE_AUTOUPDATER", "1"),
            ("ENABLE_TOOL_SEARCH", "false"),
        ]
        .map(|(k, v)| (k, OsStr::new(v))),
    );
    let env = env.into_iter().map(|(k, v)| (OsStr::new(k), Some(v))).collect::<Vec<_>>();
    tape.lock().unwrap().entries.push(json!({"type":"transcript_start","args":args,"version":"2.1.337"}));
    let args = args.iter().map(OsStr::new).collect::<Vec<_>>();
    anchor
        .spawn(&SpawnSpec {
            args: &args,
            env: &env,
            env_clear: true,
            current_dir: Some(&root.join("work")),
            stdin: Pipe::Piped,
            stdout: Pipe::Piped,
            stderr: Pipe::Null,
            lease: None,
            wrapper: None,
        })
        .unwrap()
}
