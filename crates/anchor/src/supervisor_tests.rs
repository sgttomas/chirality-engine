//! The supervisor against real processes: `/bin/sh` stands in for a supplier
//! and starts a grandchild, and the process table (`ps`) says what is left.

use super::*;
use crate::probe::{Anchor, Pipe, SpawnSpec};
use std::ffi::OsStr;
use std::io::BufRead;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

const SOON: Duration = Duration::from_secs(5);
/// Starts a grandchild that outlives the test unless it is ended, and says both pids.
const GRANDCHILD: &str = "sleep 30 >/dev/null 2>&1 & echo $$ $!";

/// The process table's word on `pid`: its state (`Z` once it has ended and is
/// unreaped), or `None` when there is no such process.
fn state(pid: i32) -> Option<String> {
    let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    let state = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!state.is_empty()).then_some(state)
}

/// Whether a process table state is of a process that has ended: unreaped
/// (`Z`), or one the kernel is still taking down (`E` among its flags).
fn ended(state: &str) -> bool {
    state.starts_with('Z') || state[1..].contains('E')
}

fn running(pid: i32) -> bool {
    state(pid).is_some_and(|state| !ended(&state))
}

fn group_of(pid: i32) -> Option<i32> {
    let out = std::process::Command::new("ps").args(["-o", "pgid=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn pids(line: &str) -> (i32, i32) {
    let mut pids = line.split_whitespace().map(|pid| pid.parse().unwrap());
    (pids.next().unwrap(), pids.next().unwrap())
}

/// The stand-in launched through the anchor: its child, its pid and its grandchild's.
async fn stand_in(script: &str) -> (SupervisedChild, i32, i32) {
    let anchor = Anchor::open(Path::new("/bin/sh"), None).unwrap();
    let args = [OsStr::new("-c"), OsStr::new(script)];
    let mut child = anchor.spawn(&SpawnSpec { args: &args, stdin: Pipe::Piped, stdout: Pipe::Piped, ..SpawnSpec::default() }).unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).await.unwrap();
    let (leader, grandchild) = pids(&line);
    assert_eq!(group_of(leader), Some(leader), "the supplier leads a group of its own");
    assert_eq!(group_of(grandchild), Some(leader), "its grandchild is in that group");
    assert_ne!(group_of(std::process::id() as i32), Some(leader), "which is not this process's");
    assert!(running(grandchild));
    (child, leader, grandchild)
}

async fn gone(pid: i32) {
    let deadline = std::time::Instant::now() + SOON;
    while state(pid).is_some() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(state(pid), None, "process {pid} is gone");
}

#[tokio::test]
async fn a_stop_ends_the_supplier_and_its_grandchild() {
    let (child, leader, grandchild) = stand_in(&format!("{GRANDCHILD}; exec sleep 30")).await;
    let supplier = child.stop_handle();
    assert_eq!(supplier.exit(), None, "running until it is stopped");
    assert!(format!("{child:?}").contains("exit: None"));
    supplier.stop();
    let exit = tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    assert_eq!(exit, Exit { code: None }, "ended by the stop's signal");
    assert!(!exit.success());
    assert_eq!(supplier.exit(), Some(exit));
    assert!(!running(grandchild), "no grandchild is left running");
    assert_eq!(state(leader), None, "the supplier is reaped");
    supplier.stop();
    gone(grandchild).await;
}

#[tokio::test]
async fn a_supplier_that_ends_on_its_own_takes_its_grandchild_with_it() {
    let (mut child, leader, grandchild) = stand_in(&format!("{GRANDCHILD}; read line; exit 3")).await;
    let supplier = child.stop_handle();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(supplier.exit(), None, "running until its input ends");
    drop(child.stdin.take());
    let exit = tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    assert_eq!(exit, Exit { code: Some(3) }, "its own exit code");
    assert!(!running(grandchild), "no grandchild is left running");
    assert_eq!(state(leader), None, "the supplier is reaped");
    gone(grandchild).await;
}

#[tokio::test]
async fn dropping_every_handle_stops_the_supplier() {
    let (child, leader, grandchild) = stand_in(&format!("{GRANDCHILD}; exec sleep 30")).await;
    let supplier = child.stop_handle();
    let exited = supplier.exited();
    drop(child);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(running(leader), "one handle is left");
    drop(supplier);
    tokio::time::timeout(SOON, exited).await.expect("waiting for its end does not keep it running");
    assert!(!running(grandchild));
    assert_eq!(state(leader), None);
}

/// What the process table said of a supplier and its grandchild at the moment
/// the supervisor reaped the supplier.
#[derive(Default)]
struct AtReap {
    leader: Option<String>,
    grandchild: Option<String>,
}

/// A real supplier whose reaping is watched.
struct Watched {
    leader: group::Leader,
    pids: (i32, i32),
    seen: Arc<Mutex<Option<AtReap>>>,
}

impl Leader for Watched {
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
        *self.seen.lock().unwrap() = Some(AtReap { leader: state(self.pids.0), grandchild: state(self.pids.1) });
        self.leader.reap()
    }
}

/// The stand-in under the supervisor, with what the process table held when it was reaped.
struct Supervised {
    child: SupervisedChild,
    stdin: Option<std::process::ChildStdin>,
    seen: Arc<Mutex<Option<AtReap>>>,
    leader: i32,
    grandchild: i32,
}

fn watched(script: &str) -> Supervised {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut leader = group::spawn(command, None).unwrap();
    let (stdin, stdout, _) = leader.pipes();
    let mut line = String::new();
    std::io::BufReader::new(stdout.unwrap()).read_line(&mut line).unwrap();
    let pids = pids(&line);
    assert_eq!(group_of(pids.1), Some(pids.0), "the grandchild is in the supplier's group");
    assert!(running(pids.1));
    let seen = Arc::<Mutex<Option<AtReap>>>::default();
    let child = supervise(Watched { leader, pids, seen: seen.clone() }, Pipes { stdin: None, stdout: None, stderr: None }).unwrap();
    Supervised { child, stdin, seen, leader: pids.0, grandchild: pids.1 }
}

/// The group had ended, and the supplier was still unreaped, when the supervisor reaped it.
fn ended_before_the_reap(seen: &Mutex<Option<AtReap>>) {
    let at_reap = seen.lock().unwrap().take().expect("the supervisor reaped the supplier");
    assert!(at_reap.leader.as_deref().is_some_and(|state| state.starts_with('Z')), "the supplier was unreaped until then: {:?}", at_reap.leader);
    assert!(at_reap.grandchild.as_deref().is_none_or(ended), "its grandchild had already ended: {:?}", at_reap.grandchild);
}

#[tokio::test]
async fn on_a_stop_the_group_is_ended_before_the_supplier_is_reaped() {
    let stand_in = watched(&format!("{GRANDCHILD}; exec sleep 30"));
    let supplier = stand_in.child.stop_handle();
    supplier.stop();
    tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    ended_before_the_reap(&stand_in.seen);
    assert_eq!(state(stand_in.leader), None, "reaped");
    assert!(!running(stand_in.grandchild));
}

#[tokio::test]
async fn when_the_supplier_ends_on_its_own_the_group_is_ended_before_it_is_reaped() {
    let mut stand_in = watched(&format!("{GRANDCHILD}; read line; exit 3"));
    let supplier = stand_in.child.stop_handle();
    drop(stand_in.stdin.take());
    let exit = tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    assert_eq!(exit.code, Some(3));
    ended_before_the_reap(&stand_in.seen);
    assert_eq!(state(stand_in.leader), None, "reaped");
    assert!(!running(stand_in.grandchild));
}

/// A real supplier whose supervisor is kept from noticing anything of it
/// until the test says, and which says when the supervisor lets go of it.
struct Unnoticed {
    leader: group::Leader,
    notice: std::sync::mpsc::Receiver<()>,
    let_go: Arc<std::sync::atomic::AtomicBool>,
}

impl Leader for Unnoticed {
    fn group(&self) -> Box<dyn Group> {
        self.leader.group()
    }
    fn wait_unreaped(&mut self) -> bool {
        let _ = self.notice.recv();
        self.leader.wait_unreaped()
    }
    fn end_group(&mut self) -> bool {
        self.leader.end_group()
    }
    fn reap(&mut self) -> Exit {
        self.leader.reap()
    }
}

/// Letting go takes a moment, so an end told before it is seen to be.
impl Drop for Unnoticed {
    fn drop(&mut self) {
        std::thread::sleep(Duration::from_millis(200));
        self.let_go.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The stand-in under a supervisor that notices nothing until told to: its
/// handle, its input, its pid and its grandchild's, the telling, and whether
/// the supervisor has let go of it.
fn unnoticed(script: &str) -> (SupervisedChild, std::process::ChildStdin, (i32, i32), std::sync::mpsc::Sender<()>, Arc<std::sync::atomic::AtomicBool>) {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut leader = group::spawn(command, None).unwrap();
    let (stdin, stdout, _) = leader.pipes();
    let mut line = String::new();
    std::io::BufReader::new(stdout.unwrap()).read_line(&mut line).unwrap();
    let (notice, held_back) = std::sync::mpsc::channel();
    let let_go = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let child = supervise(Unnoticed { leader, notice: held_back, let_go: let_go.clone() }, Pipes { stdin: None, stdout: None, stderr: None }).unwrap();
    (child, stdin.unwrap(), pids(&line), notice, let_go)
}

/// Other code in the process reaps the supplier, and a Stop comes before its
/// supervisor has noticed. The group's id is no longer the supplier's own, so
/// nothing is signalled: the member it left goes on running.
#[tokio::test]
async fn a_stop_after_other_code_reaped_the_supplier_signals_nothing() {
    let (child, stdin, (leader, grandchild), notice, _) = unnoticed(&format!("{GRANDCHILD}; read line"));
    let supplier = child.stop_handle();
    drop(stdin);
    let mut status = 0;
    // SAFETY: `status` is a valid place to write. This takes the reap the supervisor would have made.
    assert_eq!(unsafe { libc::waitpid(leader, &mut status, 0) }, leader);
    // Asked on a thread of its own, so a Stop that never returns fails here rather than holding the test.
    let asked = std::thread::spawn({
        let supplier = supplier.clone();
        move || supplier.stop()
    });
    let deadline = std::time::Instant::now() + SOON;
    while !asked.is_finished() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(asked.is_finished(), "the Stop returned at once");
    drop(child);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(running(grandchild), "the Stop sent its group no signal");
    notice.send(()).unwrap();
    let exit = tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    assert_eq!(exit, Exit::default(), "nothing is known of how it ended");
    drop(supplier);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(running(grandchild), "nor did its supervisor, or the last handle dropped");
    // SAFETY: a signal to the one process this test started and still knows to be its own.
    unsafe { libc::kill(grandchild, libc::SIGKILL) };
    gone(grandchild).await;
}

/// The supplier's end is told only once its supervisor has reaped it and let
/// go of all it held of it.
#[tokio::test]
async fn a_supplier_s_end_is_told_only_once_its_supervisor_has_let_go_of_it() {
    let (child, stdin, (leader, grandchild), notice, let_go) = unnoticed(&format!("{GRANDCHILD}; read line; exit 3"));
    let supplier = child.stop_handle();
    drop(stdin);
    notice.send(()).unwrap();
    let exit = tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    assert!(let_go.load(std::sync::atomic::Ordering::SeqCst), "let go of before its end was told");
    assert_eq!(exit, Exit { code: Some(3) });
    assert_eq!(state(leader), None, "reaped");
    assert!(!running(grandchild));
}

#[tokio::test]
async fn what_cannot_be_started_is_a_typed_error() {
    let missing = launch(Command::new("/nonexistent/supplier"), None, Arc::new(File::open("/bin/sh").unwrap())).unwrap_err();
    assert_eq!(missing, AnchorError::Spawn(std::io::ErrorKind::NotFound));
}
