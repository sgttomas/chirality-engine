//! Codex beneath the harness ports: one app-server for every Codex thread,
//! its JSON-RPC client and protocol types, restart onto a newly active
//! version, account and history.

pub mod contained;
pub(crate) mod mapping;
pub(crate) mod protocol;
pub(crate) mod codex_port;
pub(crate) mod codex_work;
pub(crate) mod events;
pub(crate) mod threads;
pub(crate) mod turns;

#[cfg(feature = "testkit")]
pub mod session;
#[cfg(not(feature = "testkit"))]
pub(crate) mod session;

#[cfg(feature = "testkit")]
pub mod rpc;
#[cfg(not(feature = "testkit"))]
pub(crate) mod rpc;

#[cfg(feature = "testkit")]
pub mod codex_store;
#[cfg(not(feature = "testkit"))]
pub(crate) mod codex_store;

reached! {
    mod access;
    mod account;
    mod codex_settings;
    mod elicit;
    mod marker;
    mod once;
    mod plane;
    mod projects;
    mod restart;
    mod transport;
}

pub use codex_port::CodexAdapter;
pub use codex_store::CodexStore;
#[cfg(feature = "testkit")]
pub use mapping::access_policy;
#[cfg(feature = "testkit")]
pub use protocol::ThreadResponse;
pub use restart::PASSES;
#[cfg(feature = "testkit")]
pub use rpc::Tap;
pub use session::Inner;
#[cfg(feature = "testkit")]
pub use transport::Connector;
pub use transport::{Launch, ProcessConnector, settings};

#[cfg(test)]
mod admission_tests;
