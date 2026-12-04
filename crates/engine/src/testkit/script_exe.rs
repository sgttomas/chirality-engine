//! A shell script as a real executable, so a test's fake supplier launches
//! through `Anchor::spawn` on every Unix (Linux refuses a `#!` script there).
//! Shared with `crates/tauri`'s tests by `#[path]`; std only.

use std::path::{Path, PathBuf};

/// Writes `body` to `<path>.sh` and compiles `path`: a program that runs
/// `/bin/sh <path>.sh` with its own arguments, as the same process. The C
/// compiler is the one Rust links with.
pub fn script_exe(path: &Path, body: &str) -> PathBuf {
    let dir = path.parent().expect("a file in a folder");
    std::fs::create_dir_all(dir).unwrap();
    let mut script = path.as_os_str().to_owned();
    script.push(".sh");
    let script = PathBuf::from(script);
    std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
    let mut source = path.as_os_str().to_owned();
    source.push(".c");
    let source = PathBuf::from(source);
    let literal = script.to_str().expect("a UTF-8 path").replace('\\', "\\\\").replace('"', "\\\"");
    std::fs::write(
        &source,
        format!(
            "#include <unistd.h>\nint main(int argc, char **argv) {{\n  char *args[argc + 2];\n  args[0] = \"sh\";\n  args[1] = \"{literal}\";\n  for (int i = 1; i < argc; i++) args[i + 1] = argv[i];\n  args[argc + 1] = 0;\n  execv(\"/bin/sh\", args);\n  return 127;\n}}\n"
        ),
    )
    .unwrap();
    let compiled = std::process::Command::new("cc").arg("-o").arg(path).arg(&source).status();
    assert!(compiled.is_ok_and(|s| s.success()), "cc could not build {}", path.display());
    path.to_path_buf()
}
