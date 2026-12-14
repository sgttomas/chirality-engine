//! Tests on what Codex really sends, as T3 Code tests its Codex adapter.
//!
//! - `replay_<scenario>`: the engine's real client and mapping against a
//!   transcript recorded from Codex at its Tested Version (`fixtures/codex/`).
//! - `record_transcripts` (ignored): records every transcript again, running
//!   Codex at its Tested Version against the stub model:
//!   `cargo test -p chirality-engine record_transcripts -- --ignored`.
//! - `live_main_path`: the main path against the real Codex, not recorded;
//!   skipped unless `CHIRALITY_TEST_CODEX` and `CHIRALITY_TEST_LIBRARY` are set
//!   (`harness::codex`, `harness::library`).

/// A Codex turn's settings, as the Codex adapter reads and tells them.
pub(crate) use chirality_engine_adapters::codex::codex_settings::CodexSettings;

mod admission;
mod indication;
#[cfg(unix)]
mod supplier_capability;
mod saved_handoff;
mod incoming_question;
mod connection_substitution;
mod conditional_action;
mod custody_recovery;
mod host_controls;
mod antigravity;
mod claude;
mod claude_model;
mod claude_subagent;
#[cfg(unix)]
mod claude_subagents;
mod claude_subagents_model;
mod gemini_subagent;
mod heard;
mod native_subagents;
mod claude_scratch;
#[cfg(unix)]
mod conformance;
pub(crate) mod frames;
mod mcp_replay;
mod native_plane;
#[cfg(unix)]
mod codex_decision;
#[cfg(unix)]
mod codex_entries;
#[cfg(unix)]
mod codex_freeze;
#[cfg(unix)]
mod codex_prepare;
#[cfg(unix)]
mod codex_lifecycle;
#[cfg(unix)]
mod codex_recovery;
#[cfg(unix)]
mod codex_restart;
#[cfg(unix)]
mod codex_sessions;
#[cfg(unix)]
mod codex_superseded;
#[cfg(unix)]
mod codex_targets;
#[cfg(unix)]
mod managed;
#[cfg(unix)]
mod sign_in;
#[cfg(unix)]
mod managed_limits;
#[cfg(unix)]
mod managed_recovery;
#[cfg(unix)]
mod minimum_versions;
#[cfg(unix)]
mod promotion;
#[cfg(unix)]
mod releases;
#[cfg(unix)]
mod shared_folder_v040;
mod gemini;
mod assignments;
mod delivery_paths;
#[cfg(unix)]
mod restricted_offer;
mod apptools;
pub(crate) mod catalog;
mod export;
pub(crate) mod fake;
mod lazy_codex;
mod launch_checks;
mod history;
mod history_live;
mod peers;
#[cfg(unix)]
pub(crate) mod processes;
mod unkept;
mod legacy_assignments;
mod subagent_calls;
mod tool_plane;
mod tool_frames;
mod codex_bearer;
mod codex_external;
mod external_codex;
pub(crate) mod external_server;
pub(crate) mod off_disk;
pub(crate) mod harness;
mod record;
mod replay_runs;
mod routing_found;
mod scenarios;
mod shared_app_server;
#[cfg(unix)]
pub(crate) mod script_exe;
pub(crate) mod scripted_codex;
pub(crate) mod ceiling;
mod subagents;
pub(crate) mod stub;
pub(crate) mod transcript;

use harness::{Ctx, codex_present, library};

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {
        mod replay {
            use super::*;
            $(
                #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                async fn $name() {
                    harness::replayed(stringify!($name), async |ctx| scenarios::$name(ctx).await).await;
                }
            )*
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        #[ignore = "runs Codex at its Tested Version to record transcripts"]
        async fn record_transcripts() {
            assert!(codex_present(), "set CHIRALITY_TEST_CODEX to Codex at its Tested Version to record");
            let only = std::env::var("CHIRALITY_RECORD").ok();
            $(
                if only.as_deref().is_none_or(|o| o == stringify!($name)) {
                    let mut ctx = Ctx::live(stringify!($name), true).await;
                    scenarios::$name(&mut ctx).await;
                    ctx.finish(stringify!($name)).await;
                }
            )*
        }
    };
}

scenarios!(start_and_models, text_turn, workflow_turn, command_approved, command_declined, file_change, patch_operations, question, interrupt, fork, revert, restart, app_tool, app_tool_kept, app_tool_cancelled, app_tool_approval, app_tool_full_access, unkept_thread, subagent, subagent_stop, subagent_message, subagent_tools, assignment, assignment_waits, assignment_exchange, assignment_projects, assignment_person, assignment_access, assignment_untooled, assignment_read, thread_refs);

#[tokio::test]
async fn protocol_schema_matches_codex_at_its_tested_version() {
    use chirality_engine_anchor::{Anchor, SpawnSpec};
    use std::ffi::OsStr;
    let Some(codex) = harness::codex() else { return };
    let run = harness::Run::new(&harness::scratch(), "schema");
    let output = run.root.join("schema");
    let args = [OsStr::new("app-server"), OsStr::new("generate-json-schema"), OsStr::new("--experimental"), OsStr::new("--out"), output.as_os_str()];
    let (home, codex_home) = (run.root.join("userhome"), run.root.join("home"));
    let env = [("PATH", OsStr::new("/usr/bin:/bin")), ("HOME", home.as_os_str()), ("CODEX_HOME", codex_home.as_os_str())].map(|(name, value)| (OsStr::new(name), Some(value)));
    let project = run.project();
    let spec = SpawnSpec { args: &args, env: &env, env_clear: true, current_dir: Some(&project), ..SpawnSpec::default() };
    let generated = Anchor::open(&codex, None).unwrap().spawn(&spec).unwrap().stop_handle().exited().await;
    assert!(generated.success());
    let schema = std::fs::read(output.join("codex_app_server_protocol.schemas.json")).unwrap();
    assert!(schema == include_bytes!("../protocol/codex_app_server_protocol.schemas.json").as_slice(), "the Codex protocol schema differs");
    std::fs::remove_dir_all(run.root).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_main_path() {
    if !codex_present() || library().is_none() {
        eprintln!("skipped: CHIRALITY_TEST_CODEX names Codex at its Tested Version, CHIRALITY_TEST_LIBRARY a Library edition's workflows");
        return;
    }
    let mut ctx = Ctx::live("main_path", false).await;
    scenarios::main_path(&mut ctx).await;
    ctx.finish("main_path").await;
}

#[tokio::test]
async fn logout_has_null_params() {
    let (engine, _connections, mut wire, _codex, _project) = fake::start_engine("logout", None).await;
    let (result, ()) = tokio::join!(engine.sign_out(crate::api::Harness::Codex), async {
        let request = wire.next().await;
        assert_eq!(request["method"], "account/logout");
        assert!(request["params"].is_null());
        wire.send(serde_json::json!({ "id": request["id"], "result": {} }));
    });
    result.unwrap();
    engine.shutdown().await;
}
