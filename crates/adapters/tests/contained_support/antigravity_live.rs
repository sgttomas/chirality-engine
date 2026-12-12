use super::*;
use chirality_engine_anchor::{Anchor, Pipe, SpawnSpec, SupervisedChild};
use live::{Proxy, Shared};
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

const CASES: [&str; 7] = ["catalog", "approval", "foreign", "list_resources", "read_resource", "manage_task", "refusal"];

fn recording(case: &str) -> String {
    format!("{}/tests/fixtures/contained/antigravity_{case}.ndjson", env!("CARGO_MANIFEST_DIR"))
}

fn expected(case: &str) -> TerminationCause {
    match case {
        "catalog" => TerminationCause::HostClosed,
        "approval" => TerminationCause::Boundary(BoundaryCause::SupplierRequest),
        "refusal" => TerminationCause::Boundary(BoundaryCause::BridgeRefusal(Refusal::InvalidArguments)),
        _ => TerminationCause::Boundary(BoundaryCause::ForeignOrBuiltInTool),
    }
}

fn limits(case: &str) -> ContainedLimits {
    if case == "refusal" { ContainedLimits { argument_bytes: 2, ..LIMITS } } else { LIMITS }
}

type Calls = Arc<Mutex<Vec<(ThreadId, TurnId, ProjectId, String, Value)>>>;

fn observed(calls: Calls) -> Catalog {
    Catalog {
        handler: Arc::new(move |call: RawToolCall| {
            let arguments = serde_json::from_str(call.arguments.get()).unwrap();
            calls.lock().unwrap().push((call.thread, call.turn, call.project, call.tool, arguments));
            Box::pin(async { ToolOutput::text("solved") })
        }),
        ..catalog()
    }
}

fn function(case: &str) -> Value {
    match case {
        "list_resources" => json!({"name":case,"args":{"ServerName":NAMESPACE}}),
        "read_resource" => json!({"name":case,"args":{"ServerName":NAMESPACE,"Uri":"test://local"}}),
        "manage_task" => json!({"name":case,"args":{"Action":"list"}}),
        _ => {
            let tool = if case == "foreign" { "outside" } else { "solve" };
            json!({"name":"call_mcp_tool","args":{"ServerName":NAMESPACE,"ToolName":tool,"Arguments":{"value":7}}})
        }
    }
}

async fn model(tape: Shared, case: &'static str) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            let tape = tape.clone();
            tokio::spawn(async move {
                let _ = respond(conn, tape, case).await;
            });
        }
    });
    (url, task)
}

async fn respond(mut stream: TcpStream, tape: Shared, case: &str) -> std::io::Result<()> {
    let Some((head, bytes)) = live::read_http(&mut stream).await else { return Ok(()) };
    if !head.lines().next().is_some_and(|s| s.contains(":streamGenerateContent")) {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
    }
    let body: Value = serde_json::from_slice(&bytes)?;
    let part = if let Some(tools) = body.get("tools") {
        let result = body["contents"].as_array().unwrap().last().unwrap()["parts"].as_array().unwrap().iter().find_map(|p| p.get("functionResponse"));
        let part = if result.is_none() { json!({"functionCall":function(case)}) } else { json!({"text":"Done."}) };
        tape.lock().unwrap().entries.push(json!({"type":"model_request","tools":tools,"result":result,"part":part}));
        part
    } else {
        json!({"text":"Local test"})
    };
    let reply = json!({
        "candidates":[{"content":{"role":"model","parts":[part]},"finishReason":"STOP","index":0}],
        "usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":10,"totalTokenCount":20}
    });
    let data = format!("data: {reply}\n\n");
    let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}", data.len());
    stream.write_all(response.as_bytes()).await
}

fn launch(root: &Path, url: &str, tape: &Shared, case: &str, definition: &str) -> SupervisedChild {
    let binary = std::env::var_os("CHIRALITY_TEST_AGY").unwrap();
    let anchor = Anchor::open(Path::new(&binary), None).unwrap();
    let home = root.join("home");
    let gemini = home.join(".gemini");
    let profile = gemini.join("antigravity-cli");
    let tmp = root.join("tmp");
    let agents = root.join("work/.agents/agents");
    for dir in [&profile, &tmp, &agents] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(agents.join("contained.md"), definition).unwrap();
    let mut settings = json!({"auth":{"type":"gemini-api-key"},"modelProvider":"gemini"});
    if case != "approval" {
        settings["toolPermission"] = json!("always-proceed");
    }
    let path = profile.join("settings.json");
    std::fs::write(&path, settings.to_string()).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o400)).unwrap();
    let mut env = vec![("HOME", home.as_os_str()), ("GEMINI_DIR", gemini.as_os_str()), ("TMPDIR", tmp.as_os_str())];
    env.extend(
        [
            ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
            ("GEMINI_API_KEY", "localhost-test-placeholder"),
            ("GOOGLE_GEMINI_BASE_URL", url),
            ("HTTP_PROXY", "http://127.0.0.1:9"),
            ("HTTPS_PROXY", "http://127.0.0.1:9"),
            ("ALL_PROXY", "http://127.0.0.1:9"),
            ("NO_PROXY", "127.0.0.1,localhost,::1"),
        ]
        .map(|(k, v)| (k, OsStr::new(v))),
    );
    let env = env.into_iter().map(|(k, v)| (OsStr::new(k), Some(v))).collect::<Vec<_>>();
    let args = ContainedAntigravity::ARGUMENTS.into_iter().chain(["--disable-telemetry"]).collect::<Vec<_>>();
    tape.lock()
        .unwrap()
        .entries
        .push(json!({"type":"transcript_start","args":args,"version":"1.5.22","agent":definition,"permission":settings["toolPermission"]}));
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

fn line(entry: &Value) -> Value {
    serde_json::from_str(entry["line"].as_str().unwrap()).unwrap()
}

fn inbound(entries: &[Value], id: i64) -> Value {
    entries.iter().filter(|e| e["type"] == "inbound").map(line).find(|f| f["id"] == id).unwrap()["result"].take()
}

fn verify(case: &str, entries: &[Value], session: &ContainedAntigravity, calls: Calls, turn: TurnId) {
    assert_eq!(session.terminal_cause(), Some(expected(case)));
    session.close_with_cause(17);
    session.close();
    assert_eq!(session.terminal_cause(), Some(TerminationCause::External(17)));
    let first = &entries[0];
    assert_eq!(first["version"], "1.5.22");
    assert_eq!(inbound(entries, 1)["agentInfo"]["version"], first["version"]);
    assert_eq!(first["agent"], ContainedAntigravity::agent_definition(&catalog()).unwrap());
    assert_eq!(first["args"], json!(["acp", "--agent", "contained", "--disable-telemetry"]));
    assert_eq!(first["permission"], if case == "approval" { Value::Null } else { json!("always-proceed") });
    let offers = entries.iter().filter(|e| e["type"] == "model_request").collect::<Vec<_>>();
    assert_eq!(offers[0]["part"]["functionCall"], function(case));
    if case == "manage_task" {
        let started = entries.iter().filter(|e| e["type"] == "inbound").map(line).any(|frame| {
            let update = &frame["params"]["update"];
            update["name"] == "manage_task" && update["rawInput"]["Action"] == "list" && update["status"] == "in_progress"
        });
        assert!(started, "the supplier must accept the task-list arguments before the session ends");
    }
    for request in &offers {
        let mut names: Vec<_> = request["tools"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["functionDeclarations"].as_array().unwrap())
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["call_mcp_tool", "list_resources", "manage_task", "read_resource"]);
    }
    let called = calls.lock().unwrap();
    if case == "catalog" {
        let id = inbound(entries, 2)["sessionId"].as_str().unwrap().to_owned();
        assert_eq!(*called, [(ThreadId(id), turn, ProjectId(PROJECT.into()), "solve".into(), json!({"value":7}))]);
        assert!(offers.iter().any(|r| r["result"].to_string().contains("solved")));
    } else {
        assert!(called.is_empty());
    }
}

// Only the scratch session's own SQLite files. Absence requires an actual
// database at both observations, with every available write-ahead log read.
#[cfg(unix)]
fn stored_registration(db: &Path, issued: &Plane, phase: &str) -> std::io::Result<Option<Plane>> {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::PermissionsExt;

    let private = |path: &Path| {
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.is_file() || meta.permissions().mode() & 0o777 != 0o600 {
            return Err(Error::new(ErrorKind::InvalidData, "expected a private scratch database file"));
        }
        std::fs::read(path)
    };
    let database = private(db)?;
    if database.len() < 100 || !database.starts_with(b"SQLite format 3\0") {
        return Err(Error::new(ErrorKind::InvalidData, "missing SQLite database header"));
    }
    let wal = match private(&db.with_extension("db-wal")) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let token = issued.authorization.strip_prefix("Bearer ").filter(|s| !s.is_empty()).expect("registered bearer");
    let saved = std::iter::once(&database).chain(wal.iter()).find_map(|bytes| {
        bytes.windows(token.len()).find(|w| *w == token.as_bytes()).map(|value| Plane {
            url: issued.url.clone(),
            authorization: format!("Bearer {}", std::str::from_utf8(value).unwrap()),
        })
    });
    eprintln!(
        "restricted ACP {phase} checked {} database bytes, WAL {}, registered bearer {}",
        database.len(),
        wal.as_ref().map_or_else(|| "absent".to_owned(), |log| format!("{} bytes", log.len())),
        if saved.is_some() { "present" } else { "absent" }
    );
    Ok(saved)
}

#[cfg(unix)]
fn inspect(root: &Path, entries: &[Value], phase: &str) -> (Plane, std::io::Result<Option<Plane>>) {
    let start = entries.iter().filter(|e| e["type"] == "outbound").map(line).find(|f| f["method"] == "session/new").unwrap();
    let issued = registration(&start);
    let id = uuid::Uuid::parse_str(inbound(entries, 2)["sessionId"].as_str().unwrap()).unwrap();
    let db = root.join(format!("home/.gemini/antigravity-cli/conversations/{id}.db"));
    let saved = stored_registration(&db, &issued, phase);
    (issued, saved)
}

#[cfg(unix)]
#[tokio::test]
async fn persistence_evidence_requires_a_private_database_and_checks_each_saved_copy() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch(live::scratch("registration"));
    let db = scratch.0.join("sample.db");
    let wal = db.with_extension("db-wal");
    let (session, _events, _host, issued) = ready().await;
    let check = || stored_registration(&db, &issued, "test");
    assert!(check().is_err());
    let write = |path: &Path, bytes: &[u8]| {
        std::fs::write(path, bytes).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    write(&db, b"");
    assert!(check().is_err());
    let mut bytes = b"SQLite format 3\0".to_vec();
    bytes.resize(4096, 0);
    write(&db, &bytes);
    assert!(check().unwrap().is_none());
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(check().is_err());
    write(&db, &bytes);
    std::fs::create_dir(&wal).unwrap();
    assert!(check().is_err());
    std::fs::remove_dir(&wal).unwrap();
    write(&wal, issued.authorization.as_bytes());
    let from_wal = check().unwrap().unwrap();
    std::fs::remove_file(&wal).unwrap();
    bytes.extend_from_slice(issued.authorization.as_bytes());
    write(&db, &bytes);
    let from_db = check().unwrap().unwrap();
    session.close();
    bounded("close before replay", session.finished()).await;
    let (peer, _peer_events, _peer_host, live) = ready().await;
    for old in [issued, from_db, from_wal] {
        refused_after_close(&old, &[&live]).await;
    }
    peer.close();
    bounded("close peer", peer.finished()).await;
}

#[tokio::test]
#[cfg(unix)]
#[ignore = "needs CHIRALITY_TEST_AGY at 1.5.22"]
async fn live_antigravity_contained() {
    for case in CASES {
        tokio::time::timeout(Duration::from_secs(45), run(case, Check::Scenario)).await.unwrap_or_else(|_| panic!("{case} timed out"));
    }
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs CHIRALITY_TEST_AGY at 1.5.22"]
async fn live_antigravity_contained_revokes_the_issued_header() {
    tokio::time::timeout(Duration::from_secs(45), run("catalog", Check::Revocation)).await.expect("database check timed out");
}

#[derive(PartialEq, Eq)]
enum Check {
    Scenario,
    Revocation,
}

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
async fn run(case: &'static str, check: Check) {
    let tape: Shared = Arc::default();
    let scratch = Scratch(live::scratch(&format!("agy-{case}-{}", uuid::Uuid::new_v4())));
    let root = &scratch.0;
    for path in [&root.canonicalize().unwrap(), root] {
        tape.lock().unwrap().redactions.push((path.to_str().unwrap().to_owned(), "/scratch".into()));
    }
    let (url, model) = model(tape.clone(), case).await;
    let proxy = Arc::new(Proxy::start(tape.clone()).await);
    let calls = Calls::default();
    let catalog = observed(calls.clone());
    let definition = ContainedAntigravity::agent_definition(&catalog).unwrap();
    let child = launch(root, &url, &tape, case, &definition);
    let frames = live::record(child, tape.clone(), proxy);
    let reaped = frames.supplier.reaped();
    let mut config = config(frames, catalog);
    config.limits = limits(case);
    config.work_dir = root.join("work");
    let (session, mut events) = ContainedAntigravity::new(config).unwrap();
    session.connect().await.unwrap_or_else(|e| panic!("{case} setup: {e:?}"));
    let turn = session.send_text(case).await.unwrap();
    let concurrent = if check == Check::Revocation { Some(ready().await) } else { None };
    let mut before_close = None;
    loop {
        match events.recv().await.unwrap() {
            ContainedEvent::Notification { method: Method::TurnCompleted, .. } => {
                if check == Check::Revocation {
                    before_close = Some(inspect(root, &tape.lock().unwrap().entries, "before close"));
                }
                session.close();
            }
            ContainedEvent::Closed { cause } => {
                assert_eq!(cause, expected(case), "{case}");
                break;
            }
            _ => {}
        }
    }
    session.finished().await;
    reaped.await;
    model.abort();
    verify(case, &tape.lock().unwrap().entries, &session, calls, turn);
    if let Some((sibling, _events, _host, other)) = concurrent {
        let (issued, before) = before_close.expect("missing pre-close observation");
        let (_, after) = inspect(root, &tape.lock().unwrap().entries, "after close");
        let (later, _later_events, _later_host, new) = ready().await;
        refused_after_close(&issued, &[&other, &new]).await;
        let before = before.expect("could not inspect the live session database");
        let after = after.expect("could not inspect the closed session database");
        for old in before.iter().chain(after.iter()) {
            refused_after_close(old, &[&other, &new]).await;
        }
        eprintln!("restricted ACP revocation passed at the closed, concurrent and later endpoints");
        for peer in [sibling, later] {
            peer.close();
            peer.finished().await;
        }
        return;
    }
    let mut tape = tape.lock().unwrap();
    let id = inbound(&tape.entries, 2)["sessionId"].as_str().unwrap().to_owned();
    tape.redactions.push((id, ID.into()));
    tape.entries.push(json!({"type":"closed","cause":expected(case)}));
    if std::env::var("CHIRALITY_RECORD_CONTAINED").as_deref() == Ok("1") {
        let text = tape.text();
        let start = tape.entries.iter().filter(|e| e["type"] == "outbound").map(line).find(|f| f["method"] == "session/new").unwrap();
        let plane = registration(&start);
        let token = plane.authorization.strip_prefix("Bearer ").unwrap();
        assert!(!text.contains(token) && !text.replace("Bearer <bearer>", "").contains("Bearer "));
        assert!(!text.contains("/Users/") && !text.contains("localhost-test-placeholder"));
        std::fs::write(recording(case), text).unwrap();
    }
}

#[tokio::test]
async fn recorded_antigravity_contained() {
    for case in CASES {
        bounded(case, replay(case)).await;
    }
}

async fn replay(case: &str) {
    let entries: Vec<Value> = std::fs::read_to_string(recording(case)).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let calls = Calls::default();
    let (transport, mut host) = frames();
    let mut config = config(transport, observed(calls.clone()));
    config.limits = limits(case);
    let (session, mut events) = ContainedAntigravity::new(config).unwrap();
    let session = Arc::new(session);
    let mut connect = Some(tokio::spawn({
        let session = session.clone();
        async move { session.connect().await }
    }));
    let mut plane: Option<Plane> = None;
    let mut replies = std::collections::HashMap::new();
    let mut turn = None;
    let mut classified = Vec::new();
    let mut closed = None;
    for entry in &entries[1..] {
        match entry["type"].as_str().unwrap() {
            "outbound" => {
                let recorded = line(entry);
                if recorded["method"] == "session/prompt" {
                    connect.take().unwrap().await.unwrap().unwrap();
                    turn = Some(session.send_text(case).await.unwrap());
                }
                let mut sent = host.written().await;
                if recorded["method"] == "session/new" {
                    plane = Some(registration(&sent));
                    let server = &mut sent["params"]["mcpServers"][0];
                    server["url"] = json!("http://127.0.0.1:<port>/mcp/contained");
                    server["headers"][0]["value"] = json!("Bearer <bearer>");
                }
                assert!(sent == recorded, "outbound ACP frame differed from its recording");
            }
            "inbound" => host.feed_taken(entry["line"].as_str().unwrap()).await,
            "mcp_request" => {
                let mut target = plane.as_ref().unwrap().clone();
                if let Some(path) = entry["path"].as_str() {
                    assert!(path.starts_with("/.well-known/"));
                    target.url = format!("{}{path}", target.url.split_once("/mcp/").unwrap().0);
                }
                let answer = target.recorded(entry).await;
                replies.insert(entry["seq"].as_u64().unwrap(), answer);
            }
            "mcp_response" => {
                let (status, answer) = replies.remove(&entry["seq"].as_u64().unwrap()).unwrap();
                if status == 0 || entry["status"] == 0 {
                    assert_eq!(case, "refusal");
                } else {
                    assert_eq!(entry["status"], status);
                    assert_eq!(entry["response"], answer);
                }
            }
            "closed" => {
                assert_eq!(entry["cause"], json!(expected(case)));
                if case == "catalog" {
                    session.close();
                }
            }
            "model_request" => {}
            _ => panic!("unexpected recording entry"),
        }
        while let Ok(Some(event)) = events.try_recv() {
            match event {
                ContainedEvent::Notification { method, activity, turn: actual, json, .. } => {
                    assert_eq!(actual, turn);
                    assert_ne!(method, Method::TurnStarted);
                    assert!(!json.contains("Bearer "));
                    classified.push((method, activity));
                }
                ContainedEvent::Closed { cause } => closed = Some(cause),
                _ => panic!("unexpected event"),
            }
        }
    }
    session.finished().await;
    assert_eq!(closed, Some(expected(case)));
    if case == "catalog" {
        assert!(classified.contains(&(Method::ItemStarted, Some(ItemActivity::CatalogToolCall))));
        assert!(classified.contains(&(Method::ItemCompleted, Some(ItemActivity::CatalogToolCall))));
        assert!(classified.contains(&(Method::AgentMessageDelta, None)));
        assert!(classified.contains(&(Method::TurnCompleted, None)));
    }
    verify(case, &entries, &session, calls, turn.unwrap());
    assert!(host.from_session.recv().await.is_none());
}
