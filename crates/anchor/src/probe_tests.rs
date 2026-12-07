//! The anchor against real executables: `/bin/sh` everywhere, and on macOS
//! scripts and compiled helpers, which Darwin runs through `/.vol` too.
#![cfg(unix)]

use super::*;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncBufReadExt, BufReader};

const SOON: Duration = Duration::from_secs(5);

/// The supplier's end, which a test waits for only so long.
async fn ended(child: &SupervisedChild) -> crate::Exit {
    tokio::time::timeout(SOON, child.stop_handle().exited()).await.expect("ended in time")
}

/// What a probe gives, which a test waits for only so long.
async fn soon<T>(probing: impl Future<Output = T>) -> T {
    tokio::time::timeout(SOON, probing).await.expect("probed in time")
}

async fn version(anchor: &Anchor, args: &[&OsStr]) -> Result<String, AnchorError> {
    soon(anchor.version(args)).await
}

/// What a supplier wrote to its output, read once it has ended.
async fn output(mut child: SupervisedChild) -> String {
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).await.unwrap();
    ended(&child).await;
    out.trim().to_string()
}

static N: AtomicUsize = AtomicUsize::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let dir = std::env::temp_dir().join(format!("chirality-probe-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir.canonicalize().unwrap())
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sh() -> PathBuf {
    PathBuf::from("/bin/sh")
}

fn os(args: &[&'static str]) -> Vec<&'static OsStr> {
    args.iter().map(|a| OsStr::new(*a)).collect()
}

fn sha256_of(path: &Path) -> [u8; 32] {
    Sha256::digest(std::fs::read(path).unwrap()).into()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "only the macOS tests call it"))]
fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn a_real_executable_is_hashed_probed_and_launched_from_the_open_file() {
    let anchor = Anchor::open(&sh(), None).unwrap();
    assert_eq!(anchor.sha256(), sha256_of(&sh()));
    assert_eq!(version(&anchor, &os(&["-c", "echo '  1.2.3  '"])).await.unwrap(), "1.2.3");
    let child = anchor.spawn(&SpawnSpec { args: &os(&["-c", "echo launched"]), stdout: Pipe::Piped, ..SpawnSpec::default() }).unwrap();
    assert_eq!(output(child).await, "launched");

    let probed = soon(probe(&sh(), Some(&sha256_of(&sh())), &os(&["-c", "printf 'v%0300d' 0"]))).await.unwrap();
    assert_eq!(probed.version.len(), 256, "kept to 256 bytes");
    assert_eq!(probed.path, sh());
    assert_eq!(probed.sha256, sha256_of(&sh()));
}

#[tokio::test]
async fn the_environment_and_folder_are_the_spec_s() {
    let dir = Scratch::new();
    let anchor = Anchor::open(&sh(), None).unwrap();
    let env = [(OsStr::new("CHIRALITY_PROBE"), Some(OsStr::new("set"))), (OsStr::new("HOME"), None)];
    let child = anchor
        .spawn(&SpawnSpec { args: &os(&["-c", "echo \"$CHIRALITY_PROBE:${HOME-unset}:$(pwd -P)\""]), env: &env, current_dir: Some(&dir.0), stdout: Pipe::Piped, ..SpawnSpec::default() })
        .unwrap();
    assert_eq!(output(child).await, format!("set:unset:{}", dir.0.display()));
}

#[tokio::test]
async fn a_digest_mismatch_never_runs_the_file() {
    let dir = Scratch::new();
    let marker = dir.path("ran");
    let exe = dir.path("exe");
    std::fs::write(&exe, format!("#!/bin/sh\ntouch '{}'\necho 9.9.9\n", marker.display())).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut wrong = sha256_of(&exe);
    wrong[0] ^= 1;
    assert_eq!(Anchor::open(&exe, Some(&wrong)).unwrap_err(), AnchorError::DigestMismatch);
    assert_eq!(soon(probe(&exe, Some(&wrong), &os(&["--version"]))).await.unwrap_err(), AnchorError::DigestMismatch);
    assert!(!marker.exists(), "nothing ran");
}

#[tokio::test]
async fn only_a_regular_file_is_anchored() {
    let dir = Scratch::new();
    assert_eq!(Anchor::open(&dir.0, None).unwrap_err(), AnchorError::NotRegularFile);
    let fifo = dir.path("fifo");
    let c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    assert_eq!(Anchor::open(&fifo, None).unwrap_err(), AnchorError::NotRegularFile, "a FIFO is refused, not waited on");
    assert_eq!(Anchor::open(&dir.path("missing"), None).unwrap_err(), AnchorError::Unreadable);
}

#[tokio::test]
async fn a_symlink_is_followed_once_at_open() {
    let dir = Scratch::new();
    let link = dir.path("sh-link");
    std::os::unix::fs::symlink(sh(), &link).unwrap();
    let anchor = Anchor::open(&link, Some(&sha256_of(&sh()))).unwrap();
    assert_eq!(version(&anchor, &os(&["-c", "echo 4.5.6"])).await.unwrap(), "4.5.6");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_change_after_open_is_refused_at_launch() {
    let dir = Scratch::new();
    let exe = dir.path("exe");
    script(&exe, "echo 1.0.0");
    let anchor = Anchor::open(&exe, None).unwrap();
    std::fs::OpenOptions::new().append(true).open(&exe).unwrap();
    assert_eq!(version(&anchor, &os(&[])).await.unwrap(), "1.0.0", "an open for writing that writes nothing changes nothing");
    std::fs::write(&exe, "#!/bin/sh\necho 6.6.6\n").unwrap();
    assert_eq!(anchor.spawn(&SpawnSpec::default()).unwrap_err(), AnchorError::Changed);
    assert_eq!(version(&anchor, &os(&[])).await.unwrap_err(), AnchorError::Changed);

    let other = dir.path("other");
    script(&other, "echo 2.0.0");
    let anchor = Anchor::open(&other, None).unwrap();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(anchor.spawn(&SpawnSpec::default()).unwrap_err(), AnchorError::Changed, "a mode change is a change");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_version_probe_fails_on_a_bad_exit_no_output_or_too_long() {
    let dir = Scratch::new();
    let failing = dir.path("failing");
    script(&failing, "echo 1.0.0; exit 3");
    assert_eq!(version(&Anchor::open(&failing, None).unwrap(), &os(&[])).await.unwrap_err(), AnchorError::VersionFailed);
    let silent = dir.path("silent");
    script(&silent, "exit 0");
    assert_eq!(version(&Anchor::open(&silent, None).unwrap(), &os(&[])).await.unwrap_err(), AnchorError::VersionFailed);

    let pid_file = dir.path("pid");
    let slow = dir.path("slow");
    script(&slow, &format!("echo $$ > '{}'\nexec sleep 30", pid_file.display()));
    let started = std::time::Instant::now();
    let slow = Anchor::open(&slow, None).unwrap();
    let err = soon(slow.version_within(&os(&[]), None, Duration::from_millis(500), std::future::pending())).await.unwrap_err();
    assert_eq!(err, AnchorError::VersionTimedOut);
    assert!(started.elapsed() < Duration::from_secs(5));
    let pid: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "killed and reaped");
}

/// A probe stopped, or dropped, while its child runs: the child is killed and reaped.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_version_probe_stopped_or_dropped_ends_its_child() {
    let dir = Scratch::new();
    let pid_file = dir.path("pid");
    let slow = dir.path("slow");
    script(&slow, &format!("echo $$ > '{}'\nexec sleep 30", pid_file.display()));
    let anchor = Anchor::open(&slow, None).unwrap();
    let started = async {
        let deadline = std::time::Instant::now() + SOON;
        while std::fs::read_to_string(&pid_file).map_or(true, |p| p.trim().is_empty()) {
            assert!(std::time::Instant::now() < deadline, "the probe's child started");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        std::fs::read_to_string(&pid_file).unwrap().trim().parse::<i32>().unwrap()
    };
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let none = os(&[]);
    let probing = anchor.version_with(&none, None, async move {
        let _ = rx.await;
    });
    let (result, pid) = tokio::join!(soon(probing), async {
        let pid = started.await;
        tx.send(()).unwrap();
        pid
    });
    assert_eq!(result.unwrap_err(), AnchorError::VersionStopped);
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "killed and reaped before it returned");

    std::fs::remove_file(&pid_file).unwrap();
    let dropped = tokio::time::timeout(Duration::from_millis(300), anchor.version(&os(&[]))).await;
    assert!(dropped.is_err());
    let pid: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while unsafe { libc::kill(pid, 0) } == 0 && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "a dropped probe's child is killed and reaped");
}

/// Two tiny programs, compiled here when a C compiler is present; scripts otherwise.
#[cfg(target_os = "macos")]
fn helper(dir: &Scratch, name: &str, says: &str) -> PathBuf {
    let out = dir.path(name);
    let source = dir.path(&format!("{name}.c"));
    std::fs::write(&source, format!("#include <stdio.h>\nint main(void) {{ puts(\"{says}\"); return 0; }}\n")).unwrap();
    let compiled = std::process::Command::new("cc").arg("-o").arg(&out).arg(&source).status().is_ok_and(|s| s.success());
    if !compiled {
        script(&out, &format!("echo {says}"));
    }
    out
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_runs_the_anchored_inode_after_its_path_is_replaced() {
    let dir = Scratch::new();
    std::fs::create_dir_all(dir.path("v1")).unwrap();
    std::fs::create_dir_all(dir.path("v2")).unwrap();
    std::fs::rename(helper(&dir, "original", "original"), dir.path("v1/tool")).unwrap();
    std::fs::rename(helper(&dir, "replacement", "replacement"), dir.path("v2/tool")).unwrap();
    std::os::unix::fs::symlink(dir.path("v1"), dir.path("current")).unwrap();
    std::fs::create_dir_all(dir.path("bin")).unwrap();
    std::fs::copy(dir.path("v1/tool"), dir.path("bin/tool")).unwrap();
    let through_link = Anchor::open(&dir.path("current/tool"), None).unwrap();
    let in_folder = Anchor::open(&dir.path("bin/tool"), None).unwrap();

    // The link is pointed at another program, and the folder on the path renamed and replaced.
    std::fs::remove_file(dir.path("current")).unwrap();
    std::os::unix::fs::symlink(dir.path("v2"), dir.path("current")).unwrap();
    std::fs::rename(dir.path("bin"), dir.path("bin-old")).unwrap();
    std::fs::create_dir_all(dir.path("bin")).unwrap();
    std::fs::copy(dir.path("v2/tool"), dir.path("bin/tool")).unwrap();

    for anchor in [&through_link, &in_folder] {
        assert_eq!(version(anchor, &os(&[])).await.unwrap(), "original");
        let child = anchor.spawn(&SpawnSpec { stdout: Pipe::Piped, ..SpawnSpec::default() }).unwrap();
        assert_eq!(output(child).await, "original");
    }

    // Renaming the file itself changes its ctime: refused, and the replacement never runs.
    let anchor = Anchor::open(&dir.path("v1/tool"), None).unwrap();
    std::fs::rename(dir.path("v1/tool"), dir.path("moved-away")).unwrap();
    std::fs::copy(dir.path("v2/tool"), dir.path("v1/tool")).unwrap();
    assert_eq!(anchor.spawn(&SpawnSpec::default()).unwrap_err(), AnchorError::Changed);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn linux_refuses_a_script_before_any_process() {
    let dir = Scratch::new();
    let marker = dir.path("ran");
    let exe = dir.path("exe");
    std::fs::write(&exe, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let anchor = Anchor::open(&exe, None).unwrap();
    assert_eq!(anchor.spawn(&SpawnSpec::default()).unwrap_err(), AnchorError::Unsupported);
    assert!(!marker.exists());
}

/// The lease is the child's too: it has the locked descriptor open while the
/// parent's own keeps `CLOEXEC`, and with the parent's handle dropped the child
/// keeps the shared lock until it has ended.
#[tokio::test]
async fn the_child_inherits_the_lease_and_holds_it_until_it_exits() {
    use std::os::unix::io::AsRawFd;
    let dir = Scratch::new();
    let in_use = dir.path(".in-use");
    std::fs::write(&in_use, b"").unwrap();
    let lease = File::open(&in_use).unwrap();
    lease.lock_shared().unwrap();
    let anchor = Anchor::open(&sh(), None).unwrap();
    let holds = format!("if [ -e /dev/fd/{} ]; then echo held; else echo dropped; fi", lease.as_raw_fd());
    let stays = format!("{holds}; exec sleep 30");
    let args = [OsStr::new("-c"), OsStr::new(&stays)];
    let mut child = anchor.spawn(&SpawnSpec { args: &args, stdout: Pipe::Piped, lease: Some(&lease), ..SpawnSpec::default() }).unwrap();
    let mut said = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut said).await.unwrap();
    assert_eq!(said.trim(), "held", "the child has the lease's descriptor open");
    let flags = unsafe { libc::fcntl(lease.as_raw_fd(), libc::F_GETFD) };
    assert_ne!(flags & libc::FD_CLOEXEC, 0, "the parent's descriptor keeps CLOEXEC");

    let args = [OsStr::new("-c"), OsStr::new(&holds)];
    let unleased = anchor.spawn(&SpawnSpec { args: &args, stdout: Pipe::Piped, ..SpawnSpec::default() }).unwrap();
    assert_eq!(output(unleased).await, "dropped", "a child given no lease has none");

    drop(lease);
    let probe = File::open(&in_use).unwrap();
    assert!(matches!(probe.try_lock(), Err(std::fs::TryLockError::WouldBlock)), "still leased by the child");
    child.stop_handle().stop();
    ended(&child).await;
    // A process another test is starting can hold a copy for the instant between its fork and exec.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while matches!(probe.try_lock(), Err(std::fs::TryLockError::WouldBlock)) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    probe.try_lock().expect("free once the child has exited");
}

#[test]
fn digests_read_and_write_as_hex() {
    let digest = sha256_of(Path::new("/bin/sh"));
    let text = hex(&digest);
    assert_eq!(parse_sha256(&text), Some(digest));
    assert_eq!(parse_sha256(&format!("  {text}\n")), Some(digest), "as a file holds it");
    assert_eq!(parse_sha256("zz"), None);
    assert_eq!(parse_sha256(&text[..62]), None, "too short");
    assert_eq!(parse_sha256(&format!("{}zz", &text[..62])), None, "not hex");
    assert_eq!(parse_sha256(&"é".repeat(32)), None, "64 bytes that are not 64 characters");
    let anchor = Anchor::open(Path::new("/bin/sh"), None).unwrap();
    assert!(format!("{anchor:?}").contains(&text), "an anchor is shown by its digest");
}

/// What is hashed is everything read, and a read a signal interrupted is made again.
#[test]
fn the_digest_is_of_everything_read_whatever_the_reads() {
    /// Gives its bytes one at a time, after one interrupted read; then fails once if asked to.
    struct Slow(&'static [u8], bool, Option<std::io::ErrorKind>);
    impl Read for Slow {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if std::mem::take(&mut self.1) {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let Some((first, rest)) = self.0.split_first() else { return self.2.take().map_or(Ok(0), |kind| Err(kind.into())) };
            (buf[0], self.0) = (*first, rest);
            Ok(1)
        }
    }
    let whole: [u8; 32] = Sha256::digest(b"#!x").into();
    assert_eq!(digest(Slow(b"#!x", true, None)), Ok((whole, *b"#!")), "the same digest and first bytes, a byte at a time");
    assert_eq!(digest(Slow(b"#", false, None)), Ok((Sha256::digest(b"#").into(), [b'#', 0])));
    assert_eq!(digest(Slow(b"#!x", false, Some(std::io::ErrorKind::PermissionDenied))), Err(AnchorError::Unreadable), "a read that fails is not the end of the file");
}

#[tokio::test]
async fn a_script_is_told_from_a_binary_and_a_stream_may_be_inherited() {
    let dir = Scratch::new();
    let exe = dir.path("exe");
    script(&exe, "exit 0");
    assert!(Anchor::open(&exe, None).unwrap().script);
    let anchor = Anchor::open(&sh(), None).unwrap();
    assert!(!anchor.script);
    let child = anchor.spawn(&SpawnSpec { args: &os(&["-c", "exit 0"]), stdin: Pipe::Inherit, ..SpawnSpec::default() }).unwrap();
    assert!(ended(&child).await.success());
}

/// The kept version output is cut at a character, never inside one.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_long_version_is_cut_at_a_whole_character() {
    let anchor = Anchor::open(&sh(), None).unwrap();
    let version = version(&anchor, &os(&["-c", r"printf '%0255d\303\251tail' 0"])).await.unwrap();
    assert_eq!(version, "0".repeat(255), "the character that would straddle the limit is left out");
}

/// A version probe's child holds the lease it is given.
#[tokio::test]
async fn a_version_probe_s_child_holds_its_lease() {
    use std::os::unix::io::AsRawFd;
    let lease = File::open(sh()).unwrap();
    let holds = format!("if [ -e /dev/fd/{} ]; then echo held; else echo dropped; fi", lease.as_raw_fd());
    let anchor = Anchor::open(&sh(), None).unwrap();
    let args = [OsStr::new("-c"), OsStr::new(&holds)];
    assert_eq!(soon(anchor.version_with(&args, Some(&lease), std::future::pending())).await.unwrap(), "held");
    assert_eq!(version(&anchor, &args).await.unwrap(), "dropped");
}

/// The macOS launch path names the held inode, and only while it resolves to it.
#[cfg(target_os = "macos")]
#[test]
fn macos_launches_the_held_inode_only_where_it_resolves() {
    let dir = Scratch::new();
    let (one, other) = (dir.path("one"), dir.path("other"));
    script(&one, "exit 0");
    script(&other, "exit 0");
    let anchor = Anchor::open(&one, None).unwrap();
    assert!(anchor.identity.is_at(&one));
    assert!(!anchor.identity.is_at(&other), "another inode on the same volume");
    assert!(!anchor.identity.is_at(&dir.path("missing")));
    let program = platform::program(&anchor).unwrap();
    assert!(anchor.identity.is_at(&program), "the volume path resolves to the held inode");
    std::fs::remove_file(&one).unwrap();
    assert_eq!(platform::program(&anchor), Err(AnchorError::Unsupported), "an inode no path reaches cannot be launched");
}

#[path = "wrapper_tests.rs"]
mod wrapper;
