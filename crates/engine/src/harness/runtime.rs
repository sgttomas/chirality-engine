//! The runtime of Antigravity and Claude Code, which run one process per open
//! thread: `Running` while any session is open, `Starting` while one opens and
//! none runs, `Failed` when none is open and the last start failed, else `Idle`.
//! One session's failed start never marks the harness failed while another runs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::api::*;
use super::native_store::NativeStore;

#[derive(Default)]
struct Counts {
    starting: usize,
    open: usize,
    failed: Option<String>,
}

pub(crate) struct Runtimes {
    store: Arc<NativeStore>,
    counts: Mutex<HashMap<Harness, Counts>>,
}

impl Runtimes {
    pub fn new(store: Arc<NativeStore>) -> Arc<Runtimes> {
        Arc::new(Runtimes { store, counts: Mutex::default() })
    }

    /// A session of `harness` is opening.
    pub fn starting(self: &Arc<Self>, harness: Harness) -> Starting {
        self.change(harness, |c| c.starting += 1);
        Starting { runtimes: self.clone(), harness, settled: false }
    }

    fn change(&self, harness: Harness, change: impl FnOnce(&mut Counts)) {
        let mut counts = self.counts.lock().unwrap();
        let entry = counts.entry(harness).or_default();
        change(entry);
        let runtime = if entry.open > 0 {
            HarnessRuntime::Running
        } else if entry.starting > 0 {
            HarnessRuntime::Starting
        } else if let Some(message) = &entry.failed {
            HarnessRuntime::Failed { message: message.clone() }
        } else {
            HarnessRuntime::Idle
        };
        // Under the counts' lock, so the published runtimes follow the counts in order.
        self.store.set_runtime(harness, runtime);
    }
}

/// A session opening; dropped unsettled (cancelled, the engine closing), it leaves no failure.
pub(crate) struct Starting {
    runtimes: Arc<Runtimes>,
    harness: Harness,
    settled: bool,
}

impl Starting {
    /// The session is open until the returned [`Running`] is dropped.
    pub fn opened(mut self) -> Running {
        self.settled = true;
        self.runtimes.change(self.harness, |c| {
            c.starting -= 1;
            c.open += 1;
            c.failed = None;
        });
        Running { runtimes: self.runtimes.clone(), harness: self.harness }
    }

    pub fn failed(mut self, message: String) {
        self.settled = true;
        self.runtimes.change(self.harness, |c| {
            c.starting -= 1;
            c.failed = Some(message);
        });
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        if !self.settled {
            self.runtimes.change(self.harness, |c| c.starting -= 1);
        }
    }
}

/// An open session counted until its process ends or this is dropped, whichever is first.
pub(crate) struct Counted {
    running: Arc<Mutex<Option<Running>>>,
    watch: tokio::task::JoinHandle<()>,
}

impl Counted {
    pub fn until(running: Running, exited: impl Future<Output = ()> + Send + 'static) -> Counted {
        let running = Arc::new(Mutex::new(Some(running)));
        let watch = tokio::spawn({
            let running = running.clone();
            async move {
                exited.await;
                running.lock().unwrap().take();
            }
        });
        Counted { running, watch }
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.watch.abort();
        self.running.lock().unwrap().take();
    }
}

/// An open session, counted until dropped.
pub(crate) struct Running {
    runtimes: Arc<Runtimes>,
    harness: Harness,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.runtimes.change(self.harness, |c| c.open -= 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime(store: &crate::store::Store) -> HarnessRuntime {
        store.harness(Harness::ClaudeCode).runtime
    }

    #[test]
    fn one_session_failing_to_start_leaves_another_running() {
        let (store, native) = crate::harness::native_store::tests::detached();
        let runtimes = Runtimes::new(native);
        assert_eq!(runtime(&store), HarnessRuntime::Idle);
        let first = runtimes.starting(Harness::ClaudeCode);
        assert_eq!(runtime(&store), HarnessRuntime::Starting);
        let running = first.opened();
        assert_eq!(runtime(&store), HarnessRuntime::Running);
        let second = runtimes.starting(Harness::ClaudeCode);
        assert_eq!(runtime(&store), HarnessRuntime::Running, "running while another opens");
        second.failed("Claude Code is signed out.".into());
        assert_eq!(runtime(&store), HarnessRuntime::Running, "one failed start does not fail the harness");
        drop(running);
        assert_eq!(runtime(&store), HarnessRuntime::Failed { message: "Claude Code is signed out.".into() }, "none open, the last start failed");
        let third = runtimes.starting(Harness::ClaudeCode);
        assert_eq!(runtime(&store), HarnessRuntime::Starting);
        drop(third.opened());
        assert_eq!(runtime(&store), HarnessRuntime::Idle, "a start that succeeds clears the failure");
        drop(runtimes.starting(Harness::ClaudeCode));
        assert_eq!(runtime(&store), HarnessRuntime::Idle, "a cancelled start is no failure");
        assert_eq!(store.harness(Harness::Antigravity).runtime, HarnessRuntime::Idle, "each harness on its own");
    }
}
