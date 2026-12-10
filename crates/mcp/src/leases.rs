//! Per-caller turn leases. Admission belongs to the host's lease for the
//! calling thread: no field an MCP client sends selects a project, turn,
//! handler or destination, and the only caller a client may name is a thread
//! on a shared-process endpoint, which still needs its own active lease.
use std::collections::{HashMap, HashSet};

use chirality_engine_core::api::{ProjectId, Result, ThreadId, TurnId};
use tokio::sync::watch;

use super::protocol::{Id, RpcError};
use super::{Attribution, Limits, Refusal, invalid};

/// MCP request IDs are unique for a client session, and each namespace is an
/// MCP server of its own: a client numbers each server's requests apart, as
/// Codex 0.174.0 does. Keep a bounded set of used tool request IDs per caller
/// and server; evicting one would permit a retry to change state twice.
pub(super) const CALLS_PER_PROCESS: usize = 65_536;

/// Names the caller of a call from the thread it names in `_meta.threadId`, if any.
type Resolve = fn(&Leases, Option<&str>) -> std::result::Result<ThreadId, RpcError>;

struct Lease {
    generation: u64,
    turn: TurnId,
    project: ProjectId,
    calls: usize,
    /// Each running call's cancellation, by its server and request ID.
    pending: HashMap<(usize, Id), watch::Sender<bool>>,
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
    taken: HashSet<(Option<ThreadId>, usize, Id)>,
    /// The most request IDs `taken` keeps.
    record: usize,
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
        }
    }

    /// A contained endpoint's: a record of at most `calls` request IDs and
    /// one lease, both reserved now, so a call or a turn grows neither.
    pub fn reserved(attribution: Attribution, calls: usize) -> Self {
        let mut leases = Self::new(attribution);
        leases.record = calls;
        leases.taken.reserve(calls);
        leases.active.reserve(1);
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
            pending: HashMap::new(),
        };
        self.active.insert(thread, lease);
        Ok(self.issued)
    }

    /// Withdraws `thread`'s lease if it is still the one of `generation`.
    /// Dropping its pending senders cancels its running calls.
    pub fn withdraw(&mut self, thread: &ThreadId, generation: u64) {
        if self.active.get(thread).is_some_and(|lease| lease.generation == generation) {
            self.active.remove(thread);
        }
    }

    pub fn deactivate(&mut self) {
        self.active.clear();
    }

    pub fn shutdown(&mut self) {
        self.closed = true;
        self.active.clear();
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
        let caller = (self.attribution == Attribution::SharedProcess).then(|| thread.clone());
        if !self.taken.insert((caller, server, id.clone())) {
            return Err(RpcError::invalid(Refusal::RepeatedRequestId, "The tool request ID was already used."));
        }
        let (stop, cancelled) = watch::channel(false);
        let lease = self.active.get_mut(&thread).expect("admitted under the same lock");
        lease.calls += 1;
        lease.pending.insert((server, id.clone()), stop);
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
        if let Some(lease) = self.active.get_mut(thread).filter(|lease| lease.generation == generation) {
            lease.pending.remove(&(server, id.clone()));
        }
    }

    /// The client cancelled its request `id` to `server`; the caller is named as for a call.
    pub fn cancel(&mut self, named: Option<&str>, server: usize, id: &Id) {
        let Ok(thread) = (self.resolve)(self, named) else { return };
        if let Some(stop) = self.active.get(&thread).and_then(|lease| lease.pending.get(&(server, id.clone()))) {
            stop.send_replace(true);
        }
    }
}

#[cfg(test)]
#[path = "leases_tests.rs"]
mod tests;
