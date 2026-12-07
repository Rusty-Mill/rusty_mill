//! WebSocket carrier for the mux protocol (C56, D-WS).
//!
//! [`Ws::accept`] answers a client's RFC 6455 upgrade, then the stream reads
//! and writes the same bytes a socket does: the payloads of the peer's
//! binary frames are the byte stream in, and everything written leaves as
//! binary frames. The mux protocol, the token and the allowlist ride on top
//! unchanged ([`crate::tls`]), so a browser is a guest like any other.
//!
//! Small on purpose: server side only, no extensions, no compression.
//! Client frames must be masked and at most [`MAX_PAYLOAD`] bytes; text
//! frames are refused. Continuation frames are data like the rest (the
//! carrier is a stream, so messages need no reassembly).

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use rusty_tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

/// RFC 6455 §1.3.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// The largest client frame payload; a bigger one closes the connection.
pub(crate) const MAX_PAYLOAD: usize = 1 << 20;
/// The largest request head read before the upgrade is refused.
const MAX_HEAD: usize = 8 << 10;
/// The most one write puts in a frame.
const CHUNK: usize = 64 << 10;
/// Subprotocol name; echoed if the client offers it, never required.
const SUBPROTOCOL: &str = "rusty-mux";

const OP_CONT: u8 = 0x0;
const OP_BINARY: u8 = 0x2;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;

/// A frame decoded from the front of a buffer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) opcode: u8,
    pub(crate) payload: Vec<u8>,
}

/// Why a client's bytes are not a frame we serve.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Bad {
    Unmasked,
    Reserved,
    Fragmented,
    TooLarge,
}

impl Bad {
    fn code(&self) -> u16 {
        match self {
            Bad::TooLarge => 1009,
            _ => 1002,
        }
    }
}

/// Decodes one frame from the front of `buf`: the frame and the bytes it
/// used, or `None` if more must arrive.
pub(crate) fn decode(buf: &[u8]) -> Result<Option<(Frame, usize)>, Bad> {
    let [b0, b1, rest @ ..] = buf else {
        return Ok(None);
    };
    if b0 & 0x70 != 0 {
        return Err(Bad::Reserved);
    }
    if b1 & 0x80 == 0 {
        return Err(Bad::Unmasked);
    }
    let opcode = b0 & 0x0f;
    let (len, rest, mut at) = match b1 & 0x7f {
        126 if rest.len() >= 2 => (u16::from_be_bytes([rest[0], rest[1]]) as u64, &rest[2..], 4),
        127 if rest.len() >= 8 => {
            let n = u64::from_be_bytes(rest[..8].try_into().unwrap_or_default());
            (n, &rest[8..], 10)
        }
        126 | 127 => return Ok(None),
        n => (n as u64, rest, 2),
    };
    // Control frames are one frame of at most 125 bytes (§5.5).
    let control = opcode & 0x8 != 0;
    if control && (b0 & 0x80 == 0 || len > 125) {
        return Err(Bad::Fragmented);
    }
    if len > MAX_PAYLOAD as u64 {
        return Err(Bad::TooLarge);
    }
    let len = len as usize;
    if rest.len() < 4 + len {
        return Ok(None);
    }
    let mask = &rest[..4];
    let payload = rest[4..4 + len]
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ mask[i % 4])
        .collect();
    at += 4 + len;
    Ok(Some((Frame { opcode, payload }, at)))
}

/// A server frame (FIN set, unmasked) with `payload`.
pub(crate) fn encode(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | opcode);
    match payload.len() {
        n if n < 126 => out.push(n as u8),
        n if n <= u16::MAX as usize => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

/// `Sec-WebSocket-Accept` for a client's key (§4.2.2).
fn accept_key(key: &str) -> String {
    let mut input = key.trim().as_bytes().to_vec();
    input.extend_from_slice(GUID.as_bytes());
    rusty_base64::encode_standard(&rusty_sha1::sha1(&input))
}

/// What the upgrade needs from the request head: the key, and whether the
/// client offered our subprotocol. `None` if it is not a WebSocket upgrade.
fn parse_head(head: &str) -> Option<(String, bool)> {
    let mut lines = head.split("\r\n");
    let mut request = lines.next()?.split(' ');
    if request.next()? != "GET" || !request.next()?.starts_with('/') {
        return None;
    }
    let (mut key, mut upgrade, mut version, mut offered) = (None, false, false, false);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "sec-websocket-key" => key = Some(value.to_string()),
            "sec-websocket-version" => version = value == "13",
            "upgrade" => upgrade = value.eq_ignore_ascii_case("websocket"),
            "sec-websocket-protocol" => offered = value.split(',').any(|p| p.trim() == SUBPROTOCOL),
            _ => {}
        }
    }
    (upgrade && version).then_some(())?;
    Some((key?, offered))
}

/// A WebSocket as a byte stream.
pub(crate) struct Ws<S> {
    io: S,
    /// Bytes read from `io`, not yet a whole frame.
    raw: Vec<u8>,
    /// Payload decoded, not yet read.
    data: Vec<u8>,
    data_at: usize,
    /// Frames queued for `io`: pongs, the close, and written data.
    out: Vec<u8>,
    out_at: usize,
    ended: bool,
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send> Ws<S> {
    /// Reads the client's upgrade request from `io` and answers it. An
    /// error means the peer is not a WebSocket client; nothing was served.
    pub(crate) async fn accept(mut io: S) -> io::Result<Self> {
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
        let mut raw = Vec::new();
        let end = loop {
            if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            if raw.len() > MAX_HEAD {
                return Err(bad("upgrade request too long"));
            }
            let mut chunk = [0u8; 1024];
            match io.read(&mut chunk).await? {
                0 => return Err(bad("closed before the upgrade")),
                n => raw.extend_from_slice(&chunk[..n]),
            }
        };
        let head = std::str::from_utf8(&raw[..end]).map_err(|_| bad("upgrade not UTF-8"))?;
        let Some((key, offered)) = parse_head(head) else {
            io.write_all(
                b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            )
            .await?;
            return Err(bad("not a WebSocket upgrade"));
        };
        let protocol = if offered {
            format!("Sec-WebSocket-Protocol: {SUBPROTOCOL}\r\n")
        } else {
            String::new()
        };
        let reply = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Accept: {}\r\n{protocol}\r\n",
            accept_key(&key)
        );
        io.write_all(reply.as_bytes()).await?;
        // Whatever followed the head is already the first frame(s).
        raw.drain(..end);
        Ok(Self {
            io,
            raw,
            data: Vec::new(),
            data_at: 0,
            out: Vec::new(),
            out_at: 0,
            ended: false,
        })
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Ws<S> {
    /// Writes queued frames to `io`; ready when none are left.
    fn poll_drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.out_at < self.out.len() {
            let n = ready!(Pin::new(&mut self.io).poll_write(cx, &self.out[self.out_at..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.out_at += n;
        }
        self.out.clear();
        self.out_at = 0;
        Poll::Ready(Ok(()))
    }

    fn queue(&mut self, frame: Vec<u8>) {
        self.out.extend_from_slice(&frame);
    }

    /// Acts on one frame: data is kept, pings are answered, a close ends
    /// the stream.
    fn on_frame(&mut self, cx: &mut Context<'_>, frame: Frame) -> io::Result<()> {
        match frame.opcode {
            OP_BINARY | OP_CONT => self.data.extend_from_slice(&frame.payload),
            OP_PING => self.queue(encode(OP_PONG, &frame.payload)),
            OP_PONG => {}
            OP_CLOSE => {
                self.queue(encode(OP_CLOSE, frame.payload.get(..2).unwrap_or_default()));
                self.ended = true;
            }
            // Text and the reserved opcodes: the protocol is binary.
            _ => return Err(self.refuse(cx, 1003)),
        }
        Ok(())
    }

    /// Sends a close with `code` (best effort: the read is ending, so no one
    /// will poll again) and returns the error that ends the read.
    fn refuse(&mut self, cx: &mut Context<'_>, code: u16) -> io::Error {
        self.queue(encode(OP_CLOSE, &code.to_be_bytes()));
        self.ended = true;
        let _ = self.poll_drain(cx);
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("websocket: closed {code}"),
        )
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for Ws<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if this.data_at < this.data.len() {
                let rest = &this.data[this.data_at..];
                let n = rest.len().min(buf.remaining());
                buf.put_slice(&rest[..n]);
                this.data_at += n;
                if this.data_at == this.data.len() {
                    this.data.clear();
                    this.data_at = 0;
                }
                return Poll::Ready(Ok(()));
            }
            // Pongs and the close go out as the stream is read; a full pipe
            // only delays them to the next write.
            let _ = this.poll_drain(cx);
            if this.ended {
                return Poll::Ready(Ok(()));
            }
            match decode(&this.raw) {
                Ok(Some((frame, used))) => {
                    this.raw.drain(..used);
                    this.on_frame(cx, frame)?;
                    continue;
                }
                Ok(None) => {}
                Err(bad) => return Poll::Ready(Err(this.refuse(cx, bad.code()))),
            }
            let mut chunk = [0u8; 8192];
            let mut read = ReadBuf::new(&mut chunk);
            ready!(Pin::new(&mut this.io).poll_read(cx, &mut read))?;
            if read.filled().is_empty() {
                this.ended = true;
                return Poll::Ready(Ok(()));
            }
            this.raw.extend_from_slice(read.filled());
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Ws<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        // One frame at a time in the queue: backpressure reaches the writer.
        ready!(this.poll_drain(cx))?;
        let n = bytes.len().min(CHUNK);
        this.queue(encode(OP_BINARY, &bytes[..n]));
        // The frame is ours now; a full pipe is flushed by the next call.
        let _ = this.poll_drain(cx)?;
        Poll::Ready(Ok(n))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        ready!(self.poll_drain(cx))?;
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if !self.ended {
            self.queue(encode(OP_CLOSE, &1000u16.to_be_bytes()));
            self.ended = true;
        }
        ready!(self.poll_drain(cx))?;
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn masked(opcode: u8, payload: &[u8], fin: bool) -> Vec<u8> {
        let mask = [1u8, 2, 3, 4];
        let mut out = vec![if fin { 0x80 } else { 0 } | opcode];
        match payload.len() {
            n if n < 126 => out.push(0x80 | n as u8),
            n => {
                out.push(0x80 | 126);
                out.extend_from_slice(&(n as u16).to_be_bytes());
            }
        }
        out.extend_from_slice(&mask);
        out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        out
    }

    #[test]
    fn the_accept_key_is_the_rfcs() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn a_masked_frame_decodes_and_reports_its_length() {
        let wire = masked(OP_BINARY, b"hello", true);
        let (frame, used) = decode(&wire).unwrap().unwrap();
        assert_eq!(
            (frame.opcode, frame.payload.as_slice()),
            (OP_BINARY, &b"hello"[..])
        );
        assert_eq!(used, wire.len());
        // Extended length, and a prefix that is not yet a frame.
        let long = masked(OP_BINARY, &[9; 300], true);
        assert_eq!(decode(&long).unwrap().unwrap().0.payload.len(), 300);
        assert_eq!(decode(&long[..long.len() - 1]), Ok(None));
        assert_eq!(decode(&long[..1]), Ok(None));
    }

    #[test]
    fn frames_that_break_the_rules_are_refused() {
        let mut unmasked = masked(OP_BINARY, b"x", true);
        unmasked[1] &= 0x7f;
        assert_eq!(decode(&unmasked), Err(Bad::Unmasked));
        let mut reserved = masked(OP_BINARY, b"x", true);
        reserved[0] |= 0x40;
        assert_eq!(decode(&reserved), Err(Bad::Reserved));
        assert_eq!(decode(&masked(OP_PING, b"x", false)), Err(Bad::Fragmented));
        // A length over the cap is refused before its payload arrives.
        let mut big = vec![0x82, 0x80 | 127];
        big.extend_from_slice(&(MAX_PAYLOAD as u64 + 1).to_be_bytes());
        assert_eq!(decode(&big), Err(Bad::TooLarge));
    }

    #[test]
    fn the_head_needs_get_upgrade_version_and_key() {
        let head = "GET /mux HTTP/1.1\r\nHost: x\r\nUpgrade: WebSocket\r\nConnection: Upgrade\r\n\
                    Sec-WebSocket-Key: abc\r\nSec-WebSocket-Version: 13\r\n\
                    Sec-WebSocket-Protocol: other, rusty-mux\r\n\r\n";
        assert_eq!(parse_head(head), Some(("abc".into(), true)));
        assert_eq!(parse_head(&head.replace("13", "8")), None);
        assert_eq!(parse_head(&head.replace("GET", "POST")), None);
        assert_eq!(
            parse_head(&head.replace("Sec-WebSocket-Key", "X-Key")),
            None
        );
        assert_eq!(
            parse_head(&head.replace("Upgrade: WebSocket", "Upgrade: h2c")),
            None
        );
    }

    #[test]
    fn written_bytes_leave_as_unmasked_binary_frames() {
        assert_eq!(encode(OP_BINARY, b"hi"), [0x82, 2, b'h', b'i']);
        let wire = encode(OP_BINARY, &[0; 200]);
        assert_eq!(&wire[..4], &[0x82, 126, 0, 200]);
    }
}
