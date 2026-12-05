//! The test double: a [`SupervisedChild`] with no process behind it, under the
//! same supervisor. It exists only with the `test-double` feature, which a
//! release build refuses.

#[cfg(unix)]
use std::os::fd::OwnedFd as PipeEnd;
#[cfg(windows)]
use std::os::windows::io::OwnedHandle as PipeEnd;
use std::sync::{Arc, Condvar, Mutex};

use tokio::process::{ChildStderr, ChildStdin, ChildStdout};

use crate::supervisor::{Exit, Group, Leader, Pipes, SupervisedChild, supervise};

/// The supplier's side of a [`SupervisedChild`] made by [`SupervisedChild::double`].
#[derive(Debug)]
pub struct Double {
    /// Reads what was written to the supplier's input.
    pub stdin: ChildStdout,
    /// What is written here is the supplier's output.
    pub stdout: ChildStdin,
    /// What is written here is the supplier's error output.
    pub stderr: ChildStdin,
    ended: Arc<Ended>,
}

impl Double {
    /// Ends the supplier with `code`, as if it had ended on its own.
    pub fn exit(&self, code: i32) {
        self.ended.settle(Exit { code: Some(code) });
    }
}

impl SupervisedChild {
    /// A supplier that is no process: its pipes are the [`Double`]'s, a Stop
    /// ends it, and so does [`Double::exit`].
    pub fn double() -> std::io::Result<(SupervisedChild, Double)> {
        let (stdin, to_supplier) = std::io::pipe()?;
        let (from_supplier, stdout) = std::io::pipe()?;
        let (errors, stderr) = std::io::pipe()?;
        let pipes = Pipes {
            stdin: Some(ChildStdin::from_std(end(to_supplier))?),
            stdout: Some(ChildStdout::from_std(end(from_supplier))?),
            stderr: Some(ChildStderr::from_std(end(errors))?),
        };
        let ended = Arc::<Ended>::default();
        let child = supervise(NoProcess(ended.clone()), pipes).map_err(std::io::Error::other)?;
        let double = Double { stdin: ChildStdout::from_std(end(stdin))?, stdout: ChildStdin::from_std(end(stdout))?, stderr: ChildStdin::from_std(end(stderr))?, ended };
        Ok((child, double))
    }
}

/// One end of a pipe, as the standard library's type for a child's stream.
fn end<P: Into<PipeEnd>, S: From<PipeEnd>>(pipe: P) -> S {
    S::from(pipe.into())
}

/// How the double ended, once it has: the first end stays.
#[derive(Debug, Default)]
struct Ended {
    exit: Mutex<Option<Exit>>,
    changed: Condvar,
}

impl Ended {
    fn settle(&self, exit: Exit) {
        self.exit.lock().unwrap().get_or_insert(exit);
        self.changed.notify_all();
    }
}

impl Group for Arc<Ended> {
    fn end(&self) {
        self.settle(Exit::default());
    }
}

struct NoProcess(Arc<Ended>);

impl Leader for NoProcess {
    fn group(&self) -> Box<dyn Group> {
        Box::new(self.0.clone())
    }

    fn wait_unreaped(&mut self) -> bool {
        let exit = self.0.exit.lock().unwrap();
        drop(self.0.changed.wait_while(exit, |exit| exit.is_none()).unwrap());
        true
    }

    fn end_group(&mut self) -> bool {
        true
    }

    fn reap(&mut self) -> Exit {
        self.0.exit.lock().unwrap().unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "double_tests.rs"]
mod tests;
