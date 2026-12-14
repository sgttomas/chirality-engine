//! Codex beneath the harness ports: one app-server for every Codex thread,
//! its JSON-RPC client and protocol types, restart onto a newly active
//! version, account and history.

pub mod contained;
pub(crate) mod mapping;
pub(crate) mod protocol;

reached! {
    mod access;
    mod account;
    mod codex_port;
    mod codex_settings;
    mod codex_store;
    mod codex_work;
    mod elicit;
    mod events;
    mod marker;
    mod once;
    mod plane;
    mod projects;
    mod restart;
    mod rpc;
    mod session;
    mod threads;
    mod transport;
    mod turns;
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
