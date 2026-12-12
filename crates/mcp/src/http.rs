//! A stateless MCP HTTP transport. One bearer identifies one supplier process.
//! No cookies, redirects, web origins, SSE subscriptions or credential logging.
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use chirality_engine_core::api::Result;
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Bytes, Incoming};
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HOST, ORIGIN};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{HeaderMap, Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::dispatch::Session;
use super::protocol::{self, Reply};
use super::{Refusal, invalid};

const RECEIVE_TIMEOUT: Duration = Duration::from_secs(10);

struct Server {
    host: String,
    origin: String,
    bearer: String,
    session: Arc<Session>,
}

/// A listener on `addr`, which must be a loopback address.
pub(super) async fn listen(addr: SocketAddr) -> Result<TcpListener> {
    if !addr.ip().is_loopback() {
        return Err(invalid("The MCP endpoint listens on loopback only."));
    }
    TcpListener::bind(addr).await.map_err(invalid)
}

pub(super) async fn serve(
    listener: TcpListener,
    addr: SocketAddr,
    bearer: String,
    session: Arc<Session>,
    mut closing: watch::Receiver<bool>,
    finished: watch::Sender<bool>,
) {
    let lifetime = session.limits.call_timeout + RECEIVE_TIMEOUT * 3;
    let server = Arc::new(Server {
        host: addr.to_string(),
        origin: format!("http://{addr}"),
        bearer,
        session,
    });
    let mut workers = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = closing.wait_for(|closed| *closed) => break,
            _ = workers.join_next(), if !workers.is_empty() => {}
            accepted = listener.accept(), if workers.len() < server.session.connections => {
                let Ok((stream, peer)) = accepted else { break };
                if !peer.ip().is_loopback() { continue; }
                let server = server.clone();
                workers.spawn(async move {
                    let service = service_fn(move |request| {
                        let server = server.clone();
                        async move { Ok::<_, Infallible>(server.reply(request).await) }
                    });
                    let mut http = http1::Builder::new();
                    http.timer(TokioTimer::new()).header_read_timeout(RECEIVE_TIMEOUT)
                        .max_headers(48).max_buf_size(16 * 1024).keep_alive(false);
                    // Also bounds a client that never reads the response.
                    let _ = timeout(lifetime, http.serve_connection(TokioIo::new(stream), service)).await;
                });
            }
        }
    }
    drop(listener);
    server.session.shutdown();
    workers.shutdown().await;
    finished.send_replace(true);
}

fn one<'a>(headers: &'a HeaderMap, key: &'static str) -> Option<&'a [u8]> {
    let mut values = headers.get_all(key).iter();
    let value = values.next()?;
    values.next().is_none().then_some(value.as_bytes())
}

/// Reads a body of at most `max` bytes into one buffer, of its declared
/// length when it has one, else of `max`: the buffer never grows.
async fn read(mut body: Incoming, declared: Option<usize>, max: usize) -> std::result::Result<Vec<u8>, StatusCode> {
    let mut bytes = Vec::with_capacity(declared.unwrap_or(max));
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| StatusCode::BAD_REQUEST)?;
        // Trailers carry no body bytes.
        let data = frame.into_data().unwrap_or_default();
        if data.len() > bytes.capacity() - bytes.len() {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        bytes.extend_from_slice(&data);
    }
    Ok(bytes)
}

impl Server {
    async fn reply(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let (reply, refusal) = self.answer(request).await;
        if let Some(refusal) = refusal {
            self.session.report(refusal);
        }
        reply
    }

    /// The response to `request`, and why it was refused when its bearer was the endpoint's.
    async fn answer(&self, request: Request<Incoming>) -> (Response<Full<Bytes>>, Option<Refusal>) {
        let empty = |status| response(status, Bytes::new());
        let refused = |status, refusal| (response(status, Bytes::new()), Some(refusal));
        let index = request
            .uri()
            .path_and_query()
            // Origin form only: an absolute-form target names an authority.
            .filter(|_| request.uri().authority().is_none())
            .and_then(|p| p.as_str().strip_prefix("/mcp/"))
            .and_then(|name| self.session.catalog.find(name));
        let Some(index) = index else {
            return (empty(StatusCode::NOT_FOUND), None);
        };
        let headers = request.headers();
        if one(headers, HOST.as_str()) != Some(self.host.as_bytes())
            || headers.contains_key(ORIGIN) && one(headers, ORIGIN.as_str()) != Some(self.origin.as_bytes())
        {
            return (empty(StatusCode::FORBIDDEN), None);
        }
        if one(headers, AUTHORIZATION.as_str()).is_none_or(|value| !bool::from(self.bearer.as_bytes().ct_eq(value))) {
            return (empty(StatusCode::UNAUTHORIZED), None);
        }
        if request.method() != Method::POST {
            let mut result = empty(StatusCode::METHOD_NOT_ALLOWED);
            result
                .headers_mut()
                .insert(hyper::header::ALLOW, hyper::header::HeaderValue::from_static("POST"));
            let negotiation = request.method() == Method::GET
                && request.body().size_hint().exact() == Some(0)
                && one(headers, "accept").is_some_and(|v| v.eq_ignore_ascii_case(b"text/event-stream"))
                && one(headers, "mcp-protocol-version").is_some_and(|v| protocol::PROTOCOLS.iter().any(|p| v == p.as_bytes()));
            return (result, (!negotiation).then_some(Refusal::InvalidRequest));
        }
        if !one(headers, CONTENT_TYPE.as_str())
            .and_then(|v| std::str::from_utf8(v).ok())
            .and_then(|s| s.split(';').next())
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
        {
            return refused(StatusCode::UNSUPPORTED_MEDIA_TYPE, Refusal::InvalidRequest);
        }
        let max = self.session.limits.body_bytes();
        let declared = request.body().size_hint().exact().map(|n| usize::try_from(n).unwrap_or(usize::MAX));
        if declared.is_some_and(|n| n > max) {
            return refused(StatusCode::PAYLOAD_TOO_LARGE, Refusal::TooLarge);
        }
        // Read before the body: a lease begun after this does not admit the request.
        let issued_then = self.session.issued();
        let discovery = one(headers, "mcp-protocol-version") == Some(super::discovery::VERSION.as_bytes())
            && one(headers, "accept").is_some_and(|v| v.eq_ignore_ascii_case(b"application/json, text/event-stream"));
        let body = match timeout(RECEIVE_TIMEOUT, read(request.into_body(), declared, max)).await {
            Err(_) => return refused(StatusCode::REQUEST_TIMEOUT, Refusal::InvalidRequest),
            Ok(Err(StatusCode::PAYLOAD_TOO_LARGE)) => return refused(StatusCode::PAYLOAD_TOO_LARGE, Refusal::TooLarge),
            Ok(Err(status)) => return refused(status, Refusal::InvalidRequest),
            Ok(Ok(body)) => body,
        };
        let parsed = protocol::parse(&body, discovery);
        drop(body);
        let reply = match parsed {
            Err(reply) => reply,
            Ok(request) => protocol::run(&self.session, index, issued_then, request).await,
        };
        match reply {
            Reply::InvalidNotification => refused(StatusCode::ACCEPTED, Refusal::InvalidRequest),
            Reply::Accepted => (empty(StatusCode::ACCEPTED), None),
            Reply::Json(bytes) => (response(StatusCode::OK, Bytes::from(bytes)), None),
            Reply::Refused(bytes, refusal) => (response(StatusCode::OK, Bytes::from(bytes)), Some(refusal)),
        }
    }
}

fn response(status: StatusCode, bytes: Bytes) -> Response<Full<Bytes>> {
    let mut res = Response::new(Full::new(bytes));
    *res.status_mut() = status;
    res.headers_mut()
        .insert(CONTENT_TYPE, hyper::header::HeaderValue::from_static("application/json"));
    res.headers_mut()
        .insert(hyper::header::CACHE_CONTROL, hyper::header::HeaderValue::from_static("no-store"));
    res
}
