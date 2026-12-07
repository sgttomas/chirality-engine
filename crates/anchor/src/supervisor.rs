//! The supervisor: the one owner of a launched supplier. It ends the
//! supplier's process group while the supplier is still unreaped, on a
//! requested Stop and when the supplier ends on its own, and only then reaps
//! it. Nothing else waits on, kills or reaps the process.

use std::fs::File;
use std::process::Command;
use std::sync::{Arc, Mutex};

use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::watch;

use crate::group;
use crate::probe::AnchorError;

/// A supplier's process group, as a Stop reaches it.
pub(crate) trait Group: Send + Sync + 'static {
    /// Signals every member of the group to end, now. Nothing is signalled
    /// once the group is no longer the supplier's own.
    fn end(&self);
}

/// A launched supplier, as the supervisor owns it: one implementation a platform.
pub(crate) trait Leader: Send + 'static {
    fn group(&self) -> Box<dyn Group>;
    /// Blocks until the supplier has ended, leaving it unreaped, so its group
    /// is still its own. `false` when it is no longer this process's to wait
    /// on: then neither it nor its group is touched again.
    fn wait_unreaped(&mut self) -> bool;
    /// Ends every member of the group, and returns once none is left alive.
    /// `false` when the supplier is no longer this process's own: then it is
    /// not reaped here, and nothing more is signalled.
    fn end_group(&mut self) -> bool;
    fn reap(&mut self) -> Exit;
}

/// How a supplier ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exit {
    /// Its exit code; on Unix `None` when a signal ended it, a Stop's included.
    pub code: Option<i32>,
}

impl Exit {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

/// A launched supplier: its pipes, and a [`Stop`]. Only [`crate::Anchor::spawn`]
/// makes one, and it gives no way to wait on, kill or reap the process.
///
/// ```compile_fail
/// let _ = chirality_engine_anchor::SupervisedChild { stdin: None, stdout: None, stderr: None };
/// ```
#[derive(Debug)]
pub struct SupervisedChild {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    stop: Stop,
}

impl SupervisedChild {
    /// Asks for Stop and tells when the supplier has ended. The supplier is
    /// stopped once this child and every handle taken from it are dropped.
    pub fn stop_handle(&self) -> Stop {
        self.stop.clone()
    }
}

/// Asks the supervisor to end a supplier, and tells when it has.
#[derive(Clone)]
pub struct Stop {
    leash: Arc<Leash>,
}

impl Stop {
    /// Ends the supplier and every process in its group, now. Nothing happens
    /// once the supplier has been reaped.
    pub fn stop(&self) {
        self.leash.0.stop();
    }

    /// Resolves once the supervisor has ended the supplier's group and reaped
    /// it. Waiting does not keep the supplier running.
    pub fn exited(&self) -> impl Future<Output = Exit> + Send + 'static {
        let mut exit = self.leash.0.exit.subscribe();
        async move { exit.wait_for(Option::is_some).await.ok().and_then(|exit| *exit).unwrap_or_default() }
    }

    /// How the supplier ended, once it has.
    pub fn exit(&self) -> Option<Exit> {
        *self.leash.0.exit.borrow()
    }
}

impl std::fmt::Debug for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stop").field("exit", &self.exit()).finish()
    }
}

/// The handles' share of a supplier: dropping the last one stops it.
struct Leash(Arc<Shared>);

impl Drop for Leash {
    fn drop(&mut self) {
        self.0.stop();
    }
}

struct Shared {
    /// The supplier's group while the supplier is unreaped; `None` once the
    /// supervisor reaps it, when the group's id is no longer its own.
    group: Mutex<Option<Box<dyn Group>>>,
    exit: watch::Sender<Option<Exit>>,
}

impl Shared {
    fn stop(&self) {
        if let Some(group) = self.group.lock().unwrap().as_ref() {
            group.end();
        }
    }

    /// The supervisor's whole work, on a thread of its own.
    fn run(&self, mut leader: impl Leader) {
        let held = leader.wait_unreaped() && leader.end_group();
        let exit = {
            // Reaped under the lock, so no Stop signals a group whose id is free again.
            let mut group = self.group.lock().unwrap();
            group.take();
            if held { leader.reap() } else { Exit::default() }
        };
        // Whatever the leader still holds of the supplier is let go before its end is told.
        drop(leader);
        self.exit.send_replace(Some(exit));
    }
}

/// The supplier's pipes, as its launcher reads and writes them.
pub(crate) struct Pipes {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
}

impl Pipes {
    fn of(leader: &mut group::Leader) -> std::io::Result<Pipes> {
        let (stdin, stdout, stderr) = leader.pipes();
        Ok(Pipes {
            stdin: stdin.map(ChildStdin::from_std).transpose()?,
            stdout: stdout.map(ChildStdout::from_std).transpose()?,
            stderr: stderr.map(ChildStderr::from_std).transpose()?,
        })
    }
}

/// Starts `command` in a process group of its own, holding `lease`, and
/// supervises it, keeping `held` (the anchored file) open until it is reaped.
pub(crate) fn launch(command: Command, lease: Option<&File>, held: Arc<File>) -> Result<SupervisedChild, AnchorError> {
    let mut leader = group::spawn(command, lease)?;
    let pipes = Pipes::of(&mut leader).map_err(|e| AnchorError::Spawn(e.kind()))?;
    supervise(Holding { leader, _held: held }, pipes)
}

/// A launched supplier and the anchored file, held open as long as the
/// supervisor holds the supplier, and let go with it before its end is told.
struct Holding {
    leader: group::Leader,
    _held: Arc<File>,
}

impl Leader for Holding {
    fn group(&self) -> Box<dyn Group> {
        self.leader.group()
    }

    fn wait_unreaped(&mut self) -> bool {
        self.leader.wait_unreaped()
    }

    fn end_group(&mut self) -> bool {
        self.leader.end_group()
    }

    fn reap(&mut self) -> Exit {
        self.leader.reap()
    }
}

/// Hands `leader` to a supervisor thread. A leader that could not be handed
/// over is ended and reaped as it is dropped.
pub(crate) fn supervise(leader: impl Leader, pipes: Pipes) -> Result<SupervisedChild, AnchorError> {
    let shared = Arc::new(Shared { group: Mutex::new(Some(leader.group())), exit: watch::channel(None).0 });
    let supervisor = shared.clone();
    std::thread::Builder::new().name("supervisor".into()).spawn(move || supervisor.run(leader)).map_err(|e| AnchorError::Spawn(e.kind()))?;
    Ok(SupervisedChild { stdin: pipes.stdin, stdout: pipes.stdout, stderr: pipes.stderr, stop: Stop { leash: Arc::new(Leash(shared)) } })
}

#[cfg(all(test, unix))]
#[path = "supervisor_tests.rs"]
mod tests;
