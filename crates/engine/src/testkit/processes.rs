//! What the process table says of a stand-in's processes, for lifecycle tests.

use std::path::Path;
use std::time::Duration;

/// Whether `pid` names a process that has not ended. `ps` shows one ended
/// and unreaped as `Z`, and one the kernel is still taking down with `E`
/// among its flags.
pub fn running(pid: &str) -> bool {
    let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
    let state = String::from_utf8_lossy(&out.stdout).trim().to_string();
    !state.is_empty() && !state.starts_with('Z') && !state[1..].contains('E')
}

/// The pid a stand-in wrote to `file`, once it has.
pub async fn pid_in(file: &Path) -> String {
    for _ in 0..500 {
        let pid = std::fs::read_to_string(file).unwrap_or_default().trim().to_string();
        if !pid.is_empty() {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no pid in {}", file.display());
}
