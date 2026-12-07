use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::api::{AppTool, HarnessConfig, ToolApproval, ToolCall, ToolNamespace, ToolOutput};

fn auth() -> Arc<dyn ExternalAuth> {
    Arc::new(|session: ExternalSession| async move { ExternalHeader::new("Authorization", format!("Bearer {}", session.namespace)) })
}

fn server(namespace: &str, url: &str, authenticated: bool) -> ExternalServer {
    ExternalServer { namespace: namespace.into(), url: url.into(), auth: authenticated.then(auth) }
}

fn app(namespace: &str) -> AppTools {
    let tool = AppTool { name: "read".into(), description: String::new(), input_schema: json!({"type": "object"}), approval: ToolApproval::Ask };
    AppTools { namespaces: vec![ToolNamespace { name: namespace.into(), description: String::new(), tools: vec![tool] }], handler: Arc::new(|_: ToolCall| async { ToolOutput::text("") }) }
}

fn refused(servers: &[ExternalServer], tools: Option<&AppTools>) -> String {
    match check_external(servers, tools, &HarnessesConfig::default()) {
        Err(EngineError::Invalid { message }) => message,
        other => panic!("{servers:?} taken: {other:?}"),
    }
}

#[test]
fn external_servers_count_among_the_namespaces_and_never_take_a_reserved_one() {
    let standard = HarnessesConfig::default();
    assert!(check_external(&[], None, &standard).is_ok());
    let both = [server("ledger", "https://ledger.example/mcp", true), server("survey", "http://127.0.0.1:9/mcp", false)];
    assert!(check_external(&both, Some(&app("estimate")), &standard).is_ok());
    for name in ["chirality", "CHIRALITY", "", "a.b", "mcp", "mcp__x", &"n".repeat(65)] {
        assert!(refused(&[server(name, "https://x.example/mcp", true)], None).contains("neither mcp nor the engine's own"), "{name:?}");
    }
    assert!(refused(&[server("ledger", "https://a.example/mcp", false), server("ledger", "https://b.example/mcp", true)], None).contains("twice"));
    assert!(refused(&[server("estimate", "https://a.example/mcp", false)], Some(&app("estimate"))).contains("twice"), "nor an application namespace");
}

#[test]
fn a_url_is_http_or_https_with_a_host_and_carries_a_header_off_the_machine_only_over_https() {
    let standard = HarnessesConfig::default();
    for url in ["not a url", "ftp://x.example/mcp", "file:///tmp/mcp", "https://user@x.example/mcp", "https://u:p@x.example/mcp", "https://x.example/mcp#part"] {
        assert!(refused(&[server("ledger", url, false)], None).contains("URL"), "{url}");
    }
    assert!(refused(&[server("ledger", "http://x.example/mcp", true)], None).contains("https"));
    for url in ["http://x.example/mcp", "https://x.example/mcp", "http://localhost:9/mcp", "http://LOCALHOST/mcp", "http://127.0.0.2:9/mcp", "http://[::1]:9/mcp"] {
        assert!(check_external(&[server("ledger", url, url.contains("https") || !url.contains("x.example"))], None, &standard).is_ok(), "{url}");
    }
    assert!(refused(&[server("ledger", "http://[2001:db8::1]/mcp", true)], None).contains("https"));
}

#[test]
fn no_external_server_beside_a_launch_with_the_application_catalog_only() {
    let mut harnesses = HarnessesConfig::default();
    harnesses.each.insert(Harness::ClaudeCode, HarnessConfig { tools: ToolPolicy::ApplicationCatalog, ..HarnessConfig::default() });
    assert!(check_external(&[], Some(&app("estimate")), &harnesses).is_ok());
    let Err(EngineError::Invalid { message }) = check_external(&[server("ledger", "https://x.example/mcp", false)], Some(&app("estimate")), &harnesses) else { panic!("taken") };
    assert!(message.contains("Claude Code"), "{message}");
}

#[test]
fn a_header_is_an_http_token_and_a_printable_value_and_shows_no_value() {
    let header = ExternalHeader::new("X-Ledger-Key", "Bearer secret-value\tx").unwrap();
    assert_eq!((header.name(), header.value()), ("X-Ledger-Key", "Bearer secret-value\tx"));
    let shown = format!("{header:?} {:?}", server("ledger", "https://x.example/mcp", true));
    assert!(!shown.contains("secret-value") && shown.contains("X-Ledger-Key") && shown.contains("authenticated: true"), "{shown}");
    for (name, value) in [("", "v"), ("Bad Name", "v"), ("X:Y", "v"), ("X", ""), ("X", "line\r\nInjected: 1"), ("X", "caf\u{e9}"), ("X", &"v".repeat(8193))] {
        assert!(matches!(ExternalHeader::new(name, value), Err(EngineError::Invalid { .. })), "{name:?} {value:?}");
    }
    assert!(ExternalHeader::new("X", "v".repeat(8192)).is_ok());
}

#[tokio::test]
async fn any_function_of_the_session_is_a_callback() {
    let session = ExternalSession { namespace: "ledger".into(), harness: Harness::Codex, project: ProjectId("p".into()), thread: Some(ThreadId("t".into())), forked_from: None };
    let header = auth().header(session).await.unwrap();
    assert_eq!(header.value(), "Bearer ledger");
}

#[test]
fn a_refusal_names_the_harness_and_server() {
    let error = EngineError::external_auth_unsupported(Harness::Antigravity, "ledger");
    assert_eq!(error.to_string(), "Antigravity cannot be given the ledger server's header.");
    assert!(matches!(error, EngineError::ExternalAuthUnsupported { harness: Harness::Antigravity, ref namespace, .. } if namespace == "ledger"));
}
