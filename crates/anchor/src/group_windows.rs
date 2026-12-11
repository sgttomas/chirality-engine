//! Process groups on Windows: a supplier starts suspended inside a job of its
//! own, which the supervisor holds. Every process the supplier starts joins
//! that job, ending the job ends them all, and Windows ends it too if this
//! process dies (`docs/embedding.md`, Verified launch).

use std::fs::File;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_NO_MORE_FILES, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, GetCurrentProcess, GetProcessIdOfThread, OpenThread, ResumeThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
    WaitForSingleObject,
};

use crate::probe::AnchorError;
use crate::supervisor::{self, Exit};

/// How long a child that failed its handoff is waited for once ended.
const END_WAIT_MS: u32 = 5000;
/// The exit code of a process ended with its job.
const ENDED: u32 = 1;

/// Starts `command` in a job of its own. Nothing is made inheritable. The
/// child is created suspended and placed in a job that ends every process in
/// it when its last handle closes, so a parent that dies at any moment (before
/// the child runs too) takes the child, and with it any lease, down with it. A
/// copy of the lease handle is then placed in the child alone, and only then
/// are its threads resumed. The job stays, held by the supplier's supervisor.
///
/// A failure before the first thread is resumed (the job, the lease's copy,
/// or listing, opening and checking the threads) ends the child before any of
/// its code runs. Once one thread is resumed, a failure (resuming a later
/// thread) ends a child that may already have begun to run. Either way it is
/// terminated and its job closed, then it is waited for up to `END_WAIT_MS`
/// (`Spawn`); if that wait times out, its end has been requested both ways
/// but neither its exit nor the lease's release is confirmed on return.
pub(crate) fn spawn(mut command: Command, lease: Option<&File>) -> Result<Leader, AnchorError> {
    let job = Job::new().map_err(AnchorError::Spawn)?;
    command.creation_flags(CREATE_SUSPENDED);
    let mut child = command.spawn().map_err(|e| AnchorError::Spawn(e.kind()))?;
    let handed = job.assign(&child).and_then(|()| lease.map_or(Ok(()), |lease| hand_over(&child, lease))).and_then(|()| resume(&child));
    match handed {
        Ok(()) => Ok(Leader { child, job: Arc::new(job) }),
        Err(kind) => {
            end(&mut child, job);
            Err(AnchorError::Spawn(kind))
        }
    }
}

/// Ends a child that failed its handoff: terminated, its job closed (which
/// ends it too, once assigned), and waited for up to `END_WAIT_MS` unless
/// neither could end it. A wait that times out leaves its exit unconfirmed.
fn end(child: &mut Child, job: Job) {
    let terminated = child.kill().is_ok();
    let closed = job.close().is_ok();
    if terminated || closed {
        unsafe { WaitForSingleObject(child.as_raw_handle() as HANDLE, END_WAIT_MS) };
    }
}

/// The supplier and the job it started in. Its process handle keeps its id
/// its own until this is dropped, which is all that reaping means here; and
/// dropping it closes the job, so nothing in the job outlives it.
pub(crate) struct Leader {
    child: Child,
    job: Arc<Job>,
}

impl Leader {
    pub(crate) fn pipes(&mut self) -> (Option<ChildStdin>, Option<ChildStdout>, Option<ChildStderr>) {
        (self.child.stdin.take(), self.child.stdout.take(), self.child.stderr.take())
    }
}

impl supervisor::Leader for Leader {
    fn group(&self) -> Box<dyn supervisor::Group> {
        Box::new(self.job.clone())
    }

    fn wait_unreaped(&mut self) -> bool {
        self.child.wait().is_ok()
    }

    fn end_group(&mut self) -> bool {
        self.job.terminate();
        true
    }

    fn reap(&mut self) -> Exit {
        Exit { code: self.child.wait().ok().and_then(|status| status.code()) }
    }
}

impl supervisor::Group for Arc<Job> {
    fn end(&self) {
        self.terminate();
    }
}

fn last_error() -> std::io::ErrorKind {
    std::io::Error::last_os_error().kind()
}

/// An anonymous job whose processes end when its last handle closes. That
/// handle is this one alone, and null once it has been closed.
struct Job(Mutex<HANDLE>);

// SAFETY: a job handle names a kernel object, and may be used from any thread.
unsafe impl Send for Job {}
// SAFETY: as above; every use is one system call on the handle.
unsafe impl Sync for Job {}

impl Job {
    fn new() -> Result<Job, std::io::ErrorKind> {
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(last_error());
        }
        let job = Job(Mutex::new(handle));
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        let ok = unsafe { SetInformationJobObject(handle, JobObjectExtendedLimitInformation, std::ptr::from_ref(&info).cast(), size) };
        if ok == 0 { Err(last_error()) } else { Ok(job) }
    }

    fn assign(&self, child: &Child) -> Result<(), std::io::ErrorKind> {
        let handle = self.0.lock().unwrap();
        if unsafe { AssignProcessToJobObject(*handle, child.as_raw_handle() as HANDLE) } == 0 { Err(last_error()) } else { Ok(()) }
    }

    /// Ends every process in the job: terminated or, where Windows refuses
    /// that, by closing the job, which ends them as its last handle goes.
    fn terminate(&self) {
        let terminated = {
            let handle = self.0.lock().unwrap();
            // SAFETY: under this lock the handle is null or this job's own, still open.
            !handle.is_null() && unsafe { TerminateJobObject(*handle, ENDED) } != 0
        };
        if !terminated {
            let _ = self.close();
        }
    }

    /// Closes the job, which ends every process still in it; nothing once it is closed.
    fn close(&self) -> Result<(), std::io::ErrorKind> {
        let open = std::mem::replace(&mut *self.0.lock().unwrap(), std::ptr::null_mut());
        // SAFETY: `open` was this job's open handle, taken under its lock, so it is closed here alone.
        if open.is_null() || unsafe { CloseHandle(open) } != 0 { Ok(()) } else { Err(last_error()) }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Duplicates the lease handle into the (suspended) child, not inheritable.
fn hand_over(child: &Child, lease: &File) -> Result<(), std::io::ErrorKind> {
    let mut copy: HANDLE = std::ptr::null_mut();
    let me = unsafe { GetCurrentProcess() };
    let ok = unsafe { DuplicateHandle(me, lease.as_raw_handle() as HANDLE, child.as_raw_handle() as HANDLE, &mut copy, 0, 0, DUPLICATE_SAME_ACCESS) };
    if ok == 0 { Err(last_error()) } else { Ok(()) }
}

/// Resumes each thread of the child, found by its process id, until it runs:
/// `ResumeThread` returns the count before it, so a thread is running only
/// once that count is 0 or 1. Every thread is listed (the snapshot closed),
/// opened, and checked to belong to the child before the first is resumed.
/// Until then the child is wholly suspended and its process handle held, so
/// no listed thread exits on its own; once open and checked, a handle names
/// that thread alone, and its id cannot be reused while it is held. A walk that ends on anything but its last entry,
/// no thread found, or a thread not opened or not the child's fails with none
/// of the child's code run.
fn resume(child: &Child) -> Result<(), std::io::ErrorKind> {
    let pid = child.id();
    let ids = threads_of(pid)?;
    if ids.is_empty() {
        return Err(std::io::ErrorKind::NotFound);
    }
    let threads = ids.into_iter().map(|id| open_thread(id, pid)).collect::<Result<Vec<_>, _>>()?;
    threads.iter().try_for_each(|thread| resume_thread(thread.as_raw_handle() as HANDLE))
}

/// Opens thread `id` to resume it (with limited query access too), only if
/// `GetProcessIdOfThread` says it belongs to process `pid`.
fn open_thread(id: u32, pid: u32) -> Result<OwnedHandle, std::io::ErrorKind> {
    let raw = unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION, 0, id) };
    if raw.is_null() {
        return Err(last_error());
    }
    // SAFETY: `raw` is an open thread handle that nothing else owns.
    let thread = unsafe { OwnedHandle::from_raw_handle(raw) };
    match unsafe { GetProcessIdOfThread(raw) } {
        0 => Err(last_error()),
        owner if owner == pid => Ok(thread),
        _ => Err(std::io::ErrorKind::InvalidData),
    }
}

/// The ids of every thread of process `pid`, from one complete snapshot walk.
fn threads_of(pid: u32) -> Result<Vec<u32>, std::io::ErrorKind> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(last_error());
    }
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
    let mut threads = Vec::new();
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            threads.push(entry.th32ThreadID);
        }
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    let ended = walk_ended();
    unsafe { CloseHandle(snapshot) };
    ended.map(|()| threads)
}

/// Resumes one thread until its suspend count reaches 0.
fn resume_thread(thread: HANDLE) -> Result<(), std::io::ErrorKind> {
    loop {
        match unsafe { ResumeThread(thread) } {
            u32::MAX => return Err(last_error()),
            0 | 1 => return Ok(()),
            _ => {}
        }
    }
}

/// The snapshot's walk ended on its last entry, not on an error.
fn walk_ended() -> Result<(), std::io::ErrorKind> {
    let code = unsafe { GetLastError() };
    if code == ERROR_NO_MORE_FILES { Ok(()) } else { Err(std::io::Error::from_raw_os_error(code as i32).kind()) }
}
