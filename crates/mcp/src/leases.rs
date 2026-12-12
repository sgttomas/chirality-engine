//! Per-caller turn leases. Admission belongs to the host's lease for the
//! calling thread: no field an MCP client sends selects a project, turn,
//! handler or destination, and the only caller a client may name is a thread
//! on a shared-process endpoint, which still needs its own active lease.
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};

use chirality_engine_core::api::{ProjectId, Result, ThreadId, TurnId};
use tokio::sync::watch;

use super::protocol::{Id, RpcError};
use super::{Attribution, Limits, Refusal, invalid};

/// MCP request IDs are unique for a client session, and each namespace is an
/// MCP server of its own: a client numbers each server's requests apart, as
/// Codex 0.174.0 does. Keep a bounded set of used tool request IDs per caller
/// and server; evicting one would permit a retry to change state twice.
pub(super) const CALLS_PER_PROCESS: usize = 65_536;

/// A request ID as the leases keep it: a number as it is, a text by a keyed
/// 128-bit digest. Every key is one size, so the record holds no text and
/// never grows past its reservation. A repeated ID always matches its key;
/// two texts share one only with negligible probability, which refuses the
/// later call and never admits a repeat.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Key {
    Number(i64),
    Text(u64, u64),
}

/// One entry of the record of request IDs.
pub(super) type Recorded = (Option<ThreadId>, usize, Key);

/// Names the caller of a call from the thread it names in `_meta.threadId`, if any.
type Resolve = fn(&Leases, Option<&str>) -> std::result::Result<ThreadId, RpcError>;

struct Lease {
    generation: u64,
    turn: TurnId,
    project: ProjectId,
    calls: usize,
    /// Each running call's cancellation, by its server and request ID.
    pending: HashMap<(usize, Key), watch::Sender<bool>>,
}

/// What an admitted call runs under.
pub(super) struct Admitted {
    pub thread: ThreadId,
    pub turn: TurnId,
    pub project: ProjectId,
    pub generation: u64,
    pub cancelled: watch::Receiver<bool>,
}

pub(super) struct Leases {
    attribution: Attribution,
    resolve: Resolve,
    closed: bool,
    /// The generation of the newest lease issued.
    issued: u64,
    /// A session-bound endpoint's thread, from its first lease on.
    session: Option<ThreadId>,
    active: HashMap<ThreadId, Lease>,
    running: usize,
    /// Each admitted call's request ID, by its caller (none on a session-bound
    /// endpoint, whose every call is its session's) and server.
    taken: HashSet<Recorded>,
    /// The most request IDs `taken` keeps.
    record: usize,
    /// The keys of text request IDs.
    digest: (RandomState, RandomState),
    /// A withdrawn lease's emptied map of running calls, for the next lease.
    spare: HashMap<(usize, Key), watch::Sender<bool>>,
}

fn shared(_: &Leases, named: Option<&str>) -> std::result::Result<ThreadId, RpcError> {
    named
        .map(|thread| ThreadId(thread.to_owned()))
        .ok_or_else(|| RpcError::refused(Refusal::NoActiveTurn, "The call names no thread in _meta.threadId."))
}

fn session_bound(leases: &Leases, _: Option<&str>) -> std::result::Result<ThreadId, RpcError> {
    leases.session.clone().ok_or_else(|| RpcError::refused(Refusal::NoActiveTurn, "There is no active turn for this call."))
}

impl Leases {
    pub fn new(attribution: Attribution) -> Self {
        let resolve: Resolve = match attribution {
            Attribution::SharedProcess => shared,
            Attribution::SessionBound => session_bound,
        };
        Self {
            attribution,
            resolve,
            closed: false,
            issued: 0,
            session: None,
            active: HashMap::new(),
            running: 0,
            taken: HashSet::new(),
            record: CALLS_PER_PROCESS,
            digest: (RandomState::new(), RandomState::new()),
            spare: HashMap::new(),
        }
    }

    fn key(&self, id: &Id) -> Key {
        match id {
            Id::Number(n) => Key::Number(*n),
            Id::Text(text) => Key::Text(self.digest.0.hash_one(text), self.digest.1.hash_one(text)),
        }
    }

    /// Ends `lease`: its running calls are cancelled, and its map is kept for the next.
    fn retire(&mut self, mut lease: Lease) {
        lease.pending.clear();
        if self.spare.capacity() == 0 {
            self.spare = lease.pending;
        }
    }

    /// A contained endpoint's: a record of at most `calls` request IDs, one
    /// lease and its map of `concurrent` running calls, all reserved now, so
    /// a call or a turn grows none of them.
    pub fn reserved(attribution: Attribution, calls: usize, concurrent: usize) -> Self {
        let mut leases = Self::new(attribution);
        leases.record = calls;
        leases.taken.reserve(calls);
        leases.active.reserve(1);
        leases.spare.reserve(concurrent);
        leases
    }

    /// Names a session-bound endpoint's thread before its first lease, which
    /// then takes it as `begin` would.
    pub fn hold(&mut self, thread: ThreadId) -> Result<()> {
        match &self.session {
            Some(own) if *own != thread => Err(invalid("The MCP bridge belongs to another thread.")),
            _ if self.attribution == Attribution::SharedProcess => Err(invalid("A shared-process MCP bridge serves many threads.")),
            _ => {
                self.session = Some(thread);
                Ok(())
            }
        }
    }

    pub fn attribution(&self) -> Attribution {
        self.attribution
    }

    pub fn issued(&self) -> u64 {
        self.issued
    }

    pub fn begin(&mut self, thread: ThreadId, turn: TurnId, project: ProjectId) -> Result<u64> {
        if self.closed {
            return Err(invalid("The MCP bridge has closed."));
        }
        if self.active.contains_key(&thread) {
            return Err(invalid("This thread's MCP turn is already active."));
        }
        if self.attribution == Attribution::SessionBound {
            if self.session.as_ref().is_some_and(|own| own != &thread) {
                return Err(invalid("The MCP bridge belongs to another thread."));
            }
            self.session.get_or_insert_with(|| thread.clone());
        }
        self.issued += 1;
        let lease = Lease {
            generation: self.issued,
            turn,
            project,
            calls: 0,
            pending: std::mem::take(&mut self.spare),
        };
        self.active.insert(thread, lease);
        Ok(self.issued)
    }

    pub fn active(&self, thread: &ThreadId, turn: &TurnId, project: &ProjectId) -> bool {
        self.active.get(thread).is_some_and(|l| &l.turn == turn && &l.project == project)
    }

    /// Withdraws `thread`'s lease if it is still the one of `generation`.
    /// Dropping its pending senders cancels its running calls.
    pub fn withdraw(&mut self, thread: &ThreadId, generation: u64) {
        if self.active.get(thread).is_some_and(|lease| lease.generation == generation)
            && let Some(lease) = self.active.remove(thread)
        {
            self.retire(lease);
        }
    }

    pub fn deactivate(&mut self) {
        for (_, lease) in std::mem::take(&mut self.active) {
            self.retire(lease);
        }
    }

    pub fn shutdown(&mut self) {
        self.closed = true;
        self.deactivate();
    }

    /// Admits a call to `server` whose request began (its headers arrived) when
    /// `issued_then` was the newest lease: a lease begun after that, such as
    /// the next turn's after a Stop, does not admit it.
    pub fn admit(
        &mut self,
        named: Option<&str>,
        server: usize,
        id: &Id,
        issued_then: u64,
        limits: &Limits,
    ) -> std::result::Result<Admitted, RpcError> {
        let thread = (self.resolve)(self, named)?;
        let lease = self
            .active
            .get(&thread)
            .filter(|lease| lease.generation <= issued_then)
            .ok_or_else(|| RpcError::refused(Refusal::NoActiveTurn, "There is no active turn for this call."))?;
        if lease.calls >= limits.calls_per_turn || self.running >= limits.concurrent_calls {
            return Err(RpcError::refused(Refusal::CallLimit, "The application tool call limit has been reached."));
        }
        if self.taken.len() >= self.record {
            return Err(RpcError::refused(Refusal::CallLimit, "The process's application tool call limit has been reached."));
        }
        let (caller, key) = ((self.attribution == Attribution::SharedProcess).then(|| thread.clone()), self.key(id));
        if !self.taken.insert((caller, server, key)) {
            return Err(RpcError::invalid(Refusal::RepeatedRequestId, "The tool request ID was already used."));
        }
        let (stop, cancelled) = watch::channel(false);
        let lease = self.active.get_mut(&thread).expect("admitted under the same lock");
        lease.calls += 1;
        lease.pending.insert((server, key), stop);
        self.running += 1;
        Ok(Admitted {
            turn: lease.turn.clone(),
            project: lease.project.clone(),
            generation: lease.generation,
            thread,
            cancelled,
        })
    }

    /// A call of `thread`'s lease `generation` to `server` has ended, however it ended.
    pub fn finish(&mut self, thread: &ThreadId, generation: u64, server: usize, id: &Id) {
        self.running -= 1;
        let key = self.key(id);
        if let Some(lease) = self.active.get_mut(thread).filter(|lease| lease.generation == generation) {
            lease.pending.remove(&(server, key));
        }
    }

    /// The client cancelled its request `id` to `server`; the caller is named as for a call.
    pub fn cancel(&mut self, named: Option<&str>, server: usize, id: &Id) {
        let Ok(thread) = (self.resolve)(self, named) else { return };
        let key = self.key(id);
        if let Some(stop) = self.active.get(&thread).and_then(|lease| lease.pending.get(&(server, key))) {
            stop.send_replace(true);
        }
    }
}

#[cfg(test)]
#[path = "leases_tests.rs"]
mod tests;
