//! The managed installs (`docs/harnesses.md`, Managed harnesses): the shared
//! folder, release channels, each harness's checks, installs, updates and
//! rollbacks, and the launcher seam the adapters launch through.

pub(crate) mod channel;
mod extract;
pub(crate) mod folder;
mod http;
pub(crate) mod install;
pub(crate) mod installs_port;
mod manage;
mod promote;
mod stage;

#[cfg(test)]
pub(crate) use chirality_engine_adapters::harness::*;

/// The session harnesses' manager over `installs`, as the assembly wires it.
#[cfg(test)]
pub(crate) fn over_installs(installs: std::sync::Arc<install::Installs>, options: crate::NativeHarnessOptions, tools: Option<std::sync::Arc<crate::AppTools>>, native: std::sync::Arc<NativeStore>, state_dir: &std::path::Path) -> crate::Result<Harnesses> {
    Harnesses::new(std::sync::Arc::new(installs_port::Managed(installs.clone())), installs, options, tools, native, state_dir)
}

#[cfg(test)]
pub(crate) mod recorded_tests;
#[cfg(test)]
mod slot_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod port_tests;
#[cfg(all(test, unix))]
mod start_tests;
#[cfg(all(test, unix))]
#[path = "claude/wire_tests.rs"]
mod claude_wire_tests;
#[cfg(all(test, unix))]
#[path = "antigravity/wire_tests.rs"]
mod antigravity_wire_tests;
