//! HTTP routing on `rusty_serve`: `POST /v1/token`, `GET /healthz`, 404 for
//! anything else, 405 for the wrong method on a known path.
//!
//! # TLS
//!
//! [`bind`] opens a plain-HTTP listener: put it on loopback, or behind an
//! external TLS terminator (`behind_tls_terminator`), because bearers cross
//! the hop. [`bind_tls`] terminates TLS in this process: it wraps each
//! accepted socket in a `rusty_tls` server stream through
//! `rusty_serve::Server::with_accept_wrapper`, before any HTTP is parsed.
//! [`route`] and the broker never see the transport.

use crate::broker::{Broker, MintInput};
use rusty_http::{Method, StatusCode};
use rusty_serve::{Conn, Limits, Request, Response, Server};
use rusty_tls::TlsAcceptor;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Largest body `rusty_serve` reads before the handler runs. The broker's
/// own 1 KiB limit (a `bad_request` after the bearer check) is stricter;
/// this only bounds memory for an unauthenticated sender.
const TRANSPORT_MAX_BODY: u64 = 64 * 1024;

fn json(status: u16, body: &str) -> Response {
    Response::json(StatusCode::from_u16(status), body.as_bytes().to_vec())
}

fn not_found() -> Response {
    json(
        404,
        r#"{"error":{"code":"not_found","message":"no such route"}}"#,
    )
}

fn method_not_allowed(allow: &str) -> Response {
    let r = json(
        405,
        r#"{"error":{"code":"method_not_allowed","message":"method not allowed"}}"#,
    );
    // `with_header` consumes the response; on the (impossible for a fixed
    // valid header) error the response is rebuilt without it.
    r.with_header("Allow", allow)
        .unwrap_or_else(|_| json(405, r#"{"error":{"code":"method_not_allowed"}}"#))
}

/// Answer one request.
pub fn route(broker: &Broker, request: &Request<'_>) -> Response {
    let path = request.target.split('?').next().unwrap_or("");
    match path {
        "/healthz" => {
            if request.method == &Method::Get {
                json(200, r#"{"ok":true}"#)
            } else {
                method_not_allowed("GET")
            }
        }
        "/v1/token" => {
            if request.method != &Method::Post {
                return method_not_allowed("POST");
            }
            let reply = broker.mint(&MintInput {
                authorization: request.authorization,
                content_type: request.headers.get("content-type"),
                body: request.body,
            });
            let response = json(reply.status, &reply.body);
            match reply.retry_after {
                Some(secs) => response
                    .with_header("Retry-After", &secs.to_string())
                    .unwrap_or_else(|_| json(reply.status, &reply.body)),
                None => response,
            }
        }
        _ => not_found(),
    }
}

/// Bind `addr` and return a plain-HTTP server ready to [`Server::run`]; see
/// the module's TLS note.
///
/// # Errors
/// The bind error.
pub fn bind(broker: Arc<Broker>, addr: SocketAddr) -> io::Result<Server> {
    let handler = move |request: &Request<'_>| route(&broker, request);
    Ok(Server::bind_shared(addr, handler)?.with_limits(Limits {
        max_body_bytes: TRANSPORT_MAX_BODY,
        idle_timeout: Duration::from_secs(15),
        ..Limits::default()
    }))
}

/// Total time a TLS handshake may take. The idle timeout bounds each read, so
/// this also stops a client that drips a byte at a time from holding a slot.
pub const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Like [`bind`], but every connection is TLS: the handshake runs on the
/// connection's thread under the idle timeout and a
/// [`TLS_HANDSHAKE_TIMEOUT`] total, so a stalled, dripping or failing one
/// is closed without an HTTP answer and holds no connection slot. The
/// connection is dropped without a TLS `close_notify`.
///
/// # Errors
/// The bind error.
pub fn bind_tls(
    broker: Arc<Broker>,
    addr: SocketAddr,
    acceptor: TlsAcceptor,
) -> io::Result<Server> {
    Ok(bind(broker, addr)?
        .with_handshake_timeout(TLS_HANDSHAKE_TIMEOUT)
        .with_accept_wrapper(move |stream| {
            let other = |e: rusty_tls::Error| io::Error::other(e.to_string());
            let mut tls = acceptor.accept(stream).map_err(other)?;
            tls.complete_handshake().map_err(other)?;
            Ok(Box::new(tls) as Box<dyn Conn>)
        }))
}
