//! What the endpoint writes while it runs, captured: a child run of this test
//! binary exercises a bridge (discovery, a call, a wrong bearer, no bearer, its
//! formatting printed), writes its bearer to a file and nowhere else, and the
//! bearer must appear in neither its standard output nor its standard error.

use std::process::Command;

use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use super::tests::{address, begin, call_by, example, path, post, read_response, rpc};
use super::*;

const BEARER_FILE: &str = "CHIRALITY_MCP_CAPTURE_BEARER_FILE";
const RAN: &str = "capture child ran its exchanges";

#[tokio::test]
#[ignore = "run only as the child of the_bearer_is_never_written_to_standard_output_or_error"]
async fn exchanges_whose_output_is_captured() {
    let Ok(file) = std::env::var(BEARER_FILE) else { return };
    let bridge = Bridge::start_raw(&example(), Attribution::SessionBound, Limits::default(), |_| async { ToolOutput::text("ok") }).await.unwrap();
    let ep = bridge.endpoint();
    std::fs::write(&file, ep.authorization().strip_prefix("Bearer ").unwrap()).unwrap();
    rpc(ep, 1, "tools/list", json!({})).await;
    let _turn = begin(&bridge, "t", "1", "p");
    call_by(ep, 2, None).await;
    let body = r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#;
    post(ep, body, address(ep), "Bearer wrong", "").await;
    let mut stream = TcpStream::connect(address(ep)).await.unwrap();
    let head = format!("POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", path(ep, 0), address(ep), body.len());
    stream.write_all(head.as_bytes()).await.unwrap();
    read_response(stream).await;
    println!("{bridge:?}");
    eprintln!("{ep:#?}");
    bridge.close().await;
    println!("{RAN}");
}

#[test]
fn the_bearer_is_never_written_to_standard_output_or_error() {
    let file = std::env::temp_dir().join(format!("chirality-mcp-capture-{}", std::process::id()));
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "capture_tests::exchanges_whose_output_is_captured", "--ignored", "--nocapture", "--test-threads", "1"])
        .env(BEARER_FILE, &file)
        .output()
        .unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains(RAN) && stdout.contains("/mcp/example"), "the child ran and printed its bridge: {stdout}");
    let bearer = std::fs::read_to_string(&file).unwrap();
    let _ = std::fs::remove_file(&file);
    assert_eq!(bearer.len(), 32);
    assert!(!stdout.contains(&bearer) && !stderr.contains(&bearer), "the bearer was written out");
}
