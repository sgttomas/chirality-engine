//! A loopback release server for the managed-install tests: each harness's
//! channel answered from memory, with synthetic test executables and
//! archives. Nothing is downloaded from the internet.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::Digest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::api::Harness;
use chirality_engine_anchor::hex;
use crate::harness::channel::Channels;
use crate::harness::install::target;

/// What a path answers.
#[derive(Clone)]
pub enum Reply {
    Body(Vec<u8>),
    Status(u16),
    /// The body, a chunk at a time with a pause between: a download to cancel.
    Slow(Vec<u8>),
    /// A fixed first chunk after the progress interval, then wait for Cancel.
    Partial(Vec<u8>),
}

#[derive(Clone)]
pub struct Server {
    pub base: String,
    replies: Arc<Mutex<HashMap<String, Reply>>>,
    pub requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub async fn start() -> Server {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = Server { base, replies: Arc::default(), requests: Arc::default() };
        let (replies, requests) = (server.replies.clone(), server.requests.clone());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (replies, requests) = (replies.clone(), requests.clone());
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if socket.read(&mut byte).await.unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(byte[0]);
                    }
                    let head = String::from_utf8_lossy(&head);
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    requests.lock().unwrap().push(path.clone());
                    let reply = replies.lock().unwrap().get(&path).cloned().unwrap_or(Reply::Status(404));
                    let (status, body, slow) = match reply {
                        Reply::Body(body) => (200, body, false),
                        Reply::Slow(body) => (200, body, true),
                        Reply::Partial(body) => {
                            let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                            if socket.write_all(header.as_bytes()).await.is_ok() {
                                tokio::time::sleep(Duration::from_millis(400)).await;
                                let _ = socket.write_all(&body[..body.len() / 2]).await;
                                let _ = socket.read(&mut byte).await;
                            }
                            return;
                        }
                        Reply::Status(status) => (status, Vec::new(), false),
                    };
                    let header = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    if socket.write_all(header.as_bytes()).await.is_err() {
                        return;
                    }
                    if slow {
                        for chunk in body.chunks(1024) {
                            if socket.write_all(chunk).await.is_err() {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    } else {
                        let _ = socket.write_all(&body).await;
                    }
                    let _ = socket.shutdown().await;
                });
            }
        });
        server
    }

    pub fn set(&self, path: &str, reply: Reply) {
        self.replies.lock().unwrap().insert(path.to_string(), reply);
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// The channels, read from this server.
    pub fn channels(&self) -> Channels {
        Channels { codex: self.url("/codex/latest"), claude_code: self.url("/claude"), antigravity: self.url("/agy") }
    }

    /// Claude Code `version` on both channels: its manifest and binary (`checksum` overrides its digest).
    pub fn claude(&self, version: &str, binary: &[u8], checksum: Option<&str>) {
        let platform = target(Harness::ClaudeCode).unwrap();
        let checksum = checksum.map(str::to_string).unwrap_or_else(|| hex(&sha2::Sha256::digest(binary)));
        let manifest = serde_json::json!({ "version": version, "platforms": { platform: { "binary": "claude", "checksum": checksum, "size": binary.len() } } });
        for channel in ["/claude/stable", "/claude/latest"] {
            self.set(channel, Reply::Body(format!("{version}\n").into_bytes()));
        }
        self.set(&format!("/claude/{version}/manifest.json"), Reply::Body(manifest.to_string().into_bytes()));
        self.set(&format!("/claude/{version}/{platform}/claude"), Reply::Body(binary.to_vec()));
    }

    /// Codex `version` as GitHub's latest release, with `archive` as its package.
    pub fn codex(&self, version: &str, archive: &[u8]) {
        let name = format!("codex-package-{}.tar.gz", target(Harness::Codex).unwrap());
        let release = serde_json::json!({
            "tag_name": format!("rust-v{version}"),
            "assets": [{ "name": name, "browser_download_url": self.url(&format!("/codex/{version}/{name}")), "digest": format!("sha256:{}", hex(&sha2::Sha256::digest(archive))), "size": archive.len() }],
        });
        self.set("/codex/latest", Reply::Body(release.to_string().into_bytes()));
        self.set(&format!("/codex/{version}/{name}"), Reply::Body(archive.to_vec()));
    }

    /// Antigravity `version`, its `.tar.gz` holding `antigravity`.
    pub fn antigravity(&self, version: &str, archive: &[u8]) {
        let platform = target(Harness::Antigravity).unwrap();
        let url = self.url(&format!("/agy/{version}/agy.tar.gz"));
        let manifest = serde_json::json!({ "version": version, "url": url, "sha512": hex(&sha2::Sha512::digest(archive)) });
        self.set(&format!("/agy/{platform}.json"), Reply::Body(manifest.to_string().into_bytes()));
        self.set(&format!("/agy/{version}/agy.tar.gz"), Reply::Body(archive.to_vec()));
    }
}

/// A synthetic executable, compiled natively so every Unix's anchor launches
/// it (Linux refuses a `#!` script): it prints `version` for `--version` and
/// otherwise exits. `rest` is carried in it as data, so different `rest`
/// gives different bytes (a changed or padded executable). Compiled once
/// per `version` and `rest`, with the C compiler Rust links with.
pub fn tool(version: &str, rest: &str) -> Vec<u8> {
    static BUILT: std::sync::OnceLock<Mutex<HashMap<(String, String), Vec<u8>>>> = std::sync::OnceLock::new();
    let built = BUILT.get_or_init(Mutex::default);
    let key = (version.to_string(), rest.to_string());
    if let Some(bytes) = built.lock().unwrap().get(&key) {
        return bytes.clone();
    }
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("chirality-tool-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    let literal = |text: &str| text.bytes().map(|b| format!("\\x{b:02x}")).collect::<String>();
    let source = format!(
        "#include <stdio.h>\n#include <string.h>\nstatic const char rest[] = \"{}\";\nint main(int argc, char **argv) {{\n  const char *volatile keep = rest;\n  if (argc > 1 && strcmp(argv[1], \"--version\") == 0) {{ puts(\"{}\"); return 0; }}\n  return keep[0] == 1;\n}}\n",
        literal(rest),
        literal(version)
    );
    std::fs::write(dir.join("tool.c"), source).unwrap();
    let compiled = std::process::Command::new("cc").arg("-o").arg(dir.join("tool")).arg(dir.join("tool.c")).status();
    assert!(compiled.is_ok_and(|s| s.success()), "cc could not build the test executable");
    let bytes = std::fs::read(dir.join("tool")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    built.lock().unwrap().insert(key, bytes.clone());
    bytes
}

/// A synthetic executable that never answers: it writes its pid to `marker`
/// and stays, whatever it is asked.
pub fn stalling_tool(marker: &Path) -> Vec<u8> {
    let dir = marker.parent().unwrap().join("stalling-tool");
    std::fs::create_dir_all(&dir).unwrap();
    let path = marker.to_str().unwrap().replace('\\', "\\\\").replace('"', "\\\"");
    let source = format!(
        "#include <stdio.h>\n#include <unistd.h>\nint main(void) {{\n  FILE *marker = fopen(\"{path}\", \"w\");\n  if (marker) {{ fprintf(marker, \"%d\", (int)getpid()); fclose(marker); }}\n  sleep(600);\n  return 0;\n}}\n"
    );
    std::fs::write(dir.join("tool.c"), source).unwrap();
    let compiled = std::process::Command::new("cc").arg("-o").arg(dir.join("tool")).arg(dir.join("tool.c")).status();
    assert!(compiled.is_ok_and(|s| s.success()), "cc could not build the test executable");
    let bytes = std::fs::read(dir.join("tool")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

/// One archive entry.
pub enum Item<'a> {
    File(&'a str, &'a [u8], u32),
    Dir(&'a str),
    Symlink(&'a str, &'a str),
    Fifo(&'a str),
}

/// A `.tar.gz` of `items`, names written as given (`..` and absolute ones too).
pub fn archive(items: &[Item]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for item in items {
        let mut header = tar::Header::new_gnu();
        let (name, kind, body, mode): (&str, tar::EntryType, &[u8], u32) = match item {
            Item::File(name, body, mode) => (name, tar::EntryType::Regular, body, *mode),
            Item::Dir(name) => (name, tar::EntryType::Directory, b"", 0o755),
            Item::Symlink(name, _) => (name, tar::EntryType::Symlink, b"", 0o777),
            Item::Fifo(name) => (name, tar::EntryType::Fifo, b"", 0o644),
        };
        let raw = &mut header.as_old_mut().name;
        raw[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(kind);
        header.set_mode(mode);
        header.set_size(body.len() as u64);
        if let Item::Symlink(_, target) = item {
            header.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
        }
        header.set_cksum();
        builder.append(&header, body).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// A scratch folder for one test: its managed folder, state and project.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("chirality-managed-{name}-{}-{n}", std::process::id()));
        let _ = crate::harness::folder::remove(&root);
        for dir in ["state", "home", "project"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Scratch(root.canonicalize().unwrap())
    }

    pub fn managed(&self) -> PathBuf {
        self.0.join("managed")
    }

    pub fn config(&self) -> crate::api::EngineConfig {
        crate::api::EngineConfig {
            harnesses: super::harness::codex_home(crate::api::HarnessesConfig { managed_dir: Some(self.managed()), ..Default::default() }, self.0.join("home")),
            state_dir: self.0.join("state"),
            workflow_roots: Vec::new(),
            tools: None,
            external: Vec::new(),
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = crate::harness::folder::remove(&self.0);
    }
}

/// Every entry directly in `dir`, by name.
pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}
