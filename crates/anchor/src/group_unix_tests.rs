//! The process-group primitives against real processes, and their retry loop
//! and process-table reading on their own.

use super::*;
use crate::supervisor::{Group as _, Leader as _, Pipes, supervise};
use std::cell::Cell;
use std::io::BufRead;
use std::process::Stdio;

/// `/bin/sh` running `script` as the leader of its own group, and the pids it says.
fn leader(script: &str) -> (Leader, Vec<libc::pid_t>) {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut leader = spawn(command, None).unwrap();
    let mut line = String::new();
    std::io::BufReader::new(leader.child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    (leader, line.split_whitespace().map(|pid| pid.parse().unwrap()).collect())
}

/// Whether `pid` still names a process, ended or not.
fn exists(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 is sent to no process.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// What `asks` gives, on a thread of its own: asked without waiting, or the test fails here.
fn at_once<T: Send + 'static>(asks: impl FnOnce() -> T + Send + 'static) -> T {
    let asked = std::thread::spawn(asks);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !asked.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(asked.is_finished(), "answered at once");
    asked.join().unwrap()
}

fn until_gone(pid: libc::pid_t) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while exists(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!exists(pid), "process {pid} is gone");
}

#[test]
fn a_group_has_a_live_member_until_all_have_ended() {
    let (mut leader, pids) = leader("sleep 30 >/dev/null 2>&1 & echo $$ $!; exec sleep 30");
    let group = leader.id();
    assert_eq!(group.0, pids[0], "the group's id is the supplier's pid");
    assert!(group.has_live_member());
    group.end();
    assert!(leader.wait_unreaped(), "ended, and still this process's to reap");
    assert!(leader.end_group(), "and its group still its own to end");
    assert!(!group.has_live_member(), "the unreaped supplier is not a live member");
    assert!(exists(pids[0]), "unreaped, so its pid is still its own");
    assert_eq!(leader.reap(), Exit { code: None });
    assert!(!exists(pids[0]), "reaped");
    until_gone(pids[1]);
}

#[test]
fn a_supplier_never_handed_over_is_ended_and_reaped_when_dropped() {
    let (leader, pids) = leader("sleep 30 >/dev/null 2>&1 & echo $$ $!; exec sleep 30");
    drop(leader);
    assert!(!exists(pids[0]), "ended and reaped");
    until_gone(pids[1]);
}

#[tokio::test]
async fn a_supplier_reaped_by_someone_else_is_left_alone() {
    let (leader, pids) = leader("echo $$");
    let mut status = 0;
    // SAFETY: `status` is a valid place to write. This takes the reap the supervisor would have made.
    assert_eq!(unsafe { libc::waitpid(pids[0], &mut status, 0) }, pids[0]);
    let group = leader.id();
    let (ended, leader) = at_once(move || (group.leader_ended(), leader));
    assert!(!ended, "no longer this process's child");
    let child = supervise(leader, Pipes { stdin: None, stdout: None, stderr: None }).unwrap();
    let exit = tokio::time::timeout(Duration::from_secs(5), child.stop_handle().exited()).await.expect("ended in time");
    assert_eq!(exit, Exit::default(), "nothing is known of how it ended");
}

/// A signal that interrupts the supervisor's wait does not end it: the wait
/// is made again, and still tells the supplier's end.
#[test]
fn a_wait_a_signal_interrupts_is_made_again() {
    extern "C" fn noted(_: libc::c_int) {}
    // SAFETY: the handler does nothing, and without `SA_RESTART` it makes a blocked call return `EINTR`.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = noted as *const () as usize;
        assert_eq!(libc::sigaction(libc::SIGUSR1, &action, std::ptr::null_mut()), 0);
    }
    let (mut leader, _) = leader("echo $$; exec sleep 30");
    let group = leader.id();
    let (thread, waiting) = std::sync::mpsc::channel();
    let waited = std::thread::spawn(move || {
        // SAFETY: `pthread_self` only reads the calling thread's identity.
        thread.send(unsafe { libc::pthread_self() } as usize).unwrap();
        group.leader_ended()
    });
    let waiting = waiting.recv().unwrap();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(10));
        // SAFETY: the thread is still running (it is joined below), so its identity is valid.
        unsafe { libc::pthread_kill(waiting as libc::pthread_t, libc::SIGUSR1) };
    }
    assert!(!waited.is_finished(), "interrupted, and still waiting for the supplier to end");
    group.end();
    assert!(waited.join().unwrap(), "and its end is still told");
    assert!(leader.end_group());
    leader.reap();
}

/// A group is signalled only while its leader is this process's child,
/// running or ended and unreaped. Once other code has reaped the leader, the
/// group's id is no longer its own: a member it left is not signalled, by a
/// Stop or by the supervisor's own ending of the group.
#[test]
fn a_group_whose_leader_someone_else_reaped_is_not_signalled() {
    let (mut leader, pids) = leader("sleep 30 >/dev/null 2>&1 & echo $$ $!; read line");
    let group = leader.id();
    assert!(group.owned(), "running, and this process's child");
    drop(leader.child.stdin.take());
    assert!(leader.wait_unreaped(), "ended on its own, and unreaped");
    assert!(group.owned(), "still its own while it is unreaped");
    let mut status = 0;
    // SAFETY: `status` is a valid place to write. This takes the reap the supervisor would have made.
    assert_eq!(unsafe { libc::waitpid(pids[0], &mut status, 0) }, pids[0]);
    let (owned, mut leader) = at_once(move || (group.owned(), leader));
    assert!(!owned, "reaped by other code: no longer its own");
    assert!(!group.kill(), "so a Stop signals nothing");
    assert!(!leader.end_group(), "nor does the supervisor's ending of the group");
    std::thread::sleep(Duration::from_millis(200));
    assert!(exists(pids[1]), "the member it left was sent no signal");
    drop(leader);
    assert!(exists(pids[1]), "nor when the leader is let go of");
    // SAFETY: a signal to the one process this test started and still knows to be its own.
    unsafe { libc::kill(pids[1], libc::SIGKILL) };
    until_gone(pids[1]);
}

/// A supplier never handed to a supervisor, which other code has reaped, is
/// let go of as it is: dropped while it is still taken for this process's
/// own, it sends the group it left no signal, and waits on nothing.
#[test]
fn a_supplier_someone_else_reaped_is_dropped_without_a_signal() {
    let (mut leader, pids) = leader("sleep 30 >/dev/null 2>&1 & echo $$ $!; read line");
    drop(leader.child.stdin.take());
    let mut status = 0;
    // SAFETY: `status` is a valid place to write. This takes the reap the drop would have made.
    assert_eq!(unsafe { libc::waitpid(pids[0], &mut status, 0) }, pids[0]);
    assert!(leader.held, "nothing has told it that it is no longer its own");
    at_once(move || drop(leader));
    std::thread::sleep(Duration::from_millis(200));
    assert!(exists(pids[1]), "the member it left was sent no signal");
    // SAFETY: a signal to the one process this test started and still knows to be its own.
    unsafe { libc::kill(pids[1], libc::SIGKILL) };
    until_gone(pids[1]);
}

#[test]
fn a_descriptor_is_kept_across_exec_only_once_asked() {
    let file = File::open("/bin/sh").unwrap();
    let close_on_exec = |file: &File| unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) } & libc::FD_CLOEXEC != 0;
    assert!(close_on_exec(&file));
    keep_across_exec(file.as_raw_fd()).unwrap();
    assert!(!close_on_exec(&file));
    keep_across_exec(file.as_raw_fd()).expect("and again, with nothing to clear");
    assert!(keep_across_exec(-1).is_err());
}

#[test]
fn the_group_is_ended_again_until_no_member_is_alive() {
    let ends = Cell::new(0);
    let end = || {
        ends.set(ends.get() + 1);
        true
    };
    assert!(end_until(end, || ends.get() < 4, Duration::from_secs(5)));
    assert_eq!(ends.get(), 4, "once, and again for each time a member was still alive");

    ends.set(0);
    assert!(end_until(end, || false, Duration::from_secs(5)));
    assert_eq!(ends.get(), 1, "once when none is alive after it");

    ends.set(0);
    let started = Instant::now();
    assert!(end_until(end, || true, Duration::from_millis(50)));
    assert!(ends.get() > 1, "again while one is alive");
    assert!(started.elapsed() >= Duration::from_millis(50), "until the limit");
    assert!(started.elapsed() < Duration::from_secs(2), "and no longer");

    ends.set(0);
    assert!(end_until(end, || true, Duration::ZERO));
    assert_eq!(ends.get(), 1, "once even with no time left");

    ends.set(0);
    let its_own_twice = || {
        ends.set(ends.get() + 1);
        ends.get() < 3
    };
    assert!(!end_until(its_own_twice, || true, Duration::from_secs(5)), "no longer its own to end");
    assert_eq!(ends.get(), 3, "and not tried again");
    assert!(!end_until(|| false, || unreachable!("nothing was ended, so nothing is asked"), Duration::from_secs(5)));
}

#[test]
fn a_process_table_line_is_a_live_member_only_in_its_group_and_not_ended() {
    assert!(is_live_member("71 (sleep) S 70 70 70 0 -1", 70));
    assert!(is_live_member("71 (a) b) c) R 70 70 70 0", 70), "a name may hold spaces and brackets");
    assert!(!is_live_member("71 (sleep) S 70 69 70 0", 70), "another group");
    assert!(!is_live_member("70 (sh) Z 1 70 70 0", 70), "ended and unreaped");
    assert!(!is_live_member("70 (sh) X 1 70 70 0", 70), "ended");
    assert!(!is_live_member("70 sh S 1 70 70 0", 70), "not a process table line");
    assert!(!is_live_member("70 (sh) S 1", 70), "cut short");
}
