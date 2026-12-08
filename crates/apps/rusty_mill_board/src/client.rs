//! `--call OP`: one board `/api/<op>` request from the command line.
//!
//! The Let Em Loose tab (#1416) spawns this instead of holding a token or an
//! HTTP client itself: it prints the JSON reply on success and fails with the
//! status and body otherwise.

use std::time::Duration;

use crate::http::Http;

/// How long one call may take.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The origin of `base`, checked before a bearer goes to it: `http` only to a
/// loopback host, `https` to any host; no credentials, path, query or fragment.
fn origin(base: &str) -> Result<&str, String> {
    let base = base.trim_end_matches('/');
    let (tls, rest) = match base.split_once("://") {
        Some(("https", r)) => (true, r),
        Some(("http", r)) => (false, r),
        _ => return Err("--board-url must start with http:// or https://".to_owned()),
    };
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', '\\']) {
        return Err("--board-url must be an origin: no path, query, fragment or user".to_owned());
    }
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split_once(']').map_or("", |(h, _)| h),
        None => rest.split(':').next().unwrap_or(""),
    };
    if host.is_empty() {
        return Err("--board-url has no host".to_owned());
    }
    if !tls && !loopback(host) {
        return Err(format!(
            "refusing to send the board token over plain http to `{host}`: use https, or a loopback host"
        ));
    }
    Ok(base)
}

/// Whether `host` (no brackets, no port) is exactly a loopback name or address.
pub(crate) fn loopback(host: &str) -> bool {
    host == "localhost"
        || host == "::1"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|a| a.is_loopback())
}

/// The URL and JSON body of a call. `args` is a JSON object, `{}` when empty.
///
/// # Errors
/// If `base` is not a safe origin (see [`origin`]), `op` is not lowercase letters
/// and `_`, or `args` is not a JSON object.
pub fn request(base: &str, op: &str, args: Option<&str>) -> Result<(String, String), String> {
    if op.is_empty() || !op.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
        return Err(format!("`{op}` is not an operation name"));
    }
    let body = args.unwrap_or("{}");
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(v) if v.is_object() => {}
        Ok(_) => return Err("--call-args must be a JSON object".to_owned()),
        Err(e) => return Err(format!("--call-args is not JSON: {e}")),
    }
    Ok((format!("{}/api/{op}", origin(base)?), body.to_owned()))
}

/// Sends the call with `token` as a bearer and returns the reply body.
///
/// # Errors
/// On a bad `op` or `args`, a transport failure, or a non-2xx status (named,
/// with the body).
pub fn call(base: &str, token: &str, op: &str, args: Option<&str>) -> Result<String, String> {
    let (url, body) = request(base, op, args)?;
    let auth = format!("Bearer {token}");
    let (status, reply) = Http::without_redirects(TIMEOUT)?.send(
        "POST",
        &url,
        &[("Authorization", auth.as_str())],
        Some(body),
    )?;
    if (200..300).contains(&status) {
        Ok(reply)
    } else {
        Err(format!("{op}: HTTP {status}: {reply}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_url_and_defaults_the_body() {
        let (url, body) = request("https://h:1/", "inbox_list", None).expect("valid call");
        assert_eq!(url, "https://h:1/api/inbox_list");
        assert_eq!(body, "{}");
    }

    #[test]
    fn passes_object_args_through() {
        let (_, body) =
            request("https://h", "lel_claims", Some(r#"{"task":"t1"}"#)).expect("valid call");
        assert_eq!(body, r#"{"task":"t1"}"#);
    }

    #[test]
    fn allows_https_anywhere_and_http_on_loopback() {
        for base in [
            "https://board.example.com",
            "https://board.example.com:8443/",
            "http://127.0.0.1:8787",
            "http://localhost:8787",
            "http://[::1]:8787",
            "http://127.1.2.3",
        ] {
            assert!(request(base, "x", None).is_ok(), "{base}");
        }
    }

    #[test]
    fn refuses_plain_http_off_loopback() {
        for base in [
            "http://board.example.com",
            "http://10.0.0.5:8787",
            "http://localhost.evil.com",
            "http://127.0.0.1.evil.com",
            "http://[2001:db8::1]",
        ] {
            assert!(request(base, "x", None).is_err(), "{base}");
        }
    }

    #[test]
    fn refuses_a_base_that_is_not_a_bare_origin() {
        for base in [
            "",
            "127.0.0.1:8787",
            "ftp://127.0.0.1",
            "file:///etc",
            "http://",
            "https://",
            "https://u:p@board.example.com",
            "https://board.example.com@evil.com",
            "https://board.example.com/x",
            "https://board.example.com?x=1",
            "https://board.example.com#f",
            "https://board.example.com\\@evil.com",
        ] {
            assert!(request(base, "x", None).is_err(), "{base}");
        }
    }

    #[test]
    fn refuses_a_path_in_the_op() {
        for op in ["", "../x", "a/b", "Inbox", "a b"] {
            assert!(request("https://h", op, None).is_err(), "{op}");
        }
    }

    #[test]
    fn refuses_args_that_are_not_an_object() {
        assert!(request("https://h", "x", Some("[1]")).is_err());
        assert!(request("https://h", "x", Some("{")).is_err());
    }

    /// A reply that redirects off the origin is returned as an error, and the
    /// second origin never sees the (synthetic) token.
    #[test]
    fn does_not_follow_a_redirect_with_the_token() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let other = TcpListener::bind("127.0.0.1:0").expect("bind");
        let first = TcpListener::bind("127.0.0.1:0").expect("bind");
        let target = format!("http://{}/x", other.local_addr().expect("addr"));
        other.set_nonblocking(true).expect("nonblocking");
        let base = format!("http://{}", first.local_addr().expect("addr"));
        let server = std::thread::spawn(move || {
            let (mut conn, _) = first.accept().expect("accept");
            let mut buf = [0u8; 2048];
            let _ = conn.read(&mut buf);
            let reply = format!(
                "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            conn.write_all(reply.as_bytes()).expect("reply");
        });
        let err = call(&base, "synthetic-token", "x", None).expect_err("a 302 is an error");
        server.join().expect("server");
        assert!(err.contains("HTTP 302"), "{err}");
        assert!(other.accept().is_err(), "the redirect target was contacted");
    }
}
