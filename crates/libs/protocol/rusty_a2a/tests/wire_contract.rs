#![cfg(feature = "server")]
//! The server's wire contract, pinned in raw bytes: status lines, the
//! headers a client relies on, JSON-RPC error bodies, and SSE framing. It
//! was written against the axum server and kept through the move to
//! `rusty_axum` (Mill Board #135); the client is hand-written so it
//! depends on neither HTTP stack.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use rusty_a2a::error::Result;
use rusty_a2a::server::{AgentExecutor, AgentServer, EventSink, RequestContext};
use rusty_a2a::types::{AgentCard, AgentInterface, Artifact, Message, Part, TaskState};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[path = "support/stub_http.rs"]
mod stub_http;

/// Works, emits one artifact, completes.
struct Echo;

#[async_trait]
impl AgentExecutor for Echo {
    async fn execute(&self, _ctx: RequestContext, events: EventSink) -> Result<()> {
        events.status(TaskState::Working);
        events.artifact(Artifact::new("result", vec![Part::text("42")]));
        events.status_with_message(TaskState::Completed, Some(Message::agent_text("done")));
        Ok(())
    }
}

async fn spawn_server() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let card = AgentCard::new(
        "Contract Agent",
        "Pins rusty_a2a's wire format.",
        "1.2.3",
        AgentInterface::json_rpc(format!("http://{addr}")),
    )
    .with_streaming(true);
    let server = AgentServer::new(card, Arc::new(Echo));
    tokio::spawn(async move { server.serve_on(listener).await.unwrap() });
    tokio::time::sleep(Duration::from_millis(20)).await;
    addr
}

/// A raw HTTP/1.1 response: status code, lowercased headers, body bytes.
struct Raw {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Raw {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Sends one request with `Connection: close` and reads to EOF. Chunked
/// bodies are de-chunked so the SSE stream reads as the client sees it.
async fn send(addr: &str, method: &str, path: &str, extra: &[(&str, &str)], body: &[u8]) -> Raw {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut raw))
        .await
        .expect("response within 10s")
        .unwrap();
    parse(&raw)
}

fn parse(raw: &[u8]) -> Raw {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("end of head");
    let head = std::str::from_utf8(&raw[..split]).unwrap();
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let rest = &raw[split + 4..];
    let chunked = headers
        .iter()
        .any(|(n, v)| n == "transfer-encoding" && v.contains("chunked"));
    let body = if chunked { dechunk(rest) } else { rest.to_vec() };
    Raw {
        status,
        headers,
        body,
    }
}

fn dechunk(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let eol = rest
            .windows(2)
            .position(|w| w == b"\r\n")
            .expect("chunk size line");
        let size_hex = std::str::from_utf8(&rest[..eol])
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        let size = usize::from_str_radix(size_hex.trim(), 16).unwrap();
        rest = &rest[eol + 2..];
        if size == 0 {
            return out;
        }
        out.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

fn rpc(method: &str, params: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).unwrap()
}

#[tokio::test]
async fn agent_card_is_cacheable_and_honours_if_none_match() {
    let addr = spawn_server().await;
    let ok = send(&addr, "GET", "/.well-known/agent-card.json", &[], b"").await;
    assert_eq!(ok.status, 200);
    assert!(ok.header("content-type").unwrap().starts_with("application/json"));
    assert_eq!(ok.header("cache-control"), Some("public, max-age=300"));
    let etag = ok.header("etag").expect("etag").to_string();
    let card: Value = serde_json::from_slice(&ok.body).unwrap();
    assert_eq!(card["name"], "Contract Agent");
    assert_eq!(card["version"], "1.2.3");

    let not_modified = send(
        &addr,
        "GET",
        "/.well-known/agent-card.json",
        &[("If-None-Match", &etag)],
        b"",
    )
    .await;
    assert_eq!(not_modified.status, 304);
    assert_eq!(not_modified.header("etag"), Some(etag.as_str()));
    assert_eq!(not_modified.header("cache-control"), Some("public, max-age=300"));
    assert!(not_modified.body.is_empty());
}

#[tokio::test]
async fn jsonrpc_parse_and_shape_errors_are_400_with_null_id() {
    let addr = spawn_server().await;
    for (body, code) in [(&b"{not json"[..], -32700), (&br#"{"hello":1}"#[..], -32600)] {
        let r = send(&addr, "POST", "/", &[("Content-Type", "application/json")], body).await;
        assert_eq!(r.status, 400);
        assert!(r.header("content-type").unwrap().starts_with("application/json"));
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(v["jsonrpc"], "2.0");
        assert_eq!(v["id"], Value::Null);
        assert_eq!(v["error"]["code"], code);
    }
}

#[tokio::test]
async fn unknown_method_is_a_200_jsonrpc_error_echoing_the_id() {
    let addr = spawn_server().await;
    let r = send(
        &addr,
        "POST",
        "/",
        &[("Content-Type", "application/json"), ("A2A-Version", "1.0")],
        &rpc("NoSuchMethod", json!({})),
    )
    .await;
    assert_eq!(r.status, 200);
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(v["id"], 1);
    assert_eq!(v["error"]["code"], -32601);
}

#[tokio::test]
async fn streaming_message_is_sse_with_one_jsonrpc_envelope_per_data_frame() {
    let addr = spawn_server().await;
    let params = json!({"message": serde_json::to_value(Message::user_text("hi")).unwrap()});
    let r = send(
        &addr,
        "POST",
        "/",
        &[
            ("Content-Type", "application/json"),
            ("Accept", "text/event-stream"),
            ("A2A-Version", "1.0"),
        ],
        &rpc("SendStreamingMessage", params),
    )
    .await;
    assert_eq!(r.status, 200);
    assert!(r.header("content-type").unwrap().starts_with("text/event-stream"));

    let text = String::from_utf8(r.body).unwrap();
    assert!(text.ends_with("\n\n"), "frames end with a blank line: {text:?}");
    let frames: Vec<&str> = text.split("\n\n").filter(|f| !f.is_empty()).collect();
    let mut kinds = Vec::new();
    for frame in frames {
        // Keep-alive comments (`:`) may interleave; every other frame is a
        // single unformatted `data:` line holding one JSON-RPC response.
        if frame.starts_with(':') {
            continue;
        }
        let data = frame
            .strip_prefix("data: ")
            .unwrap_or_else(|| panic!("data frame: {frame:?}"));
        assert!(!data.contains('\n'), "one data line per event: {frame:?}");
        let v: Value = serde_json::from_str(data).unwrap();
        assert_eq!(v["jsonrpc"], "2.0");
        assert_eq!(v["id"], 1);
        let result = v["result"].as_object().expect("result object");
        kinds.push(result.keys().next().unwrap().clone());
    }
    assert_eq!(kinds.first().map(String::as_str), Some("task"), "{kinds:?}");
    assert!(kinds.iter().any(|k| k == "artifactUpdate"), "{kinds:?}");
    assert_eq!(
        kinds.last().map(String::as_str),
        Some("statusUpdate"),
        "{kinds:?}"
    );
}

/// The documented way to mount the agent beside an application's own
/// routes: merge them into the agent's router, which carries the tokio
/// bridge as a layer. Both the agent and the merged route answer.
#[tokio::test]
async fn application_routes_merge_into_the_agent_router() {
    let card = AgentCard::new(
        "Contract Agent",
        "Pins rusty_a2a's wire format.",
        "1.2.3",
        AgentInterface::json_rpc("http://127.0.0.1"),
    );
    let mine = rusty_axum::Router::new().route("/ping", rusty_axum::routing::get(|| async { "pong" }));
    let router = AgentServer::new(card, Arc::new(Echo))
        .into_router(tokio::runtime::Handle::current())
        .merge(mine);
    let addr = stub_http::serve(router).to_string();

    let ping = send(&addr, "GET", "/ping", &[], b"").await;
    assert_eq!(ping.status, 200);
    assert_eq!(ping.body, b"pong");
    let card = send(&addr, "GET", "/.well-known/agent-card.json", &[], b"").await;
    assert_eq!(card.status, 200);
    let rpc = send(
        &addr,
        "POST",
        "/",
        &[("Content-Type", "application/json"), ("A2A-Version", "1.0")],
        &rpc(
            "SendMessage",
            json!({"message": serde_json::to_value(Message::user_text("hi")).unwrap()}),
        ),
    )
    .await;
    assert_eq!(rpc.status, 200);
    let v: Value = serde_json::from_slice(&rpc.body).unwrap();
    assert!(
        v.get("result").is_some(),
        "the agent ran on the bridged runtime: {v}"
    );
}
