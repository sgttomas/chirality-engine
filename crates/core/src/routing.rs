//! The routing index: for every thread the engine routes, on any harness,
//! what it takes to find and open the thread again after a restart (its
//! harness, project, the supplier's own id, settings, title and recency) and
//! nothing said in it. It is kept in the state folder, and read and written
//! only here. A write goes whole to a file beside the index, which then
//! replaces it, so a write that is interrupted leaves the index as it was.

#![deny(clippy::await_holding_lock)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::api::*;

const FILE: &str = "routing.json";
/// Where a write is made whole before it replaces the index.
const STAGED: &str = "routing.json.tmp";

/// The settings a thread was made with, or the person last chose for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Chosen {
    Turn(TurnSettings),
    Harness(HarnessSettings),
}

/// One thread, as the index keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Route {
    harness: Harness,
    project: ProjectId,
    /// The supplier's own id of the thread.
    native: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settings: Option<Chosen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    updated_at: i64,
    /// The thread whose agent started this one, for a supplier's subagent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<ThreadId>,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    threads: Vec<Route>,
}

impl Route {
    /// The route of a thread `harness`'s adapter told of; `None` for an id that is not of that harness.
    fn of(harness: Harness, thread: &ThreadSummary) -> Option<Route> {
        let native = match harness {
            Harness::Codex => thread.id.0.clone(),
            _ => thread.id.0.strip_prefix(harness.prefix())?.strip_prefix(':')?.to_string(),
        };
        let settings = thread.harness_settings.clone().map(Chosen::Harness).or_else(|| thread.settings.clone().map(Chosen::Turn));
        let parent = thread.subagent.as_ref().map(|s| s.parent.clone());
        Some(Route { harness, project: thread.project.clone(), native, settings, title: thread.title.clone(), updated_at: thread.updated_at, parent })
    }

    fn id(&self) -> ThreadId {
        match self.harness {
            Harness::Codex => ThreadId(self.native.clone()),
            harness => ThreadId(format!("{}:{}", harness.prefix(), self.native)),
        }
    }

    /// The thread as recorded: idle, read, and nothing more known of it until its supplier says.
    fn summary(&self) -> ThreadSummary {
        let (settings, harness_settings) = match self.settings.clone() {
            Some(Chosen::Turn(settings)) => (Some(settings), None),
            Some(Chosen::Harness(settings)) => (None, Some(settings)),
            None => (None, None),
        };
        ThreadSummary {
            harness: (self.harness != Harness::Codex).then_some(self.harness),
            harness_settings,
            id: self.id(),
            project: self.project.clone(),
            title: self.title.clone(),
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: None,
            subagent: self.parent.clone().map(|parent| Subagent { parent, path: String::new(), nickname: None }),
            assigned_by: None,
            updated_at: self.updated_at,
            settings,
        }
    }
}

/// A change of the index, made as the store applies an adapter's changes.
pub(crate) enum Change {
    /// A thread `Harness`'s adapter told of, in a project the engine has.
    Record(Harness, Box<ThreadSummary>),
    /// A thread that has ended, in a project the engine still has.
    Forget(ThreadId),
}

#[derive(Default)]
struct Held {
    routes: BTreeMap<ThreadId, Route>,
    /// A change not yet on disk: the last write failed.
    unsaved: bool,
}

pub(crate) struct Routes {
    dir: PathBuf,
    held: Mutex<Held>,
}

impl Routes {
    /// The index in `dir`; none yet is an empty one. A file left from an interrupted write is not read.
    pub fn load(dir: &Path) -> Result<Routes> {
        let routes = match std::fs::read(dir.join(FILE)) {
            Ok(bytes) => serde_json::from_slice::<Stored>(&bytes).map_err(|e| unreadable(&e))?.threads,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(unreadable(&e)),
        };
        let routes = routes.into_iter().map(|r| (r.id(), r)).collect();
        Ok(Routes { dir: dir.to_path_buf(), held: Mutex::new(Held { routes, unsaved: false }) })
    }

    /// The harness a thread is routed to.
    pub fn harness(&self, id: &ThreadId) -> Option<Harness> {
        self.held.lock().unwrap().routes.get(id).map(|r| r.harness)
    }

    /// Each harness's threads in `project`, as recorded, newest first.
    pub fn recorded(&self, project: &ProjectId) -> Vec<(Harness, ThreadSummary)> {
        let held = self.held.lock().unwrap();
        let mut routes: Vec<&Route> = held.routes.values().filter(|r| &r.project == project).collect();
        routes.sort_by_key(|r| std::cmp::Reverse(r.updated_at));
        routes.into_iter().map(|r| (r.harness, r.summary())).collect()
    }

    /// Applies `changes`, and writes the index once if they changed it (or a write before failed).
    /// A write that fails leaves the index on disk as it was; the next change writes it again.
    pub fn apply(&self, changes: Vec<Change>) {
        let mut held = self.held.lock().unwrap();
        let mut changed = held.unsaved;
        for change in changes {
            changed |= match change {
                Change::Record(harness, thread) => match Route::of(harness, &thread) {
                    Some(route) if held.routes.get(&thread.id) != Some(&route) => {
                        held.routes.insert(thread.id.clone(), route);
                        true
                    }
                    _ => false,
                },
                Change::Forget(id) => held.routes.remove(&id).is_some(),
            };
        }
        if changed {
            held.unsaved = self.save(&held.routes).is_err();
        }
    }

    fn save(&self, routes: &BTreeMap<ThreadId, Route>) -> std::io::Result<()> {
        let stored = Stored { threads: routes.values().cloned().collect() };
        let bytes = serde_json::to_vec_pretty(&stored).expect("routes serialise");
        stage(&self.dir, &bytes)?;
        replace(&self.dir)
    }
}

fn unreadable(e: &dyn std::fmt::Display) -> EngineError {
    EngineError::Invalid { message: format!("{FILE} cannot be read: {e}") }
}

/// Writes `bytes` whole to the staged file and to the disk.
fn stage(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut file = std::fs::File::create(dir.join(STAGED))?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// The staged file becomes the index in one step; the folder is written to the disk after it.
fn replace(dir: &Path) -> std::io::Result<()> {
    std::fs::rename(dir.join(STAGED), dir.join(FILE))?;
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
#[path = "routing_tests.rs"]
mod tests;
