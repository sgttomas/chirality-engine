//! Codex is given the tool plane's bearer only in its requests' `config`: after
//! a thread's start, fork, resume in a Codex started again and close, no file
//! Codex or the engine wrote holds any bearer the run issued. Live only:
//! skipped unless `CHIRALITY_TEST_CODEX` names Codex at its Tested Version.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::harness::{Ctx, codex_present};
use crate::Reach;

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
    super::scenarios::app_tool_kept(&mut ctx).await;
    watching.abort();
    ctx.engine.shutdown().await;
    let bearers: Vec<String> = issued.lock().unwrap().iter().cloned().collect();
    assert_eq!(bearers.len(), 2, "one endpoint for each Codex process");
    super::off_disk::assert_off_disk(&ctx.run.root, &bearers);
    ctx.finish("app_tool_kept").await;
}
