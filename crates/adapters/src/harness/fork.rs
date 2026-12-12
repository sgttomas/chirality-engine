//! A thread forked at a message, through its supplier's own session fork, and
//! one of a thread's subagents stopped.
//! Claude Code keeps a fork only once it is sent a message, so until then
//! the fork is held here, and where it was forked is kept in the routing index
//! (the thread and a message's id, no text): its first session launches as
//! Claude Code's fork, after a restart as well.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::{Harnesses, claude, invalid};
use crate::api::*;
use crate::ports::owner;
use chirality_engine_core::{ForkPoint, now};

/// The forks Claude Code does not keep yet, by thread.
#[derive(Default)]
pub struct Forks(Mutex<HashMap<ThreadId, Arc<claude::Fork>>>);

impl Forks {
    /// Takes the forks Claude Code has kept.
    fn take_kept(&self) -> Vec<ThreadId> {
        let mut forks = self.0.lock().unwrap();
        let kept: Vec<ThreadId> = forks.iter().filter(|(_, f)| f.kept.load(Ordering::Acquire)).map(|(id, _)| id.clone()).collect();
        forks.retain(|id, _| !kept.contains(id));
        kept
    }
}

impl Harnesses {
    /// The fork a session of `thread` begins as; none once Claude Code keeps
    /// it, which leaves where it was forked to Claude Code.
    pub(super) fn unkept(&self, thread: &ThreadId) -> Option<Arc<claude::Fork>> {
        let kept = self.forks.take_kept();
        for id in &kept {
            self.store.fork_point(id, None);
        }
        self.forks.0.lock().unwrap().get(thread).cloned()
    }

    /// The forks from before a restart, by where each was forked: each holds
    /// its source's conversation up to there, read when it opens.
    pub fn restore_forks(&self, forks: Vec<(ThreadId, ForkPoint)>) {
        let mut held = self.forks.0.lock().unwrap();
        for (id, point) in forks {
            let Some((_, from)) = point.from.0.split_once(':') else { continue };
            let fork = claude::Fork { from: from.to_owned(), at: point.at, held: None, kept: Arc::default() };
            held.entry(id).or_insert_with(|| Arc::new(fork));
        }
    }

    /// A new thread whose conversation is `thread`'s up to and including the
    /// turn `through`, which has ended; `thread` stays as it is.
    pub async fn fork(&self, thread: &ThreadId, through: &TurnId) -> Result<ThreadId> {
        let mut record = self.record(thread)?;
        if let Some(saved) = &mut record.settings {
            super::selections::forget_full_access(&mut saved.values);
        }
        let harness = owner(thread);
        if self.unkept(thread).is_some() {
            return Err(invalid("Send this thread a message before forking it."));
        }
        let key = self.key(&record.project, harness, Some(thread))?;
        let slot = self.slot(&key)?;
        let entry = self.opened(&slot, &key, super::Opening::Current).await?;
        let open = entry.as_ref().unwrap();
        let turns = open.live.lock().unwrap().turns.clone();
        let at = turns.iter().position(|t| &t.id == through).ok_or_else(|| EngineError::NotFound { what: format!("turn {}", through.0) })?;
        if turns[at].state == TurnState::Running {
            return Err(invalid("A turn can be forked once it has ended."));
        }
        let cut = open.session.fork_point(through).ok_or_else(|| invalid("This turn has no reply to fork from."))?;
        let turns = turns[..=at].to_vec();
        let cuts = turns.iter().filter_map(|t| Some((t.id.clone(), open.session.fork_point(&t.id)?))).collect();
        let point = ForkPoint { from: thread.clone(), at: cut.clone() };
        let fork = claude::Fork { from: open.session.id().to_owned(), at: cut, held: Some((turns, cuts)), kept: Arc::new(AtomicBool::new(false)) };
        drop(entry);
        let id = ThreadId(format!("{}:{}", harness.prefix(), self.new_session()));
        self.forks.0.lock().unwrap().insert(id.clone(), Arc::new(fork));
        self.store.publish_native(ThreadSummary {
            harness,
            id: id.clone(),
            project: record.project,
            title: record.title,
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: Some(thread.clone()),
            subagent: None,
            assigned_by: None,
            updated_at: now(),
            settings: record.settings,
        });
        self.store.fork_point(&id, Some(point));
        Ok(id)
    }

    /// Stops the subagent `task` in the thread's open session; the turn it is in goes on.
    pub async fn stop_subagent(&self, thread: &ThreadId, task: &str) -> Result<()> {
        let record = self.record(thread)?;
        let key = self.key(&record.project, owner(thread), Some(thread))?;
        let slot = self.slot(&key)?;
        let session = slot.open.lock().await.as_ref().map(|open| open.session.clone());
        let session = session.ok_or_else(|| invalid("That subagent is not running."))?;
        slot.during(session.stop_subagent(task)).await
    }

    /// The forks Claude Code has kept leave where they were forked to it; the
    /// others stay as they are, to be made once they are sent a message.
    pub(super) fn settle_forks(&self) {
        for id in self.forks.take_kept() {
            self.store.fork_point(&id, None);
        }
    }

    /// The id a new session takes: the one tests name, or a new one.
    fn new_session(&self) -> String {
        #[cfg(any(test, feature = "testkit"))]
        if let Some(named) = self.suppliers.get().and_then(|s| s.new_session()) {
            return named;
        }
        uuid::Uuid::new_v4().to_string()
    }
}
