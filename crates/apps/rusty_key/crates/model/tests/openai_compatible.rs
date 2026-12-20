//! `OpenAiCompatible` against a local one-shot HTTP server: no network.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use rk_model::{ChatModel, Message, OpenAiCompatible, Request, ToolCall, ToolDef};
use serde_json::{json, Value};

/// Serve one request with `content_type`/`body`; returns the base URL and the
/// request body the client sent.
fn serve(content_type: &'static str, body: String) -> (String, mpsc::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}/v1", listener.local_addr().expect("addr"));
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let Ok((mut conn, _)) = listener.accept() else {
            return;
        };
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        let head_end = loop {
            let n = conn.read(&mut buf).unwrap_or(0);
            if n == 0 {
                return;
            }
            raw.extend_from_slice(&buf[..n]);
            if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        let head = String::from_utf8_lossy(&raw[..head_end]).to_ascii_lowercase();
        let len: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        while raw.len() < head_end + len {
            let n = conn.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        let _ = tx.send(serde_json::from_slice(&raw[head_end..]).unwrap_or(Value::Null));
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = conn.write_all(resp.as_bytes());
    });
    (base, rx)
}

fn request() -> Request {
    Request {
        system: "be brief".into(),
        messages: vec![
            Message::User("read it".into()),
            Message::Assistant {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "c0".into(),
                    name: "read_file".into(),
                    args: json!({"path": "a"}),
                }],
            },
            Message::ToolResult {
                call_id: "c0".into(),
                content: "hello".into(),
            },
        ],
        tools: vec![ToolDef {
            name: "read_file".into(),
            schema: json!({"type": "object"}),
        }],
    }
}

fn sse(events: &[Value]) -> String {
    let mut out: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    out.push_str("data: [DONE]\n\n");
    out
}

#[rusty_tokio::test]
async fn step_returns_text_usage_and_sends_the_conversation() {
    let body = json!({
        "id": "x", "created": 0, "model": "m",
        "choices": [{"index": 0, "finish_reason": "stop",
            "message": {"role": "assistant", "content": "done"}}],
        "usage": {"prompt_tokens": 7, "completion_tokens": 3, "total_tokens": 10}
    });
    let (base, sent) = serve("application/json", body.to_string());
    let step = OpenAiCompatible::new(base, "k", "m")
        .step(&request())
        .await
        .expect("step");
    assert_eq!(step.text, "done");
    assert!(step.tool_calls.is_empty());
    assert_eq!(
        (step.usage.input_tokens, step.usage.output_tokens),
        (Some(7), Some(3))
    );

    let sent = sent.recv().expect("request body");
    assert_eq!(sent["stream"], false);
    assert_eq!(
        sent["messages"][0],
        json!({"role": "system", "content": "be brief"})
    );
    assert_eq!(
        sent["messages"][2]["tool_calls"][0]["function"]["arguments"],
        "{\"path\":\"a\"}"
    );
    assert_eq!(sent["messages"][3]["tool_call_id"], "c0");
    assert_eq!(sent["tools"][0]["function"]["name"], "read_file");
}

#[rusty_tokio::test]
async fn step_parses_tool_calls() {
    let body = json!({
        "id": "x", "created": 0, "model": "m",
        "choices": [{"index": 0, "finish_reason": "tool_calls", "message": {
            "role": "assistant", "content": null,
            "tool_calls": [{"id": "c1", "type": "function",
                "function": {"name": "glob", "arguments": "{\"pattern\":\"*.rs\"}"}}]}}]
    });
    let (base, _) = serve("application/json", body.to_string());
    let step = OpenAiCompatible::new(base, "k", "m")
        .step(&request())
        .await
        .expect("step");
    assert_eq!(step.tool_calls.len(), 1);
    assert_eq!(step.tool_calls[0].name, "glob");
    assert_eq!(step.tool_calls[0].args, json!({"pattern": "*.rs"}));
    assert_eq!(step.usage.input_tokens, None);
}

#[rusty_tokio::test]
async fn step_rejects_malformed_tool_arguments() {
    let body = json!({
        "id": "x", "created": 0, "model": "m",
        "choices": [{"index": 0, "finish_reason": "tool_calls", "message": {
            "role": "assistant", "content": null,
            "tool_calls": [{"id": "c1", "type": "function",
                "function": {"name": "glob", "arguments": "{oops"}}]}}]
    });
    let (base, _) = serve("application/json", body.to_string());
    let err = OpenAiCompatible::new(base, "k", "m")
        .step(&request())
        .await
        .expect_err("bad args");
    assert!(err.to_string().contains("tool arguments"), "{err}");
}

#[rusty_tokio::test]
async fn streaming_forwards_deltas_assembles_tool_calls_and_reports_usage() {
    let chunk =
        |delta: Value| json!({"choices": [{"index": 0, "delta": delta, "finish_reason": null}]});
    let body = sse(&[
        chunk(json!({"role": "assistant", "content": "Hel"})),
        chunk(json!({"content": "lo"})),
        chunk(
            json!({"tool_calls": [{"index": 0, "id": "c9", "type": "function",
            "function": {"name": "grep", "arguments": "{\"pattern\":"}}]}),
        ),
        chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": "\"x\"}"}}]})),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}}),
    ]);
    let (base, sent) = serve("text/event-stream", body);
    let mut seen = Vec::new();
    let step = OpenAiCompatible::new(base, "k", "m")
        .step_streaming(&request(), &mut |t| seen.push(t.to_string()))
        .await
        .expect("stream");
    assert_eq!(seen, ["Hel", "lo"]);
    assert_eq!(step.text, "Hello");
    assert_eq!(
        step.tool_calls,
        [ToolCall {
            id: "c9".into(),
            name: "grep".into(),
            args: json!({"pattern": "x"})
        }]
    );
    assert_eq!(
        (step.usage.input_tokens, step.usage.output_tokens),
        (Some(5), Some(2))
    );
    let sent = sent.recv().expect("request body");
    assert_eq!(sent["stream"], true);
    assert_eq!(sent["stream_options"], json!({"include_usage": true}));
}

#[rusty_tokio::test]
async fn truncated_stream_is_a_protocol_error() {
    let chunk =
        |delta: Value| json!({"choices": [{"index": 0, "delta": delta, "finish_reason": null}]});
    let body = sse(&[chunk(json!({"tool_calls": [{"index": 0, "id": "c1",
        "function": {"name": "grep", "arguments": "{\"pattern\":"}}]}))]);
    let (base, _sent) = serve("text/event-stream", body);
    let err = OpenAiCompatible::new(base, "k", "m")
        .step_streaming(&request(), &mut |_| {})
        .await
        .expect_err("truncated");
    assert!(matches!(err, rk_model::ModelError::Protocol(m) if m.contains("finish_reason")));
}

#[rusty_tokio::test]
async fn embed_returns_the_first_vector() {
    let body = json!({"object": "list", "model": "m",
        "data": [{"object": "embedding", "index": 0, "embedding": [0.5, -1.0]}],
        "usage": {"prompt_tokens": 1, "total_tokens": 1}});
    let (base, sent) = serve("application/json", body.to_string());
    let v = OpenAiCompatible::new(base, "k", "m")
        .embed("hi")
        .await
        .expect("embed");
    assert_eq!(v, [0.5, -1.0]);
    assert_eq!(sent.recv().expect("body")["input"], "hi");
}

#[rusty_tokio::test]
async fn upstream_error_surfaces_as_provider_error() {
    // Nothing listens on port 1: connection refused.
    let err = OpenAiCompatible::new("http://127.0.0.1:1/v1", "k", "m")
        .step(&request())
        .await
        .expect_err("refused");
    assert!(matches!(err, rk_model::ModelError::Provider(_)), "{err:?}");
}
