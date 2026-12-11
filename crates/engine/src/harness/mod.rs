//! The engine's tests of each harness's adapter over the managed installs, as
//! the assembly wires them: the adapters' harness module, and what the tests
//! reach of the installs.

pub(crate) use chirality_engine_adapters::harness::*;
#[cfg(unix)]
pub(crate) use chirality_engine_install::testkit::managed;
pub(crate) use chirality_engine_install::channel;

/// The shared folder's records, and what the tests do to its files.
pub(crate) mod folder {
    pub(crate) use chirality_engine_install::folder::*;
    pub(crate) use chirality_engine_install::testkit::folder::*;
}

/// The installs, and each harness's release target.
pub(crate) mod install {
    pub(crate) use chirality_engine_install::install::*;
    pub(crate) use chirality_engine_install::testkit::install::*;
}

/// The session harnesses' manager over `installs`, as the assembly wires it.
pub(crate) fn over_installs(installs: std::sync::Arc<install::Installs>, config: crate::HarnessesConfig, tools: Option<std::sync::Arc<crate::AppTools>>, native: std::sync::Arc<NativeStore>) -> Harnesses {
    served_over_installs(installs, config, tools.map(|t| std::sync::Arc::new(crate::Served::application((*t).clone()))), native)
}

/// [`over_installs`], each standard session served `served`.
pub(crate) fn served_over_installs(installs: std::sync::Arc<install::Installs>, config: crate::HarnessesConfig, served: Option<std::sync::Arc<crate::Served>>, native: std::sync::Arc<NativeStore>) -> Harnesses {
    let managed = crate::managed::Managed::over(&installs);
    Harnesses::new(managed.clone(), managed, config, served, native)
}

pub(crate) mod recorded_tests;
mod recorded_tools_tests;
mod slot_tests;
mod tests;

mod port_tests;
#[cfg(unix)]
mod start_tests;
#[cfg(unix)]
#[path = "claude/wire_tests.rs"]
mod claude_wire_tests;
#[cfg(test)]
#[path = "claude/turns_tests.rs"]
mod claude_turns_tests;
#[cfg(unix)]
#[path = "claude/tool_servers_tests.rs"]
mod claude_tool_servers_tests;
#[cfg(unix)]
#[path = "antigravity/wire_tests.rs"]
mod antigravity_wire_tests;
#[cfg(unix)]
#[path = "antigravity/tool_servers_tests.rs"]
mod antigravity_tool_servers_tests;
#[cfg(unix)]
mod external_tests;
