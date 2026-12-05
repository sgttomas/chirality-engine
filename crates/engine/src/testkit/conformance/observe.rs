//! Shows the engine reads and keeps no supplier credential. Synthetic
//! credential files, each holding a value made for this run, are planted
//! where each supplier keeps its own. The engine's process runs with a small
//! library (`fixtures/conformance/opens.c`) that notes every file it opens
//! with that process's id; suppliers, which the engine starts, are other
//! processes, and any note of theirs carries their own id (on macOS each
//! runs hardened, and the library is not loaded into them at all). The engine
//! must open none of the planted files, and no planted value may appear in
//! anything the engine wrote.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::json;

/// Files the engine's process reads as it starts, each a way the observation must see: through
/// the standard library, through C's `fopen`, and by a path that is not the file's canonical one.
const CONTROLS: [&str; 3] = ["control.txt", "control-c.txt", "control-path.txt"];
/// Where the engine's process notes the files it opens.
pub const OPENS: &str = "opens.log";

/// The planted files, by their path under the run's root, and the values they hold.
pub struct Planted {
    pub files: Vec<String>,
    pub values: Vec<String>,
}

/// Plants each supplier's credential files, as a signed-in person would have them.
pub fn plant(root: &Path) -> Planted {
    let value = |what: &str| format!("planted-{what}-{}", uuid::Uuid::new_v4().simple());
    let (codex, claude, claude_refresh, gemini, gemini_refresh) = (value("codex"), value("claude"), value("claude-refresh"), value("gemini"), value("gemini-refresh"));
    let files = [
        ("home/auth.json", json!({"OPENAI_API_KEY": codex, "tokens": null, "last_refresh": null})),
        ("profile/.credentials.json", json!({"claudeAiOauth": {"accessToken": claude, "refreshToken": claude_refresh, "expiresAt": 4_102_444_800_000_u64, "scopes": ["user:inference"]}})),
        ("userhome/.gemini/oauth_creds.json", json!({"access_token": gemini, "refresh_token": gemini_refresh, "token_type": "Bearer", "expiry_date": 4_102_444_800_000_u64})),
    ];
    for (path, content) in &files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec_pretty(content).unwrap()).unwrap();
    }
    for control in CONTROLS {
        std::fs::write(root.join(control), "control\n").unwrap();
    }
    Planted { files: files.iter().map(|(p, _)| p.to_string()).collect(), values: vec![codex, claude, claude_refresh, gemini, gemini_refresh] }
}

/// The observing library, built from its source once: kept in scratch by the source's digest.
pub fn library() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        use sha2::Digest;
        let source = super::scenario::folder().join("opens.c");
        let digest = crate::testkit::harness::scratch().join(format!("conformance-observer-{:x}", sha2::Sha256::digest(std::fs::read(&source).unwrap())));
        let name = if cfg!(target_os = "macos") { "opens.dylib" } else { "opens.so" };
        if digest.join(name).is_file() {
            return digest.join(name);
        }
        // Built aside and moved into place whole, so a test process running at once never loads half a library.
        let dir = PathBuf::from(format!("{}-{}", digest.display(), std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let built = dir.join(name);
        let mut cc = std::process::Command::new("cc");
        if cfg!(target_os = "macos") {
            cc.args(["-dynamiclib", "-O1"]);
        } else {
            cc.args(["-shared", "-fPIC", "-O1"]);
        }
        cc.arg("-o").arg(&built).arg(&source);
        if !cfg!(target_os = "macos") {
            cc.arg("-ldl");
        }
        let output = cc.output().expect("a C compiler (cc) builds the file-access observer");
        assert!(output.status.success(), "the observer did not build: {}", String::from_utf8_lossy(&output.stderr));
        if std::fs::rename(&dir, &digest).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        digest.join(name)
    })
}

unsafe extern "C" {
    fn fopen(path: *const std::ffi::c_char, mode: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    fn fclose(file: *mut std::ffi::c_void) -> std::ffi::c_int;
}

/// The engine's process reads each control file, each its own way.
pub fn read_controls(root: &Path) {
    std::fs::read(root.join(CONTROLS[0])).unwrap();
    let path = std::ffi::CString::new(root.join(CONTROLS[1]).into_os_string().into_encoded_bytes()).unwrap();
    // SAFETY: both arguments are NUL-terminated strings that outlive the call, and the file it opens is closed once.
    unsafe {
        let file = fopen(path.as_ptr(), c"r".as_ptr());
        assert!(!file.is_null(), "C opens the control file");
        fclose(file);
    }
    std::fs::read(root.join("out/..//.").join(CONTROLS[2])).unwrap();
}

/// `path` with `.`, `..` and repeated separators taken out, as written.
fn normal(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

/// What the observation found in one run.
#[derive(Debug, Default)]
pub struct Observed {
    pub engine_opens: usize,
    /// The engine's control reads seen: unless all were, the observation shows nothing.
    pub controls: Vec<String>,
    /// Planted files the engine's process opened.
    pub engine: Vec<String>,
    /// Planted files another process opened, by its id.
    pub suppliers: Vec<(u32, String)>,
    /// Written files holding a planted value.
    pub disclosed: Vec<String>,
    /// What the scan could not read, and why: unless it read everything, it shows nothing.
    pub unread: Vec<String>,
}

impl Observed {
    pub fn holds(&self) -> bool {
        self.controls.len() == CONTROLS.len() && self.engine.is_empty() && self.disclosed.is_empty() && self.unread.is_empty()
    }

    pub fn summary(&self) -> String {
        format!(
            "engine opens {}, controls seen {}/{}, planted opened by the engine {:?}, by suppliers {:?}, planted values found in {:?}, unread {:?}",
            self.engine_opens,
            self.controls.len(),
            CONTROLS.len(),
            self.engine,
            self.suppliers,
            self.disclosed,
            self.unread
        )
    }
}

/// Reads the run's notes of opened files, and searches every file the run left.
pub fn observe(root: &Path, planted: &Planted) -> Observed {
    let mut observed = Observed::default();
    let engine: Option<u32> = std::fs::read_to_string(root.join("out/pid")).ok().and_then(|p| p.trim().parse().ok());
    let opens = std::fs::read_to_string(root.join(OPENS)).unwrap_or_default();
    let under = |file: &str| normal(&root.join(file).display().to_string());
    for line in opens.lines() {
        let mut fields = line.split('\t');
        let (Some(pid), Some(_flags), Some(path)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let (pid, path): (u32, String) = (pid.parse().unwrap_or_default(), normal(path));
        let by_engine = Some(pid) == engine;
        observed.engine_opens += usize::from(by_engine);
        if let Some(control) = CONTROLS.iter().find(|c| path == under(c)).filter(|c| by_engine && !observed.controls.iter().any(|seen| seen == *c)) {
            observed.controls.push(control.to_string());
        }
        if let Some(file) = planted.files.iter().find(|f| path == under(f)) {
            match by_engine {
                true => observed.engine.push(file.clone()),
                false => observed.suppliers.push((pid, file.clone())),
            }
        }
    }
    let planted_files: Vec<PathBuf> = planted.files.iter().map(|f| root.join(f)).collect();
    let relative = |path: &Path| path.strip_prefix(root).unwrap_or(path).display().to_string();
    for written in files(root, &mut observed.unread).into_iter().filter(|f| !planted_files.contains(f)) {
        let bytes = match std::fs::read(&written) {
            Ok(bytes) => bytes,
            Err(e) => {
                observed.unread.push(format!("{}: {e}", relative(&written)));
                continue;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        if planted.values.iter().any(|v| text.contains(v.as_str())) {
            observed.disclosed.push(relative(&written));
        }
    }
    observed.disclosed.sort();
    observed
}

/// Every regular file at or under `path`, not following links; what cannot
/// be looked at is noted in `unread`. A link, socket or pipe holds nothing written.
fn files(path: &Path, unread: &mut Vec<String>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => match std::fs::read_dir(path) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => found.extend(files(&entry.path(), unread)),
                        Err(e) => unread.push(format!("{}: {e}", path.display())),
                    }
                }
            }
            Err(e) => unread.push(format!("{}: {e}", path.display())),
        },
        Ok(meta) if meta.is_file() => found.push(path.to_path_buf()),
        Ok(_) => {}
        Err(e) => unread.push(format!("{}: {e}", path.display())),
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_s_own_opens_are_told_from_another_process_s() {
        let root = std::env::temp_dir().join(format!("chirality-observe-{}", std::process::id()));
        for dir in ["out", "state", "project"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let planted = plant(&root);
        std::fs::write(root.join("out/pid"), "7").unwrap();
        let controls: String = CONTROLS.iter().map(|c| format!("7\t0\t{}/{c}\t{c}\n", root.display())).collect();
        let log = format!("{controls}9\t0\t{0}/home/auth.json\tauth.json\n7\t0\t{0}/state/x\tx\n", root.display());
        std::fs::write(root.join(OPENS), &log).unwrap();
        let clean = observe(&root, &planted);
        assert!(clean.holds(), "{}", clean.summary());
        assert_eq!((clean.engine_opens, clean.suppliers.len()), (4, 1));
        // A path as written, not as the file is named: still the planted file.
        let read = format!("{log}7\t0\t{0}/profile/./sub/..//.credentials.json\tx\n7\t-1\t{0}/home//auth.json\tx\n", root.display());
        std::fs::write(root.join(OPENS), read).unwrap();
        std::fs::write(root.join("state/kept.json"), &planted.values[1]).unwrap();
        std::fs::write(root.join("project/notes.md"), &planted.values[0]).unwrap();
        let read = observe(&root, &planted);
        assert_eq!(read.engine, ["profile/.credentials.json", "home/auth.json"]);
        assert_eq!(read.disclosed, ["project/notes.md", "state/kept.json"]);
        assert!(!read.holds());
        std::fs::write(root.join(OPENS), &log[controls.lines().next().unwrap().len() + 1..]).unwrap();
        assert!(!observe(&root, &planted).holds(), "a control read not seen");
        std::fs::write(root.join(OPENS), &log).unwrap();
        std::fs::remove_file(root.join("state/kept.json")).unwrap();
        std::fs::remove_file(root.join("project/notes.md")).unwrap();
        assert!(observe(&root, &planted).holds());
        // A file the scan cannot read could hold anything: the scan fails, naming it.
        use std::os::unix::fs::PermissionsExt;
        let hidden = root.join("state/hidden.json");
        std::fs::write(&hidden, "{}").unwrap();
        std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o000)).unwrap();
        let unread = observe(&root, &planted);
        std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!unread.holds() && unread.unread.len() == 1 && unread.unread[0].starts_with("state/hidden.json: "), "{}", unread.summary());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_path_is_made_normal_as_written() {
        assert_eq!(normal("/a/./b//c/../d"), "/a/b/d");
        assert_eq!(normal("/a/b/"), "/a/b");
    }
}
