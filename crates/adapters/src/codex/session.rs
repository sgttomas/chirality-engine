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
use crate::installed::{Installed, Launchable, unusable};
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

/// Resuming an active thread establishes its session, but not idleness.
/// Keep the observation even when a different operation did the loading.
pub(super) struct Loaded {
    pub access: Option<Access>,
    pub idle_seen: AtomicBool,
    /// After a conditional start, idle status can precede the actual
    /// completion even when Codex did not announce the turn's start.
    pub awaiting_end: Mutex<Option<TurnId>>,
}

/// One connection to one Codex process.
pub struct Session {
    pub client: Arc<RpcClient>,
    pub generation: u64,
    pub stopper: Arc<dyn Stopper>,
    /// Stopped to move to another version: its end is not a death.
    pub retired: AtomicBool,
    /// True once its end has been handled: a replacement runs, or none will.
    pub(crate) done: tokio::sync::watch::Sender<bool>,
    /// Threads this process has started, resumed or forked, with the access
    /// Codex reported when it resumed or forked one.
    loaded: Mutex<HashMap<ThreadId, Arc<Loaded>>>,
    /// Threads the engine started in this process and has not yet read, with
    /// the number of the last event before each started where it is known,
    /// else the core's number before it first told of the thread: Codex may
    /// not have kept their first message.
    unkept: Mutex<HashMap<ThreadId, Option<u64>>>,
    /// One load of a thread at a time in this process: its start, resume or
    /// fork asks for its external headers once, and a second caller finds it loaded.
    loading: Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<()>>>>,
}

impl Session {
    /// The lock a load of `thread` in this process holds.
    pub(crate) fn loading(&self, thread: &ThreadId) -> Arc<tokio::sync::Mutex<()>> {
        self.loading.lock().unwrap().entry(thread.clone()).or_default().clone()
    }

    pub(super) fn loaded(&self, thread: &ThreadId) -> Option<Arc<Loaded>> {
        self.loaded.lock().unwrap().get(thread).cloned()
    }

    pub fn mark_loaded(&self, thread: &ThreadId, access: Option<Access>) {
        self.remember_load(thread, access, true);
    }

    pub(super) fn remember_load(&self, thread: &ThreadId, access: Option<Access>, idle_seen: bool) -> Arc<Loaded> {
        let loaded = Arc::new(Loaded { access, idle_seen: AtomicBool::new(idle_seen), awaiting_end: Mutex::default() });
        self.loaded.lock().unwrap().insert(thread.clone(), loaded.clone());
        loaded
    }

    /// Neither dispatch nor a late answer can claim a subsequent load.
    pub(super) fn on_load(&self, thread: &ThreadId, expected: &Arc<Loaded>, apply: impl FnOnce()) -> bool {
        let loaded = self.loaded.lock().unwrap();
        if !loaded.get(thread).is_some_and(|current| Arc::ptr_eq(current, expected)) {
            return false;
        }
        apply();
        true
    }

    pub(super) fn completed(&self, thread: &ThreadId, turn: &TurnId) {
        if let Some(loaded) = self.loaded(thread) {
            loaded.awaiting_end.lock().unwrap().take_if(|id| id == turn);
        }
    }

    /// Codex has unloaded the thread; the next turn resumes it.
    pub fn forget_loaded(&self, thread: &ThreadId) {
        self.loaded.lock().unwrap().remove(thread);
        self.unkept.lock().unwrap().remove(thread);
    }

    /// The engine has started the thread, after event number `seq`.
    #[cfg(any(test, feature = "testkit"))]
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
        RpcError::Closed => EngineError::Unavailable { harness: Harness::Codex, message: "Codex stopped".into() },
        other => EngineError::Supplier { harness: Harness::Codex, message: other.to_string() },
    }
}

pub struct Inner {
    pub store: Arc<CodexStore>,
    pub harnesses: Arc<Harnesses>,
    pub installs: Arc<dyn Installed>,
    pub config: EngineConfig,
    pub(crate) connector: Arc<dyn Connector>,
    tap: Option<Tap>,
    pub current: Mutex<Option<Arc<Session>>>,
    /// The Codex being started, before it answers `initialize`: shutdown ends it.
    opening: Mutex<Option<Arc<dyn Stopper>>>,
    pub connected: Once<Result<()>>,
    shut: Once<()>,
    generation: AtomicU64,
    shutting_down: AtomicBool,
    /// Connection attempts under way, which shutdown waits for.
    attempts: tokio::sync::watch::Sender<usize>,
    /// The Codex work running, which a move to another Codex version waits for.
    pub work: crate::codex_work::CodexWork,
    /// One move to another Codex version at a time.
    pub restarting: tokio::sync::Mutex<()>,
    /// A restart waits for Codex's work to end.
    pub restart_due: AtomicBool,
    /// How long Codex has to confirm that nothing runs, shortened by tests.
    #[cfg(any(test, feature = "testkit"))]
    pub confirm: Mutex<Option<Duration>>,
    /// One check of a changed `active.json` entry at a time.
    pub(crate) verifying: tokio::sync::Mutex<()>,
    /// The ChatGPT sign-in under way, to cancel it.
    pub login: Mutex<Option<String>>,
    pub admission: crate::turns::Admission,
    /// The application's tools, served to the running Codex's threads.
    pub plane: Arc<crate::plane::Plane>,
}

impl Inner {
    /// The Codex adapter with the assembly's harnesses and installs, before any
    /// harness is checked: the assembly checks them, and [`Inner::checked`]
    /// starts Codex when it is due.
    pub fn new(config: EngineConfig, harnesses: Arc<Harnesses>, installs: Arc<dyn Installed>, store: Arc<CodexStore>, connector: Arc<dyn Connector>) -> Arc<Inner> {
        Self::made(config, harnesses, installs, store, connector, None)
    }

    /// [`Inner::new`], every frame its connections carry told to `tap` (tests record them).
    #[cfg(feature = "testkit")]
    pub fn tapped(config: EngineConfig, harnesses: Arc<Harnesses>, installs: Arc<dyn Installed>, store: Arc<CodexStore>, connector: Arc<dyn Connector>, tap: Option<Tap>) -> Arc<Inner> {
        Self::made(config, harnesses, installs, store, connector, tap)
    }

    fn made(config: EngineConfig, harnesses: Arc<Harnesses>, installs: Arc<dyn Installed>, store: Arc<CodexStore>, connector: Arc<dyn Connector>, tap: Option<Tap>) -> Arc<Inner> {
        let plane = Arc::new(crate::plane::Plane::new(harnesses.served()));
        Arc::new(Inner {
            store, harnesses, installs,
            plane,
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
            work: Default::default(),
            restarting: Default::default(),
            restart_due: AtomicBool::new(false),
            #[cfg(any(test, feature = "testkit"))]
            confirm: Mutex::new(None),
            verifying: Default::default(),
            login: Mutex::new(None),
            admission: Default::default(),
        })
    }

    /// Runs `publish` unless the engine has shut down, under the same lock as
    /// shutdown: nothing published this way follows it.
    pub fn unless_shut_down<T>(&self, publish: impl FnOnce() -> T) -> Option<T> {
        let _current = self.current.lock().unwrap();
        (!self.shutting_down.load(Ordering::SeqCst)).then(publish)
    }

    /// The harness's first check has finished; Codex starts if it is due.
    pub fn checked(self: &Arc<Self>, harness: Harness) {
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
            return Err(EngineError::Unavailable { harness: Harness::Codex, message: SHUT_DOWN.into() });
        }
        self.before_connect().await;
        // A live Codex is used as it is, whatever a later start would find.
        if self.live_session().is_none()
            && let Some(message) = self.codex_unusable()
        {
            return Err(EngineError::Unavailable { harness: Harness::Codex, message });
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
                return Err(EngineError::Unavailable { harness: Harness::Codex, message: SHUT_DOWN.into() });
            }
            tokio::spawn(inner.clone().run(session, incoming));
            Ok(())
        });
        started.await.unwrap_or_else(|| Err(EngineError::Unavailable { harness: Harness::Codex, message: "the engine's start ended".into() }))?;
        // A start that held once is no answer while no Codex runs (it stopped, and was not started
        // again), nor while the one running has ended: a replacement under way is waited for.
        self.join_recovery().await;
        match self.live_session() {
            Some(_) => Ok(()),
            None => Err(self.session().err().unwrap_or_else(|| EngineError::Unavailable { harness: Harness::Codex, message: "Codex stopped".into() })),
        }
    }

    /// The running Codex, unless its connection has already ended.
    pub fn live_session(&self) -> Option<Arc<Session>> {
        self.current.lock().unwrap().clone().filter(|s| !s.client.has_ended())
    }

    pub fn session(&self) -> Result<Arc<Session>> {
        self.current.lock().unwrap().clone().ok_or_else(|| EngineError::Unavailable {
            harness: Harness::Codex,
            message: match (self.codex_unusable(), self.store.harness(Harness::Codex).runtime) {
                (Some(message), _) | (None, HarnessRuntime::Failed { message }) => message,
                _ => "Codex is starting".into(),
            },
        })
    }

    /// Why Codex cannot be started: it is being checked, not installed, too old, or unusable.
    pub fn codex_unusable(&self) -> Option<String> {
        unusable(Harness::Codex, &self.store.harness(Harness::Codex).install)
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
        // The running Codex's tool calls are refused, and their handlers dropped, before it is stopped.
        self.plane.shut_down().await;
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
            // Every check and install stops, and nothing they find is published from here on.
            self.installs.shut();
            reaped
        };
        // Native admission closes before a call waiting for a first check is let go,
        // so none goes on to check again or open a session.
        let slots = self.harnesses.closing(None);
        self.installs.settle().await;
        for harness in Harness::ALL {
            self.installs.mark_checked(harness);
        }
        self.harnesses.closed(slots, None).await;
        // A restart or recovery under way sees the shutdown and ends, once the Codex it stopped is reaped.
        drop(self.restarting.lock().await);
        let _ = self.attempts.subscribe().wait_for(|n| *n == 0).await;
        for reaped in reaped {
            let _ = tokio::time::timeout(REAP_TIMEOUT, reaped).await;
        }
    }

    /// A connection attempt, counted until it ends; none starts after shutdown.
    fn begin_attempt(&self) -> Result<Attempt<'_>> {
        let _current = self.current.lock().unwrap();
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(EngineError::Unavailable { harness: Harness::Codex, message: SHUT_DOWN.into() });
        }
        self.attempts.send_modify(|n| *n += 1);
        Ok(Attempt(&self.attempts))
    }

    pub fn is_shut_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// Sets Codex's runtime, one not running, unless the engine has shut down,
    /// whose runtime is the last. Only a running Codex has a running version.
    fn set_status(&self, runtime: HarnessRuntime) {
        let _current = self.current.lock().unwrap();
        if !self.shutting_down.load(Ordering::SeqCst) {
            self.store.change_harness(Harness::Codex, |s| {
                s.running_version = None;
                s.runtime = runtime;
            });
        }
    }

    /// Starts Codex (`prepared`, when given) and makes it the running one. A restart
    /// pending once it runs (the active version changed while it started) follows once idle.
    pub async fn open(self: &Arc<Self>, prepared: Option<Launchable>) -> Result<(Arc<Session>, mpsc::UnboundedReceiver<Incoming>)> {
        let _attempt = self.begin_attempt()?;
        self.set_status(HarnessRuntime::Starting);
        let failed = |message: String| {
            self.set_status(HarnessRuntime::Failed { message: message.clone() });
            EngineError::Unavailable { harness: Harness::Codex, message }
        };
        let connection = self.connector.connect(prepared).await.map_err(failed)?;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.plane.open(generation).await.map_err(|e| failed(e.to_string()))?;
        // Tool calls the connection's threads make are admitted no more once it ends.
        let plane = self.plane.clone();
        let on_end: Box<dyn FnOnce() + Send> = Box::new(move || plane.close(generation));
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
            return Err(EngineError::Unavailable { harness: Harness::Codex, message: SHUT_DOWN.into() });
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
                let session = Arc::new(Session { client, generation, stopper, retired: AtomicBool::new(false), done: tokio::sync::watch::channel(false).0, loaded: Mutex::default(), unkept: Mutex::default(), loading: Mutex::default() });
                *current = Some(session.clone());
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
                return Err(EngineError::Unavailable { harness: Harness::Codex, message: SHUT_DOWN.into() });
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
    pub async fn run(self: Arc<Self>, mut session: Arc<Session>, mut incoming: mpsc::UnboundedReceiver<Incoming>) {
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
                let thread = message.thread().map(str::to_owned);
                match message {
                    Incoming::Notification { method, params } => self.on_notification(&session, &method, params).await,
                    Incoming::Request { id, method, params } => self.on_request(session.generation, id, &method, params),
                }
                // Counted on its own client, even once it is no longer current.
                session.client.mark_handled(thread);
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
