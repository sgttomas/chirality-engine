//! Codex beneath the harness ports: one app-server for every Codex thread,
//! its JSON-RPC client and protocol types, restart onto a newly active
//! version, account and history.

reached! {
    mod access;
    mod account;
    mod calls;
    mod codex_port;
    mod codex_settings;
    mod codex_store;
    mod codex_work;
    mod elicit;
    mod events;
    mod mapping;
    mod marker;
    mod once;
    mod plane;
    mod projects;
    mod protocol;
    mod restart;
    mod rpc;
    mod session;
    mod threads;
    mod tools;
    mod transport;
    mod turns;
}

pub use codex_port::CodexAdapter;
pub use codex_store::CodexStore;
pub use restart::PASSES;
#[cfg(feature = "testkit")]
pub use rpc::Tap;
pub use session::Inner;
#[cfg(feature = "testkit")]
pub use transport::Connector;
pub use transport::{Launch, ProcessConnector, settings};
