//! The routing index: for every thread the engine routes, on any harness,
//! what it takes to find and open the thread again after a restart (its
//! harness, project, the supplier's own id, settings, title and recency),
//! the thread that assigned it and whether that assignment is closed, and
//! nothing said in it. It is kept in the state folder, and read and written
//! only here. Engines that share the folder each write only their own changes,
//! over the index as it is on disk, one at a time under a lock file. A write
//! goes whole to a file beside the index, which then replaces it, so a write
//! that is interrupted leaves the index as it was.

#![deny(clippy::await_holding_lock)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::api::*;
use crate::sink::ForkPoint;

const FILE: &str = "routing.json";
/// Where a write is made whole before it replaces the index; one writer at a time holds the lock.
const STAGED: &str = "routing.json.tmp";
/// The lock every engine sharing the folder takes to write.
const LOCK: &str = "routing.lock";

/// One thread, as the index keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Route {
    harness: Harness,
    project: ProjectId,
    /// The supplier's own id of the thread.
    native: String,
    /// The settings it was made with, or the person last chose for it, read
    /// from either form the index has kept them in. Ones that cannot be read
    /// are not kept: the thread keeps its route.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    settings: Option<TurnSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    updated_at: i64,
    /// The thread whose agent started this one, for a supplier's subagent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<ThreadId>,
    /// The thread whose agent assigned this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assigned_by: Option<ThreadId>,
    /// The assigner has closed the assignment: no more reports go to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    closed: bool,
    /// Where it was forked, until its supplier has made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fork: Option<ForkPoint>,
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
        let settings = thread.settings.clone();
        let parent = thread.subagent.as_ref().map(|s| s.parent.clone());
        Some(Route { harness, project: thread.project.clone(), native, settings, title: thread.title.clone(), updated_at: thread.updated_at, parent, assigned_by: None, closed: false, fork: None })
    }

    fn id(&self) -> ThreadId {
        match self.harness {
            Harness::Codex => ThreadId(self.native.clone()),
            harness => ThreadId(format!("{}:{}", harness.prefix(), self.native)),
        }
    }

    /// The thread as recorded: idle, read, and nothing more known of it until its supplier says.
    fn summary(&self) -> ThreadSummary {
        ThreadSummary {
            harness: self.harness,
            id: self.id(),
            project: self.project.clone(),
            title: self.title.clone(),
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: self.fork.as_ref().map(|f| f.from.clone()),
            subagent: self.parent.clone().map(|parent| Subagent { parent, path: String::new(), nickname: None }),
            assigned_by: self.assigned_by.clone(),
            updated_at: self.updated_at,
            settings: self.settings.clone(),
        }
    }
}

/// Settings as the index records them: in one form for every harness, or as
/// an engine before that recorded them, a Codex turn's or a session harness's
/// selections.
#[derive(Deserialize)]
#[serde(untagged)]
enum Recorded {
    Shared(TurnSettings),
    Earlier(Earlier),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Earlier {
    Turn { model: String, effort: Option<String>, access: Access },
    Harness { values: BTreeMap<String, String> },
}

impl From<Recorded> for TurnSettings {
    /// A Codex turn's model and reasoning level are its selections `model` and
    /// `effort`; a session harness's access was never recorded.
    fn from(recorded: Recorded) -> TurnSettings {
        match recorded {
            Recorded::Shared(settings) => settings,
            Recorded::Earlier(Earlier::Turn { model, effort, access }) => {
                let values = [("model".to_string(), Some(model)), ("effort".to_string(), effort)].into_iter().filter_map(|(k, v)| Some((k, v?))).collect();
                TurnSettings { access, values }
            }
            Recorded::Earlier(Earlier::Harness { values }) => TurnSettings { access: Access::Unknown, values },
        }
    }
}

/// Settings as recorded, or none where they cannot be read as settings.
fn readable<'de, D: serde::Deserializer<'de>>(recorded: D) -> std::result::Result<Option<TurnSettings>, D::Error> {
    let value = serde_json::Value::deserialize(recorded)?;
    Ok(serde_json::from_value::<Recorded>(value).ok().map(TurnSettings::from))
}

/// A change of the index, made as the store applies an adapter's changes.
pub(crate) enum Change {
    /// A thread `Harness`'s adapter told of, in a project the engine has.
    Record(Harness, Box<ThreadSummary>),
    /// A thread that has ended, in a project the engine still has.
    Forget(ThreadId),
    /// The first thread was assigned by the second, under the title the
    /// assignment gave it where the thread has none.
    Assigned(ThreadId, ThreadId, Option<String>),
    /// The assignment of the thread was closed.
    Closed(ThreadId),
    /// The first thread was assigned by the second before the index kept
    /// assignments, as its first message says: held in memory alone until
    /// whether it was closed is read.
    Recovered(ThreadId, ThreadId),
    /// The assignment found from the thread's first message was not closed: it is recorded.
    Confirmed(ThreadId),
    /// Where the thread was forked, until its supplier has made it.
    Fork(ThreadId, Option<ForkPoint>),
}

struct Held {
    routes: BTreeMap<ThreadId, Route>,
    /// Assignments found from threads' first messages whose close is not yet
    /// read, by thread, with their assigners: in memory, never written.
    recovered: BTreeMap<ThreadId, ThreadId>,
    /// This engine's changes not yet on disk: a route, or `None` for one removed.
    pending: BTreeMap<ThreadId, Option<Route>>,
}

impl Held {
    /// Keeps `route` for the thread, to be written, where it changes what is kept.
    fn put(&mut self, id: &ThreadId, route: Option<Route>) {
        if let Some(route) = route.filter(|r| self.routes.get(id) != Some(r)) {
            self.routes.insert(id.clone(), route.clone());
            self.pending.insert(id.clone(), Some(route));
        }
    }
}

pub(crate) struct Routes {
    dir: PathBuf,
    held: Mutex<Held>,
}

impl Routes {
    /// The index in `dir`; none yet is an empty one. A file left from an interrupted write is not read.
    pub fn load(dir: &Path) -> Result<Routes> {
        let routes = read(dir).map_err(|e| EngineError::Invalid { message: format!("{FILE} cannot be read: {e}") })?;
        Ok(Routes { dir: dir.to_path_buf(), held: Mutex::new(Held { routes, recovered: BTreeMap::new(), pending: BTreeMap::new() }) })
    }

    /// The harness a thread is routed to.
    pub fn harness(&self, id: &ThreadId) -> Option<Harness> {
        self.held.lock().unwrap().routes.get(id).map(|r| r.harness)
    }

    /// The thread that assigned this one, and whether it has closed the assignment.
    /// The title recorded for the thread.
    pub fn title(&self, id: &ThreadId) -> Option<String> {
        self.held.lock().unwrap().routes.get(id).and_then(|r| r.title.clone())
    }

    pub fn assignment(&self, id: &ThreadId) -> (Option<ThreadId>, bool) {
        let held = self.held.lock().unwrap();
        match held.routes.get(id).map(|r| (r.assigned_by.clone(), r.closed)) {
            Some((None, _)) | None => (held.recovered.get(id).cloned(), false),
            Some(recorded) => recorded,
        }
    }

    /// Whether the thread's assignment was found from its first message and its close is not yet read.
    pub fn unconfirmed(&self, id: &ThreadId) -> bool {
        self.held.lock().unwrap().recovered.contains_key(id)
    }

    /// Each harness's threads in `project`, as recorded, newest first; at the
    /// same recency (whole seconds), the later id first, as Codex's ids rise with time.
    pub fn recorded(&self, project: &ProjectId) -> Vec<(Harness, ThreadSummary)> {
        let held = self.held.lock().unwrap();
        let mut routes: Vec<&Route> = held.routes.values().filter(|r| &r.project == project).collect();
        routes.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.native.cmp(&a.native)));
        routes.into_iter().map(|r| (r.harness, r.summary())).collect()
    }

    /// The points each harness's threads in `project` were forked at, for those their suppliers have not made yet.
    pub fn forks(&self, project: &ProjectId) -> Vec<(Harness, ThreadId, ForkPoint)> {
        let held = self.held.lock().unwrap();
        let forks = held.routes.values().filter(|r| &r.project == project);
        forks.filter_map(|r| Some((r.harness, r.id(), r.fork.clone()?))).collect()
    }

    /// Applies `changes`, and writes those that changed a route, with any a
    /// write before could not. A write that fails leaves the index on disk as
    /// it was; the next change, or [`Routes::save`], writes it again.
    pub fn apply(&self, changes: Vec<Change>) {
        let mut held = self.held.lock().unwrap();
        for change in changes {
            match change {
                Change::Record(harness, thread) => {
                    let kept = held.routes.get(&thread.id).map(|r| (r.assigned_by.clone(), r.closed, r.fork.clone()));
                    // An assignment is the engine's to record, never an adapter's to set or drop; a fork point stays until it is cleared.
                    let route = Route::of(harness, &thread).map(|route| match kept {
                        Some((assigned_by, closed, fork)) => Route { assigned_by, closed, fork, ..route },
                        None => route,
                    });
                    held.put(&thread.id, route);
                }
                Change::Fork(id, fork) => {
                    let route = held.routes.get(&id).cloned().map(|route| Route { fork, ..route });
                    held.put(&id, route);
                }
                Change::Forget(id) => {
                    held.recovered.remove(&id);
                    if held.routes.remove(&id).is_some() {
                        held.pending.insert(id, None);
                    }
                }
                Change::Assigned(id, by, title) => {
                    held.recovered.remove(&id);
                    let route = held.routes.get(&id).cloned().map(|route| Route { assigned_by: Some(by), closed: false, title: route.title.clone().or(title), ..route });
                    held.put(&id, route);
                }
                // A recovered assignment is recorded, as closed or not, once that is read.
                Change::Closed(id) => {
                    let recovered = held.recovered.remove(&id);
                    let route = held.routes.get(&id).cloned().map(|route| Route { assigned_by: route.assigned_by.clone().or(recovered), closed: true, ..route });
                    held.put(&id, route);
                }
                Change::Recovered(id, by) => {
                    held.recovered.insert(id, by);
                }
                Change::Confirmed(id) => {
                    let recovered = held.recovered.remove(&id);
                    let route = held.routes.get(&id).cloned().map(|route| Route { assigned_by: route.assigned_by.clone().or(recovered), ..route });
                    held.put(&id, route);
                }
            }
        }
        self.write(&mut held);
    }

    /// Writes what a write before could not, if anything.
    pub fn save(&self) {
        let mut held = self.held.lock().unwrap();
        self.write(&mut held);
    }

    fn write(&self, held: &mut Held) {
        if !held.pending.is_empty() && self.merge(&held.pending).is_ok() {
            held.pending.clear();
        }
    }

    /// Under the lock, the index on disk with `pending` over it, written
    /// whole in its place: what other engines wrote of their own threads stays.
    fn merge(&self, pending: &BTreeMap<ThreadId, Option<Route>>) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let lock = std::fs::File::options().create(true).truncate(false).write(true).open(self.dir.join(LOCK))?;
        lock.lock()?;
        let mut routes = read(&self.dir)?;
        for (id, route) in pending {
            match route {
                Some(route) => routes.insert(id.clone(), route.clone()),
                None => routes.remove(id),
            };
        }
        let bytes = serde_json::to_vec_pretty(&Stored { threads: routes.into_values().collect() }).expect("routes serialise");
        stage(&self.dir, &bytes)?;
        replace(&self.dir)
    }
}

/// The index on disk in `dir`, by thread; none yet is an empty one.
fn read(dir: &Path) -> std::io::Result<BTreeMap<ThreadId, Route>> {
    let routes = match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice::<Stored>(&bytes).map_err(std::io::Error::other)?.threads,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    Ok(routes.into_iter().map(|r| (r.id(), r)).collect())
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
