//! Codex is given the tool plane's bearer only in its requests' `config`: after
//! a thread's start, its fork, its resume in a Codex started again, and close,
//! no file Codex or the engine wrote holds any bearer the run issued. Live
//! only: skipped unless `CHIRALITY_TEST_CODEX` names Codex at its Tested Version.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::harness::{Ctx, codex_present};
use super::off_disk::assert_off_disk;
use super::scenarios::check_turn;
use crate::Reach;
use crate::api::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_codex_keeps_no_bearer_on_disk() {
    if !codex_present() {
        eprintln!("skipped: CHIRALITY_TEST_CODEX names Codex at its Tested Version");
        return;
    }
    let mut ctx = Ctx::live("app_tool_kept", false).await;
    // Every endpoint the engine gives a Codex, the first and the one after the restart.
    let issued: Arc<Mutex<BTreeSet<String>>> = Arc::default();
    let watching = tokio::spawn({
        let (engine, issued) = (ctx.engine.clone(), issued.clone());
        async move {
            loop {
                if let Some(endpoint) = engine.inner().plane.endpoint() {
                    issued.lock().unwrap().insert(endpoint.authorization().to_owned());
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    });
    let bearers = || issued.lock().unwrap().iter().cloned().collect::<Vec<String>>();
    let root = ctx.run.root.clone();
    let project = ctx.engine.add_project(ctx.run.project()).await.unwrap();
    let (thread, first) = check_turn(&mut ctx, None, &project, "first", 1).await;
    assert_off_disk(&root, &bearers(), "start");
    let fork = ctx.engine.fork(&thread, &first.id).await.unwrap();
    check_turn(&mut ctx, Some(&fork), &project, "forked", 2).await;
    assert_off_disk(&root, &bearers(), "fork");
    ctx.kill_codex();
    ctx.wait("Codex to stop", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Starting).then_some(())).await;
    ctx.wait("Codex to be back", |e| matches!(e, Event::Harness { state } if state.harness == Harness::Codex && state.runtime == HarnessRuntime::Running).then_some(())).await;
    check_turn(&mut ctx, Some(&thread), &project, "resumed", 3).await;
    assert_off_disk(&root, &bearers(), "resume");
    watching.abort();
    ctx.engine.shutdown().await;
    assert_eq!(bearers().len(), 2, "one endpoint for each Codex process");
    assert_off_disk(&root, &bearers(), "close");
    ctx.finish("app_tool_kept").await;
}
