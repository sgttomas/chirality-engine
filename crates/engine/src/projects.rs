//! The folders the person has added, kept in `projects.json` in the state folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::api::*;
use crate::session::Inner;

const FILE: &str = "projects.json";

#[derive(Default, Serialize, Deserialize)]
struct File {
    projects: Vec<Project>,
}

pub(crate) fn load(state_dir: &Path) -> Result<Vec<Project>> {
    match std::fs::read(state_dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice::<File>(&bytes).map(|f| f.projects).map_err(|e| invalid(format!("{FILE} cannot be read: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(invalid(format!("{FILE} cannot be read: {e}"))),
    }
}

pub(crate) fn save(state_dir: &Path, projects: &[Project]) -> Result<()> {
    std::fs::create_dir_all(state_dir).map_err(|e| invalid(e.to_string()))?;
    let bytes = serde_json::to_vec_pretty(&File { projects: projects.to_vec() }).expect("projects serialise");
    let temp = state_dir.join(format!("{FILE}.tmp"));
    std::fs::write(&temp, bytes).and_then(|_| std::fs::rename(&temp, state_dir.join(FILE))).map_err(|e| invalid(e.to_string()))
}

/// A project for a folder; its id is derived from the folder, so adding the
/// same folder twice gives the same project.
pub(crate) fn project_for(path: &Path) -> Result<Project> {
    let path: PathBuf = path.canonicalize().map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    if !path.is_dir() {
        return Err(invalid(format!("{} is not a folder", path.display())));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    Ok(Project { id: ProjectId(format!("{:016x}", fnv1a(path.to_string_lossy().as_bytes()))), name, path })
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, b| (hash ^ *b as u64).wrapping_mul(0x100000001b3))
}

fn invalid(message: String) -> EngineError {
    EngineError::Invalid { message }
}

/// A text file inside the project folder; a path outside it is refused.
pub(crate) fn read_file(project: &Project, path: PathBuf) -> Result<String> {
    let path = if path.is_absolute() { path } else { project.path.join(path) };
    let real = path.canonicalize().map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    if !real.starts_with(&project.path) {
        return Err(invalid(format!("{} is outside the project", path.display())));
    }
    std::fs::read_to_string(&real).map_err(|e| invalid(format!("{}: {e}", path.display())))
}

impl Inner {
    /// A project was added: its Codex threads are listed, or Codex is started to list them.
    pub(crate) async fn project_added(self: &std::sync::Arc<Self>, project: &Project) -> Result<()> {
        if self.session().is_ok() && self.native_in_use() {
            // Discovery in one harness never holds up another, even if Codex stops replying.
            let (inner, listed) = (self.clone(), project.clone());
            tokio::spawn(async move { inner.list_threads(&listed).await });
        } else if self.session().is_ok() {
            self.list_threads(project).await?;
        } else if self.codex_unusable().is_none() {
            // Adding a project starts Codex when it is installed, in the
            // background: its start lists every project's threads.
            let inner = self.clone();
            tokio::spawn(async move { inner.connect().await });
        }
        Ok(())
    }

    /// Antigravity or Claude Code is ready, or still being checked.
    fn native_in_use(&self) -> bool {
        Harness::ALL.into_iter().filter(|h| *h != Harness::Codex).any(|h| matches!(self.store.harness(h).install, InstallState::Ready { .. } | InstallState::Checking))
    }

    /// A project was removed: its Codex threads leave the snapshot.
    pub(crate) fn project_removed(&self, project: &ProjectId) {
        let session = self.session().ok();
        for id in self.store.thread_ids() {
            if self.store.thread(&id).is_some_and(|e| &e.project == project) {
                self.store.remove_thread(&id);
                // Taken in again if the project is added back: read afresh, nothing waiting.
                self.hooks.forget_thread(&id);
                if let Some(session) = &session {
                    session.forget_loaded(&id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_persist_and_keep_their_ids() {
        let dir = std::env::temp_dir().join(format!("chirality-projects-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let project = project_for(&dir.join("folder")).unwrap();
        assert_eq!(project, project_for(&dir.join("folder/.")).unwrap());
        assert_eq!(project.name, "folder");
        save(&dir, std::slice::from_ref(&project)).unwrap();
        assert_eq!(load(&dir).unwrap(), vec![project]);
        assert!(project_for(&dir.join("missing")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
