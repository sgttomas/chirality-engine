//! A stateless MCP HTTP transport. One bearer identifies one supplier process.
//! No cookies, redirects, web origins, SSE subscriptions or credential logging.
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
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

const CONNECTIONS: usize = 32;
const RECEIVE_TIMEOUT: Duration = Duration::from_secs(10);
const ENVELOPE_BYTES: usize = 64 * 1024;

struct Server {
    host: String,
    origin: String,
    bearer: String,
    session: Arc<Session>,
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
            accepted = listener.accept(), if workers.len() < CONNECTIONS => {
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

impl Server {
    async fn reply(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let empty = |status| response(status, Bytes::new());
        if request.uri().scheme().is_some()
            || request.uri().authority().is_some()
            || request.uri().path_and_query().is_none_or(|p| p.as_str() != "/mcp")
        {
            return empty(StatusCode::NOT_FOUND);
        }
        let headers = request.headers();
        if one(headers, HOST.as_str()) != Some(self.host.as_bytes())
            || headers.contains_key(ORIGIN) && one(headers, ORIGIN.as_str()) != Some(self.origin.as_bytes())
        {
            return empty(StatusCode::FORBIDDEN);
        }
        if one(headers, AUTHORIZATION.as_str()).is_none_or(|value| !bool::from(self.bearer.as_bytes().ct_eq(value))) {
            return empty(StatusCode::UNAUTHORIZED);
        }
        if request.method() != Method::POST {
            let mut result = empty(StatusCode::METHOD_NOT_ALLOWED);
            result
                .headers_mut()
                .insert(hyper::header::ALLOW, hyper::header::HeaderValue::from_static("POST"));
            return result;
        }
        if !one(headers, CONTENT_TYPE.as_str())
            .and_then(|v| std::str::from_utf8(v).ok())
            .and_then(|s| s.split(';').next())
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
        {
            return empty(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        let generation = self.session.generation();
        let body = Limited::new(request.into_body(), self.session.limits.argument_bytes + ENVELOPE_BYTES);
        match timeout(RECEIVE_TIMEOUT, body.collect()).await {
            Err(_) => empty(StatusCode::REQUEST_TIMEOUT),
            Ok(Err(_)) => empty(StatusCode::PAYLOAD_TOO_LARGE),
            Ok(Ok(data)) => match protocol::handle(&self.session, generation, &data.to_bytes()).await {
                Reply::Accepted => empty(StatusCode::ACCEPTED),
                Reply::Json(bytes) => response(StatusCode::OK, Bytes::from(bytes)),
            },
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
