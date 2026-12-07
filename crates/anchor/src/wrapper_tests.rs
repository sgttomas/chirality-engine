//! Wrapped launches: the held file runs inside a host's wrapper, by a name for
//! the file itself, in the supplier's process group and environment. On macOS
//! the wrapper is `sandbox-exec` with a deny-by-default profile built from
//! [`Anchor::canonical_path`]; every other target refuses a wrapped launch.

use super::*;

#[cfg(target_os = "macos")]
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// A program that says `says`, then tries to create the file its first
/// argument names and says whether it could.
#[cfg(target_os = "macos")]
fn compiled(path: &Path, says: &str) {
    let source = path.with_extension("c");
    std::fs::write(
        &source,
        format!(
            "#include <stdio.h>\nint main(int argc, char **argv) {{\n  puts(\"{says}\");\n  if (argc > 1) {{ FILE *f = fopen(argv[1], \"w\"); puts(f ? \"wrote\" : \"denied\"); }}\n  return 0;\n}}\n"
        ),
    )
    .unwrap();
    let built = std::process::Command::new("cc").arg("-o").arg(path).arg(&source).status().expect("a C compiler, which macOS's command line tools give");
    assert!(built.success(), "compiled");
}

/// Denies everything but executing `allowed` and the reads the dynamic linker makes.
#[cfg(target_os = "macos")]
fn profile(allowed: &Path) -> String {
    format!(r#"(version 1)(deny default)(allow process-exec (literal "{}"))(allow file-read* (literal "/") (subpath "/usr/lib") (subpath "/System"))"#, allowed.display())
}

/// What the held file says when launched, wrapped by `sandbox-exec` under `profile` or not, with `args`.
#[cfg(target_os = "macos")]
async fn says(anchor: &Anchor, profile: Option<&str>, args: &[&OsStr]) -> String {
    let wrapper_args = profile.map(|p| [OsStr::new("-p"), OsStr::new(p)]);
    let wrapper = wrapper_args.as_ref().map(|a| Wrapper { program: Path::new(SANDBOX_EXEC), args: a });
    let child = anchor.spawn(&SpawnSpec { args, stdout: Pipe::Piped, wrapper, ..SpawnSpec::default() }).unwrap();
    output(child).await
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_wrapped_launch_runs_the_held_file_inside_a_deny_by_default_profile() {
    let dir = Scratch::new();
    std::fs::create_dir_all(dir.path("forbidden")).unwrap();
    let marker = dir.path("forbidden/marker");
    let tool = dir.path("tool");
    compiled(&tool, "held");
    let anchor = Anchor::open(&tool, None).unwrap();
    let args = [marker.as_os_str()];

    assert_eq!(says(&anchor, None, &args).await, "held\nwrote", "unwrapped, the operation the profile forbids succeeds");
    std::fs::remove_file(&marker).unwrap();

    let canonical = anchor.canonical_path().unwrap();
    assert_eq!(canonical, tool, "the path the held inode resolves to");
    assert_eq!(says(&anchor, Some(&profile(&canonical)), &args).await, "held\ndenied", "the held file ran, inside the profile");
    assert!(!marker.exists());

    let held_name = platform::program(&anchor).unwrap();
    assert!(held_name.starts_with("/.vol"), "the wrapper is given the inode's own name");
    assert_eq!(says(&anchor, Some(&profile(&held_name)), &args).await, "", "a profile allowing any other path runs nothing");
    assert!(!marker.exists());
}

/// The held file's folder is moved and a decoy put where it was: the wrapped
/// launch runs the held file, and the profile denies the decoy. The folder is
/// what moves because renaming the file itself changes its ctime, which
/// `spawn` refuses as `Changed` (`macos_runs_the_anchored_inode_after_its_path_is_replaced`).
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_wrapped_launch_runs_the_held_file_and_never_a_decoy_at_its_old_path() {
    let dir = Scratch::new();
    std::fs::create_dir_all(dir.path("bin")).unwrap();
    let original = dir.path("bin/tool");
    compiled(&original, "held");
    let anchor = Anchor::open(&original, None).unwrap();
    let read_too_soon = profile(&anchor.canonical_path().unwrap());

    std::fs::rename(dir.path("bin"), dir.path("moved")).unwrap();
    std::fs::create_dir_all(dir.path("bin")).unwrap();
    compiled(&original, "decoy");

    let canonical = anchor.canonical_path().unwrap();
    assert_eq!(canonical, dir.path("moved/tool"));
    let profile = profile(&canonical);
    assert_eq!(says(&anchor, Some(&profile), &[]).await, "held");
    let decoy = std::process::Command::new(SANDBOX_EXEC).arg("-p").arg(&profile).arg(&original).output().unwrap();
    assert!(!decoy.status.success() && decoy.stdout.is_empty(), "the decoy is denied under the same profile");
    assert_eq!(says(&anchor, Some(&read_too_soon), &[]).await, "", "a profile read before the move runs nothing");
}

/// An unlinked file keeps the path it had, which a decoy may now hold: no
/// canonical path is given for it, and it is not launched. A change `spawn`
/// refuses, a mode change in place too, gives no canonical path either.
#[cfg(target_os = "macos")]
#[test]
fn a_held_file_changed_or_unlinked_has_no_canonical_path() {
    let dir = Scratch::new();
    let tool = dir.path("tool");
    script(&tool, "exit 0");
    let anchor = Anchor::open(&tool, None).unwrap();
    std::fs::remove_file(&tool).unwrap();
    script(&tool, "echo decoy");
    assert_eq!(anchor.canonical_path(), Err(AnchorError::Changed));
    let wrapper = Wrapper { program: Path::new("/usr/bin/env"), args: &[] };
    assert_eq!(anchor.spawn(&SpawnSpec { wrapper: Some(wrapper), ..SpawnSpec::default() }).unwrap_err(), AnchorError::Changed);

    let anchor = Anchor::open(&tool, None).unwrap();
    assert_eq!(anchor.canonical_path().unwrap(), tool);
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(anchor.canonical_path(), Err(AnchorError::Changed), "as spawn refuses it");
}

/// A file with two names has no path of its own: executed through `/.vol`,
/// the sandbox checks whichever name the kernel last looked it up by, so a
/// profile allowing one of them can deny it. No canonical path is given for
/// it; with one name again, it has one, and runs inside its profile.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_held_file_with_two_names_has_no_canonical_path() {
    let dir = Scratch::new();
    let (one, other) = (dir.path("one"), dir.path("other"));
    compiled(&one, "held");
    std::fs::hard_link(&one, &other).unwrap();
    let anchors = [Anchor::open(&one, None).unwrap(), Anchor::open(&other, None).unwrap()];
    for anchor in &anchors {
        assert_eq!(anchor.canonical_path(), Err(AnchorError::HardLinked));
    }
    std::fs::remove_file(&other).unwrap();
    let anchor = Anchor::open(&one, None).unwrap();
    let profile = profile(&anchor.canonical_path().unwrap());
    for _ in 0..3 {
        assert_eq!(says(&anchor, Some(&profile), &[]).await, "held");
    }
}

/// Whether this process has a descriptor open on the file at `path`. Each
/// is opened again through `/dev/fd`, which gives the file's own device.
#[cfg(target_os = "macos")]
fn held_open(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let file = std::fs::metadata(path).unwrap();
    let open = std::fs::read_dir("/dev/fd").unwrap().flatten().filter_map(|fd| File::open(fd.path()).and_then(|open| open.metadata()).ok());
    open.into_iter().any(|meta| meta.dev() == file.dev() && meta.ino() == file.ino())
}

/// The anchor dropped as soon as a wrapped child starts: the held file stays
/// open, so its inode is not freed and given to another file, until the
/// wrapper has run it and the child has been reaped.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_held_file_stays_open_until_the_wrapped_child_is_reaped() {
    use tokio::io::AsyncWriteExt;
    let dir = Scratch::new();
    let tool = dir.path("tool");
    script(&tool, "echo held");
    assert!(!held_open(&tool));
    let anchor = Anchor::open(&tool, None).unwrap();
    assert!(held_open(&tool), "held by the anchor");
    let wrapper_args = [OsStr::new("-c"), OsStr::new("read go; exec \"$@\""), OsStr::new("wrapper")];
    let wrapper = Wrapper { program: Path::new("/bin/sh"), args: &wrapper_args };
    let mut child = anchor.spawn(&SpawnSpec { stdin: Pipe::Piped, stdout: Pipe::Piped, wrapper: Some(wrapper), ..SpawnSpec::default() }).unwrap();
    drop(anchor);
    assert!(held_open(&tool), "held while the wrapper waits");
    child.stdin.take().unwrap().write_all(b"go\n").await.unwrap();
    assert_eq!(output(child).await, "held", "and run once it goes on");
    assert!(!held_open(&tool), "let go once the child is reaped");
}


/// Whether `pid` still names a process.
#[cfg(target_os = "macos")]
fn exists(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 is sent to no process.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[cfg(target_os = "macos")]
async fn until_gone(pid: libc::pid_t) {
    let deadline = std::time::Instant::now() + SOON;
    while exists(pid) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!exists(pid), "process {pid} is gone");
}

/// A wrapper that stays, starting the held file as its child, which starts a
/// grandchild: all three in the supplier's group, and none left once the
/// supplier is stopped or ends on its own.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_wrapped_launch_leaves_no_grandchild_after_stop_or_exit() {
    let dir = Scratch::new();
    let wrapper_args = [OsStr::new("-c"), OsStr::new("\"$@\"; exit $?"), OsStr::new("wrapper")];
    let wrapper = Wrapper { program: Path::new("/bin/sh"), args: &wrapper_args };
    for (name, then, stopped) in [("stays", "exec sleep 30", true), ("ends", "exit 0", false)] {
        let tool = dir.path(name);
        script(&tool, &format!("sleep 30 >/dev/null 2>&1 &\necho $PPID $$ $!\n{then}"));
        let anchor = Anchor::open(&tool, None).unwrap();
        let mut child = anchor.spawn(&SpawnSpec { stdout: Pipe::Piped, wrapper: Some(wrapper), ..SpawnSpec::default() }).unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).await.unwrap();
        let pids: Vec<libc::pid_t> = line.split_whitespace().map(|pid| pid.parse().unwrap()).collect();
        assert_eq!(pids.len(), 3, "{name}: {line}");
        assert_ne!(pids[0], pids[1], "{name}: the wrapper stays, the held file its child");
        if stopped {
            // SAFETY: `getpgid` takes a number only.
            let groups: Vec<_> = pids.iter().map(|pid| unsafe { libc::getpgid(*pid) }).collect();
            assert_eq!(groups, [pids[0]; 3], "the wrapper leads the group, and what it runs is in it");
            child.stop_handle().stop();
        }
        let exit = ended(&child).await;
        assert_eq!(exit.success(), !stopped, "{name}");
        for pid in pids {
            until_gone(pid).await;
        }
    }
}

/// With the environment cleared, the child sees only what the launch names,
/// and what the wrapper itself adds.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_wrapped_launch_with_a_cleared_environment_passes_only_the_named_variables() {
    assert!(std::env::vars_os().any(|(key, _)| key == "PATH"), "this process has a variable to inherit");
    let anchor = Anchor::open(Path::new("/usr/bin/env"), None).unwrap();
    let wrapper_args = [OsStr::new("CHIRALITY_WRAPPED=by-wrapper")];
    let wrapper = Wrapper { program: Path::new("/usr/bin/env"), args: &wrapper_args };
    let env = [(OsStr::new("CHIRALITY_NAMED"), Some(OsStr::new("named")))];
    let spec = SpawnSpec { env: &env, env_clear: true, stdout: Pipe::Piped, wrapper: Some(wrapper), ..SpawnSpec::default() };
    let seen = output(anchor.spawn(&spec).unwrap()).await;
    let mut seen: Vec<&str> = seen.lines().collect();
    seen.sort_unstable();
    assert_eq!(seen, ["CHIRALITY_NAMED=named", "CHIRALITY_WRAPPED=by-wrapper"]);
}

/// Where no held-file name exists, a wrapped launch fails before any process
/// starts, a changed file's too, and never falls back to the path the file
/// was opened by.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_wrapped_launch_without_a_held_file_name_starts_nothing() {
    let dir = Scratch::new();
    let marker = dir.path("ran");
    let wrapper_args = [OsStr::new("-c"), OsStr::new("touch \"$0\""), marker.as_os_str()];
    let wrapper = Wrapper { program: Path::new("/bin/sh"), args: &wrapper_args };
    let tool = dir.path("tool");
    std::fs::copy(sh(), &tool).unwrap();
    let anchor = Anchor::open(&tool, None).unwrap();
    assert_eq!(anchor.spawn(&SpawnSpec { wrapper: Some(wrapper), ..SpawnSpec::default() }).unwrap_err(), AnchorError::NoHeldFileName);
    assert_eq!(anchor.canonical_path(), Err(AnchorError::NoHeldFileName));
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(anchor.spawn(&SpawnSpec::default()).unwrap_err(), AnchorError::Changed);
    assert_eq!(anchor.spawn(&SpawnSpec { wrapper: Some(wrapper), ..SpawnSpec::default() }).unwrap_err(), AnchorError::NoHeldFileName, "whatever else holds");
    assert!(!marker.exists(), "nothing ran");
}
