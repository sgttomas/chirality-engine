//! The Codex adapter's app-server: one Codex session at a time, started,
//! initialised, watched, restarted when it dies, and stopped.

#![deny(clippy::await_holding_lock)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::api::*;
use crate::harness::install::{Installs, Launchable};
use crate::hooks::EngineHooks;
use crate::once::Once;
use crate::restart::Handled;
use crate::protocol as p;
use crate::rpc::{Incoming, RpcClient, RpcError, Tap};
use crate::codex_store::CodexStore;
use crate::harness::Harnesses;
use crate::transport::{Connector, Stopper};

const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long shutdown waits for Codex to be reaped: its two seconds to end, then the kill.
const REAP_TIMEOUT: Duration = Duration::from_secs(5);
/// More deaths than this within [`DEATH_WINDOW`] and the engine stops restarting.
const MAX_DEATHS: usize = 3;
const DEATH_WINDOW: Duration = Duration::from_secs(60);
/// The engine's status, and what it says to every request, once it has shut down.
const SHUT_DOWN: &str = "the engine has shut down";

/// One connection to one Codex process.
pub(crate) struct Session {
    pub client: Arc<RpcClient>,
    pub generation: u64,
    pub(crate) stopper: Arc<dyn Stopper>,
    /// Stopped to move to another version: its end is not a death.
    pub(crate) retired: AtomicBool,
    /// True once its end has been handled: a replacement runs, or none will.
    pub(crate) done: tokio::sync::watch::Sender<bool>,
    /// Threads this process has started, resumed or forked, with the access
    /// Codex reported when it resumed or forked one.
    loaded: Mutex<HashMap<ThreadId, Option<Access>>>,
    /// Threads the engine started in this process and has not yet read, with
    /// the number of the last event before each started where it is known,
    /// else the core's number before it first told of the thread: Codex may
    /// not have kept their first message.
    unkept: Mutex<HashMap<ThreadId, Option<u64>>>,
}

impl Session {
    /// `None` if the thread is not loaded, else the access Codex loaded it with, if it said.
    pub fn loaded_access(&self, thread: &ThreadId) -> Option<Option<Access>> {
        self.loaded.lock().unwrap().get(thread).copied()
    }

    pub fn mark_loaded(&self, thread: &ThreadId, access: Option<Access>) {
        self.loaded.lock().unwrap().insert(thread.clone(), access);
    }

    /// Codex has unloaded the thread; the next turn resumes it.
    pub fn forget_loaded(&self, thread: &ThreadId) {
        self.loaded.lock().unwrap().remove(thread);
        self.unkept.lock().unwrap().remove(thread);
    }

    /// The engine has started the thread, after event number `seq`.
    #[cfg(test)]
    pub fn mark_unkept(&self, thread: &ThreadId, seq: u64) {
        self.unkept.lock().unwrap().insert(thread.clone(), Some(seq));
    }

    /// The engine has started the thread, after the event before the core first tells of it.
    pub fn mark_unborn(&self, thread: &ThreadId) {
        self.unkept.lock().unwrap().insert(thread.clone(), None);
    }

    /// While the thread has not been read: the number before it started, where known.
    pub fn unkept_since(&self, thread: &ThreadId) -> Option<Option<u64>> {
        self.unkept.lock().unwrap().get(thread).copied()
    }

    pub fn mark_kept(&self, thread: &ThreadId) {
        self.unkept.lock().unwrap().remove(thread);
    }

    pub async fn call<R: DeserializeOwned>(&self, method: &str, params: impl Serialize) -> Result<R> {
        self.client.request(method, params).await.map_err(engine_error)
    }

    pub async fn call_value(&self, method: &str, params: impl Serialize) -> Result<Value> {
        self.client.request_value(method, params).await.map_err(engine_error)
    }
}

pub(crate) fn engine_error(error: RpcError) -> EngineError {
    match error {
        RpcError::Closed => EngineError::CodexUnavailable { message: "Codex stopped".into() },
        other => EngineError::Codex { message: other.to_string() },
    }
}

pub(crate) struct Inner {
    pub store: Arc<CodexStore>,
    pub harnesses: Arc<Harnesses>,
    pub installs: Arc<Installs>,
    pub config: EngineConfig,
    pub(crate) connector: Arc<dyn Connector>,
    tap: Option<Tap>,
    pub(crate) current: Mutex<Option<Arc<Session>>>,
    /// The Codex being started, before it answers `initialize`: shutdown ends it.
    opening: Mutex<Option<Arc<dyn Stopper>>>,
    pub(crate) connected: Once<Result<()>>,
    shut: Once<()>,
    generation: AtomicU64,
    shutting_down: AtomicBool,
    /// Connection attempts under way, which shutdown waits for.
    attempts: tokio::sync::watch::Sender<usize>,
    /// The first checks of the harnesses' installations, which shutdown stops and waits for.
    probes: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// The Codex work running, which a move to another Codex version waits for.
    pub work: crate::codex_work::CodexWork,
    /// One move to another Codex version at a time.
    pub(crate) restarting: tokio::sync::Mutex<()>,
    /// A restart waits for Codex's work to end.
    pub(crate) restart_due: AtomicBool,
    /// How long Codex has to confirm that nothing runs, shortened by tests.
    #[cfg(test)]
    pub(crate) confirm: Mutex<Option<Duration>>,
    /// One check of a changed `active.json` entry at a time.
    pub(crate) verifying: tokio::sync::Mutex<()>,
    /// The ChatGPT sign-in under way, to cancel it.
    pub login: Mutex<Option<String>>,
    /// The application's tool calls being answered.
    pub tool_calls: crate::calls::Calls,
    pub admission: crate::turns::Admission,
    /// Built-in engine hooks wired from the crate root.
    pub hooks: Arc<dyn EngineHooks>,
}

impl Inner {
    /// The Codex adapter with the assembly's harnesses and installs, before any
    /// harness is checked: [`Inner::check_harnesses`] checks them, and starts
    /// Codex when it is due.
    pub fn new(config: EngineConfig, harnesses: Arc<Harnesses>, installs: Arc<Installs>, store: Arc<CodexStore>, connector: Arc<dyn Connector>, tap: Option<Tap>, hooks: Arc<dyn EngineHooks>) -> Arc<Inner> {
        let inner = Arc::new(Inner {
            store, harnesses, installs,
            config,
            connector,
            tap,
            current: Mutex::new(None),
            opening: Mutex::new(None),
            connected: Once::default(),
            shut: Once::default(),
            generation: AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
            attempts: tokio::sync::watch::channel(0).0,
            probes: Mutex::default(),
            work: Default::default(),
            restarting: Default::default(),
            restart_due: AtomicBool::new(false),
            #[cfg(test)]
            confirm: Mutex::new(None),
            verifying: Default::default(),
            login: Mutex::new(None),
            tool_calls: Default::default(),
            admission: Default::default(),
            hooks,
        });
        // A promotion or rollback of Codex moves it to that version once no Codex work runs.
        let weak = Arc::downgrade(&inner);
        *inner.installs.promoted.lock().unwrap() = Some(Box::new(move |harness| {
            if let Some(inner) = weak.upgrade().filter(|_| harness == Harness::Codex) {
                // A Codex installed now starts as at the engine's start; a running one moves once idle.
                inner.revive_connection();
                inner.checked(Harness::Codex);
                tokio::spawn(async move { inner.notice_codex().await });
            }
        }));
        inner
    }

    /// Checks each harness's installation without waiting: what needs nothing
    /// run is published at once, the rest is `Checking` until its probe, in a
    /// task of its own, finishes. A call for a harness waits for its own check
    /// only. Codex starts as its check finishes `Ready` with projects. `codex`
    /// is Codex's installation when the caller gives its connection (tests).
    pub fn check_harnesses(self: &Arc<Self>, codex: Option<InstallState>) {
        for harness in Harness::ALL {
            let given = if harness == Harness::Codex { codex.clone() } else { None };
            let known = given.or_else(|| self.installs.quick(harness));
            let managed = self.installs.managed(harness);
            let install = known.clone().unwrap_or(InstallState::Checking);
            self.installs.store().change_harness(harness, move |s| {
                s.managed = managed;
                s.install = install;
            });
            if known.is_some() {
                // Read as absent, so a later read that differs (one that cannot be read) is checked and published.
                if !(harness == Harness::Codex && codex.is_some()) && known == Some(InstallState::NotInstalled) && self.installs.shared(harness) {
                    self.installs.publish_found(harness, InstallState::NotInstalled, Some(crate::harness::folder::ActiveRead::Absent));
                }
                // No `active.json`, yet a folder: what a first install that crashed left is removed.
                if known == Some(InstallState::NotInstalled) && managed && self.installs.folder(harness).is_some_and(|f| f.is_dir()) {
                    let installs = self.installs.clone();
                    self.probes.lock().unwrap().push(tokio::spawn(async move { installs.prune(harness).await }));
                }
                self.checked(harness);
                continue;
            }
            let (inner, installs) = (Arc::downgrade(self), self.installs.clone());
            let probe = tokio::spawn(async move {
                let (state, found) = installs.inspect_found(harness).await;
                // Versions no process runs any more are removed as the engine starts.
                installs.prune(harness).await;
                match inner.upgrade() {
                    Some(inner) => inner.probed(harness, state, found).await,
                    None => {
                        installs.publish_found(harness, state, found);
                        installs.mark_checked(harness);
                    }
                }
            });
            self.probes.lock().unwrap().push(probe);
        }
    }

    /// A first check's result, published unless the engine has shut down
    /// (nothing a probe found is said after that; under the same lock as
    /// shutdown) or `active.json` changed since it was read (a rollback, a
    /// promotion). Then what it names now is checked, unless a check that
    /// read it has been published meanwhile.
    async fn probed(self: &Arc<Self>, harness: Harness, mut state: InstallState, mut found: Option<crate::harness::folder::ActiveRead>) {
        for _ in 0..crate::restart::PASSES {
            {
                let _current = self.current.lock().unwrap();
                if self.shutting_down.load(Ordering::SeqCst) {
                    self.installs.mark_checked(harness);
                    return;
                }
                if self.installs.publish_current(harness, state, found) {
                    break;
                }
            }
            if self.installs.found_read(harness).is_some_and(|read| Some(read) == self.installs.active_now(harness)) {
                break;
            }
            (state, found) = self.installs.inspect_found(harness).await;
        }
        self.checked(harness);
    }

    /// The harness's first check has finished; Codex starts if it is due.
    fn checked(self: &Arc<Self>, harness: Harness) {
        self.installs.mark_checked(harness);
        if harness == Harness::Codex && self.starts_codex_at_once() {
            let inner = self.clone();
            tokio::spawn(async move { inner.connect().await });
        }
    }

    /// Starts Codex and reads the account, models and each project's threads,
    /// once: every caller waits for the same start.
    pub async fn connect(self: &Arc<Self>) -> Result<()> {
        self.installs.checked(Harness::Codex).await;
        if self.is_shut_down() {
            return Err(EngineError::CodexUnavailable { message: SHUT_DOWN.into() });
        }
        self.before_connect().await;
        // A live Codex is used as it is, whatever a later start would find.
        if self.live_session().is_none()
            && let Some(message) = self.codex_unusable()
        {
            return Err(EngineError::CodexUnavailable { message });
        }
        let inner = self.clone();
        let started = self.connected.run(|| async move {
            let (session, incoming) = inner.open(None).await?;
            inner.read_account().await;
            inner.read_models().await;
            for project in inner.store.projects() {
                let _ = inner.list_threads(&project).await;
            }
            if inner.shutting_down.load(Ordering::SeqCst) {
                // Shut down while it read: not started.
                return Err(EngineError::CodexUnavailable { message: SHUT_DOWN.into() });
            }
            tokio::spawn(inner.clone().run(session, incoming));
            Ok(())
        });
        started.await.unwrap_or_else(|| Err(EngineError::CodexUnavailable { message: "the engine's start ended".into() }))?;
        // A start that held once is no answer while no Codex runs (it stopped, and was not started
        // again), nor while the one running has ended: a replacement under way is waited for.
        self.join_recovery().await;
        match self.live_session() {
            Some(_) => Ok(()),
            None => Err(self.session().err().unwrap_or_else(|| EngineError::CodexUnavailable { message: "Codex stopped".into() })),
        }
    }

    /// The running Codex, unless its connection has already ended.
    pub fn live_session(&self) -> Option<Arc<Session>> {
        self.current.lock().unwrap().clone().filter(|s| !s.client.has_ended())
    }

    pub fn session(&self) -> Result<Arc<Session>> {
        self.current.lock().unwrap().clone().ok_or_else(|| EngineError::CodexUnavailable {
            message: match (self.codex_unusable(), self.store.harness(Harness::Codex).runtime) {
                (Some(message), _) | (None, HarnessRuntime::Failed { message }) => message,
                _ => "Codex is starting".into(),
            },
        })
    }

    /// Why Codex cannot be started: it is being checked, not installed, too old, or unusable.
    pub fn codex_unusable(&self) -> Option<String> {
        crate::harness::install::unusable(Harness::Codex, &self.store.harness(Harness::Codex).install)
    }

    /// Codex's installation is ready and a project exists: Codex starts without being asked.
    pub fn starts_codex_at_once(&self) -> bool {
        self.codex_unusable().is_none() && !self.store.projects().is_empty()
    }

    /// Stops Codex, once; every caller waits for the same shutdown. It ends
    /// the running Codex and one still starting (each has two seconds, then is
    /// killed), stops each harness's first check (killing and reaping a
    /// version probe still running; nothing a check found is published after
    /// this begins), and returns once no connection attempt is under way, no
    /// application tool call of any session is still running, and each Codex
    /// has been reaped (waiting at most [`REAP_TIMEOUT`] for that). Under the
    /// same lock as a session's publication and an attempt's start.
    pub async fn shutdown(self: &Arc<Self>) {
        let inner = self.clone();
        self.shut.run(|| async move { inner.shut_down().await }).await;
    }

    async fn shut_down(&self) {
        let reaped = {
            let mut current = self.current.lock().unwrap();
            self.shutting_down.store(true, Ordering::SeqCst);
            self.store.change_harness(Harness::Codex, |s| {
                s.runtime = HarnessRuntime::Failed { message: SHUT_DOWN.into() };
                s.running_version = None;
            });
            let mut reaped = Vec::new();
            if let Some(session) = current.take() {
                session.client.close();
                session.stopper.stop();
                reaped.push(session.stopper.reaped());
            }
            if let Some(opening) = self.opening.lock().unwrap().take() {
                opening.stop();
                reaped.push(opening.reaped());
            }
            self.tool_calls.close();
            self.hooks.codex_stopped();
            // Every check and install stops, and nothing they find is published from here on.
            self.installs.shut();
            reaped
        };
        // Native admission closes before a call waiting for a first check is let go,
        // so none goes on to check again or open a session.
        let slots = self.harnesses.closing(None);
        let probes = std::mem::take(&mut *self.probes.lock().unwrap());
        for mut probe in probes {
            if tokio::time::timeout(REAP_TIMEOUT, &mut probe).await.is_err() {
                probe.abort();
                let _ = probe.await;
            }
        }
        self.installs.settle().await;
        for harness in Harness::ALL {
            self.installs.mark_checked(harness);
        }
        self.harnesses.closed(slots, None).await;
        // A restart or recovery under way sees the shutdown and ends, once the Codex it stopped is reaped.
        drop(self.restarting.lock().await);
        let _ = self.attempts.subscribe().wait_for(|n| *n == 0).await;
        self.tool_calls.idle().await;
        for reaped in reaped {
            let _ = tokio::time::timeout(REAP_TIMEOUT, reaped).await;
        }
    }

    /// A connection attempt, counted until it ends; none starts after shutdown.
    fn begin_attempt(&self) -> Result<Attempt<'_>> {
        let _current = self.current.lock().unwrap();
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EngineError::CodexUnavailable { message: SHUT_DOWN.into() });
        }
        self.attempts.send_modify(|n| *n += 1);
        Ok(Attempt(&self.attempts))
    }

    pub fn is_shut_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// Sets Codex's runtime unless the engine has shut down, whose runtime is
    /// the last. Only a running Codex has a running version.
    fn set_status(&self, runtime: HarnessRuntime) {
        let _current = self.current.lock().unwrap();
        if !self.shutting_down.load(Ordering::SeqCst) {
            self.store.change_harness(Harness::Codex, |s| {
                if runtime != HarnessRuntime::Running {
                    s.running_version = None;
                }
                s.runtime = runtime;
            });
        }
    }

    /// Starts Codex (`prepared`, when given) and makes it the running one. A restart
    /// pending once it runs (the active version changed while it started) follows once idle.
    pub(crate) async fn open(self: &Arc<Self>, prepared: Option<Launchable>) -> Result<(Arc<Session>, mpsc::UnboundedReceiver<Incoming>)> {
        let _attempt = self.begin_attempt()?;
        self.set_status(HarnessRuntime::Starting);
        let failed = |message: String| {
            self.set_status(HarnessRuntime::Failed { message: message.clone() });
            EngineError::CodexUnavailable { message }
        };
        let connection = self.connector.connect(prepared).await.map_err(failed)?;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        // Requests the connection delivered before ending are taken from no more.
        let calls = self.tool_calls.clone();
        let on_end: Box<dyn FnOnce() + Send> = Box::new(move || calls.close_session(generation));
        let (client, incoming, stopper) = RpcClient::start(connection, self.tap.clone(), Some(on_end));
        let stopper: Arc<dyn Stopper> = Arc::from(stopper);
        let refused = {
            let _current = self.current.lock().unwrap();
            let refused = self.shutting_down.load(Ordering::SeqCst);
            if !refused {
                *self.opening.lock().unwrap() = Some(stopper.clone());
            }
            refused
        };
        if refused {
            // Shutdown began as this Codex was spawned; it waits for this attempt, so for the reaping too.
            client.close();
            stopper.kill();
            let _ = tokio::time::timeout(REAP_TIMEOUT, stopper.reaped()).await;
            return Err(EngineError::CodexUnavailable { message: SHUT_DOWN.into() });
        }
        let _opening = Opening(&self.opening);
        let params = p::InitializeParams {
            client_info: p::ClientInfo { name: "chirality", title: "Chirality", version: env!("CARGO_PKG_VERSION") },
            capabilities: p::Capabilities { experimental_api: true, request_attestation: false, opt_out_notification_methods: vec!["turn/diff/updated"] },
        };
        let response = tokio::time::timeout(INITIALIZE_TIMEOUT, client.request::<p::InitializeResponse>("initialize", params)).await;
        let response = match response {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => {
                stopper.kill();
                return Err(failed(format!("Codex did not start: {error}")));
            }
            Err(_) => {
                stopper.kill();
                return Err(failed("Codex did not start in time".into()));
            }
        };
        client.notify("initialized", None).map_err(|e| failed(e.to_string()))?;
        let opened = {
            let mut current = self.current.lock().unwrap();
            if self.shutting_down.load(Ordering::SeqCst) {
                client.close();
                stopper.kill();
                Err(stopper.reaped())
            } else {
                let session = Arc::new(Session { client, generation, stopper, retired: AtomicBool::new(false), done: tokio::sync::watch::channel(false).0, loaded: Mutex::default(), unkept: Mutex::default() });
                *current = Some(session.clone());
                self.tool_calls.open(generation);
                let running = version(&response.user_agent);
                self.store.change_harness(Harness::Codex, |s| {
                    s.runtime = HarnessRuntime::Running;
                    s.running_version = Some(running);
                });
                Ok(session)
            }
        };
        let session = match opened {
            Ok(session) => session,
            Err(reaped) => {
                // Shutdown waits for this attempt, so for this Codex to be reaped too.
                let _ = tokio::time::timeout(REAP_TIMEOUT, reaped).await;
                return Err(EngineError::CodexUnavailable { message: SHUT_DOWN.into() });
            }
        };
        if self.store.harness(Harness::Codex).pending_restart {
            self.restart_when_idle();
        }
        Ok((session, incoming))
    }

    /// Handles what `session` sends until its connection ends; then, unless
    /// it was stopped (shutdown, or a move to another version), starts its
    /// replacement and goes on with that. Only its own session is acted on:
    /// a newer one that runs meanwhile is never this loop's.
    pub(crate) async fn run(self: Arc<Self>, mut session: Arc<Session>, mut incoming: mpsc::UnboundedReceiver<Incoming>) {
        let mut deaths: Vec<Instant> = Vec::new();
        let ended = |session: &Session| self.shutting_down.load(Ordering::SeqCst) || session.retired.load(Ordering::SeqCst);
        loop {
            while let Some(message) = incoming.recv().await {
                // What Codex sent is taken in once the core has room for what it says.
                self.store.ready().await;
                // A Codex stopped to move to another version, confirmed idle first: what it still sends is not acted on.
                if session.retired.load(Ordering::SeqCst) {
                    break;
                }
                match message {
                    Incoming::Notification { method, params } => self.on_notification(&method, params).await,
                    Incoming::Request { id, method, params } => self.on_request(session.generation, id, &method, params),
                }
                // Counted on its own client, even once it is no longer current.
                session.client.mark_handled();
            }
            session.client.stop_handling();
            // Callers that saw this end go on once it is handled, however this goes.
            let handled = Handled(session.clone());
            // Shut down, or stopped to move to another version: not a death.
            if ended(&session) {
                return;
            }
            // Its replacement is started as a restart is: a connection asked for meanwhile waits for it.
            let recovering = self.restarting.lock().await;
            {
                let mut current = self.current.lock().unwrap();
                if ended(&session) || !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &session)) {
                    return;
                }
                current.take();
            }
            self.work.reset();
            self.after_death(session.generation);
            deaths.retain(|at| at.elapsed() < DEATH_WINDOW);
            deaths.push(Instant::now());
            if deaths.len() > MAX_DEATHS {
                self.set_status(HarnessRuntime::Failed { message: "Codex keeps stopping".into() });
                return;
            }
            match self.open(None).await {
                Ok(next) => (session, incoming) = next,
                Err(_) => {
                    // No Codex runs: the next connection starts one again.
                    self.forget_connection();
                    return;
                }
            }
            drop((handled, recovering));
            // What Codex did while the engine could not hear it (a subagent it started, a
            // thread it ended) is in its listing, as at the start.
            for project in self.store.projects() {
                let _ = self.list_threads(&project).await;
            }
        }
    }
}

/// Clears the Codex being started when its start ends, however it ends.
struct Opening<'a>(&'a Mutex<Option<Arc<dyn Stopper>>>);

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().take();
    }
}

struct Attempt<'a>(&'a tokio::sync::watch::Sender<usize>);

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

/// `chirality/0.171.0 (Mac OS ...)` gives `0.171.0`.
fn version(user_agent: &str) -> String {
    let after = user_agent.split_once('/').map(|(_, rest)| rest).unwrap_or(user_agent);
    after.split_whitespace().next().unwrap_or(after).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_comes_from_the_user_agent() {
        assert_eq!(super::version("chirality/0.171.0 (Mac OS 27.2.0; arm64) unknown (chirality; 0.1.0)"), "0.171.0");
    }
}
