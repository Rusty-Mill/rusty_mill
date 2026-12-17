//! The clients' body-size and deadline behaviour, against canned HTTP responses on a local
//! socket: no agent runs, and every byte the client reads is fixed here.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use rusty_a2a::client::{A2aClient, ClientError, RestClient};
use rusty_a2a::types::{Message, SendMessageResult};
use rusty_stream::StreamExt;

/// How long a canned server holds its socket open after its last byte.
const HOLD: Duration = Duration::from_secs(3);

/// Serves one connection: reads the request, writes `reply`, then holds the socket open.
fn canned(reply: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if conn.read(&mut byte).unwrap_or(0) == 0 {
                return;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
        let len = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .map_or(0, |v| v.trim().parse().unwrap());
        let mut body = vec![0; len];
        conn.read_exact(&mut body).unwrap();
        let _ = conn.write_all(&reply);
        let _ = conn.flush();
        thread::sleep(HOLD);
    });
    url
}

fn http(status: &str, content_type: &str, length: usize, body: &[u8]) -> Vec<u8> {
    let mut out =
        format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {length}\r\n\r\n")
            .into_bytes();
    out.extend_from_slice(body);
    out
}

/// A reply of more than the 1 MiB `rusty_request` buffers by default.
fn big_message() -> Message {
    Message::agent_text("x".repeat(2 << 20))
}

fn sse_head() -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec()
}

fn sse_chunk(data: &str) -> Vec<u8> {
    let event = format!("data: {data}\n\n");
    format!("{:x}\r\n{event}\r\n", event.len()).into_bytes()
}

fn is_timeout(e: &ClientError) -> bool {
    matches!(e, ClientError::Transport(rusty_request::Error::Timeout))
}

#[tokio::test]
async fn a_jsonrpc_result_over_one_mib_is_returned() {
    let result = SendMessageResult::Message {
        message: big_message(),
    };
    let envelope = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": result});
    let body = serde_json::to_vec(&envelope).unwrap();
    let url = canned(http("200 OK", "application/json", body.len(), &body));

    let got = A2aClient::new(url)
        .send_message(Message::user_text("hi"), None)
        .await
        .expect("a 2 MiB result");
    assert!(matches!(got, SendMessageResult::Message { .. }));
}

#[tokio::test]
async fn a_rest_result_over_one_mib_is_returned() {
    let body = serde_json::to_vec(&SendMessageResult::Message {
        message: big_message(),
    })
    .unwrap();
    let url = canned(http("200 OK", "application/json", body.len(), &body));

    let got = RestClient::new(url)
        .send_message(Message::user_text("hi"), None)
        .await
        .expect("a 2 MiB result");
    assert!(matches!(got, SendMessageResult::Message { .. }));
}

/// A 500 whose body promises more than it sends.
fn stalled_error() -> Vec<u8> {
    http("500 Internal Server Error", "text/plain", 1000, b"partial")
}

#[tokio::test]
async fn a_stalled_jsonrpc_error_body_ends_at_the_configured_deadline() {
    let client = A2aClient::new(canned(stalled_error())).with_timeout(Duration::from_millis(300));
    let err = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .err()
        .expect("an error");
    assert!(is_timeout(&err), "{err:?}");
}

#[tokio::test]
async fn a_stalled_rest_error_body_ends_at_the_configured_deadline() {
    let client = RestClient::new(canned(stalled_error())).with_timeout(Duration::from_millis(300));
    let err = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .err()
        .expect("an error");
    assert!(is_timeout(&err), "{err:?}");
}

fn one_event_then_silence() -> Vec<u8> {
    let message = serde_json::to_string(&serde_json::json!({"message": big_small()})).unwrap();
    let mut reply = sse_head();
    reply.extend(sse_chunk(&message));
    reply
}

fn big_small() -> Message {
    Message::agent_text("one")
}

#[tokio::test]
async fn a_rest_stream_ends_at_the_configured_deadline() {
    let client = RestClient::new(canned(one_event_then_silence())).with_timeout(Duration::from_millis(400));
    let mut stream = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .unwrap();
    assert!(
        stream.next().await.unwrap().is_ok(),
        "the event sent before the stall"
    );
    let err = stream.next().await.unwrap().expect_err("the deadline");
    assert!(is_timeout(&err), "{err:?}");
}

#[tokio::test]
async fn a_jsonrpc_stream_ends_at_the_configured_deadline() {
    let event = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {"message": big_small()}});
    let mut reply = sse_head();
    reply.extend(sse_chunk(&event.to_string()));
    let client = A2aClient::new(canned(reply)).with_timeout(Duration::from_millis(400));
    let mut stream = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .unwrap();
    assert!(stream.next().await.unwrap().is_ok());
    let err = stream.next().await.unwrap().expect_err("the deadline");
    assert!(is_timeout(&err), "{err:?}");
}

#[tokio::test]
async fn a_default_stream_has_no_deadline() {
    let client = RestClient::new(canned(one_event_then_silence()));
    let mut stream = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .unwrap();
    assert!(stream.next().await.unwrap().is_ok());
    // Silence for far longer than the configured deadlines above: still open, not an error.
    let waited = tokio::time::timeout(Duration::from_millis(1500), stream.next()).await;
    assert!(waited.is_err(), "the stream must stay open, got {waited:?}");
}

/// A client whose own timeout, not `with_timeout`, is the caller's configured deadline.
fn http_with_timeout() -> rusty_request::Client {
    rusty_request::Client::builder()
        .timeout(Duration::from_millis(400))
        .build()
}

#[tokio::test]
async fn a_with_http_client_timeout_bounds_a_stalled_rest_stream() {
    let client = RestClient::with_http_client(canned(one_event_then_silence()), http_with_timeout());
    let mut stream = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .unwrap();
    assert!(stream.next().await.unwrap().is_ok());
    let err = stream.next().await.unwrap().expect_err("the client's timeout");
    assert!(is_timeout(&err), "{err:?}");
}

#[tokio::test]
async fn a_with_http_client_timeout_bounds_a_stalled_jsonrpc_stream() {
    let event = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {"message": big_small()}});
    let mut reply = sse_head();
    reply.extend(sse_chunk(&event.to_string()));
    let client = A2aClient::with_http_client(canned(reply), http_with_timeout());
    let mut stream = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .unwrap();
    assert!(stream.next().await.unwrap().is_ok());
    let err = stream.next().await.unwrap().expect_err("the client's timeout");
    assert!(is_timeout(&err), "{err:?}");
}

#[tokio::test]
async fn a_with_http_client_timeout_bounds_a_stalled_error_body() {
    let rest = RestClient::with_http_client(canned(stalled_error()), http_with_timeout());
    let err = rest
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .err()
        .expect("an error");
    assert!(is_timeout(&err), "{err:?}");

    let rpc = A2aClient::with_http_client(canned(stalled_error()), http_with_timeout());
    let err = rpc
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .err()
        .expect("an error");
    assert!(is_timeout(&err), "{err:?}");
}

#[tokio::test]
async fn with_timeout_overrides_the_client_timeout() {
    let client = RestClient::with_http_client(canned(stalled_error()), http_with_timeout())
        .with_timeout(Duration::from_millis(100));
    let started = std::time::Instant::now();
    let err = client
        .send_streaming_message(Message::user_text("hi"), None)
        .await
        .err()
        .expect("an error");
    assert!(is_timeout(&err), "{err:?}");
    assert!(
        started.elapsed() < Duration::from_millis(350),
        "{:?}",
        started.elapsed()
    );
}
