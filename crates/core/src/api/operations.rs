//! The operations available over IPC. The event channel carries `subscribe`.
//! The declaration uses the engine's Rust signatures. The compiler checks
//! each call, and ts-rs supplies the corresponding interface types.
use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;
use ts_rs::TS;

use super::*;

#[derive(Serialize)]
struct Type {
    rust: String,
    ts: String,
}

#[derive(Serialize)]
pub(super) struct Operation {
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<&'static str>,
    pub(super) name: &'static str,
    kind: &'static str,
    inputs: Vec<(&'static str, Type)>,
    output: Type,
}

macro_rules! binding {
    ($ty:ty) => {
        Type { rust: stringify!($ty).replace(' ', ""), ts: <$ty as TS>::name() }
    };
}

macro_rules! returned {
    (sync, $value:expr) => {{ let value = $value; Ok(value) }};
    (async, $value:expr) => { $value.await };
}

macro_rules! operations {
    ($($kind:ident $name:ident($($arg:ident: $ty:ty),*) -> $result:ty;)+) => {{
        // Taking each function as a value checks the signatures without
        // starting an engine or executing the operations.
        $(
            async fn $name(engine: &Engine, $($arg: $ty),*) -> Result<$result> {
                returned!($kind, engine.$name($($arg),*))
            }
            let _ = $name;
        )+
        vec![$(Operation {
            method: None,
            name: stringify!($name),
            kind: stringify!($kind),
            inputs: vec![$((stringify!($arg), binding!($ty))),*],
            output: binding!($result),
        }),+]
    }};
}

pub(super) fn declaration() -> Vec<Operation> {
    let operations = operations! {
        sync snapshot() -> Snapshot;
        async sign_in(harness: Harness) -> ();
        async cancel_sign_in(harness: Harness) -> ();
        async sign_out(harness: Harness) -> ();
        async add_project(path: PathBuf) -> Project;
        async remove_project(project: &ProjectId) -> ();
        async workflows(project: &ProjectId) -> Vec<Workflow>;
        async read_workflow(project: &ProjectId, workflow: &WorkflowId) -> WorkflowDocument;
        async read_thread(thread: &ThreadId) -> ThreadView;
        async start_thread(project: &ProjectId, harness: Harness, message: Message, settings: TurnSettings) -> ThreadId;
        async harness_options(project: &ProjectId, harness: Harness, thread: Option<&ThreadId>, settings: Option<TurnSettings>) -> Vec<HarnessOption>;
        async send(thread: &ThreadId, message: Message, settings: TurnSettings) -> ();
        async try_start_turn(project: &ProjectId, thread: &ThreadId, message: Message, settings: TurnSettings) -> TurnAdmission;
        async interrupt(thread: &ThreadId) -> ();
        async stop_subagent(thread: &ThreadId, subagent: &str) -> ();
        async fork(thread: &ThreadId, through: &TurnId) -> ThreadId;
        async revert(thread: &ThreadId, from: &TurnId) -> ();
        async rename(thread: &ThreadId, title: String) -> ();
        async archive(thread: &ThreadId) -> ();
        sync mark_read(thread: &ThreadId) -> ();
        async answer(request: &RequestId, answer: Answer) -> ();
        async read_file(project: &ProjectId, path: PathBuf) -> String;
        async check_harness_updates() -> ();
        async install_harness(harness: Harness) -> ();
        async update_harness(harness: Harness) -> ();
        async cancel_harness_install(harness: Harness) -> ();
        async rollback_harness(harness: Harness) -> ();
        async apply_harness_update(harness: Harness) -> ();
    };
    let names: BTreeSet<_> = operations.iter().map(|op| op.name).collect();
    assert_eq!(names.len(), operations.len(), "each operation has a unique name");
    assert!(!names.contains("subscribe"));
    operations
}

/// A second command for a test application, backed by a real engine operation.
pub(super) fn trial() -> Vec<Operation> {
    let named = |name| declaration().into_iter().find(|op| op.name == name).unwrap();
    let first = named("snapshot");
    let add = named("add_project");
    vec![first, Operation { name: "probe_project", method: Some(add.name), ..add }]
}
