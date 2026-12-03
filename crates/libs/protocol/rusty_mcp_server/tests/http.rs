#![allow(clippy::unwrap_used)]
//! The Streamable HTTP transport over real sockets: validation, status
//! mapping, plain-JSON versus event-stream replies, and cancellation by
//! hanging up.

use rusty_json::Value;
use rusty_mcp_proto::{CallToolResult, ContentBlock, Tool};
use rusty_mcp_server::{bind_http, HttpConfig, Server};
use rusty_serve::{Limits, ShutdownHandle};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn schema() -> Value {
    let mut s = Value::object();
    s.insert("type", "object");
    s
}

/// A tool whose `region` and `shard` arguments are mirrored into headers.
fn routed_schema() -> Value {
    Value::from_json_str(
        r#"{"type":"object","properties":{
            "region":{"type":"string","x-mcp-header":"Region"},
            "shard":{"type":"integer","x-mcp-header":"Shard"},
            "query":{"type":"string"}}}"#,
    )
    .unwrap()
}

fn text(s: &str) -> CallToolResult {
    CallToolResult {
        content: vec![ContentBlock::text(s)],
        ..CallToolResult::default()
    }
}

struct Fixture {
    addr: SocketAddr,
    stop: ShutdownHandle,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.shutdown();
    }
}

fn start(config: HttpConfig) -> Fixture {
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let server = Arc::new(
        Server::builder("http-fixture", "1")
            .tool(Tool::new("add", schema()), |_c, call| {
                let n = |k: &str| {
                    call.arguments
                        .as_ref()
                        .and_then(|a| a.get(k))
                        .and_then(Value::as_i64)
                };
                Ok(text(
                    &(n("a").unwrap_or(0) + n("b").unwrap_or(0)).to_string(),
                ))
            })
            .tool(Tool::new("progress", schema()), |ctx, _c| {
                for i in 1..=3 {
                    ctx.progress(f64::from(i), Some(3.0), None);
                }
                Ok(text("finished"))
            })
            .tool(Tool::new("route", routed_schema()), |_c, _p| {
                Ok(text("routed"))
            })
            .task_tool(Tool::new("job", schema()), |_c, _p| Ok(text("job done")))
            .tool(Tool::new("slow", schema()), |_c, _p| {
                std::thread::sleep(Duration::from_millis(400));
                Ok(text("slow done"))
            })
            .tool(Tool::new("wait", schema()), move |ctx, _p| {
                let until = Instant::now() + Duration::from_secs(10);
                while !ctx.is_cancelled() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(5));
                }
                flag.store(ctx.is_cancelled(), Ordering::SeqCst);
                Ok(text("stopped"))
            })
            .build()
            .unwrap(),
    );
    let http = bind_http(
        server,
        "127.0.0.1:0".parse().unwrap(),
        config,
        Limits::default(),
    )
    .unwrap();
    let addr = http.local_addr().unwrap();
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());
    Fixture {
        addr,
        stop,
        cancelled,
    }
}

fn fast() -> HttpConfig {
    HttpConfig {
        sse_after: Duration::from_millis(100),
        keep_alive: Duration::from_millis(50),
        ..HttpConfig::default()
    }
}

struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then_some(v.trim())
        })
    }

    fn json(&self) -> Value {
        Value::from_json_str(&self.body).unwrap_or_else(|e| panic!("{e}: {:?}", self.body))
    }

    /// The `data:` payloads of an event-stream body.
    fn events(&self) -> Vec<Value> {
        self.body
            .lines()
            .filter_map(|l| l.strip_prefix("data: "))
            .map(|d| Value::from_json_str(d).unwrap())
            .collect()
    }
}

/// Undo `Transfer-Encoding: chunked`.
fn dechunk(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((len, tail)) = rest.split_once("\r\n") {
        let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
        if n == 0 {
            break;
        }
        out.push_str(&tail[..n]);
        rest = &tail[n + 2..];
    }
    out
}

const JSON_AND_SSE: &str = "application/json, text/event-stream";

fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Reply {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut raw = format!(
        "{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    let have = |n: &str| headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    if !have("host") {
        raw.push_str(&format!("Host: {addr}\r\n"));
    }
    for (k, v) in headers {
        raw.push_str(&format!("{k}: {v}\r\n"));
    }
    raw.push_str("\r\n");
    raw.push_str(body);
    stream.write_all(raw.as_bytes()).unwrap();
    let mut all = String::new();
    let _ = stream.read_to_string(&mut all);
    let (head, body) = all.split_once("\r\n\r\n").unwrap_or((&all, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let body = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        dechunk(body)
    } else {
        body.to_owned()
    };
    Reply {
        status,
        head: head.to_owned(),
        body,
    }
}

fn post(addr: SocketAddr, headers: &[(&str, &str)], body: &str) -> Reply {
    let mut h = vec![
        ("Accept", JSON_AND_SSE),
        ("Content-Type", "application/json"),
    ];
    h.extend_from_slice(headers);
    request(addr, "POST", "/mcp", &h, body)
}

fn code(r: &Reply) -> i64 {
    r.json()
        .get("error")
        .unwrap()
        .get("code")
        .unwrap()
        .as_i64()
        .unwrap()
}

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"c","version":"1"}}}"#;
const LIST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
const META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;

fn modern_call(id: i64, tool: &str, extra_meta: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{tool}","arguments":{{"a":2,"b":3}},"_meta":{{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{{}}{extra_meta}}}}}}}"#
    )
}

fn modern_headers<'a>(method: &'a str, name: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("MCP-Protocol-Version", "2026-07-28"),
        ("Mcp-Method", method),
        ("Mcp-Name", name),
    ]
}

#[test]
fn a_classic_client_works_with_or_without_echoing_its_session() {
    let f = start(fast());
    let init = post(f.addr, &[], INIT);
    assert_eq!(init.status, 200);
    assert_eq!(init.header("Mcp-Session-Id").map(str::len), Some(32));
    assert!(init
        .header("content-type")
        .unwrap()
        .starts_with("application/json"));
    assert_eq!(
        init.json()
            .get("result")
            .unwrap()
            .get("protocolVersion")
            .and_then(Value::as_str),
        Some("2025-06-18")
    );

    // After `initialize` a classic client sends the version in a header.
    let listed = post(f.addr, &[("MCP-Protocol-Version", "2025-06-18")], LIST);
    assert_eq!(listed.status, 200);
    assert_eq!(
        listed
            .json()
            .get("result")
            .unwrap()
            .get("tools")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert!(
        listed.json().get("result").unwrap().get("ttlMs").is_none(),
        "no cache hints for a classic revision"
    );

    // A pre-2025-06-18 client sends no header: 2025-03-26 is assumed.
    assert_eq!(post(f.addr, &[], LIST).status, 200);

    // A classic error is an HTTP 200 JSON-RPC error.
    let unknown = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"zzz"}}"#;
    let r = post(f.addr, &[("MCP-Protocol-Version", "2025-06-18")], unknown);
    assert_eq!((r.status, code(&r)), (200, -32602));

    // A notification is accepted and has no body.
    let note = post(
        f.addr,
        &[],
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    );
    assert_eq!((note.status, note.body.as_str()), (202, ""));
}

#[test]
fn a_stateless_client_gets_cache_hints_and_http_status_codes() {
    let f = start(fast());
    let list = format!(r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{{META}}}}}"#);
    let r = post(f.addr, &modern_headers("tools/list", ""), &list);
    assert_eq!(r.status, 200);
    let result = r.json();
    let result = result.get("result").unwrap();
    assert_eq!(result.get("ttlMs").and_then(Value::as_i64), Some(0));
    assert_eq!(
        result.get("cacheScope").and_then(Value::as_str),
        Some("public")
    );

    let called = post(
        f.addr,
        &modern_headers("tools/call", "add"),
        &modern_call(3, "add", ""),
    );
    assert_eq!(called.status, 200);
    assert_eq!(
        called
            .json()
            .get("result")
            .unwrap()
            .get("content")
            .unwrap()
            .get_index(0)
            .unwrap()
            .get("text")
            .and_then(Value::as_str),
        Some("5")
    );

    // Modern errors map to statuses: unknown tool 400, unknown method 404.
    let r = post(
        f.addr,
        &modern_headers("tools/call", "zzz"),
        &modern_call(4, "zzz", ""),
    );
    assert_eq!((r.status, code(&r)), (400, -32602));
    let nope = format!(r#"{{"jsonrpc":"2.0","id":5,"method":"nope","params":{{{META}}}}}"#);
    let r = post(f.addr, &modern_headers("nope", ""), &nope);
    assert_eq!((r.status, code(&r)), (404, -32601));
    // `server/discover` works without a handshake.
    let discover =
        format!(r#"{{"jsonrpc":"2.0","id":6,"method":"server/discover","params":{{{META}}}}}"#);
    let r = post(f.addr, &modern_headers("server/discover", ""), &discover);
    assert_eq!(r.status, 200);
    assert!(r
        .json()
        .get("result")
        .unwrap()
        .get("supportedVersions")
        .is_some());
}

#[test]
fn standard_headers_must_agree_with_the_body() {
    let f = start(fast());
    let call = modern_call(1, "add", "");
    let cases: Vec<(Vec<(&str, &str)>, &str)> = vec![
        (
            vec![("MCP-Protocol-Version", "2026-07-28"), ("Mcp-Name", "add")],
            "missing Mcp-Method",
        ),
        (modern_headers("tools/list", "add"), "wrong Mcp-Method"),
        (
            vec![
                ("MCP-Protocol-Version", "2026-07-28"),
                ("Mcp-Method", "tools/call"),
            ],
            "missing Mcp-Name",
        ),
        (modern_headers("tools/call", "other"), "wrong Mcp-Name"),
        (
            modern_headers("tools/call", "=?base64?!!!?="),
            "bad base64 Mcp-Name",
        ),
    ];
    for (headers, what) in cases {
        let r = post(f.addr, &headers, &call);
        assert_eq!((r.status, code(&r)), (400, -32020), "{what}: {}", r.body);
    }
    // A name that needs encoding arrives wrapped in the base64 sentinel.
    let r = post(
        f.addr,
        &modern_headers("tools/call", "=?base64?YWRk?="),
        &call,
    );
    assert_eq!(r.status, 200, "{}", r.body);
}

#[test]
fn mirrored_parameters_must_agree_with_the_body() {
    let f = start(fast());
    let call = |args: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"route","arguments":{args},{META}}}}}"#
        )
    };
    let with = |extra: &[(&'static str, &'static str)]| {
        let mut h = modern_headers("tools/call", "route");
        h.extend_from_slice(extra);
        h
    };
    let both = call(r#"{"region":"us-west1","shard":7,"query":"q"}"#);
    let ok = [
        (
            with(&[("Mcp-Param-Region", "us-west1"), ("Mcp-Param-Shard", "7")]),
            both.clone(),
            "plain",
        ),
        (
            with(&[("mcp-param-region", "us-west1"), ("Mcp-Param-Shard", "7.0")]),
            both.clone(),
            "any case, numeric compare",
        ),
        (
            with(&[
                ("Mcp-Param-Region", "=?base64?dXMtd2VzdDE=?="),
                ("Mcp-Param-Shard", "7"),
            ]),
            both.clone(),
            "base64",
        ),
        (
            with(&[]),
            call(r#"{"query":"q"}"#),
            "absent arguments need no header",
        ),
        (
            with(&[]),
            call(r#"{"region":null}"#),
            "null needs no header",
        ),
        (
            with(&[("Mcp-Param-Region", "eu")]),
            call("{}"),
            "a header without its argument is ignored",
        ),
    ];
    for (headers, body, what) in ok {
        let r = post(f.addr, &headers, &body);
        assert_eq!(r.status, 200, "{what}: {}", r.body);
    }
    let bad = [
        (
            with(&[("Mcp-Param-Shard", "7")]),
            "missing Mcp-Param-Region",
        ),
        (
            with(&[("Mcp-Param-Region", "us-east1"), ("Mcp-Param-Shard", "7")]),
            "wrong region",
        ),
        (
            with(&[("Mcp-Param-Region", "us-west1"), ("Mcp-Param-Shard", "8")]),
            "wrong shard",
        ),
        (
            with(&[
                ("Mcp-Param-Region", "=?base64?!!!?="),
                ("Mcp-Param-Shard", "7"),
            ]),
            "bad base64",
        ),
    ];
    for (headers, what) in bad {
        let r = post(f.addr, &headers, &both);
        assert_eq!((r.status, code(&r)), (400, -32020), "{what}: {}", r.body);
    }
}

#[test]
fn version_header_and_meta_must_agree() {
    let f = start(fast());
    // `_meta` names a revision but the header is missing, or differs.
    let call = modern_call(1, "add", "");
    let r = post(
        f.addr,
        &[("Mcp-Method", "tools/call"), ("Mcp-Name", "add")],
        &call,
    );
    assert_eq!((r.status, code(&r)), (400, -32020));
    let mut h = modern_headers("tools/call", "add");
    h[0] = ("MCP-Protocol-Version", "2025-06-18");
    let r = post(f.addr, &h, &call);
    assert_eq!((r.status, code(&r)), (400, -32020));
    // A 2026 header with no `_meta` version is invalid params.
    let bare = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let r = post(f.addr, &modern_headers("tools/list", ""), bare);
    assert_eq!((r.status, code(&r)), (400, -32602));
    // An unknown header version, and a header that disagrees with `initialize`.
    let r = post(f.addr, &[("MCP-Protocol-Version", "2031-01-01")], LIST);
    assert_eq!((r.status, code(&r)), (400, -32022));
    let r = post(f.addr, &[("MCP-Protocol-Version", "2025-03-26")], INIT);
    assert_eq!((r.status, code(&r)), (400, -32600));
}

#[test]
fn http_level_requests_are_refused_with_the_right_status() {
    let f = start(HttpConfig {
        allowed_origins: vec!["https://app.example".into()],
        ..fast()
    });
    let get = request(
        f.addr,
        "GET",
        "/mcp",
        &[("Accept", "text/event-stream")],
        "",
    );
    assert_eq!(get.status, 405);
    assert_eq!(get.header("Allow"), Some("POST, DELETE"));
    assert_eq!(
        request(f.addr, "DELETE", "/mcp", &[], "").status,
        400,
        "DELETE without a session id"
    );
    assert_eq!(
        request(
            f.addr,
            "POST",
            "/other",
            &[
                ("Accept", JSON_AND_SSE),
                ("Content-Type", "application/json")
            ],
            LIST
        )
        .status,
        404
    );
    assert_eq!(
        request(
            f.addr,
            "POST",
            "/mcp?x=1",
            &[
                ("Accept", JSON_AND_SSE),
                ("Content-Type", "application/json")
            ],
            INIT
        )
        .status,
        200,
        "a query string is ignored"
    );

    assert_eq!(
        post(f.addr, &[("Host", "evil.example")], INIT).status,
        403,
        "DNS rebinding"
    );
    assert_eq!(
        post(f.addr, &[("Host", "localhost:9999")], INIT).status,
        200,
        "any port on an allowed host"
    );
    assert_eq!(post(f.addr, &[("Host", "[::1]:80")], INIT).status, 200);
    assert_eq!(
        post(f.addr, &[("Origin", "https://evil.example")], INIT).status,
        403,
        "cross-origin"
    );
    assert_eq!(
        post(f.addr, &[("Origin", "https://app.example")], INIT).status,
        200,
        "a listed origin"
    );

    let no_sse = request(
        f.addr,
        "POST",
        "/mcp",
        &[
            ("Accept", "application/json"),
            ("Content-Type", "application/json"),
        ],
        INIT,
    );
    assert_eq!(no_sse.status, 406);
    let wrong_type = request(
        f.addr,
        "POST",
        "/mcp",
        &[("Accept", JSON_AND_SSE), ("Content-Type", "text/plain")],
        INIT,
    );
    assert_eq!(wrong_type.status, 415);

    let r = post(f.addr, &[], "{not json");
    assert_eq!((r.status, code(&r)), (400, -32700));
    let r = post(f.addr, &[], "42");
    assert_eq!((r.status, code(&r)), (400, -32600));
    let r = post(f.addr, &[], r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#);
    assert_eq!(
        (r.status, code(&r)),
        (400, -32600),
        "batches are not supported"
    );
}

#[test]
fn a_browser_origin_is_refused_by_default() {
    let f = start(fast());
    assert_eq!(
        post(f.addr, &[("Origin", "http://localhost:3000")], INIT).status,
        403
    );
    // And a custom host list can open the server up.
    let open = start(HttpConfig {
        allowed_hosts: Vec::new(),
        ..fast()
    });
    assert_eq!(
        post(open.addr, &[("Host", "anything.example")], INIT).status,
        200
    );
}

#[test]
fn a_quick_silent_call_is_plain_json() {
    let f = start(fast());
    let r = post(
        f.addr,
        &modern_headers("tools/call", "add"),
        &modern_call(1, "add", ""),
    );
    assert!(
        r.header("content-type")
            .unwrap()
            .starts_with("application/json"),
        "{}",
        r.head
    );
    assert!(r.header("transfer-encoding").is_none());
}

#[test]
fn progress_switches_the_reply_to_an_event_stream() {
    let f = start(fast());
    let call = modern_call(7, "progress", r#","progressToken":"tok""#);
    let r = post(f.addr, &modern_headers("tools/call", "progress"), &call);
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("text/event-stream"));
    let events = r.events();
    assert_eq!(
        events.len(),
        4,
        "three progress notifications and the answer: {}",
        r.body
    );
    for (i, e) in events[..3].iter().enumerate() {
        assert_eq!(
            e.get("method").and_then(Value::as_str),
            Some("notifications/progress")
        );
        assert_eq!(
            e.get("params")
                .unwrap()
                .get("progress")
                .and_then(Value::as_f64),
            Some((i + 1) as f64)
        );
        assert_eq!(
            e.get("params")
                .unwrap()
                .get("progressToken")
                .and_then(Value::as_str),
            Some("tok")
        );
    }
    let last = &events[3];
    assert_eq!(last.get("id").and_then(Value::as_i64), Some(7));
    assert!(last.get("result").is_some());
}

#[test]
fn a_slow_call_becomes_an_event_stream_with_keep_alives() {
    let f = start(fast());
    let r = post(
        f.addr,
        &modern_headers("tools/call", "slow"),
        &modern_call(1, "slow", ""),
    );
    assert_eq!(r.header("content-type"), Some("text/event-stream"));
    assert!(
        r.body.contains(": ping"),
        "kept alive while it ran: {:?}",
        r.body
    );
    let events = r.events();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0]
            .get("result")
            .unwrap()
            .get("content")
            .unwrap()
            .get_index(0)
            .unwrap()
            .get("text")
            .and_then(Value::as_str),
        Some("slow done")
    );
}

#[test]
fn hanging_up_cancels_the_call() {
    let f = start(fast());
    let mut stream = TcpStream::connect(f.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let body = modern_call(1, "wait", "");
    let raw = format!(
        "POST /mcp HTTP/1.1\r\nHost: {}\r\nAccept: {JSON_AND_SSE}\r\nContent-Type: application/json\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\nMcp-Name: wait\r\nContent-Length: {}\r\n\r\n{body}",
        f.addr,
        body.len()
    );
    stream.write_all(raw.as_bytes()).unwrap();
    // Wait for the stream to start (its head), then hang up.
    let mut buf = [0u8; 256];
    assert!(
        stream.read(&mut buf).unwrap() > 0,
        "the event stream started"
    );
    drop(stream);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !f.cancelled.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        f.cancelled.load(Ordering::SeqCst),
        "the tool was never cancelled"
    );
}

#[test]
fn slow_calls_do_not_block_each_other() {
    let f = start(fast());
    let started = Instant::now();
    let a = std::thread::spawn({
        let addr = f.addr;
        move || {
            post(
                addr,
                &modern_headers("tools/call", "slow"),
                &modern_call(1, "slow", ""),
            )
        }
    });
    let b = std::thread::spawn({
        let addr = f.addr;
        move || {
            post(
                addr,
                &modern_headers("tools/call", "slow"),
                &modern_call(2, "slow", ""),
            )
        }
    });
    let (a, b) = (a.join().unwrap(), b.join().unwrap());
    assert!(a.body.contains("slow done") && b.body.contains("slow done"));
    assert!(
        started.elapsed() < Duration::from_millis(750),
        "ran in parallel, took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_listener_that_hangs_up_deregisters_and_one_that_stays_hears_changes() {
    use rusty_mcp_proto::ResourceTemplate;
    use rusty_mcp_server::{ChangeBroadcaster, ChangeKinds};

    let changes = ChangeBroadcaster::new();
    let server = Arc::new(
        Server::builder("listen", "1")
            .resource_template(ResourceTemplate::new("mem://{x}", "m"), |_c, _v, r| {
                Ok(rusty_mcp_proto::ReadResourceResult {
                    contents: vec![rusty_mcp_proto::ResourceContents::Text {
                        uri: r.uri,
                        mime_type: None,
                        text: String::new(),
                        meta: None,
                    }],
                    ..Default::default()
                })
            })
            .notify_changes(&changes, ChangeKinds::all_resources())
            .build()
            .unwrap(),
    );
    let http = bind_http(
        server,
        "127.0.0.1:0".parse().unwrap(),
        fast(),
        Limits::default(),
    )
    .unwrap();
    let addr = http.local_addr().unwrap();
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());

    let body = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"subscriptions/listen","params":{{"notifications":{{"resourcesListChanged":true,"resourceSubscriptions":["mem://a"]}},{META}}}}}"#
    );
    let open = |body: &str| {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let raw = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAccept: {JSON_AND_SSE}\r\nContent-Type: application/json\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: subscriptions/listen\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(raw.as_bytes()).unwrap();
        stream
    };
    let read_until = |stream: &mut TcpStream, needle: &str| {
        let mut seen = String::new();
        let mut buf = [0u8; 512];
        let deadline = Instant::now() + Duration::from_secs(5);
        while !seen.contains(needle) && Instant::now() < deadline {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => seen.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
        }
        seen
    };

    let mut stays = open(&body);
    let acked = read_until(&mut stays, "subscriptions/acknowledged");
    assert!(
        acked.contains("text/event-stream") && acked.contains("subscriptionId"),
        "{acked}"
    );
    let mut leaves = open(&body.replace(r#""id":1"#, r#""id":2"#));
    read_until(&mut leaves, "subscriptions/acknowledged");
    assert_eq!(changes.listeners(), 2);

    drop(leaves);
    let deadline = Instant::now() + Duration::from_secs(5);
    while changes.listeners() > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(changes.listeners(), 1, "the listener that hung up left");

    changes.resource_updated("mem://a");
    let heard = read_until(&mut stays, "notifications/resources/updated");
    assert!(
        heard.contains("mem://a"),
        "the one that stayed hears the change: {heard}"
    );
    stop.shutdown();
}

const CLASSIC: (&str, &str) = ("MCP-Protocol-Version", "2025-06-18");

fn open_session(f: &Fixture) -> String {
    post(f.addr, &[], INIT)
        .header("Mcp-Session-Id")
        .unwrap()
        .to_owned()
}

#[test]
fn a_session_id_is_issued_only_for_a_classic_initialize_and_only_when_enabled() {
    let f = start(fast());
    assert_ne!(open_session(&f), open_session(&f), "ids are unique");
    let discover = post(
        f.addr,
        &modern_headers("server/discover", ""),
        &format!(r#"{{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{{{META}}}}}"#),
    );
    assert!(discover.header("Mcp-Session-Id").is_none(), "stateless");
    let off = start(HttpConfig {
        max_sessions: 0,
        ..fast()
    });
    let init = post(off.addr, &[], INIT);
    assert_eq!(init.status, 200);
    assert!(init.header("Mcp-Session-Id").is_none());
}

#[test]
fn an_unknown_or_ended_session_is_404_and_delete_ends_it() {
    let f = start(fast());
    let bogus = post(f.addr, &[CLASSIC, ("Mcp-Session-Id", "nope")], LIST);
    assert_eq!((bogus.status, code(&bogus)), (404, -32600));

    let id = open_session(&f);
    let ok = post(f.addr, &[CLASSIC, ("Mcp-Session-Id", &id)], LIST);
    assert_eq!(ok.status, 200);
    let end = request(f.addr, "DELETE", "/mcp", &[("Mcp-Session-Id", &id)], "");
    assert_eq!(end.status, 200);
    let after = post(f.addr, &[CLASSIC, ("Mcp-Session-Id", &id)], LIST);
    assert_eq!(after.status, 404, "ended");
    let again = request(f.addr, "DELETE", "/mcp", &[("Mcp-Session-Id", &id)], "");
    assert_eq!(again.status, 404);
}

#[test]
fn a_cancelled_notification_on_the_session_stops_the_running_call() {
    let f = start(fast());
    let id = open_session(&f);
    let addr = f.addr;
    let session = id.clone();
    let call = std::thread::spawn(move || {
        let body = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"wait"}}"#;
        post(addr, &[CLASSIC, ("Mcp-Session-Id", &session)], body)
    });
    // Let the call get going, then cancel it from another connection.
    std::thread::sleep(Duration::from_millis(300));
    let note = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#;
    let ack = post(f.addr, &[CLASSIC, ("Mcp-Session-Id", &id)], note);
    assert_eq!(ack.status, 202);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !f.cancelled.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(f.cancelled.load(Ordering::SeqCst), "never cancelled");
    let reply = call.join().unwrap();
    assert!(
        !reply.body.contains("stopped"),
        "a cancelled call gets no answer: {:?}",
        reply.body
    );
}

#[test]
fn a_cancel_cannot_reach_another_sessions_call() {
    let f = start(fast());
    let (mine, theirs) = (open_session(&f), open_session(&f));
    let addr = f.addr;
    let session = theirs.clone();
    let call = std::thread::spawn(move || {
        let body = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"wait"}}"#;
        post(addr, &[CLASSIC, ("Mcp-Session-Id", &session)], body)
    });
    std::thread::sleep(Duration::from_millis(300));
    let note = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#;
    assert_eq!(
        post(f.addr, &[CLASSIC, ("Mcp-Session-Id", &mine)], note).status,
        202
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !f.cancelled.load(Ordering::SeqCst),
        "wrong session cancelled it"
    );
    // Ending the owner's session does cancel it.
    request(f.addr, "DELETE", "/mcp", &[("Mcp-Session-Id", &theirs)], "");
    call.join().unwrap();
    assert!(f.cancelled.load(Ordering::SeqCst));
}

#[test]
fn sessions_are_capped_and_idle_ones_expire() {
    let f = start(HttpConfig {
        max_sessions: 1,
        session_idle: Duration::from_millis(200),
        ..fast()
    });
    let first = open_session(&f);
    let full = post(f.addr, &[], INIT);
    assert_eq!((full.status, code(&full)), (503, -32603));
    std::thread::sleep(Duration::from_millis(300));
    let gone = post(f.addr, &[CLASSIC, ("Mcp-Session-Id", &first)], LIST);
    assert_eq!(gone.status, 404, "idle too long");
    assert_eq!(post(f.addr, &[], INIT).status, 200, "room again");
}

#[test]
fn a_task_started_in_one_post_is_polled_from_others() {
    let f = start(fast());
    let caps = r#""io.modelcontextprotocol/clientCapabilities":{"extensions":{"io.modelcontextprotocol/tasks":{}}}"#;
    let body = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"job","_meta":{{"io.modelcontextprotocol/protocolVersion":"2026-07-28",{caps}}}}}}}"#
    );
    let created = post(f.addr, &modern_headers("tools/call", "job"), &body);
    assert_eq!(created.status, 200);
    let id = created.json()["result"]["taskId"]
        .as_str()
        .unwrap()
        .to_owned();

    let get = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tasks/get","params":{{"taskId":"{id}","_meta":{{{META_ONLY}}}}}}}"#,
        META_ONLY = r#""io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}"#
    );
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let r = post(f.addr, &modern_headers("tasks/get", &id), &get);
        assert_eq!(r.status, 200);
        if r.json()["result"]["status"].as_str() == Some("completed") {
            assert_eq!(
                r.json()["result"]["result"]["content"][0]["text"],
                "job done"
            );
            break;
        }
        assert!(Instant::now() < until, "never completed: {}", r.body);
        std::thread::sleep(Duration::from_millis(10));
    }
    // The routing header must carry the task id, like any other name.
    let wrong = post(f.addr, &modern_headers("tasks/get", "other"), &get);
    assert_eq!(wrong.status, 400);
}

#[test]
fn a_session_opened_at_the_stateless_revision_needs_no_meta_afterwards() {
    let f = start(fast());
    let init = INIT.replace("2025-06-18", "2026-07-28");
    let opened = post(f.addr, &[("MCP-Protocol-Version", "2026-07-28")], &init);
    assert_eq!(opened.status, 200);
    assert_eq!(
        opened.json()["result"]["protocolVersion"].as_str(),
        Some("2026-07-28")
    );
    let id = opened.header("Mcp-Session-Id").unwrap().to_owned();
    let headers = [
        ("MCP-Protocol-Version", "2026-07-28"),
        ("Mcp-Session-Id", id.as_str()),
    ];
    let listed = post(f.addr, &headers, LIST);
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert!(
        listed.json()["result"]["ttlMs"].is_number(),
        "the session's revision decides: cache hints are present"
    );
    // Without the session there is no way to know the revision.
    let alone = post(f.addr, &[("MCP-Protocol-Version", "2026-07-28")], LIST);
    assert_eq!(alone.status, 400);
}

// ---- sessions' standalone stream (GET) and classic resources/subscribe ----

use rusty_mcp_proto::{ReadResourceResult, Resource};
use rusty_mcp_server::{ChangeBroadcaster, ChangeKinds};

/// A server with changes announced and two readable resources.
fn start_push(config: HttpConfig, kinds: ChangeKinds) -> (Fixture, ChangeBroadcaster) {
    let changes = ChangeBroadcaster::new();
    let server = Arc::new(
        Server::builder("push-fixture", "1")
            .tool(Tool::new("noop", schema()), |_c, _p| Ok(text("ok")))
            .prompt(rusty_mcp_proto::Prompt::new("p"), |_c, _g| {
                Ok(Default::default())
            })
            .resource(Resource::new("mem://a", "a"), |_c, _r| {
                Ok(ReadResourceResult::default())
            })
            .resource(Resource::new("mem://b", "b"), |_c, _r| {
                Ok(ReadResourceResult::default())
            })
            .notify_changes(&changes, kinds)
            .build()
            .unwrap(),
    );
    let http = bind_http(
        server,
        "127.0.0.1:0".parse().unwrap(),
        config,
        Limits::default(),
    )
    .unwrap();
    let addr = http.local_addr().unwrap();
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());
    (
        Fixture {
            addr,
            stop,
            cancelled: Arc::new(AtomicBool::new(false)),
        },
        changes,
    )
}

/// An open `GET` stream, read incrementally.
struct Stream {
    sock: TcpStream,
    seen: String,
    status: u16,
    done: usize,
}

fn open_stream(addr: SocketAddr, session: &str, extra: &[(&str, &str)]) -> Stream {
    let mut sock = TcpStream::connect(addr).unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut raw = format!(
        "GET /mcp HTTP/1.1\r\nHost: {addr}\r\nAccept: text/event-stream\r\nMcp-Session-Id: {session}\r\nMCP-Protocol-Version: 2025-06-18\r\n"
    );
    for (k, v) in extra {
        raw.push_str(&format!("{k}: {v}\r\n"));
    }
    raw.push_str("\r\n");
    sock.write_all(raw.as_bytes()).unwrap();
    let mut s = Stream {
        sock,
        seen: String::new(),
        status: 0,
        done: 0,
    };
    s.pump(Duration::from_secs(5), |s| s.seen.contains("\r\n\r\n"));
    s.status = s
        .seen
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    s
}

impl Stream {
    /// Read until `until` holds or `limit` passes. Returns whether it held;
    /// notes when the server closed the stream.
    fn pump(&mut self, limit: Duration, until: impl Fn(&Stream) -> bool) -> bool {
        let deadline = Instant::now() + limit;
        let mut buf = [0u8; 4096];
        while Instant::now() < deadline {
            if until(self) {
                return true;
            }
            match self.sock.read(&mut buf) {
                Ok(0) => return until(self),
                Ok(n) => self.seen.push_str(&String::from_utf8_lossy(&buf[..n])),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return until(self),
            }
        }
        until(self)
    }

    /// Every `(id, message)` read so far.
    fn all(&self) -> Vec<(u64, Value)> {
        let mut out = Vec::new();
        let mut id = 0;
        for line in self.seen.split('\n') {
            let line = line.trim_end_matches('\r');
            if let Some(n) = line.strip_prefix("id: ") {
                id = n.parse().unwrap();
            } else if let Some(d) = line.strip_prefix("data: ") {
                if let Ok(v) = Value::from_json_str(d) {
                    out.push((id, v));
                }
            }
        }
        out
    }

    /// The next `n` events, waiting for them.
    fn events(&mut self, n: usize) -> Vec<(u64, Value)> {
        let want = self.done + n;
        assert!(
            self.pump(Duration::from_secs(5), |s| s.all().len() >= want),
            "only {} of {want} events: {:?}",
            self.all().len(),
            self.seen
        );
        let got = self.all()[self.done..want].to_vec();
        self.done = want;
        got
    }

    fn method(m: &(u64, Value)) -> &str {
        m.1["method"].as_str().unwrap()
    }
}

const SUB_A: &str =
    r#"{"jsonrpc":"2.0","id":5,"method":"resources/subscribe","params":{"uri":"mem://a"}}"#;

fn sub_headers(id: &str) -> [(&str, &str); 2] {
    [CLASSIC, ("Mcp-Session-Id", id)]
}

fn session_on(f: &Fixture) -> String {
    open_session(f)
}

#[test]
fn the_stream_carries_list_changes_and_updates_to_followed_resources_only() {
    let (f, changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    let sub = post(f.addr, &sub_headers(&id), SUB_A);
    assert_eq!(sub.status, 200);
    assert!(sub.json()["result"].is_object());

    let mut stream = open_stream(f.addr, &id, &[]);
    assert_eq!(stream.status, 200);
    changes.resource_updated("mem://b");
    changes.resource_updated("mem://a");
    changes.tools_changed();
    let got = stream.events(2);
    assert_eq!(Stream::method(&got[0]), "notifications/resources/updated");
    assert_eq!(got[0].1["params"]["uri"], "mem://a");
    assert_eq!(Stream::method(&got[1]), "notifications/tools/list_changed");
    assert!(got[0].0 < got[1].0, "event ids increase");
    assert!(
        got[1].1["params"].is_null(),
        "a classic session has no _meta tag"
    );
}

#[test]
fn events_before_the_stream_opens_are_kept_for_it() {
    let (f, changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    changes.resources_changed();
    changes.prompts_changed();
    let mut stream = open_stream(f.addr, &id, &[]);
    let got = stream.events(2);
    assert_eq!(
        Stream::method(&got[0]),
        "notifications/resources/list_changed"
    );
    assert_eq!(
        Stream::method(&got[1]),
        "notifications/prompts/list_changed"
    );
}

#[test]
fn unsubscribing_stops_the_updates_and_bad_subscriptions_are_refused() {
    let (f, changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    post(f.addr, &sub_headers(&id), SUB_A);
    let unsub = SUB_A.replace("subscribe", "unsubscribe");
    assert_eq!(post(f.addr, &sub_headers(&id), &unsub).status, 200);
    let mut stream = open_stream(f.addr, &id, &[]);
    changes.resource_updated("mem://a");
    changes.tools_changed();
    let got = stream.events(1);
    assert_eq!(Stream::method(&got[0]), "notifications/tools/list_changed");

    let unknown = SUB_A.replace("mem://a", "mem://nope");
    let r = post(f.addr, &sub_headers(&id), &unknown);
    assert_eq!(code(&r), -32002);
    let bad = r#"{"jsonrpc":"2.0","id":6,"method":"resources/subscribe","params":{}}"#;
    assert_eq!(code(&post(f.addr, &sub_headers(&id), bad)), -32602);
    // Without a session the method does not exist.
    assert_eq!(code(&post(f.addr, &[CLASSIC], SUB_A)), -32601);
}

#[test]
fn a_server_that_does_not_announce_updates_refuses_subscriptions() {
    let kinds = ChangeKinds {
        tools_list: true,
        ..ChangeKinds::default()
    };
    let (f, _changes) = start_push(fast(), kinds);
    let id = session_on(&f);
    assert_eq!(code(&post(f.addr, &sub_headers(&id), SUB_A)), -32601);
}

#[test]
fn a_new_stream_takes_over_from_the_old_one() {
    let (f, changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    let mut old = open_stream(f.addr, &id, &[]);
    // A reconnect must work at once, even though the old connection still looks alive.
    let mut new = open_stream(f.addr, &id, &[]);
    assert_eq!(new.status, 200);
    assert!(
        old.pump(Duration::from_secs(5), |s| s.seen.contains("0\r\n\r\n")),
        "the old stream should have ended"
    );
    changes.tools_changed();
    let got = new.events(1);
    assert_eq!(Stream::method(&got[0]), "notifications/tools/list_changed");
}

#[test]
fn last_event_id_replays_what_was_missed() {
    let (f, changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    let mut first = open_stream(f.addr, &id, &[]);
    changes.tools_changed();
    changes.prompts_changed();
    changes.resources_changed();
    let got = first.events(3);
    let seen_upto = got[0].0;
    drop(first);
    // The client only processed the first frame.
    let again_id = seen_upto.to_string();
    let mut again = open_stream(f.addr, &id, &[("Last-Event-ID", again_id.as_str())]);
    let replay = again.events(2);
    assert_eq!(replay[0].0, got[1].0);
    assert_eq!(replay[1].0, got[2].0);
    assert_eq!(
        Stream::method(&replay[0]),
        "notifications/prompts/list_changed"
    );
}

#[test]
fn a_client_that_fell_behind_is_told_to_recheck_everything() {
    let (f, changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    post(f.addr, &sub_headers(&id), SUB_A);
    // Far more than the buffer holds, none of it of interest to this session.
    for _ in 0..500 {
        changes.resource_updated("mem://b");
    }
    let mut stream = open_stream(f.addr, &id, &[]);
    let got = stream.events(4);
    let methods: Vec<&str> = got.iter().map(Stream::method).collect();
    for expected in [
        "notifications/tools/list_changed",
        "notifications/prompts/list_changed",
        "notifications/resources/list_changed",
        "notifications/resources/updated",
    ] {
        assert!(
            methods.contains(&expected),
            "{expected} missing: {methods:?}"
        );
    }
}

#[test]
fn an_idle_stream_sends_keep_alive_comments() {
    let (f, _changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    let mut stream = open_stream(f.addr, &id, &[]);
    assert!(stream.pump(Duration::from_secs(5), |s| s.seen.contains(": ping")));
}

#[test]
fn deleting_the_session_ends_its_stream() {
    let (f, _changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    let mut stream = open_stream(f.addr, &id, &[]);
    assert_eq!(
        request(f.addr, "DELETE", "/mcp", &[("Mcp-Session-Id", &id)], "").status,
        200
    );
    assert!(
        stream.pump(Duration::from_secs(5), |s| s.seen.contains("0\r\n\r\n")),
        "the stream never ended: {:?}",
        stream.seen
    );
}

#[test]
fn the_stream_is_refused_without_what_it_needs() {
    let (f, _changes) = start_push(fast(), ChangeKinds::all());
    let id = session_on(&f);
    let get = |headers: &[(&str, &str)]| request(f.addr, "GET", "/mcp", headers, "");
    let sse = ("Accept", "text/event-stream");
    assert_eq!(get(&[sse]).status, 400, "no session id");
    assert_eq!(get(&[sse, ("Mcp-Session-Id", "nope")]).status, 404);
    assert_eq!(get(&[("Mcp-Session-Id", &id)]).status, 406, "no Accept");
    assert_eq!(
        get(&[
            sse,
            ("Mcp-Session-Id", &id),
            ("Origin", "https://evil.example")
        ])
        .status,
        403
    );
    // Servers with nothing to push, or with sessions off, offer no stream.
    let plain = start(fast());
    let plain_id = open_session(&plain);
    let r = request(
        plain.addr,
        "GET",
        "/mcp",
        &[sse, ("Mcp-Session-Id", &plain_id)],
        "",
    );
    assert_eq!((r.status, r.header("Allow")), (405, Some("POST, DELETE")));
    let (off, _c) = start_push(
        HttpConfig {
            max_sessions: 0,
            ..fast()
        },
        ChangeKinds::all(),
    );
    assert_eq!(request(off.addr, "GET", "/mcp", &[sse], "").status, 405);
}

struct Gated;

impl rusty_mcp_server::ResourceSource for Gated {
    fn resources(
        &self,
        _ctx: &rusty_mcp_server::CallContext,
    ) -> Result<Vec<rusty_mcp_proto::Resource>, rusty_mcp_proto::ErrorData> {
        Ok(vec![rusty_mcp_proto::Resource::new("src://ok", "ok")])
    }

    fn templates(
        &self,
        _ctx: &rusty_mcp_server::CallContext,
    ) -> Result<Vec<rusty_mcp_proto::ResourceTemplate>, rusty_mcp_proto::ErrorData> {
        Ok(Vec::new())
    }

    fn knows(&self, caller: &rusty_mcp_server::Caller, uri: &str) -> bool {
        uri == "src://ok" && caller.header("x-pass").is_some()
    }

    fn read(
        &self,
        _ctx: &rusty_mcp_server::CallContext,
        _params: &rusty_mcp_proto::ReadResourceParams,
    ) -> Option<Result<rusty_mcp_proto::ReadResourceResult, rusty_mcp_proto::ErrorData>> {
        None
    }
}

#[test]
fn a_classic_subscription_to_a_source_resource_follows_the_sources_say_per_caller() {
    let changes = ChangeBroadcaster::new();
    let kinds = ChangeKinds {
        resource_updates: true,
        ..ChangeKinds::default()
    };
    let server = Arc::new(
        Server::builder("src", "1")
            .resource_source(Gated)
            .notify_changes(&changes, kinds)
            .build()
            .unwrap(),
    );
    let http = bind_http(
        server,
        "127.0.0.1:0".parse().unwrap(),
        fast(),
        Limits::default(),
    )
    .unwrap();
    let addr = http.local_addr().unwrap();
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());
    let f = Fixture {
        addr,
        stop,
        cancelled: Arc::new(AtomicBool::new(false)),
    };
    let id = session_on(&f);
    let sub = SUB_A.replace("mem://a", "src://ok");
    // Known to the source for a caller that sent the pass...
    let with_pass = [CLASSIC, ("Mcp-Session-Id", id.as_str()), ("X-Pass", "1")];
    let ok = post(f.addr, &with_pass, &sub);
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert!(ok.json()["result"].is_object());
    // ...and not for one that did not, nor for a URI it does not know.
    assert_eq!(code(&post(f.addr, &sub_headers(&id), &sub)), -32002);
    let other = SUB_A.replace("mem://a", "src://other");
    assert_eq!(code(&post(f.addr, &with_pass, &other)), -32002);
}

#[test]
fn a_host_that_screens_origins_and_hosts_itself_can_open_both() {
    let f = start(HttpConfig {
        allowed_hosts: Vec::new(),
        allowed_origins: vec!["*".to_owned()],
        ..fast()
    });
    assert_eq!(
        post(
            f.addr,
            &[
                ("Host", "mcp.public.example"),
                ("Origin", "https://app.example")
            ],
            INIT
        )
        .status,
        200,
        "a public host and a browser origin"
    );
    // The default stays closed.
    let closed = start(fast());
    assert_eq!(
        post(closed.addr, &[("Host", "mcp.public.example")], INIT).status,
        403
    );
}

/// A tool source that offers nothing and records which sessions ended.
struct Ended(Arc<std::sync::Mutex<Vec<String>>>);

impl rusty_mcp_server::ToolSource for Ended {
    fn tools(&self) -> Vec<Tool> {
        Vec::new()
    }

    fn call(
        &self,
        _ctx: &rusty_mcp_server::CallContext,
        _call: &rusty_mcp_proto::CallToolParams,
    ) -> Option<Result<CallToolResult, rusty_mcp_proto::ErrorData>> {
        None
    }

    fn session_ended(&self, session: &str) {
        self.0.lock().unwrap().push(session.to_owned());
    }
}

fn start_recording(config: HttpConfig) -> (Fixture, Arc<std::sync::Mutex<Vec<String>>>) {
    let ended = Arc::new(std::sync::Mutex::new(Vec::new()));
    let server = Arc::new(
        Server::builder("ended-fixture", "1")
            .tool_source(Ended(Arc::clone(&ended)))
            .build()
            .unwrap(),
    );
    let http = bind_http(
        server,
        "127.0.0.1:0".parse().unwrap(),
        config,
        Limits::default(),
    )
    .unwrap();
    let addr = http.local_addr().unwrap();
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());
    let fixture = Fixture {
        addr,
        stop,
        cancelled: Arc::new(AtomicBool::new(false)),
    };
    (fixture, ended)
}

#[test]
fn the_tool_source_hears_when_a_session_is_deleted() {
    let (f, ended) = start_recording(fast());
    let id = open_session(&f);
    assert!(ended.lock().unwrap().is_empty());
    let end = request(f.addr, "DELETE", "/mcp", &[("Mcp-Session-Id", &id)], "");
    assert_eq!(end.status, 200);
    assert_eq!(*ended.lock().unwrap(), std::slice::from_ref(&id));

    // Ending it again is a 404 and says nothing more.
    request(f.addr, "DELETE", "/mcp", &[("Mcp-Session-Id", &id)], "");
    assert_eq!(ended.lock().unwrap().len(), 1);
}

#[test]
fn the_tool_source_hears_when_a_session_goes_idle() {
    let (f, ended) = start_recording(HttpConfig {
        session_idle: Duration::from_millis(150),
        ..fast()
    });
    let id = open_session(&f);
    std::thread::sleep(Duration::from_millis(250));
    let gone = post(f.addr, &[CLASSIC, ("Mcp-Session-Id", &id)], LIST);
    assert_eq!(gone.status, 404);
    assert_eq!(*ended.lock().unwrap(), [id]);
}

#[test]
fn the_tool_source_hears_of_idle_sessions_swept_to_make_room() {
    let (f, ended) = start_recording(HttpConfig {
        max_sessions: 1,
        session_idle: Duration::from_millis(150),
        ..fast()
    });
    let first = open_session(&f);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(post(f.addr, &[], INIT).status, 200, "room again");
    assert_eq!(*ended.lock().unwrap(), [first]);
}

/// The session the last `whoami` call ran in.
type Seen = Arc<std::sync::Mutex<Option<rusty_mcp_server::ClassicSession>>>;

/// Answers `whoami` with the session the server validated for the call.
fn start_whoami() -> (Fixture, Seen) {
    let seen = Seen::default();
    let keep = Arc::clone(&seen);
    let server = Arc::new(
        Server::builder("whoami-fixture", "1")
            .tool(Tool::new("whoami", schema()), move |ctx, _c| {
                (*keep.lock().unwrap()) = ctx.session().cloned();
                let session = ctx.session();
                Ok(text(session.map_or("none", |s| s.id())))
            })
            .build()
            .unwrap(),
    );
    let http = bind_http(
        server,
        "127.0.0.1:0".parse().unwrap(),
        fast(),
        Limits::default(),
    )
    .unwrap();
    let addr = http.local_addr().unwrap();
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());
    let fixture = Fixture {
        addr,
        stop,
        cancelled: Arc::new(AtomicBool::new(false)),
    };
    (fixture, seen)
}

fn answer(r: &Reply) -> String {
    r.json()
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .unwrap()
        .to_owned()
}

#[test]
fn handlers_see_only_the_session_the_server_validated() {
    let (f, seen) = start_whoami();
    let id = open_session(&f);
    let classic = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"whoami"}}"#;
    let in_session = post(f.addr, &[CLASSIC, ("Mcp-Session-Id", &id)], classic);
    assert_eq!(answer(&in_session), id);
    let handle = seen.lock().unwrap().clone().unwrap();
    assert!(!handle.has_ended());
    assert_eq!(answer(&post(f.addr, &[CLASSIC], classic)), "none");

    // A stateless request's session header is ignored, so handlers never see it.
    let mut headers = modern_headers("tools/call", "whoami");
    headers.push(("Mcp-Session-Id", "chosen-by-the-client"));
    let stateless = post(f.addr, &headers, &modern_call(3, "whoami", ""));
    assert_eq!(stateless.status, 200);
    assert_eq!(answer(&stateless), "none");

    // A handler still holding the session sees it end.
    request(f.addr, "DELETE", "/mcp", &[("Mcp-Session-Id", &id)], "");
    assert!(handle.has_ended(), "every copy shares the flag");
}
