//! The application's own MCP servers as each standard session's supplier is
//! given them: directly, with no engine endpoint in between. A harness that
//! does not declare `external_mcp_auth` is refused an authenticated server
//! before any header is asked for; on any other, each authenticated server's
//! header is asked for once for the session and given to its supplier alone.

use crate::api::*;

/// An external server as one session's supplier is given it. Never
/// serialized, and its `Debug` shows the header's name only.
#[derive(Debug)]
pub struct Wired {
    pub namespace: String,
    pub url: String,
    /// The header issued for this session; `None` for a server that takes none.
    pub header: Option<ExternalHeader>,
}

/// `ExternalAuthUnsupported` when `servers` has an authenticated one and the
/// harness does not declare that it can take its header (`declared`).
pub fn refuse(servers: &[ExternalServer], harness: Harness, declared: bool) -> Result<()> {
    match servers.iter().find(|s| s.auth.is_some()) {
        Some(server) if !declared => Err(EngineError::external_auth_unsupported(harness, &server.namespace)),
        _ => Ok(()),
    }
}

/// Every server, each authenticated one with the header its callback issues
/// for the session of `thread` (or of the thread Codex is to name, forked from
/// `forked_from` where it is a fork) in `project` on `harness`. The first
/// callback that fails refuses the session.
pub async fn issue(servers: &[ExternalServer], harness: Harness, project: &ProjectId, thread: Option<&ThreadId>, forked_from: Option<&ThreadId>) -> Result<Vec<Wired>> {
    let mut wired = Vec::with_capacity(servers.len());
    for server in servers {
        let header = match &server.auth {
            Some(auth) => {
                let session = ExternalSession { namespace: server.namespace.clone(), harness, project: project.clone(), thread: thread.cloned(), forked_from: forked_from.cloned() };
                Some(auth.header(session).await?)
            }
            None => None,
        };
        wired.push(Wired { namespace: server.namespace.clone(), url: server.url.clone(), header });
    }
    Ok(wired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn each_authenticated_server_is_asked_once_for_the_session_and_none_where_refused() {
        let asked: Arc<Mutex<Vec<ExternalSession>>> = Arc::default();
        let auth: Arc<dyn ExternalAuth> = Arc::new({
            let asked = asked.clone();
            move |session: ExternalSession| {
                let n = { let mut asked = asked.lock().unwrap(); asked.push(session); asked.len() };
                async move { ExternalHeader::new("Authorization", format!("Bearer {n}")) }
            }
        });
        let servers = vec![
            ExternalServer { namespace: "ledger".into(), url: "https://ledger.example/mcp".into(), auth: Some(auth) },
            ExternalServer { namespace: "survey".into(), url: "http://127.0.0.1:9/mcp".into(), auth: None },
        ];
        let refused = refuse(&servers, Harness::Antigravity, false);
        assert!(matches!(refused, Err(EngineError::ExternalAuthUnsupported { ref namespace, .. }) if namespace == "ledger"));
        assert!(refuse(&servers[1..], Harness::Antigravity, false).is_ok() && refuse(&servers, Harness::ClaudeCode, true).is_ok());
        assert!(asked.lock().unwrap().is_empty(), "a refusal asks for nothing");
        let (project, thread) = (ProjectId("p".into()), ThreadId("t".into()));
        let wired = issue(&servers, Harness::Codex, &project, None, Some(&thread)).await.unwrap();
        assert_eq!(wired.iter().map(|w| (w.namespace.as_str(), w.header.as_ref().map(|h| h.value()))).collect::<Vec<_>>(), [("ledger", Some("Bearer 1")), ("survey", None)]);
        let expected = ExternalSession { namespace: "ledger".into(), harness: Harness::Codex, project, thread: None, forked_from: Some(thread) };
        assert_eq!(*asked.lock().unwrap(), [expected]);
        assert!(!format!("{wired:?}").contains("Bearer 1"), "a header's value is never shown");
        let failing: Arc<dyn ExternalAuth> = Arc::new(|_: ExternalSession| async { Err(EngineError::Invalid { message: "no".into() }) });
        let servers = [ExternalServer { auth: Some(failing), ..servers[1].clone() }];
        assert!(issue(&servers, Harness::ClaudeCode, &ProjectId("p".into()), None, None).await.is_err(), "a callback's refusal refuses the session");
    }
}
