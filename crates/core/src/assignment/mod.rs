//! Assignment between threads (`IF-06`): the engine's own tools, namespace
//! `chirality`, served to every standard session over the tool plane beside
//! the application's, with which one thread gives work to another, ordinary
//! thread on any harness and the two exchange messages.
//!
//! - `tools`: the namespace, and the answer to each call.
//! - `read`: another thread, as an agent reads it.
//! - `report`: an ended turn's last reply, back to the thread whose message started it.
//! - `items`, `mark`: how a marked message and a call look on every harness.
//!
//! The engine keeps, beyond its routing index, only which thread assigned
//! which and whether that assignment is closed: messages and reports are
//! messages in each supplier's history, marked with their sender.

pub mod mark;

mod items;
mod read;
mod report;
mod tools;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use tokio::sync::{Notify, oneshot};

use crate::api::*;
use crate::engine::Core;

pub use items::{shape, shaped};
pub use tools::SUBAGENT_REFUSED;
pub(crate) use report::report_ends;

/// The namespace the engine's tools are served in; no application may declare it.
pub const NAMESPACE: &str = RESERVED_NAMESPACE;

/// A turn that ended, as the store applied it: and the thread the turn-delivery queue says it owes a report.
#[derive(Debug)]
pub(crate) struct Ended {
    pub thread: ThreadId,
    pub turn: TurnId,
    pub state: TurnState,
    pub owed: Option<ThreadId>,
}

/// The engine's tools, made before the engine whose calls they answer and
/// bound to it once it is assembled. Until then, and once it is gone, a call
/// is answered as failed.
#[derive(Clone, Default)]
pub struct Binding {
    core: Arc<OnceLock<Weak<Core>>>,
    /// Tools a test has ask before each call, where every one is pre-approved in production.
    asking: Vec<String>,
}

impl Binding {
    pub fn new() -> Binding {
        Binding::default()
    }

    /// With `tools` asking the person before each call, for tests of a
    /// prompted call; every tool of the namespace is pre-approved otherwise.
    #[cfg(feature = "testkit")]
    pub fn asking(tools: &[&str]) -> Binding {
        Binding { asking: tools.iter().map(|t| t.to_string()).collect(), ..Binding::default() }
    }

    /// What a standard session's tool endpoint serves: the engine's namespace,
    /// then the application's, each call answered by its own.
    pub fn served(&self, app: Option<AppTools>) -> AppTools {
        let mut namespaces = vec![tools::namespace(&self.asking)];
        namespaces.extend(app.iter().flat_map(|a| a.namespaces.iter().cloned()));
        let (core, app) = (self.core.clone(), app.map(|a| a.handler));
        let handler = move |call: ToolCall| -> ToolFuture {
            match (call.namespace.as_deref() == Some(NAMESPACE), &app) {
                (true, _) => Box::pin(tools::answer(core.get().and_then(Weak::upgrade), call)),
                (false, Some(app)) => app.call(call),
                (false, None) => Box::pin(async { ToolOutput::failure("Unsupported tool.") }),
            }
        };
        AppTools { namespaces, handler: Arc::new(handler) }
    }

    pub(crate) fn bind(&self, core: &Arc<Core>) {
        let _ = self.core.set(Arc::downgrade(core));
    }
}

/// `read` as `caller`'s agent calls it with `arguments`, for the engine's tests.
#[cfg(feature = "testkit")]
pub async fn read_as(engine: &crate::Engine, caller: &ThreadId, arguments: serde_json::Value) -> std::result::Result<serde_json::Value, String> {
    read::read(engine, caller, serde_json::from_value(arguments).map_err(|e| e.to_string())?).await
}

/// Whether `namespace` is the engine's own, exactly as the engine serves it:
/// its name, and each tool's name, description and arguments.
pub fn is_own(namespace: &ToolNamespace) -> bool {
    let own = tools::namespace(&[]);
    let same = |a: &AppTool, b: &AppTool| a.name == b.name && a.description == b.description && a.input_schema == b.input_schema;
    namespace.name == own.name && namespace.description == own.description && namespace.tools.len() == own.tools.len() && namespace.tools.iter().zip(&own.tools).all(|(a, b)| same(a, b))
}

/// What the engine holds of assignments while it runs, in memory.
#[derive(Default)]
pub(crate) struct Assignments {
    /// Assigners whose `assign` is opening a thread, and how many: the
    /// thread's first turn can end before the assignment is recorded.
    opening: Mutex<HashMap<ThreadId, usize>>,
    opened: Notify,
    /// Each recipient's last report looked at, so the next to it waits: a
    /// thread's reports come in the order their turns ended, and no
    /// recipient waits on another's.
    last_report: Mutex<HashMap<ThreadId, oneshot::Receiver<()>>>,
    /// Turn ends looked at for a report, for tests to wait on.
    #[cfg(any(test, feature = "testkit"))]
    pub looked: std::sync::atomic::AtomicUsize,
}

/// An `assign` opening a thread, until dropped.
struct Opening<'a> {
    assignments: &'a Assignments,
    assigner: ThreadId,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut opening = self.assignments.opening.lock().unwrap();
        if let Some(count) = opening.get_mut(&self.assigner) {
            *count -= 1;
            if *count == 0 {
                opening.remove(&self.assigner);
            }
        }
        drop(opening);
        self.assignments.opened.notify_waiters();
    }
}

impl Assignments {
    fn opening(&self, assigner: &ThreadId) -> Opening<'_> {
        *self.opening.lock().unwrap().entry(assigner.clone()).or_default() += 1;
        Opening { assignments: self, assigner: assigner.clone() }
    }

    /// Whether any `assign` is opening a thread.
    fn any_opening(&self) -> bool {
        !self.opening.lock().unwrap().is_empty()
    }

    /// Returns once `assigner` opens no thread.
    async fn settled(&self, assigner: &ThreadId) {
        loop {
            let notified = self.opened.notified();
            if !self.opening.lock().unwrap().contains_key(assigner) {
                return;
            }
            notified.await;
        }
    }

    /// A place for a report to `recipient` after its earlier ones: what to wait for, and what to tell when done.
    fn reserve_report(&self, recipient: &ThreadId) -> (Option<oneshot::Receiver<()>>, oneshot::Sender<()>) {
        let (done, next) = oneshot::channel();
        (self.last_report.lock().unwrap().insert(recipient.clone(), next), done)
    }
}

#[cfg(test)]
#[path = "fake_tests.rs"]
mod fake;
#[cfg(test)]
#[path = "assignment_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "report_tests.rs"]
mod report_tests;
