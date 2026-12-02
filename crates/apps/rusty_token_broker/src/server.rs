//! HTTP routing on `rusty_serve`: `POST /v1/token`, `GET /healthz`, 404 for
//! anything else, 405 for the wrong method on a known path.
//!
//! # TLS seam
//!
//! `rusty_serve::Server` owns a `std::net::TcpListener` and hands the
//! handler parsed requests; it has no hook to wrap an accepted stream in
//! `rusty_tls::TlsAcceptor`. Making it take one is a change to `rusty_serve`,
//! which this crate does not make. So this server speaks **plain HTTP** and
//! [`bind`] is the only place a socket is opened: put a TLS terminator in
//! front of it (or, later, swap `bind` for a TLS-wrapping listener) without
//! touching [`route`] or the broker. Until then, bind it to loopback or a
//! private interface behind the terminator, because bearers cross this hop.

use crate::broker::{Broker, MintInput};
use rusty_http::{Method, StatusCode};
use rusty_serve::{Limits, Request, Response, Server};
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

/// Bind `addr` and return a server ready to [`Server::run`]. The single
/// place a socket is opened; see the module's TLS seam note.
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
