//! A shared folder as `v0.4.0` writes it is read, updated, promoted and
//! rolled back by the installs crate, and what it leaves is in `v0.4.0`'s
//! form: the same names, records, bytes, modes and lock (`IF-04`, frozen).

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use chirality_engine_install::{Installs, InstallsPort};
use serde::{Deserialize, Serialize};

use super::releases::{Scratch, Server, names, tool};
use crate::api::*;
use crate::harness::managed::sha;
use crate::ports::HarnessInstalls;

/// An `active.json` entry as `v0.4.0` reads and writes it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry040 {
    version: String,
    executable: String,
    sha256: String,
}

/// `active.json` as `v0.4.0` reads and writes it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Active040 {
    active: Entry040,
    previous: Option<Entry040>,
}

/// `.verified.json` as `v0.4.0` reads and writes it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Verified040 {
    files: Vec<File040>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File040 {
    path: String,
    sha256: String,
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The bytes `v0.4.0` writes for `active.json`: pretty JSON, `active` then `previous`.
fn active_bytes(active: (&str, &str, &str), previous: Option<(&str, &str, &str)>) -> String {
    let entry = |(version, executable, sha256): (&str, &str, &str)| format!("{{\n    \"version\": \"{version}\",\n    \"executable\": \"{executable}\",\n    \"sha256\": \"{sha256}\"\n  }}");
    format!("{{\n  \"active\": {},\n  \"previous\": {}\n}}", entry(active), previous.map_or("null".into(), entry))
}

/// A release `v0.4.0` promoted into `<folder>/<version>/`: `files`, an empty
/// `.in-use`, folders and executables `0555`, other files `0444`.
fn release040(folder: &Path, version: &str, files: &[(&str, &[u8], bool)]) {
    let dir = folder.join(version);
    for (path, bytes, _) in files {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), bytes).unwrap();
    }
    std::fs::write(dir.join(".in-use"), b"").unwrap();
    for (path, _, executable) in files {
        std::fs::set_permissions(dir.join(path), std::fs::Permissions::from_mode(if *executable { 0o555 } else { 0o444 })).unwrap();
    }
    std::fs::set_permissions(dir.join(".in-use"), std::fs::Permissions::from_mode(0o444)).unwrap();
    for sub in [dir.join("bin"), dir.join("codex-path"), dir.clone()] {
        if sub.is_dir() {
            std::fs::set_permissions(sub, std::fs::Permissions::from_mode(0o555)).unwrap();
        }
    }
    std::fs::write(folder.join(".lock"), b"").unwrap();
}

/// `active.json` in `folder`, read as `v0.4.0` reads it, and its bytes exactly as `v0.4.0` writes them.
fn read040(folder: &Path) -> Active040 {
    let bytes = std::fs::read(folder.join("active.json")).unwrap();
    let active: Active040 = serde_json::from_slice(&bytes).expect("v0.4.0 reads it");
    assert_eq!(serde_json::to_vec_pretty(&active).unwrap(), bytes, "written as v0.4.0 writes it");
    active
}

fn entry040(folder: &Path, version: &str, executable: &str) -> Entry040 {
    Entry040 { version: version.into(), executable: executable.into(), sha256: sha(&folder.join(version).join(executable)) }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_v040_folder_is_read_updated_promoted_and_rolled_back_and_left_as_v040_wrote_it() {
    let (dir, server) = (Scratch::new("v040"), Server::start().await);
    let claude = dir.managed().join("claude-code");
    let older = tool("2.1.338 (Claude Code)", "");
    release040(&claude, "2.1.338", &[("claude", &older, true)]);
    std::fs::write(claude.join("active.json"), active_bytes(("2.1.338", "claude", &sha(&claude.join("2.1.338/claude"))), None)).unwrap();

    let codex = dir.managed().join("codex");
    let binary = tool("codex-cli 0.174.0", "");
    release040(&codex, "0.174.0", &[("bin/codex", &binary, true), ("codex-path/rg", b"rg", true)]);
    let listed = |path: &str| format!("    {{\n      \"path\": \"{path}\",\n      \"sha256\": \"{}\"\n    }}", sha(&codex.join("0.174.0").join(path)));
    let verified = format!("{{\n  \"files\": [\n{},\n{}\n  ]\n}}", listed("bin/codex"), listed("codex-path/rg"));
    std::fs::set_permissions(codex.join("0.174.0"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(codex.join("0.174.0/.verified.json"), &verified).unwrap();
    std::fs::set_permissions(codex.join("0.174.0/.verified.json"), std::fs::Permissions::from_mode(0o444)).unwrap();
    std::fs::set_permissions(codex.join("0.174.0"), std::fs::Permissions::from_mode(0o555)).unwrap();
    std::fs::write(codex.join("active.json"), active_bytes(("0.174.0", "bin/codex", &sha(&codex.join("0.174.0/bin/codex"))), None)).unwrap();
    let codex_before = std::fs::read(codex.join("active.json")).unwrap();

    let installs = Installs::alone(&dir.config().harnesses);
    installs.use_channels(server.channels());
    let port = InstallsPort(installs.clone());
    let ready = |version: &str, rollback: Option<&str>| InstallState::Ready { version: version.into(), path: claude.join(version).join("claude"), update_available: None, rollback_version: rollback.map(Into::into) };
    assert_eq!(installs.refresh(Harness::ClaudeCode).await, ready("2.1.338", None), "read");
    let InstallState::Ready { version, .. } = installs.refresh(Harness::Codex).await else { panic!("Codex is not ready") };
    assert_eq!(version, "0.174.0");
    assert_eq!(serde_json::from_str::<Verified040>(&std::fs::read_to_string(codex.join("0.174.0/.verified.json")).unwrap()).unwrap().files.len(), 2);

    server.claude("2.1.340", &tool("2.1.340 (Claude Code)", ""), None);
    port.install(Harness::ClaudeCode, true).await.unwrap();
    installs.settle().await;
    assert_eq!(port.state(Harness::ClaudeCode).install, ready("2.1.340", Some("2.1.338")), "updated and promoted");
    assert_eq!(read040(&claude), Active040 { active: entry040(&claude, "2.1.340", "claude"), previous: Some(entry040(&claude, "2.1.338", "claude")) });
    assert_eq!(names(&claude), [".lock", "2.1.338", "2.1.340", "active.json"]);
    for version in ["2.1.338", "2.1.340"] {
        assert_eq!(names(&claude.join(version)), [".in-use", "claude"]);
        let release = claude.join(version);
        assert_eq!((mode(&release), mode(&release.join("claude")), mode(&release.join(".in-use"))), (0o555, 0o555, 0o444), "{version} is read-only");
    }
    assert_eq!(std::fs::read(claude.join("2.1.338/claude")).unwrap(), older, "the release v0.4.0 promoted is left as it was");

    port.rollback(Harness::ClaudeCode).await.unwrap();
    installs.settle().await;
    let rolled = InstallState::Ready { version: "2.1.338".into(), path: claude.join("2.1.338/claude"), update_available: Some("2.1.340".into()), rollback_version: Some("2.1.340".into()) };
    assert_eq!(port.state(Harness::ClaudeCode).install, rolled, "rolled back, the newer release offered again");
    assert_eq!(read040(&claude), Active040 { active: entry040(&claude, "2.1.338", "claude"), previous: Some(entry040(&claude, "2.1.340", "claude")) });
    assert_eq!(names(&claude), [".lock", "2.1.338", "2.1.340", "active.json"]);

    assert_eq!(std::fs::read(codex.join("active.json")).unwrap(), codex_before, "a folder only read is left as it was");
    assert_eq!(std::fs::read_to_string(codex.join("0.174.0/.verified.json")).unwrap(), verified);
    assert_eq!(names(&codex), [".lock", "0.174.0", "active.json"]);
    assert_eq!(names(&codex.join("0.174.0")), [".in-use", ".verified.json", "bin", "codex-path"]);
    installs.shut();
}
