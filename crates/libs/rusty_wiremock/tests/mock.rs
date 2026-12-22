//! Behaviour of the matcher-driven mock server, driven over raw sockets.
#![cfg(feature = "server")]

use rusty_wiremock::mock::*;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
    fn raw() -> RawWaker {
        fn clone(_: *const ()) -> RawWaker {
            raw()
        }
        fn noop(_: *const ()) {}
        RawWaker::new(
            std::ptr::null(),
            &RawWakerVTable::new(clone, noop, noop, noop),
        )
    }
    let waker = unsafe { Waker::from_raw(raw()) };
    let mut cx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Sends `raw` to the server and returns the full response text.
fn send(server: &MockServer, raw: &str) -> String {
    let addr = server.uri().trim_start_matches("http://").to_owned();
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

fn post(server: &MockServer, target: &str, body: &str) -> String {
    send(
        server,
        &format!(
            "POST {target} HTTP/1.1\r\nHost: x\r\nX-Key: abc\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

#[test]
fn unmatched_request_gets_404_and_is_recorded() {
    block_on(async {
        let server = MockServer::start().await;
        assert!(post(&server, "/nope", "").starts_with("HTTP/1.1 404"));
        let seen = server.received_requests().await.unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].url.path(), "/nope");
        assert_eq!(seen[0].method.as_str(), "POST");
    });
}

#[test]
fn matchers_select_the_mock_and_first_registered_wins() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/a"))
            .and(header("x-key", "abc"))
            .and(body_partial_json(json!({"k": {"x": 1}})))
            .and(query_param("q", "a b"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({"ok": true})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(202))
            .mount(&server)
            .await;
        let hit = post(&server, "/a?q=a%20b", r#"{"k":{"x":1,"y":2}}"#);
        assert!(hit.starts_with("HTTP/1.1 201"), "{hit}");
        assert!(hit.ends_with(r#"{"ok":true}"#));
        assert!(post(&server, "/a?q=zzz", "{}").starts_with("HTTP/1.1 202"));
        server.verify().await;
    });
}

#[test]
fn up_to_n_times_hands_over_to_the_next_mock() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        assert!(post(&server, "/", "").starts_with("HTTP/1.1 500"));
        assert!(post(&server, "/", "").starts_with("HTTP/1.1 200"));
    });
}

#[test]
fn body_matchers_basic_auth_and_custom_match() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(basic_auth("u", "p"))
            .and(body_string_contains("needle"))
            .and(body_json(json!({"n": "needle"})))
            .and(|r: &Request| r.header("x-key") == Some("abc"))
            .respond_with(ResponseTemplate::new(200).set_body_raw("a: b", "text/event-stream"))
            .mount(&server)
            .await;
        let body = r#"{"n":"needle"}"#;
        let ok = send(
            &server,
            &format!(
                "POST / HTTP/1.1\r\nAuthorization: Basic dTpw\r\nX-Key: abc\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("content-type: text/event-stream"));
        assert!(post(&server, "/", body).starts_with("HTTP/1.1 404"));
    });
}

#[test]
fn chunked_request_body_is_decoded() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(body_json(json!({"a": 1})))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let r = send(
            &server,
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n4\r\n:1}\n\r\n0\r\n\r\n",
        );
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    });
}

#[test]
fn delay_is_applied() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(150)))
            .mount(&server)
            .await;
        let t = Instant::now();
        post(&server, "/", "");
        assert!(t.elapsed() >= Duration::from_millis(150));
    });
}

#[test]
fn reset_clears_mocks_and_requests() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        post(&server, "/", "");
        server.reset().await;
        assert!(server.received_requests().await.unwrap().is_empty());
        assert!(post(&server, "/", "").starts_with("HTTP/1.1 404"));
    });
}

#[test]
#[should_panic(expected = "unmet expectations")]
fn unmet_expectation_panics_on_verify() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        server.verify().await;
    });
}

#[test]
fn dropping_the_server_releases_stalled_clients() {
    block_on(async {
        let server = MockServer::start().await;
        let addr = server.uri().trim_start_matches("http://").to_owned();
        let mut stalled = TcpStream::connect(addr).unwrap();
        stalled
            .write_all(b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nab")
            .unwrap();
        let t = Instant::now();
        drop(server);
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "drop hung on a stalled client"
        );
        let mut rest = String::new();
        let _ = stalled.read_to_string(&mut rest); // EOF, not a hang
    });
}

#[test]
fn chunked_trailers_are_consumed_and_oversized_chunks_rejected() {
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(body_json(json!({"a": 1})))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let ok = send(
            &server,
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n6\r\n{\"a\":1\r\n2\r\n}\n\r\n0\r\nX-T: 1\r\n\r\n",
        );
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        let huge = send(
            &server,
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nFFFFFFFFFFFFFFFF\r\n",
        );
        assert!(huge.is_empty(), "{huge}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    });
}

#[test]
fn chunk_without_crlf_terminator_is_rejected() {
    block_on(async {
        let server = MockServer::start().await;
        let r = send(
            &server,
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n1\r\naXX0\r\n\r\n",
        );
        assert!(r.is_empty(), "{r}");
        assert!(server.received_requests().await.unwrap().is_empty());
    });
}
