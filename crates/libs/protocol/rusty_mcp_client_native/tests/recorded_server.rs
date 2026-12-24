#![allow(clippy::unwrap_used)]
//! The client against a recorded independent server: the exchange below was
//! captured on the wire from `rmcp` 3.9.0's Streamable HTTP server (tools
//! only, with and without sessions: the bytes are identical, since it speaks
//! the stateless revision) and is replayed here, so the client is checked
//! against another implementation's framing without that implementation in
//! the workspace (ADR-0002). To refresh it, record a new `rmcp` exchange
//! outside the workspace and paste the `data:` lines.

use rusty_mcp_client_native::json::Value;
use rusty_mcp_client_native::{Client, ClientConfig, HttpConfig, HttpTransport, NoHandler};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

/// `server/discover`, `tools/list` and `tools/call add 40 2`, as `rmcp`
/// answered them: one SSE event each, in a chunked `text/event-stream` body.
const RECORDED: [(&str, &str); 3] = [
    (
        "server/discover",
        r#"{"jsonrpc":"2.0","id":1,"result":{"resultType":"complete","supportedVersions":["2024-11-05","2025-03-26","2025-06-18","2025-11-25","2026-07-28"],"capabilities":{"tools":{}},"ttlMs":0,"cacheScope":"private","_meta":{"io.modelcontextprotocol/serverInfo":{"name":"rmcp","version":"3.9.0"}}}}"#,
    ),
    (
        "tools/list",
        r#"{"jsonrpc":"2.0","id":2,"result":{"resultType":"complete","ttlMs":0,"cacheScope":"private","tools":[{"name":"add","description":"Add two integers","inputSchema":{"type":"object"}}]}}"#,
    ),
    (
        "tools/call",
        r#"{"jsonrpc":"2.0","id":3,"result":{"resultType":"complete","content":[{"type":"text","text":"42"}],"isError":false}}"#,
    ),
];

/// Read one request: its head (lower-cased) and its body.
fn read_request(stream: &mut TcpStream) -> Option<(String, String)> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .and_then(|n| n.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if got.len() >= end + 4 + len {
                let body = String::from_utf8_lossy(&got[end + 4..end + 4 + len]).into_owned();
                return Some((head, body));
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return None,
            Ok(n) => got.extend_from_slice(&buf[..n]),
        }
    }
}

/// Replays `RECORDED` on a thread of its own, checking that each request is
/// the one `rmcp` was sent: header, method, id. Returns the URL.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        for (n, (method, event)) in RECORDED.iter().enumerate() {
            let (head, body) = read_request(&mut stream).expect("a request");
            assert!(head.starts_with("post /mcp http/1.1"), "{head}");
            assert!(head.contains("mcp-protocol-version: 2026-07-28"), "{head}");
            assert!(head.contains(&format!("mcp-method: {method}")), "{head}");
            let request = Value::from_json_str(&body).unwrap();
            assert_eq!(request["method"], *method, "{body}");
            assert_eq!(request["id"], n as i64 + 1, "{body}");
            let frame = format!("data: {event}\n\n");
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\n\
                 x-accel-buffering: no\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{frame}\r\n0\r\n\r\n",
                frame.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    url
}

#[test]
fn a_recorded_rmcp_server_works() {
    let transport = HttpTransport::new(HttpConfig::new(serve())).unwrap();
    let mut c = Client::connect(
        transport,
        ClientConfig::new("c", "1"),
        NoHandler,
        Duration::from_secs(10),
    )
    .unwrap();
    assert_eq!(c.session().server_info().unwrap().name, "rmcp");
    assert_eq!(c.list_tools().unwrap()[0].name, "add");
    let mut args = Value::object();
    args.insert("a", 40);
    args.insert("b", 2);
    let r = c.call_tool("add", Some(args)).unwrap();
    assert!(format!("{r:?}").contains("42"), "{r:?}");
}
