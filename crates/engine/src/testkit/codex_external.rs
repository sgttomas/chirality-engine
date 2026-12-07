//! Codex at its Tested Version with an application's own authenticated MCP
//! server on loopback: the server hears, from each session's calls, the
//! header the callback issued for that session; a thread resumed while its
//! Codex still has it loaded keeps the header it was loaded with (`G2-11`);
//! and after start, a resume of the loaded thread, fork, resume in a Codex
//! started again, and close, no file holds any header issued. Live only:
//! skipped unless `CHIRALITY_TEST_CODEX` names Codex at its Tested Version.

use std::sync::Arc;

use serde_json::json;

use super::external_codex::Issued;
use super::external_server::{ECHOED, ExternalServer};
use super::harness::{Ctx, codex_present, settings, text};
use super::off_disk::assert_off_disk;
use super::stub::{calls, tool_call};
use crate::Reach;
use crate::api::*;

/// A turn whose model calls the server's `echo`: on `thread`, or a thread it starts.
/// Gives the thread, and the headers the server heard during the turn.
async fn echoed(ctx: &mut Ctx, server: &ExternalServer, project: &ProjectId, thread: Option<&ThreadId>, key: &str) -> (ThreadId, Vec<Option<String>>) {
    ctx.script(key, calls(key, tool_call(&format!("call_{key}"), "mcp__ledger", "echo", json!({})), true));
    let before = server.heard().len();
    let message = text(&format!("STUB[{key}] read the ledger"));
    let thread = match thread {
        Some(thread) => {
            ctx.engine.send(thread, message, settings(Access::FullAccess)).await.expect("the message is sent");
            thread.clone()
        }
        None => ctx.engine.start_thread(project, Harness::Codex, message, settings(Access::FullAccess)).await.expect("the thread starts"),
    };
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    let call = server.calls().pop().expect("the model's call reached the server");
    assert_eq!(call.thread.as_deref(), Some(thread.0.as_str()), "Codex names the calling thread");
    let view = ctx.read_thread(&thread).await;
    assert!(serde_json::to_string(&view.turns.last().unwrap().items).unwrap().contains(ECHOED), "the server's answer reached the model");
    (thread, server.headers_since(before))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_codex_external_server_header_per_session() {
    if !codex_present() {
        eprintln!("skipped: CHIRALITY_TEST_CODEX names Codex at its Tested Version");
        return;
    }
    let server = ExternalServer::start().await;
    let issued = Arc::new(Issued::default());
    let external = issued.server("ledger", &server.url);
    let mut ctx = Ctx::live_configured("external_server", false, |config| config.external = vec![external]).await;
    let root = ctx.run.root.clone();
    let project = ctx.engine.add_project(ctx.run.project()).await.unwrap();
    let headers = || issued.headers.lock().unwrap().clone();
    let session = |thread: Option<&ThreadId>, forked_from: Option<&ThreadId>| ExternalSession { namespace: "ledger".into(), harness: Harness::Codex, project: project.id.clone(), thread: thread.cloned(), forked_from: forked_from.cloned() };

    let (thread, heard) = echoed(&mut ctx, &server, &project.id, None, "start").await;
    let (asked, first) = issued.last();
    assert_eq!((asked, heard), (session(None, None), vec![Some(first.clone())]));
    assert_off_disk(&root, &headers(), "start");

    let (_, heard) = echoed(&mut ctx, &server, &project.id, Some(&thread), "loaded").await;
    assert_eq!((issued.count(), heard), (1, vec![Some(first.clone())]), "a loaded thread is not resumed, and keeps its header");

    // G2-11: a resume of the thread while its Codex still has it loaded, with a header issued for it.
    ctx.engine.inner().session().unwrap().forget_loaded(&thread);
    let (_, heard) = echoed(&mut ctx, &server, &project.id, Some(&thread), "reloaded").await;
    let (asked, fresh) = issued.last();
    assert_eq!((asked, issued.count()), (session(Some(&thread), None), 2));
    eprintln!("Codex 0.174.0, a resume of an already-loaded thread with a fresh header: the server heard the {} header", if heard == vec![Some(fresh.clone())] { "fresh" } else { "earlier" });
    assert_eq!(heard, vec![Some(first.clone())], "the live connection keeps the header the thread was loaded with");
    assert_off_disk(&root, &headers(), "resume of the loaded thread");

    let last = ctx.read_thread(&thread).await.turns.last().unwrap().id.clone();
    let fork = ctx.engine.fork(&thread, &last).await.unwrap();
    let (asked, forked) = issued.last();
    assert_eq!(asked, session(None, Some(&thread)));
    let (_, heard) = echoed(&mut ctx, &server, &project.id, Some(&fork), "forked").await;
    assert_eq!(heard, vec![Some(forked)], "a fork connects with its own header");
    assert_off_disk(&root, &headers(), "fork");

    ctx.kill_codex();
    ctx.wait("Codex to stop", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Starting).then_some(())).await;
    ctx.wait("Codex to be back", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Running).then_some(())).await;
    let (_, heard) = echoed(&mut ctx, &server, &project.id, Some(&thread), "resumed").await;
    let (asked, resumed) = issued.last();
    assert_eq!((asked, heard), (session(Some(&thread), None), vec![Some(resumed)]), "a resume into a Codex started again connects with its own header");
    assert_off_disk(&root, &headers(), "resume");

    ctx.engine.shutdown().await;
    assert_eq!(issued.count(), 4);
    assert_off_disk(&root, &headers(), "close");
    ctx.finish("external_server").await;
}
