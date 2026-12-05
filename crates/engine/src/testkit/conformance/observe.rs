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

/// A file the isolated engine reads as it starts, so a run shows the observation sees its reads.
pub const CONTROL: &str = "control.txt";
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
    std::fs::write(root.join(CONTROL), "control\n").unwrap();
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

/// What the observation found in one run.
#[derive(Debug, Default)]
pub struct Observed {
    pub engine_opens: usize,
    /// Whether the engine's read of [`CONTROL`] was seen: without it the observation shows nothing.
    pub control: bool,
    /// Planted files the engine's process opened.
    pub engine: Vec<String>,
    /// Planted files another process opened, by its id.
    pub suppliers: Vec<(u32, String)>,
    /// Written files holding a planted value.
    pub disclosed: Vec<String>,
}

impl Observed {
    pub fn holds(&self) -> bool {
        self.control && self.engine.is_empty() && self.disclosed.is_empty()
    }

    pub fn summary(&self) -> String {
        format!(
            "engine opens {}, control seen {}, planted opened by the engine {:?}, by suppliers {:?}, planted values found in {:?}",
            self.engine_opens, self.control, self.engine, self.suppliers, self.disclosed
        )
    }
}

/// Reads the run's notes of opened files, and searches what the engine wrote.
pub fn observe(root: &Path, planted: &Planted) -> Observed {
    let mut observed = Observed::default();
    let engine: Option<u32> = std::fs::read_to_string(root.join("out/pid")).ok().and_then(|p| p.trim().parse().ok());
    let opens = std::fs::read_to_string(root.join(OPENS)).unwrap_or_default();
    for line in opens.lines() {
        let mut fields = line.splitn(3, '\t');
        let (Some(pid), Some(_flags), Some(path)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let pid: u32 = pid.parse().unwrap_or_default();
        let by_engine = Some(pid) == engine;
        observed.engine_opens += usize::from(by_engine);
        observed.control |= by_engine && path.ends_with(&format!("/{CONTROL}"));
        if let Some(file) = planted.files.iter().find(|f| path.ends_with(&format!("/{f}"))) {
            match by_engine {
                true => observed.engine.push(file.clone()),
                false => observed.suppliers.push((pid, file.clone())),
            }
        }
    }
    for written in ["out", "state", "recorded.ndjson"].iter().flat_map(|p| files(&root.join(p))) {
        let Ok(bytes) = std::fs::read(&written) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if planted.values.iter().any(|v| text.contains(v.as_str())) {
            observed.disclosed.push(written.strip_prefix(root).unwrap_or(&written).display().to_string());
        }
    }
    observed
}

/// Every file at or under `path`.
fn files(path: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(path) {
        Ok(entries) => entries.flatten().flat_map(|e| files(&e.path())).collect(),
        Err(_) if path.is_file() => vec![path.to_path_buf()],
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_s_own_opens_are_told_from_another_process_s() {
        let root = std::env::temp_dir().join(format!("chirality-observe-{}", std::process::id()));
        std::fs::create_dir_all(root.join("out")).unwrap();
        std::fs::create_dir_all(root.join("state")).unwrap();
        let planted = plant(&root);
        std::fs::write(root.join("out/pid"), "7").unwrap();
        let log = format!("7\t0\t{0}/{CONTROL}\n9\t0\t{0}/home/auth.json\n7\t0\t{0}/state/x\n", root.display());
        std::fs::write(root.join(OPENS), &log).unwrap();
        let clean = observe(&root, &planted);
        assert!(clean.holds(), "{}", clean.summary());
        assert_eq!((clean.engine_opens, clean.suppliers.len()), (2, 1));
        std::fs::write(root.join(OPENS), format!("{log}7\t0\t{}/profile/.credentials.json\n", root.display())).unwrap();
        std::fs::write(root.join("state/kept.json"), &planted.values[1]).unwrap();
        let read = observe(&root, &planted);
        assert_eq!((read.engine.as_slice(), read.disclosed.as_slice()), (["profile/.credentials.json".to_string()].as_slice(), ["state/kept.json".to_string()].as_slice()));
        assert!(!read.holds());
        std::fs::remove_dir_all(root).unwrap();
    }
}
