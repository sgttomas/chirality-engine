//! Tests on what Codex really sends, as T3 Code tests its Codex adapter.
//!
//! - `replay_<scenario>`: the engine's real client and mapping against a
//!   transcript recorded from the pinned Codex (`fixtures/codex/`).
//! - `record_transcripts` (ignored): records every transcript again, running
//!   the pinned Codex against the stub model:
//!   `cargo test -p chirality-engine record_transcripts -- --ignored`.
//! - `live_main_path`: the main path against the real Codex, not recorded;
//!   skipped unless `CHIRALITY_TEST_CODEX` and `CHIRALITY_TEST_LIBRARY` are set
//!   (`harness::codex`, `harness::library`).

mod admission;
mod antigravity;
mod claude;
mod claude_model;
mod claude_scratch;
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
mod managed_limits;
#[cfg(unix)]
mod managed_recovery;
#[cfg(unix)]
mod promotion;
#[cfg(unix)]
mod releases;
mod gemini;
mod assignment_paths;
mod read_paths;
mod report_order;
mod assignments;
mod apptools;
pub(crate) mod catalog;
mod export;
mod fake;
mod lazy_codex;
mod launch_checks;
mod history;
mod history_live;
mod peers;
mod unkept;
mod tool_calls;
pub(crate) mod harness;
mod record;
mod scenarios;
#[cfg(unix)]
pub(crate) mod script_exe;
mod subagents;
pub(crate) mod stub;
mod transcript;

use harness::{Ctx, codex_present, library};

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {
        mod replay {
            use super::*;
            $(
                #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                async fn $name() {
                    let mut ctx = Ctx::replay(stringify!($name)).await;
                    scenarios::$name(&mut ctx).await;
                    ctx.finish(stringify!($name)).await;
                }
            )*
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        #[ignore = "runs the pinned Codex to record transcripts"]
        async fn record_transcripts() {
            assert!(codex_present(), "set CHIRALITY_TEST_CODEX to the pinned Codex to record");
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

scenarios!(start_and_models, text_turn, workflow_turn, command_approved, command_declined, file_change, question, interrupt, fork, revert, restart, app_tool, app_tool_kept, app_tool_cancelled, unkept_thread, subagent, subagent_stop, subagent_message, subagent_tools, assignment, assignment_waits, assignment_exchange, assignment_projects, assignment_person, assignment_access, assignment_untooled, assignment_read, thread_refs);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_main_path() {
    if !codex_present() || library().is_none() {
        eprintln!("skipped: CHIRALITY_TEST_CODEX names the pinned Codex, CHIRALITY_TEST_LIBRARY a Library edition's workflows");
        return;
    }
    let mut ctx = Ctx::live("main_path", false).await;
    scenarios::main_path(&mut ctx).await;
    ctx.finish("main_path").await;
}
