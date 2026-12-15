//! Line-delimited JSON-RPC over a [`Connection`]: requests with ids,
//! notifications, and the server's own requests, which are always answered.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::transport::Connection;

/// Which way a frame went, for the frame tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Out,
    In,
}

/// Sees every frame, in order, as raw lines. The recorder is built on it.
pub type Tap = Arc<dyn Fn(Direction, &str) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum RpcError {
    /// The connection ended before the answer came.
    Closed,
    /// Codex answered with an error.
    Server { code: i64, message: String },
    /// The answer did not have the expected shape.
    Decode(String),
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RpcError::Closed => write!(f, "Codex stopped"),
            RpcError::Server { message, .. } => write!(f, "{message}"),
            RpcError::Decode(message) => write!(f, "unexpected answer from Codex: {message}"),
        }
    }
}

/// What Codex sends of its own accord.
#[derive(Clone, Debug)]
pub enum Incoming {
    Notification { method: String, params: Value },
    /// Codex waits for [`RpcClient::respond`] with this `id`.
    Request { id: Value, method: String, params: Value },
}

impl Incoming {
    pub(super) fn thread(&self) -> Option<&str> {
        let (Self::Notification { params, .. } | Self::Request { params, .. }) = self;
        params["threadId"].as_str().or_else(|| params["thread"]["id"].as_str())
    }
}

type Reply = oneshot::Sender<Result<Value, RpcError>>;

pub struct RpcClient {
    out: Mutex<Option<mpsc::UnboundedSender<String>>>,
    next_id: AtomicI64,
    pending: Arc<Mutex<HashMap<i64, Reply>>>,
    tap: Option<Tap>,
    ended: crate::transport::Ended,
    /// The frames Codex sent of its own accord, counted under one lock that
    /// is never held while another is taken.
    gate: Arc<Mutex<Gate>>,
    /// Bumped after every change of `gate`, for whoever waits on it.
    changed: Arc<tokio::sync::watch::Sender<u64>>,
}

/// Frames Codex sent of its own accord: how many were queued and how many
/// handled; whether the rest will never be handled (closed); and whether no
/// more are taken (frozen: the session is being stopped).
#[derive(Default)]
struct Gate {
    routed: u64,
    handled: u64,
    /// Only the most recent unhandled frame for each thread. An admission
    /// need not wait on an unrelated thread or an account read.
    threads: HashMap<String, u64>,
    /// A request may be shown on an ancestor instead of its source thread.
    requests: HashMap<String, u64>,
    closed: bool,
    frozen: bool,
}

impl RpcClient {
    /// Starts reading the connection. The returned receiver ends when Codex
    /// does; `on_end` runs as soon as the connection ends, before any waiting
    /// caller is released or a request still queued is handled.
    pub fn start(connection: Connection, tap: Option<Tap>, on_end: Option<Box<dyn FnOnce() + Send>>) -> (Arc<RpcClient>, mpsc::UnboundedReceiver<Incoming>, Box<dyn crate::transport::Stopper>) {
        let Connection { outgoing, mut incoming, stopper, ended } = connection;
        let pending: Arc<Mutex<HashMap<i64, Reply>>> = Arc::default();
        let (gate, changed) = (Arc::<Mutex<Gate>>::default(), Arc::new(tokio::sync::watch::channel(0).0));
        let client = Arc::new(RpcClient { out: Mutex::new(Some(outgoing)), next_id: AtomicI64::new(1), pending: pending.clone(), tap: tap.clone(), ended: ended.clone(), gate: gate.clone(), changed: changed.clone() });
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        let reader = client.clone();
        tokio::spawn(async move {
            while let Some(line) = incoming.recv().await {
                if let Some(tap) = &tap {
                    tap(Direction::In, &line);
                }
                let Ok(frame) = serde_json::from_str::<Value>(&line) else { continue };
                route(frame, &pending, &events_tx, &reader);
            }
            ended.mark();
            // The connection ended: what it delivered may still be handled, but a wait for it is not left hanging.
            reader.stop_handling();
            if let Some(on_end) = on_end {
                on_end();
            }
            for (_, reply) in pending.lock().unwrap().drain() {
                let _ = reply.send(Err(RpcError::Closed));
            }
        });
        (client, events_rx, stopper)
    }

    pub async fn request<R: DeserializeOwned>(&self, method: &str, params: impl Serialize) -> Result<R, RpcError> {
        let value = self.request_value(method, params).await?;
        serde_json::from_value(value).map_err(|e| RpcError::Decode(format!("{method}: {e}")))
    }

    pub async fn request_value(&self, method: &str, params: impl Serialize) -> Result<Value, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let _guard = Remove(&self.pending, id);
        // The connection ended before this was registered, so it was not failed with the rest: no answer will come.
        if self.ended.is_set() {
            return Err(RpcError::Closed);
        }
        let params = serde_json::to_value(params).map_err(|e| RpcError::Decode(e.to_string()))?;
        self.send(json!({ "id": id, "method": method, "params": params }))?;
        rx.await.unwrap_or(Err(RpcError::Closed))
    }

    pub fn notify(&self, method: &str, params: Option<Value>) -> Result<(), RpcError> {
        let mut frame = json!({ "method": method });
        if let Some(params) = params {
            frame["params"] = params;
        }
        self.send(frame)
    }

    pub fn respond(&self, id: Value, result: Value) -> Result<(), RpcError> {
        self.send(json!({ "id": id, "result": result }))
    }

    pub fn respond_error(&self, id: Value, code: i64, message: &str) -> Result<(), RpcError> {
        self.send(json!({ "id": id, "error": { "code": code, "message": message } }))
    }

    /// Changes `gate` under its lock, then wakes whoever waits on it.
    fn change<R>(&self, change: impl FnOnce(&mut Gate) -> R) -> R {
        let changed = change(&mut self.gate.lock().unwrap());
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
        changed
    }

    /// A frame Codex sent of its own accord is queued: counted, unless the
    /// session is frozen, when it is dropped (`false`) and never handled.
    fn take(&self, incoming: &Incoming) -> bool {
        self.change(|g| {
            if !g.frozen {
                g.routed += 1;
                if let Some(thread) = incoming.thread() {
                    g.threads.insert(thread.to_owned(), g.routed);
                    if matches!(incoming, Incoming::Request { .. }) {
                        g.requests.insert(thread.to_owned(), g.routed);
                    }
                }
            }
            !g.frozen
        })
    }

    /// One frame Codex sent of its own accord has been handled.
    pub(super) fn mark_handled(&self, thread: Option<String>) {
        self.change(|g| {
            g.handled += 1;
            if let Some(thread) = thread {
                for pending in [&mut g.threads, &mut g.requests] {
                    if pending.get(&thread) == Some(&g.handled) {
                        pending.remove(&thread);
                    }
                }
            }
        });
    }

    /// A notification or supplier request already reached the transport,
    /// but its effect is not yet known to the adapter.
    #[cfg(test)]
    pub(super) fn pending_for(&self, thread: &str) -> bool {
        self.pending_on(thread, |_| false)
    }

    /// The caller already holds the thread map. Resolve outstanding requests
    /// against that same view without dropping the transport lock.
    pub(super) fn pending_on(&self, thread: &str, shown_here: impl Fn(&str) -> bool) -> bool {
        let gate = self.gate.lock().unwrap();
        gate.threads.contains_key(thread) || gate.requests.keys().any(|id| shown_here(id))
    }

    /// No more frames will be handled: whoever reads them has stopped (the
    /// connection closed, or its reader ended). Every wait in [`RpcClient::drained`] ends.
    pub fn stop_handling(&self) {
        self.change(|g| g.closed = true);
    }

    /// `true` once every frame Codex sent of its own accord before now (and so
    /// before the answer to any request already answered) has been handled;
    /// `false` as soon as they no longer will be.
    pub async fn drained(&self) -> bool {
        let mut changed = self.changed.subscribe();
        let queued = self.gate.lock().unwrap().routed;
        loop {
            {
                let g = self.gate.lock().unwrap();
                if g.closed || g.handled >= queued {
                    return g.handled >= queued;
                }
            }
            if changed.changed().await.is_err() {
                return false;
            }
        }
    }

    /// When every frame Codex sent of its own accord and queued so far has
    /// been handled (none waits, none is being handled), no more are taken
    /// from now on, in the same step: `true`. A frame that arrives after is
    /// dropped, never queued nor handled. `false`, changing nothing, while
    /// one waits or is being handled, or once frames are no longer handled.
    pub fn try_freeze(&self) -> bool {
        self.change(|g| {
            let quiet = !g.closed && g.handled >= g.routed;
            g.frozen |= quiet;
            quiet
        })
    }

    /// Frames Codex sent of its own accord and queued so far.
    #[cfg(any(test, feature = "testkit"))]
    pub fn routed(&self) -> u64 {
        self.gate.lock().unwrap().routed
    }

    /// Whether the connection's source has ended, even if lines it delivered before still wait.
    pub fn has_ended(&self) -> bool {
        self.ended.is_set()
    }

    /// Whether frames are still handled: [`RpcClient::stop_handling`] has not been called.
    #[cfg(all(any(test, feature = "testkit"), unix))]
    pub fn is_handling(&self) -> bool {
        !self.gate.lock().unwrap().closed
    }

    /// Closes Codex's input, which asks it to end; nothing it sent is handled after this.
    pub fn close(&self) {
        self.out.lock().unwrap().take();
        self.stop_handling();
    }

    fn send(&self, frame: Value) -> Result<(), RpcError> {
        let line = frame.to_string();
        let out = self.out.lock().unwrap();
        let sender = out.as_ref().ok_or(RpcError::Closed)?;
        if let Some(tap) = &self.tap {
            tap(Direction::Out, &line);
        }
        sender.send(line).map_err(|_| RpcError::Closed)
    }
}

/// Removes a pending entry however the request ends, so a cancelled caller
/// leaves nothing behind.
struct Remove<'a>(&'a Mutex<HashMap<i64, Reply>>, i64);

impl Drop for Remove<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

fn route(mut frame: Value, pending: &Mutex<HashMap<i64, Reply>>, events: &mpsc::UnboundedSender<Incoming>, client: &RpcClient) {
    let method = frame.get("method").and_then(Value::as_str).map(str::to_string);
    let id = frame.get("id").cloned().filter(|id| !id.is_null());
    let params = frame.get_mut("params").map(Value::take).unwrap_or(Value::Null);
    match (method, id) {
        // Of a frozen session (being stopped), nothing Codex sends of its own accord is queued.
        (Some(method), id) => {
            let incoming = match id {
                Some(id) => Incoming::Request { id, method, params },
                None => Incoming::Notification { method, params },
            };
            if client.take(&incoming) {
                let _ = events.send(incoming);
            }
        }
        (None, Some(id)) => {
            let Some(id) = id.as_i64() else { return };
            let Some(reply) = pending.lock().unwrap().remove(&id) else { return };
            let result = match frame.get_mut("error") {
                Some(error) => Err(RpcError::Server {
                    code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: error.get("message").and_then(Value::as_str).unwrap_or("error").to_string(),
                }),
                None => Ok(frame.get_mut("result").map(Value::take).unwrap_or(Value::Null)),
            };
            let _ = reply.send(result);
        }
        (None, None) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::Stopper;

    struct NoStop;
    impl Stopper for NoStop {
        fn stop(&self) {}
        fn kill(&self) {}
    }

    fn pair() -> (Arc<RpcClient>, mpsc::UnboundedReceiver<Incoming>, mpsc::UnboundedReceiver<String>, mpsc::UnboundedSender<String>) {
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let (in_tx, in_rx) = mpsc::unbounded_channel();
        let (client, events, _) = RpcClient::start(Connection { outgoing: out_tx, incoming: in_rx, stopper: Box::new(NoStop), ended: Default::default() }, None, None);
        (client, events, out_rx, in_tx)
    }

    async fn delivered<T>(delivery: impl Future<Output = T>) -> T {
        tokio::time::timeout(std::time::Duration::from_secs(2), delivery)
            .await
            .expect("the RPC client stopped making progress")
    }

    /// Observe routing without taking the frame from the receiver.
    async fn queue_one(client: &RpcClient, inbound: &mpsc::UnboundedSender<String>) {
        let mut changed = client.changed.subscribe();
        inbound.send(r#"{"method":"n","params":{}}"#.into()).unwrap();
        delivered(changed.changed()).await.unwrap();
        assert_eq!(client.routed(), 1);
    }

    #[tokio::test]
    async fn admission_tracks_only_its_threads_frames_until_the_last_is_handled() {
        let (client, mut events, _out, inbound) = pair();
        for frame in [
            json!({"method":"thread/started","params":{"thread":{"id":"a"}}}),
            json!({"method":"turn/started","params":{"threadId":"b"}}),
            json!({"id":7,"method":"item/tool/requestUserInput","params":{"threadId":"a"}}),
            json!({"method":"account/updated","params":{}}),
        ] {
            inbound.send(frame.to_string()).unwrap();
        }
        let mut ordered = vec![];
        for _ in 0..4 {
            ordered.push(delivered(events.recv()).await.unwrap());
        }
        for (frame, a, b) in [
            (&ordered[0], true, true), (&ordered[1], true, false),
            (&ordered[2], false, false), (&ordered[3], false, false),
        ] {
            assert!(!client.pending_for("other"));
            client.mark_handled(frame.thread().map(str::to_owned));
            assert_eq!((client.pending_for("a"), client.pending_for("b")), (a, b));
        }
        assert!(delivered(client.drained()).await);
    }

    #[tokio::test]
    async fn a_request_keeps_its_recipient_occupied_through_later_source_notifications() {
        let (client, mut events, _out, inbound) = pair();
        for frame in [
            json!({"id":1,"method":"item/tool/requestUserInput","params":{"threadId":"child"}}),
            json!({"id":2,"method":"item/tool/requestUserInput","params":{"threadId":"child"}}),
            json!({"method":"thread/status/changed","params":{"threadId":"child"}}),
        ] {
            inbound.send(frame.to_string()).unwrap();
        }
        let first = delivered(events.recv()).await.unwrap();
        let second = delivered(events.recv()).await.unwrap();
        let notice = delivered(events.recv()).await.unwrap();
        let held = || client.pending_on("parent", |source| source == "child");
        assert!(held());
        assert!(!client.pending_on("sibling", |source| source == "other"));
        client.mark_handled(first.thread().map(str::to_owned));
        assert!(held());
        client.mark_handled(second.thread().map(str::to_owned));
        assert!(!held());
        assert!(client.pending_for("child"));
        client.mark_handled(notice.thread().map(str::to_owned));
        assert!(!client.pending_for("child"));
        assert!(delivered(client.drained()).await);
    }

    #[tokio::test]
    async fn requests_are_correlated_and_server_frames_routed() {
        let (client, mut events, mut out, inbound) = pair();
        let call = tokio::spawn({
            let client = client.clone();
            async move { client.request_value("a/b", json!({"x": 1})).await }
        });
        let sent: Value = serde_json::from_str(&delivered(out.recv()).await.unwrap()).unwrap();
        assert_eq!(sent, json!({"id": 1, "method": "a/b", "params": {"x": 1}}));
        inbound.send(r#"{"method":"n","params":{"k":2}}"#.into()).unwrap();
        inbound.send(r#"{"id":"s1","method":"ask","params":{}}"#.into()).unwrap();
        inbound.send(r#"{"id":1,"result":{"ok":true}}"#.into()).unwrap();
        assert_eq!(delivered(call).await.unwrap(), Ok(json!({"ok": true})));
        assert!(matches!(delivered(events.recv()).await, Some(Incoming::Notification { method, .. }) if method == "n"));
        assert!(matches!(delivered(events.recv()).await, Some(Incoming::Request { id, .. }) if id == json!("s1")));
    }

    #[tokio::test]
    async fn errors_and_closing_fail_requests() {
        let (client, _events, mut out, inbound) = pair();
        let first = tokio::spawn({
            let client = client.clone();
            async move { client.request_value("x", json!({})).await }
        });
        delivered(out.recv()).await.unwrap();
        inbound.send(r#"{"id":1,"error":{"code":-32600,"message":"no"}}"#.into()).unwrap();
        assert_eq!(delivered(first).await.unwrap(), Err(RpcError::Server { code: -32600, message: "no".into() }));
        let second = tokio::spawn({
            let client = client.clone();
            async move { client.request_value("y", json!({})).await }
        });
        delivered(out.recv()).await.unwrap();
        drop(inbound);
        assert_eq!(delivered(second).await.unwrap(), Err(RpcError::Closed));
        let third = tokio::time::timeout(std::time::Duration::from_millis(500), client.request_value("z", json!({})));
        assert_eq!(third.await.expect("failed at once, not left waiting"), Err(RpcError::Closed), "asked after the connection ended");
    }

    /// A wait for frames to be handled ends once they never will be: the
    /// connection closed, or its reader stopped, with frames still queued.
    #[tokio::test]
    async fn drained_ends_when_frames_will_never_be_handled() {
        let (client, _events, _out, inbound) = pair();
        assert!(delivered(client.drained()).await, "nothing queued");
        queue_one(&client, &inbound).await;
        let waiting = tokio::spawn({
            let client = client.clone();
            async move { client.drained().await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "a frame is queued and not handled");
        client.close();
        let drained = tokio::time::timeout(std::time::Duration::from_secs(2), waiting).await.expect("not left waiting").unwrap();
        assert!(!drained);
        assert!(!delivered(client.drained()).await, "closed: never drained again");

        let (client, _events, _out, inbound) = pair();
        queue_one(&client, &inbound).await;
        client.mark_handled(None);
        assert!(delivered(client.drained()).await);
        client.stop_handling();
        assert!(delivered(client.drained()).await, "everything queued was handled before it stopped");
    }

    /// The connection's end alone (no close, no shutdown) ends a wait for a
    /// frame still queued, even with nobody left to handle it.
    #[tokio::test]
    async fn drained_ends_when_the_connection_ends() {
        let (client, events, _out, inbound) = pair();
        queue_one(&client, &inbound).await;
        drop(events);
        let waiting = tokio::spawn({
            let client = client.clone();
            async move { client.drained().await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "a frame is queued and not handled");
        drop(inbound);
        let drained = tokio::time::timeout(std::time::Duration::from_millis(500), waiting).await.expect("ends with the connection").unwrap();
        assert!(!drained);
        assert!(client.has_ended());
    }

    /// Once frozen with nothing unhandled, a frame Codex sends is dropped:
    /// never queued, counted or handed on. A freeze while a frame waits fails.
    #[tokio::test]
    async fn a_frozen_client_takes_no_more_frames() {
        let (client, mut events, _out, inbound) = pair();
        queue_one(&client, &inbound).await;
        assert!(!client.try_freeze(), "a frame is queued and not handled");
        delivered(events.recv()).await.unwrap();
        assert!(!client.try_freeze(), "a frame is being handled");
        client.mark_handled(None);
        assert!(client.try_freeze());
        inbound.send(r#"{"method":"turn/started","params":{}}"#.into()).unwrap();
        inbound.send(r#"{"id":"s2","method":"ask","params":{}}"#.into()).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert_eq!(client.routed(), 1, "dropped, not counted");
        assert!(events.try_recv().is_err(), "nothing handed on");
        assert!(delivered(client.drained()).await);
    }
}
