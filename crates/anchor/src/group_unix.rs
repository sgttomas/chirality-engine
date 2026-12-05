//! Process groups on Unix. A supplier starts as the leader of a group of its
//! own. While it is unreaped its pid stays reserved, and with it the group's
//! id, so the group can be signalled without reaching any other process.

use std::fs::File;
use std::ops::BitOr;
use std::os::unix::io::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use std::time::{Duration, Instant};

use crate::probe::AnchorError;
use crate::supervisor::{self, Exit};

/// How long a group's members are given to end once they are killed.
const END_LIMIT: Duration = Duration::from_secs(2);
const END_POLL: Duration = Duration::from_millis(1);

/// Starts `command` as the leader of a new process group. `lease` stays open
/// in that child: on Unix the descriptor, without `CLOEXEC` in the child only.
pub(crate) fn spawn(mut command: Command, lease: Option<&File>) -> Result<Leader, AnchorError> {
    command.process_group(0);
    if let Some(lease) = lease {
        let fd = lease.as_raw_fd();
        // SAFETY: after fork the closure only calls `fcntl`, which is async-signal-safe.
        unsafe { command.pre_exec(move || keep_across_exec(fd)) };
    }
    let child = command.spawn().map_err(|e| AnchorError::Spawn(e.kind()))?;
    Ok(Leader { child, held: true })
}

/// Clears `CLOEXEC` on `fd`, in the process that calls it.
fn keep_across_exec(fd: RawFd) -> std::io::Result<()> {
    // SAFETY: `fcntl` on a descriptor number reads and writes no memory.
    let flags = checked(unsafe { libc::fcntl(fd, libc::F_GETFD) })?;
    // SAFETY: as above.
    checked(unsafe { libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) }).map(drop)
}

/// What a system call returned, or the error it left when it returned -1.
fn checked(returned: libc::c_int) -> std::io::Result<libc::c_int> {
    if returned == -1 { Err(std::io::Error::last_os_error()) } else { Ok(returned) }
}

/// The supplier: the leader of its group, whose id is the leader's pid.
pub(crate) struct Leader {
    child: Child,
    /// The supplier is unreaped and this process's own child, so its pid and
    /// its group's id are still its own.
    held: bool,
}

impl Leader {
    pub(crate) fn pipes(&mut self) -> (Option<ChildStdin>, Option<ChildStdout>, Option<ChildStderr>) {
        (self.child.stdin.take(), self.child.stdout.take(), self.child.stderr.take())
    }

    fn id(&self) -> ProcessGroup {
        ProcessGroup(self.child.id() as libc::pid_t)
    }
}

impl supervisor::Leader for Leader {
    fn group(&self) -> Box<dyn supervisor::Group> {
        Box::new(self.id())
    }

    fn wait_unreaped(&mut self) -> bool {
        self.held = self.id().leader_ended();
        self.held
    }

    fn end_group(&mut self) -> bool {
        let group = self.id();
        self.held = end_until(|| group.kill(), || group.has_live_member(), END_LIMIT);
        self.held
    }

    fn reap(&mut self) -> Exit {
        self.held = false;
        Exit { code: self.child.wait().ok().and_then(|status| status.code()) }
    }
}

/// A supplier never handed to a supervisor is ended and reaped here.
impl Drop for Leader {
    fn drop(&mut self) {
        if !self.held {
            return;
        }
        if supervisor::Leader::end_group(self) {
            supervisor::Leader::reap(self);
        }
    }
}

/// A process group by its id, which is its leader's pid.
#[derive(Clone, Copy)]
struct ProcessGroup(libc::pid_t);

impl supervisor::Group for ProcessGroup {
    fn end(&self) {
        self.kill();
    }
}

impl ProcessGroup {
    /// Kills every member, while the group is still the supplier's own.
    /// `false` when it is not, and then no signal is sent.
    fn kill(self) -> bool {
        let owned = self.owned();
        if owned {
            // SAFETY: `killpg` takes numbers only. The id is the group's own while its leader is this process's unreaped child.
            unsafe { libc::killpg(self.0, libc::SIGKILL) };
        }
        owned
    }

    /// Blocks until the leader has ended, leaving it unreaped. `false` when
    /// the leader is not this process's child to wait on.
    fn leader_ended(self) -> bool {
        self.waited(0)
    }

    /// Whether the leader is still this process's child, running or ended
    /// and unreaped: only then is the group's id its own. Never blocks.
    fn owned(self) -> bool {
        self.waited(libc::WNOHANG)
    }

    /// Waits on the leader with `options` too, never reaping it. `false`
    /// when it is not this process's child to wait on.
    fn waited(self, options: libc::c_int) -> bool {
        loop {
            // SAFETY: `siginfo_t` is plain data, valid when zeroed, and `waitid` writes only into it.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: `info` is a valid place to write; the other arguments are numbers.
            match unsafe { libc::waitid(libc::P_PID, self.0 as libc::id_t, &mut info, libc::WEXITED.bitor(libc::WNOWAIT).bitor(options)) } {
                0 => return true,
                // A signal interrupted the wait: it is made again.
                -1 if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
                _ => return false,
            }
        }
    }

    /// Whether any member of the group has not ended. Signal 0 reaches no
    /// one, and Darwin and the BSDs count no exited member for it.
    #[cfg(not(target_os = "linux"))]
    fn has_live_member(self) -> bool {
        // SAFETY: `killpg` takes numbers only, and signal 0 is sent to no process.
        unsafe { libc::killpg(self.0, 0) == 0 }
    }

    /// Whether any member of the group has not ended. Linux counts an exited,
    /// unreaped member for signal 0, so the process table is read instead.
    /// (`mutants::skip` is never applied: the mutation run reads it as
    /// written, and builds for macOS only.)
    #[cfg(target_os = "linux")]
    #[cfg_attr(false, mutants::skip)]
    fn has_live_member(self) -> bool {
        let Ok(processes) = std::fs::read_dir("/proc") else { return false };
        processes.flatten().any(|process| std::fs::read_to_string(process.path().join("stat")).is_ok_and(|stat| is_live_member(&stat, self.0)))
    }
}

/// Whether a line of `/proc/<pid>/stat` (`pid (name) state parent group ...`,
/// where the name may hold spaces and brackets) is a process of `group` that
/// has not ended.
#[cfg(any(target_os = "linux", test))]
fn is_live_member(stat: &str, group: libc::pid_t) -> bool {
    let Some((_, fields)) = stat.rsplit_once(')') else { return false };
    let mut fields = fields.split_ascii_whitespace();
    let ended = matches!(fields.next(), Some("Z" | "X"));
    fields.nth(1).and_then(|id| id.parse().ok()) == Some(group) && !ended
}

/// Calls `end`, and again for as long as `alive` holds, until `limit` has
/// passed. `false`, at once, when `end` says there is nothing left of its own
/// to end.
fn end_until(mut end: impl FnMut() -> bool, mut alive: impl FnMut() -> bool, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if !end() {
            return false;
        }
        if !alive() || Instant::now() >= deadline {
            return true;
        }
        std::thread::sleep(END_POLL);
    }
}

#[cfg(test)]
#[path = "group_unix_tests.rs"]
mod tests;
