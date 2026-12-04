//! Windows: open with `FILE_SHARE_READ` only, launch the final path, and hand
//! a lease to a suspended child inside a job that ends it if the parent dies
//! before the child is resumed (`docs/embedding.md`, Step 3).

use super::*;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_NO_MORE_FILES, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_GUID};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, GetCurrentProcess, GetProcessIdOfThread, OpenThread, ResumeThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
    WaitForSingleObject,
};

/// How long a child that failed its handoff is waited for once ended.
const END_WAIT_MS: u32 = 5000;

/// Shared for reading only: while the handle is held, no one can open the file
/// to write, rename or delete it.
pub fn open(path: &Path) -> Result<File, AnchorError> {
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).map_err(|_| match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => AnchorError::NotRegularFile,
        _ => AnchorError::Unreadable,
    })
}

/// The final path in the volume GUID namespace, resolved once, so a drive
/// letter mapped again later changes nothing.
pub fn final_path(file: &File) -> Result<PathBuf, AnchorError> {
    let handle = file.as_raw_handle() as HANDLE;
    let mut buf = vec![0u16; 512];
    loop {
        let n = unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, FILE_NAME_NORMALIZED | VOLUME_NAME_GUID) } as usize;
        if n == 0 {
            return Err(AnchorError::Unsupported);
        }
        if n < buf.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buf[..n])));
        }
        buf.resize(n + 1, 0);
    }
}

/// The final path, only when it names an `.exe`: Rust's process creation
/// completes a name without one and runs a batch file through `cmd.exe`,
/// either of which would run something other than the anchored file.
pub fn program(anchor: &Anchor) -> Result<PathBuf, AnchorError> {
    if !names_an_exe(&anchor.final_path) {
        return Err(AnchorError::Unsupported);
    }
    Ok(anchor.final_path.clone())
}

/// Nothing is made inheritable. With a lease, the child is created
/// suspended and placed in a job that ends every process in it when its last
/// handle closes, so a parent that dies at any moment before the child runs
/// (between the copy of the lease and the resume too) takes the child, and
/// with it the lease, down with it. A copy of the lease handle is then placed
/// in the child alone, its threads are resumed, and only then is the job's
/// kill-on-close cleared before the job handle is closed: the running child
/// keeps its lease until it exits.
///
/// A failure before the first thread is resumed (the job, the lease's copy,
/// or listing, opening and checking the threads) ends the child before any of
/// its code runs. Once one thread is resumed, a failure (resuming a later
/// thread, or clearing kill-on-close) ends a child that may already have begun
/// to run. Either way `start_kill` is called and its job closed with
/// kill-on-close still set, then it is waited for up to `END_WAIT_MS`
/// (`Spawn`); if that wait times out, its end has been requested both ways
/// but neither its exit nor the lease's release is confirmed on return.
pub fn spawn(mut command: Command, lease: Option<&File>) -> Result<Child, AnchorError> {
    let Some(lease) = lease else {
        return command.spawn().map_err(|e| AnchorError::Spawn(e.kind()));
    };
    let job = Job::new().map_err(AnchorError::Spawn)?;
    command.creation_flags(CREATE_SUSPENDED);
    let mut child = command.spawn().map_err(|e| AnchorError::Spawn(e.kind()))?;
    let handed = job.assign(&child).and_then(|()| hand_over(&child, lease)).and_then(|()| resume(&child)).and_then(|()| job.release());
    match handed {
        Ok(()) => {
            // Kill-on-close is cleared: closing the job leaves the child running.
            drop(job);
            Ok(child)
        }
        Err(kind) => {
            end(&mut child, job);
            Err(AnchorError::Spawn(kind))
        }
    }
}

/// Ends a child that failed its handoff: `start_kill` called, its job closed
/// with kill-on-close still set (which ends it too, once assigned), and waited
/// for up to `END_WAIT_MS` unless neither could end it. A wait that times out
/// leaves its exit unconfirmed.
fn end(child: &mut Child, job: Job) {
    let terminated = child.start_kill().is_ok();
    let closed = job.close().is_ok();
    if (terminated || closed)
        && let Some(process) = child.raw_handle()
    {
        unsafe { WaitForSingleObject(process as HANDLE, END_WAIT_MS) };
    }
}

fn last_error() -> std::io::ErrorKind {
    std::io::Error::last_os_error().kind()
}

/// An anonymous job whose processes end when its last handle closes, until
/// [`Job::release`] clears that.
struct Job(HANDLE);

impl Job {
    fn new() -> Result<Job, std::io::ErrorKind> {
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(last_error());
        }
        let job = Job(handle);
        job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        Ok(job)
    }

    fn limit(&self, flags: u32) -> Result<(), std::io::ErrorKind> {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = flags;
        let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        let ok = unsafe { SetInformationJobObject(self.0, JobObjectExtendedLimitInformation, std::ptr::from_ref(&info).cast(), size) };
        if ok == 0 { Err(last_error()) } else { Ok(()) }
    }

    fn assign(&self, child: &Child) -> Result<(), std::io::ErrorKind> {
        let process = child.raw_handle().ok_or(std::io::ErrorKind::Other)? as HANDLE;
        if unsafe { AssignProcessToJobObject(self.0, process) } == 0 { Err(last_error()) } else { Ok(()) }
    }

    /// Clears kill-on-close, so closing the job leaves the running child alone.
    fn release(&self) -> Result<(), std::io::ErrorKind> {
        self.limit(0)
    }

    fn close(self) -> Result<(), std::io::ErrorKind> {
        let handle = self.0;
        std::mem::forget(self);
        if unsafe { CloseHandle(handle) } == 0 { Err(last_error()) } else { Ok(()) }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Duplicates the lease handle into the (suspended) child, not inheritable.
fn hand_over(child: &Child, lease: &File) -> Result<(), std::io::ErrorKind> {
    let process = child.raw_handle().ok_or(std::io::ErrorKind::Other)? as HANDLE;
    let mut copy: HANDLE = std::ptr::null_mut();
    let me = unsafe { GetCurrentProcess() };
    let ok = unsafe { DuplicateHandle(me, lease.as_raw_handle() as HANDLE, process, &mut copy, 0, 0, DUPLICATE_SAME_ACCESS) };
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
    let pid = child.id().ok_or(std::io::ErrorKind::Other)?;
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
