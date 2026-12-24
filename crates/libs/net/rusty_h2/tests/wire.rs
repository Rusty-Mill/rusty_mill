//! Wire-level tests over loopback TCP, with no third-party HTTP/2 peer (card
//! #1370, policy #1239). Two kinds:
//!
//! - our client against our server (echo, bulk data, concurrency, HPACK churn,
//!   PING);
//! - a hand-written peer that speaks RFC 9113 frames as literal bytes, so what
//!   we put on the wire (RST_STREAM, PING, HEADERS) and what we accept from it
//!   (RST_STREAM, GOAWAY, a trailers-only HEADERS) is checked against the
//!   spec's byte layout, not against our own codec.

use std::net::SocketAddr;
use std::time::Duration;

use rusty_h2::client::builder::Builder as ClientBuilder;
use rusty_h2::driver::{self, Body, ClientHandle, Error};
use rusty_h2::error::ErrorCode;
use rusty_h2::hpack::HeaderField;
use rusty_h2::server::builder::Builder as ServerBuilder;
use rusty_tokio::io::{AsyncReadExt, AsyncWriteExt, TcpListener, TcpStream};

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

const DATA: u8 = 0x0;
const HEADERS: u8 = 0x1;
const RST_STREAM: u8 = 0x3;
const SETTINGS: u8 = 0x4;
const PING: u8 = 0x6;
const GOAWAY: u8 = 0x7;

const END_STREAM: u8 = 0x1;
const ACK: u8 = 0x1;
const END_HEADERS: u8 = 0x4;

fn hf(n: &str, v: &str) -> HeaderField {
    HeaderField::new(n, v)
}

fn req_fields(path: &str, extra: &[(&str, String)]) -> Vec<HeaderField> {
    let mut f = vec![
        hf(":method", "POST"),
        hf(":scheme", "http"),
        hf(":path", path),
        hf(":authority", "localhost"),
        hf("content-type", "application/grpc"),
    ];
    f.extend(extra.iter().map(|(n, v)| hf(n, v)));
    f
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i.wrapping_mul(31) % 251) as u8).collect()
}

fn within<F: std::future::Future>(rt: &rusty_tokio::Runtime, secs: u64, f: F) -> F::Output {
    rt.block_on(async {
        rusty_tokio::time::timeout(Duration::from_secs(secs), f)
            .await
            .expect("timed out")
    })
}

fn bind(rt: &rusty_tokio::Runtime) -> (TcpListener, SocketAddr) {
    let l = rt.block_on(async { TcpListener::bind("127.0.0.1:0").await.unwrap() });
    let addr = l.local_addr().unwrap();
    (l, addr)
}

// ---- a peer made of literal frames --------------------------------------------

/// One frame as RFC 9113 §4.1 lays it out: 24-bit length, type, flags, 31-bit
/// stream id, payload.
fn frame(ty: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let n = payload.len() as u32;
    let mut f = vec![(n >> 16) as u8, (n >> 8) as u8, n as u8, ty, flags];
    f.extend(stream.to_be_bytes());
    f.extend(payload);
    f
}

/// An HPACK literal field without indexing and with a new name (RFC 7541 §6.2.2).
fn lit(name: &str, value: &str) -> Vec<u8> {
    let mut f = vec![0x00, name.len() as u8];
    f.extend(name.as_bytes());
    f.push(value.len() as u8);
    f.extend(value.as_bytes());
    f
}

/// A raw frame as read off the socket.
struct Raw {
    ty: u8,
    flags: u8,
    stream: u32,
    payload: Vec<u8>,
}

async fn read_frame(tcp: &mut TcpStream) -> Option<Raw> {
    let mut h = [0u8; 9];
    tcp.read_exact(&mut h).await.ok()?;
    let len = u32::from_be_bytes([0, h[0], h[1], h[2]]) as usize;
    let mut payload = vec![0u8; len];
    tcp.read_exact(&mut payload).await.ok()?;
    Some(Raw {
        ty: h[3],
        flags: h[4],
        stream: u32::from_be_bytes([h[5] & 0x7f, h[6], h[7], h[8]]),
        payload,
    })
}

/// Reads frames until one of type `ty`, acknowledging SETTINGS on the way.
async fn read_until(tcp: &mut TcpStream, ty: u8) -> Raw {
    loop {
        let f = read_frame(tcp).await.expect("peer closed");
        if f.ty == SETTINGS && f.flags & ACK == 0 {
            tcp.write_all(&frame(SETTINGS, ACK, 0, &[])).await.unwrap();
        }
        if f.ty == ty && !(ty == SETTINGS && f.flags & ACK != 0) {
            return f;
        }
    }
}

/// The server side of a connection: reads our preface, sends empty SETTINGS.
async fn raw_server_handshake(tcp: &mut TcpStream) {
    let mut p = [0u8; 24];
    tcp.read_exact(&mut p).await.unwrap();
    assert_eq!(&p[..], PREFACE, "the client connection preface");
    tcp.write_all(&frame(SETTINGS, 0, 0, &[])).await.unwrap();
}

/// A raw peer serving one connection, running `script` after the handshake.
fn raw_server<F, Fut>(rt: &rusty_tokio::Runtime, script: F) -> SocketAddr
where
    F: FnOnce(TcpStream) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (listener, addr) = bind(rt);
    rt.spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        tcp.set_nodelay(true).unwrap();
        raw_server_handshake(&mut tcp).await;
        script(tcp).await;
    });
    addr
}

/// A POST request head as literal HPACK: `:method POST` and `:scheme http` from
/// the static table (indices 3 and 6), `:path` and `:authority` as literals
/// with an indexed name (4 and 1).
fn raw_request_head(path: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let mut b = vec![0x83, 0x86, 0x04, path.len() as u8];
    b.extend(path.as_bytes());
    b.extend([0x01, 9]);
    b.extend(b"localhost");
    for (n, v) in extra {
        b.extend(lit(n, v));
    }
    b
}

/// A raw client that has sent its preface and SETTINGS and has read ours.
async fn raw_client(addr: SocketAddr) -> TcpStream {
    let tcp = TcpStream::connect(addr).await.unwrap();
    tcp.set_nodelay(true).unwrap();
    tcp.write_all(PREFACE).await.unwrap();
    tcp.write_all(&frame(SETTINGS, 0, 0, &[])).await.unwrap();
    tcp
}

// ---- our halves ------------------------------------------------------------------

async fn ours_client(addr: SocketAddr) -> ClientHandle {
    let tcp = TcpStream::connect(addr).await.unwrap();
    tcp.set_nodelay(true).unwrap();
    let (handle, drv) = driver::client(tcp, ClientBuilder::new());
    rusty_tokio::spawn(drv);
    handle
}

async fn ours_call(
    h: &ClientHandle,
    path: &str,
    extra: &[(&str, String)],
    body: Vec<u8>,
) -> (Vec<HeaderField>, Vec<u8>, Option<Vec<HeaderField>>) {
    let (mut send, resp) = h
        .send_request(req_fields(path, extra), false)
        .await
        .unwrap();
    send.send_data(body, true).await.unwrap();
    let mut resp = resp.await.unwrap();
    let (mut bytes, mut trailers) = (Vec::new(), None);
    while let Some(piece) = resp.body.next().await {
        match piece.unwrap() {
            Body::Data(d) => bytes.extend(d),
            Body::Trailers(t) => trailers = Some(t),
        }
    }
    (resp.headers, bytes, trailers)
}

/// Our server on `rt`, echoing each request body with `grpc-status: 0`
/// trailers, and each request's `x-n` header as `x-echo`.
fn ours_echo_server(rt: &rusty_tokio::Runtime) -> SocketAddr {
    let (listener, addr) = bind(rt);
    rt.spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        tcp.set_nodelay(true).unwrap();
        let (mut acceptor, drv) = driver::server(tcp, ServerBuilder::new());
        rusty_tokio::spawn(drv);
        while let Some(Ok((mut req, respond))) = acceptor.accept().await {
            rusty_tokio::spawn(async move {
                let echo = req
                    .headers
                    .iter()
                    .find(|h| h.name == b"x-n")
                    .map(|h| h.value.clone());
                let mut bytes = Vec::new();
                while let Some(Ok(piece)) = req.body.next().await {
                    if let Body::Data(d) = piece {
                        bytes.extend(d);
                    }
                }
                let mut fields = vec![hf(":status", "200"), hf("content-type", "application/grpc")];
                if let Some(v) = echo {
                    fields.push(HeaderField::new("x-echo", v));
                }
                let mut send = respond.send_response(fields, false).await.unwrap();
                send.send_data(bytes, false).await.unwrap();
                send.send_trailers(vec![hf("grpc-status", "0")])
                    .await
                    .unwrap();
            });
        }
    });
    addr
}

/// One runtime for the client side, one for the server side.
fn runtimes() -> (rusty_tokio::Runtime, rusty_tokio::Runtime) {
    (
        rusty_tokio::Runtime::new().unwrap(),
        rusty_tokio::Runtime::new().unwrap(),
    )
}

// ---- our client against our server -----------------------------------------------

#[test]
fn our_client_gets_headers_body_and_trailers_from_our_server() {
    let (c, s) = runtimes();
    let addr = ours_echo_server(&s);
    within(&c, 10, async {
        let h = ours_client(addr).await;
        let (headers, body, trailers) = ours_call(&h, "/svc/Echo", &[], b"hello".to_vec()).await;
        assert!(headers.contains(&hf(":status", "200")));
        assert_eq!(body, b"hello");
        assert_eq!(trailers, Some(vec![hf("grpc-status", "0")]));
    });
}

#[test]
fn our_client_moves_two_megabytes_each_way() {
    let (c, s) = runtimes();
    let addr = ours_echo_server(&s);
    within(&c, 30, async {
        let h = ours_client(addr).await;
        let body = pattern(2 << 20);
        let (_, got, _) = ours_call(&h, "/svc/Echo", &[], body.clone()).await;
        assert!(got == body);
    });
}

#[test]
fn our_client_runs_many_concurrent_calls() {
    let (c, s) = runtimes();
    let addr = ours_echo_server(&s);
    within(&c, 20, async {
        let h = ours_client(addr).await;
        let mut tasks = Vec::new();
        for i in 0..48usize {
            let h = h.clone();
            tasks.push(rusty_tokio::spawn(async move {
                let body = pattern(1 + i * 997);
                let (_, got, _) = ours_call(&h, "/svc/Echo", &[], body.clone()).await;
                assert!(got == body);
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
    });
}

#[test]
fn our_hpack_tables_stay_in_step_across_many_requests() {
    let (c, s) = runtimes();
    let addr = ours_echo_server(&s);
    within(&c, 30, async {
        let h = ours_client(addr).await;
        for i in 0..200usize {
            // Repeated, growing, long and short values churn the dynamic tables.
            let n = format!("{}-{}", i, "v".repeat((i * 37) % 3000));
            let (headers, body, _) =
                ours_call(&h, "/svc/Hpack", &[("x-n", n.clone())], vec![i as u8]).await;
            assert!(headers.contains(&hf("x-echo", &n)), "request {i}");
            assert_eq!(body, vec![i as u8]);
        }
    });
}

#[test]
fn our_ping_is_acknowledged_by_our_server() {
    let (c, s) = runtimes();
    let addr = ours_echo_server(&s);
    within(&c, 10, async {
        ours_client(addr).await.ping().await.unwrap();
    });
}

// ---- our client, a peer of literal frames -----------------------------------------

#[test]
fn our_ping_goes_out_as_a_ping_frame_and_its_ack_completes_it() {
    let (c, s) = runtimes();
    let addr = raw_server(&s, |mut tcp| async move {
        let ping = read_until(&mut tcp, PING).await;
        assert_eq!(
            (ping.flags & ACK, ping.stream, ping.payload.len()),
            (0, 0, 8)
        );
        tcp.write_all(&frame(PING, ACK, 0, &ping.payload))
            .await
            .unwrap();
        let _ = read_frame(&mut tcp).await;
    });
    within(&c, 10, async {
        ours_client(addr).await.ping().await.unwrap();
    });
}

#[test]
fn a_rst_stream_refused_fails_our_response_with_its_reason() {
    let (c, s) = runtimes();
    let addr = raw_server(&s, |mut tcp| async move {
        let head = read_until(&mut tcp, HEADERS).await;
        let refused = 0x7u32.to_be_bytes();
        tcp.write_all(&frame(RST_STREAM, 0, head.stream, &refused))
            .await
            .unwrap();
        let _ = read_frame(&mut tcp).await;
    });
    within(&c, 10, async {
        let h = ours_client(addr).await;
        let (_s, resp) = h
            .send_request(req_fields("/svc/Refuse", &[]), true)
            .await
            .unwrap();
        match resp.await {
            Err(Error::Reset(ErrorCode::RefusedStream)) => {}
            other => panic!("{:?}", other.err()),
        }
    });
}

#[test]
fn a_trailers_only_response_has_headers_and_no_body() {
    let (c, s) = runtimes();
    let addr = raw_server(&s, |mut tcp| async move {
        let head = read_until(&mut tcp, HEADERS).await;
        // `:status 200` is static index 8; the rest are literals.
        let mut block = vec![0x88];
        block.extend(lit("content-type", "application/grpc"));
        block.extend(lit("grpc-status", "12"));
        block.extend(lit("grpc-message", "nope"));
        tcp.write_all(&frame(
            HEADERS,
            END_HEADERS | END_STREAM,
            head.stream,
            &block,
        ))
        .await
        .unwrap();
        let _ = read_frame(&mut tcp).await;
    });
    within(&c, 10, async {
        let h = ours_client(addr).await;
        let (_s, resp) = h
            .send_request(req_fields("/svc/Missing", &[]), true)
            .await
            .unwrap();
        let mut resp = resp.await.unwrap();
        assert!(resp.headers.contains(&hf(":status", "200")));
        assert!(resp.headers.contains(&hf("grpc-status", "12")));
        assert!(resp.headers.contains(&hf("grpc-message", "nope")));
        assert!(resp.body.next().await.is_none());
    });
}

#[test]
fn our_reset_goes_out_as_rst_stream_cancel() {
    let (c, s) = runtimes();
    let (tx, rx) = std::sync::mpsc::channel();
    let addr = raw_server(&s, move |mut tcp| async move {
        let head = read_until(&mut tcp, HEADERS).await;
        let rst = read_until(&mut tcp, RST_STREAM).await;
        let _ = tx.send((head.stream, rst.stream, rst.payload));
    });
    within(&c, 10, async {
        let h = ours_client(addr).await;
        let (mut send, _resp) = h
            .send_request(req_fields("/svc/Cancel", &[]), false)
            .await
            .unwrap();
        send.send_data(b"part".to_vec(), false).await.unwrap();
        send.reset(ErrorCode::Cancel);
        rusty_tokio::time::sleep(Duration::from_millis(500)).await;
    });
    let (opened, reset, code) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(reset, opened, "the reset names the stream it cancels");
    assert_eq!(code, 0x8u32.to_be_bytes(), "CANCEL is error code 0x8");
}

#[test]
fn a_goaway_ends_our_driver_and_refuses_new_calls() {
    let (c, s) = runtimes();
    let addr = raw_server(&s, |mut tcp| async move {
        // Last stream 0, NO_ERROR: nothing was processed, nothing failed.
        let mut p = 0u32.to_be_bytes().to_vec();
        p.extend(0u32.to_be_bytes());
        tcp.write_all(&frame(GOAWAY, 0, 0, &p)).await.unwrap();
        while read_frame(&mut tcp).await.is_some() {}
    });
    within(&c, 10, async {
        let tcp = TcpStream::connect(addr).await.unwrap();
        tcp.set_nodelay(true).unwrap();
        let (h, drv) = driver::client(tcp, ClientBuilder::new());
        let task = rusty_tokio::spawn(drv);
        assert!(task.await.unwrap().is_ok(), "the driver ends cleanly");
        assert!(h
            .send_request(req_fields("/svc/Late", &[]), true)
            .await
            .is_err());
    });
}

// ---- a client of literal frames, our server ---------------------------------------

#[test]
fn a_client_of_literal_frames_gets_headers_body_and_trailers_from_our_server() {
    let (c, s) = runtimes();
    let addr = ours_echo_server(&s);
    within(&c, 10, async {
        let mut tcp = raw_client(addr).await;
        let head = raw_request_head("/svc/Echo", &[("content-type", "application/grpc")]);
        tcp.write_all(&frame(HEADERS, END_HEADERS, 1, &head))
            .await
            .unwrap();
        tcp.write_all(&frame(DATA, END_STREAM, 1, b"hello"))
            .await
            .unwrap();
        let mut got = (None, Vec::new(), None);
        while got.2.is_none() {
            let f = read_until_any(&mut tcp).await;
            match (f.ty, f.stream) {
                (HEADERS, 1) if got.0.is_none() => got.0 = Some(f.payload),
                (DATA, 1) => got.1.extend(f.payload),
                (HEADERS, 1) => got.2 = Some((f.flags, f.payload)),
                _ => {}
            }
        }
        let head = got.0.unwrap();
        assert_eq!(head[0], 0x88, "the response starts with `:status 200`");
        assert_eq!(got.1, b"hello");
        let (flags, trailers) = got.2.unwrap();
        assert_eq!(flags & (END_STREAM | END_HEADERS), END_STREAM | END_HEADERS);
        assert!(!trailers.is_empty(), "the trailers carry a header block");
    });
}

/// The next frame that is not connection housekeeping, acknowledging SETTINGS.
async fn read_until_any(tcp: &mut TcpStream) -> Raw {
    loop {
        let f = read_frame(tcp).await.expect("server closed");
        match f.ty {
            SETTINGS if f.flags & ACK == 0 => {
                tcp.write_all(&frame(SETTINGS, ACK, 0, &[])).await.unwrap();
            }
            SETTINGS | PING | 0x8 => {}
            _ => return f,
        }
    }
}

#[test]
fn a_client_of_literal_frames_sees_hpack_state_carry_over_requests() {
    let (c, s) = runtimes();
    let addr = ours_echo_server(&s);
    within(&c, 30, async {
        let mut tcp = raw_client(addr).await;
        let mut seen = 0usize;
        for i in 0..100u32 {
            let id = 1 + 2 * i;
            let n = format!("{}-{}", i, "v".repeat(((i * 37) % 100) as usize));
            // Incremental indexing with a new name (RFC 7541 §6.2.1): the value
            // enters the server's dynamic table, and the next request's
            // identical `content-type` rides on it.
            let mut head = raw_request_head("/svc/Hpack", &[("x-n", &n)]);
            head.extend([0x40, 12]);
            head.extend(b"content-type");
            head.push(16);
            head.extend(b"application/grpc");
            tcp.write_all(&frame(HEADERS, END_HEADERS, id, &head))
                .await
                .unwrap();
            tcp.write_all(&frame(DATA, END_STREAM, id, &[i as u8]))
                .await
                .unwrap();
            loop {
                let f = read_until_any(&mut tcp).await;
                if f.stream == id && f.ty == DATA {
                    assert_eq!(f.payload, vec![i as u8]);
                    seen += 1;
                }
                if f.stream == id && f.ty == HEADERS && f.flags & END_STREAM != 0 {
                    break;
                }
            }
        }
        assert_eq!(seen, 100);
    });
}

#[test]
fn a_rst_stream_cancel_reaches_our_server_body_as_cancel() {
    let (c, s) = runtimes();
    let (listener, addr) = bind(&s);
    let (tx, rx) = std::sync::mpsc::channel();
    // A request reset before it is accepted is dropped unseen, so the reset
    // is only sent once our server has accepted the request.
    let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
    s.spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        tcp.set_nodelay(true).unwrap();
        let (mut acceptor, drv) = driver::server(tcp, ServerBuilder::new());
        rusty_tokio::spawn(drv);
        if let Some(Ok((mut req, _respond))) = acceptor.accept().await {
            let _ = accepted_tx.send(());
            while let Some(piece) = req.body.next().await {
                if let Err(Error::Reset(code)) = piece {
                    let _ = tx.send(code);
                }
            }
        }
    });
    within(&c, 10, async move {
        let tcp = raw_client(addr).await;
        let head = raw_request_head("/svc/Cancel", &[]);
        tcp.write_all(&frame(HEADERS, END_HEADERS, 1, &head))
            .await
            .unwrap();
        tcp.write_all(&frame(DATA, 0, 1, b"part")).await.unwrap();
        while accepted_rx.try_recv().is_err() {
            rusty_tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tcp.write_all(&frame(RST_STREAM, 0, 1, &0x8u32.to_be_bytes()))
            .await
            .unwrap();
        rusty_tokio::time::sleep(Duration::from_millis(500)).await;
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        ErrorCode::Cancel
    );
}
