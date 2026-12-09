//! The control channel's frames: `u32` big-endian length, `u8` type, fields.
//!
//! The same framing as the mux wire, over a plugin's stdin and stdout. A
//! frame type this version does not know decodes as [`Frame::Unknown`], so a
//! newer peer's extra frames are skipped, not fatal.

use std::fmt;
use std::io::{self, Read, Write};

use rusty_wire::{Reader, Writer};

/// The largest frame accepted: 1 MiB. A larger length is refused as soon as
/// the prefix arrives, before any body is buffered.
pub const MAX_FRAME: u32 = 1 << 20;

/// The SDK protocol version a plugin announces in [`Frame::Hello`].
pub const VERSION: u8 = 1;

/// Why a frame could not be read or written.
#[derive(Debug)]
pub enum Error {
    /// The length prefix is over [`MAX_FRAME`].
    TooLarge(u32),
    /// A zero length: a frame has at least its type byte.
    Empty,
    /// The body ended before its fields did, or had bytes left over.
    Malformed(&'static str),
    /// The stream failed.
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(n) => write!(f, "frame of {n} bytes is over the {MAX_FRAME} limit"),
            Self::Empty => f.write_str("empty frame"),
            Self::Malformed(what) => write!(f, "malformed frame: {what}"),
            Self::Io(e) => write!(f, "control channel: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The type of a method parameter. Values travel as text, as in `rusty-mux-ctl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Text,
    Int,
    Bool,
}

impl Ty {
    const fn code(self) -> u8 {
        match self {
            Self::Text => 0,
            Self::Int => 1,
            Self::Bool => 2,
        }
    }

    fn from_code(code: u8) -> Result<Self, Error> {
        match code {
            0 => Ok(Self::Text),
            1 => Ok(Self::Int),
            2 => Ok(Self::Bool),
            _ => Err(Error::Malformed("parameter type")),
        }
    }

    /// The JSON Schema type name, for the catalog.
    pub const fn json(self) -> &'static str {
        match self {
            Self::Text => "string",
            Self::Int => "integer",
            Self::Bool => "boolean",
        }
    }
}

/// One parameter of a [`Method`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: Ty,
    pub required: bool,
    pub doc: String,
}

/// One method a plugin's block type offers, called as `TYPE.name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub name: String,
    pub doc: String,
    pub params: Vec<Param>,
}

/// A block type: its name, a title, and what it offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Describe {
    /// The type's name, lowercase ASCII letters, digits and `-`.
    pub ty: String,
    pub title: String,
    pub methods: Vec<Method>,
    /// The names of the events the plugin may raise.
    pub events: Vec<String>,
}

/// A frame of the control channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// Plugin to host, first: the SDK version, the plugin's name and version.
    Hello {
        sdk: u8,
        name: String,
        version: String,
    },
    /// Plugin to host, second: what the block type offers.
    Describe(Describe),
    /// Plugin to host: VT bytes for the block's screen.
    Draw(Vec<u8>),
    /// Plugin to host: the answer to a [`Frame::Call`].
    Reply {
        call: u32,
        result: Result<String, String>,
    },
    /// Plugin to host: an event, one of the described names.
    Event { name: String, value: String },
    /// Plugin to host: the block ends.
    Exit(i32),
    /// Host to plugin, after the describe: the block's size and whether a
    /// client owns it.
    Welcome { cols: u16, rows: u16, owner: bool },
    /// Host to plugin: typing from the block's lease holder.
    Input(Vec<u8>),
    /// Host to plugin: the block's size changed.
    Resize { cols: u16, rows: u16 },
    /// Host to plugin: a call of one described method.
    Call {
        call: u32,
        method: String,
        args: Vec<(String, String)>,
    },
    /// Host to plugin: hang up.
    Close,
    /// A type this version does not know.
    Unknown(u8),
}

const HELLO: u8 = 1;
const DESCRIBE: u8 = 2;
const DRAW: u8 = 3;
const REPLY: u8 = 4;
const EVENT: u8 = 5;
const EXIT: u8 = 6;
const WELCOME: u8 = 0x81;
const INPUT: u8 = 0x82;
const RESIZE: u8 = 0x83;
const CALL: u8 = 0x84;
const CLOSE: u8 = 0x85;

fn put_bytes(w: &mut Writer, bytes: &[u8]) {
    w.write_u32_be(u32::try_from(bytes.len()).unwrap_or(u32::MAX));
    w.write_bytes(bytes);
}

fn put_str(w: &mut Writer, s: &str) {
    put_bytes(w, s.as_bytes());
}

fn put_count(w: &mut Writer, n: usize) {
    w.write_u16_be(u16::try_from(n).unwrap_or(u16::MAX));
}

fn get_str(r: &mut Reader<'_>) -> Result<String, Error> {
    let len = r.read_u32_be().map_err(|_| Error::Malformed("length"))?;
    let bytes = r
        .read_bytes(len as usize)
        .map_err(|_| Error::Malformed("field past the frame"))?;
    String::from_utf8(bytes.to_vec()).map_err(|_| Error::Malformed("text is not UTF-8"))
}

fn get_u8(r: &mut Reader<'_>) -> Result<u8, Error> {
    r.read_u8().map_err(|_| Error::Malformed("short"))
}

fn get_u16(r: &mut Reader<'_>) -> Result<u16, Error> {
    r.read_u16_be().map_err(|_| Error::Malformed("short"))
}

fn get_u32(r: &mut Reader<'_>) -> Result<u32, Error> {
    r.read_u32_be().map_err(|_| Error::Malformed("short"))
}

impl Frame {
    fn write_body(&self, w: &mut Writer) -> u8 {
        match self {
            Self::Hello { sdk, name, version } => {
                w.write_u8(*sdk);
                put_str(w, name);
                put_str(w, version);
                HELLO
            }
            Self::Describe(d) => {
                put_str(w, &d.ty);
                put_str(w, &d.title);
                put_count(w, d.methods.len());
                for m in &d.methods {
                    put_str(w, &m.name);
                    put_str(w, &m.doc);
                    put_count(w, m.params.len());
                    for p in &m.params {
                        put_str(w, &p.name);
                        w.write_u8(p.ty.code());
                        w.write_u8(u8::from(p.required));
                        put_str(w, &p.doc);
                    }
                }
                put_count(w, d.events.len());
                for e in &d.events {
                    put_str(w, e);
                }
                DESCRIBE
            }
            Self::Draw(bytes) => {
                w.write_bytes(bytes);
                DRAW
            }
            Self::Reply { call, result } => {
                w.write_u32_be(*call);
                match result {
                    Ok(v) => {
                        w.write_u8(1);
                        put_str(w, v);
                    }
                    Err(reason) => {
                        w.write_u8(0);
                        put_str(w, reason);
                    }
                }
                REPLY
            }
            Self::Event { name, value } => {
                put_str(w, name);
                put_str(w, value);
                EVENT
            }
            Self::Exit(code) => {
                w.write_u32_be(u32::from_be_bytes(code.to_be_bytes()));
                EXIT
            }
            Self::Welcome { cols, rows, owner } => {
                w.write_u16_be(*cols);
                w.write_u16_be(*rows);
                w.write_u8(u8::from(*owner));
                WELCOME
            }
            Self::Input(bytes) => {
                w.write_bytes(bytes);
                INPUT
            }
            Self::Resize { cols, rows } => {
                w.write_u16_be(*cols);
                w.write_u16_be(*rows);
                RESIZE
            }
            Self::Call { call, method, args } => {
                w.write_u32_be(*call);
                put_str(w, method);
                put_count(w, args.len());
                for (k, v) in args {
                    put_str(w, k);
                    put_str(w, v);
                }
                CALL
            }
            Self::Close => CLOSE,
            Self::Unknown(ty) => *ty,
        }
    }

    fn read_body(ty: u8, body: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(body);
        let frame = match ty {
            HELLO => Self::Hello {
                sdk: get_u8(&mut r)?,
                name: get_str(&mut r)?,
                version: get_str(&mut r)?,
            },
            DESCRIBE => Self::Describe(read_describe(&mut r)?),
            DRAW => return Ok(Self::Draw(body.to_vec())),
            INPUT => return Ok(Self::Input(body.to_vec())),
            REPLY => {
                let call = get_u32(&mut r)?;
                let ok = get_u8(&mut r)? == 1;
                let text = get_str(&mut r)?;
                Self::Reply {
                    call,
                    result: if ok { Ok(text) } else { Err(text) },
                }
            }
            EVENT => Self::Event {
                name: get_str(&mut r)?,
                value: get_str(&mut r)?,
            },
            EXIT => Self::Exit(i32::from_be_bytes(get_u32(&mut r)?.to_be_bytes())),
            WELCOME => Self::Welcome {
                cols: get_u16(&mut r)?,
                rows: get_u16(&mut r)?,
                owner: get_u8(&mut r)? == 1,
            },
            RESIZE => Self::Resize {
                cols: get_u16(&mut r)?,
                rows: get_u16(&mut r)?,
            },
            CALL => {
                let call = get_u32(&mut r)?;
                let method = get_str(&mut r)?;
                let n = get_u16(&mut r)?;
                let mut args = Vec::new();
                for _ in 0..n {
                    args.push((get_str(&mut r)?, get_str(&mut r)?));
                }
                Self::Call { call, method, args }
            }
            CLOSE => Self::Close,
            other => return Ok(Self::Unknown(other)),
        };
        if r.is_empty() {
            Ok(frame)
        } else {
            Err(Error::Malformed("bytes after the last field"))
        }
    }
}

fn read_describe(r: &mut Reader<'_>) -> Result<Describe, Error> {
    let ty = get_str(r)?;
    let title = get_str(r)?;
    let mut methods = Vec::new();
    for _ in 0..get_u16(r)? {
        let name = get_str(r)?;
        let doc = get_str(r)?;
        let mut params = Vec::new();
        for _ in 0..get_u16(r)? {
            params.push(Param {
                name: get_str(r)?,
                ty: Ty::from_code(get_u8(r)?)?,
                required: get_u8(r)? == 1,
                doc: get_str(r)?,
            });
        }
        methods.push(Method { name, doc, params });
    }
    let mut events = Vec::new();
    for _ in 0..get_u16(r)? {
        events.push(get_str(r)?);
    }
    Ok(Describe {
        ty,
        title,
        methods,
        events,
    })
}

/// Encodes `frame` whole, with its length prefix.
pub fn encode(frame: &Frame) -> Result<Vec<u8>, Error> {
    let mut w = Writer::new();
    w.write_u32_be(0);
    w.write_u8(0);
    let ty = frame.write_body(&mut w);
    let mut bytes = w.into_vec();
    let len = u32::try_from(bytes.len() - 4).unwrap_or(u32::MAX);
    if len > MAX_FRAME {
        return Err(Error::TooLarge(len));
    }
    bytes[..4].copy_from_slice(&len.to_be_bytes());
    bytes[4] = ty;
    Ok(bytes)
}

/// Decodes the frame at the start of `buf`: `Ok(None)` until it is whole,
/// then the frame and the bytes it used.
pub fn decode(buf: &[u8]) -> Result<Option<(Frame, usize)>, Error> {
    let mut r = Reader::new(buf);
    let Ok(len) = r.read_u32_be() else {
        return Ok(None);
    };
    if len > MAX_FRAME {
        return Err(Error::TooLarge(len));
    }
    if len == 0 {
        return Err(Error::Empty);
    }
    let Ok(body) = r.read_bytes(len as usize) else {
        return Ok(None);
    };
    Ok(Some((
        Frame::read_body(body[0], &body[1..])?,
        4 + len as usize,
    )))
}

/// Reads one frame; `Ok(None)` at a clean end of stream.
pub fn read_frame(input: &mut impl Read) -> Result<Option<Frame>, Error> {
    let mut prefix = [0u8; 4];
    match input.read_exact(&mut prefix) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes(prefix);
    if len > MAX_FRAME {
        return Err(Error::TooLarge(len));
    }
    if len == 0 {
        return Err(Error::Empty);
    }
    let mut body = vec![0u8; len as usize];
    input.read_exact(&mut body)?;
    Frame::read_body(body[0], &body[1..]).map(Some)
}

/// Writes one frame and flushes.
pub fn write_frame(out: &mut (impl Write + ?Sized), frame: &Frame) -> Result<(), Error> {
    out.write_all(&encode(frame)?)?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn describe() -> Describe {
        Describe {
            ty: "counter".into(),
            title: "Counter".into(),
            methods: vec![Method {
                name: "add".into(),
                doc: "Add to the count.".into(),
                params: vec![Param {
                    name: "n".into(),
                    ty: Ty::Int,
                    required: true,
                    doc: "How much.".into(),
                }],
            }],
            events: vec!["changed".into()],
        }
    }

    fn all() -> Vec<Frame> {
        vec![
            Frame::Hello {
                sdk: VERSION,
                name: "counter".into(),
                version: "1".into(),
            },
            Frame::Describe(describe()),
            Frame::Draw(b"\x1b[2Jhi".to_vec()),
            Frame::Reply {
                call: 7,
                result: Ok("3".into()),
            },
            Frame::Reply {
                call: 8,
                result: Err("no".into()),
            },
            Frame::Event {
                name: "changed".into(),
                value: "3".into(),
            },
            Frame::Exit(-1),
            Frame::Welcome {
                cols: 80,
                rows: 24,
                owner: true,
            },
            Frame::Input(b"q".to_vec()),
            Frame::Resize { cols: 1, rows: 2 },
            Frame::Call {
                call: 9,
                method: "add".into(),
                args: vec![("n".into(), "2".into())],
            },
            Frame::Close,
        ]
    }

    #[test]
    fn every_frame_round_trips() {
        for frame in all() {
            let bytes = encode(&frame).unwrap();
            let (back, used) = decode(&bytes).unwrap().unwrap();
            assert_eq!((back, used), (frame, bytes.len()));
        }
    }

    #[test]
    fn a_partial_frame_is_not_yet() {
        let bytes = encode(&Frame::Close).unwrap();
        assert!(decode(&bytes[..bytes.len() - 1]).unwrap().is_none());
        assert!(decode(&bytes[..2]).unwrap().is_none());
    }

    #[test]
    fn an_oversize_length_is_refused_before_the_body() {
        let prefix = (MAX_FRAME + 1).to_be_bytes();
        assert!(matches!(decode(&prefix), Err(Error::TooLarge(_))));
        assert!(matches!(
            read_frame(&mut &prefix[..]),
            Err(Error::TooLarge(_))
        ));
        let big = Frame::Draw(vec![0; MAX_FRAME as usize]);
        assert!(matches!(encode(&big), Err(Error::TooLarge(_))));
    }

    #[test]
    fn an_empty_frame_is_refused() {
        assert!(matches!(decode(&[0, 0, 0, 0]), Err(Error::Empty)));
    }

    #[test]
    fn an_unknown_type_is_skipped_not_fatal() {
        let bytes = [0, 0, 0, 3, 0x7f, 1, 2];
        let (frame, used) = decode(&bytes).unwrap().unwrap();
        assert_eq!((frame, used), (Frame::Unknown(0x7f), 7));
    }

    #[test]
    fn truncated_and_trailing_bodies_are_malformed() {
        // A Reply whose text length runs past the frame.
        let short = [0, 0, 0, 10, REPLY, 0, 0, 0, 1, 1, 0, 0, 0, 9];
        assert!(matches!(decode(&short), Err(Error::Malformed(_))));
        // A Close with a stray byte.
        let extra = [0, 0, 0, 2, CLOSE, 0];
        assert!(matches!(decode(&extra), Err(Error::Malformed(_))));
        // A parameter type this version lacks: the Int code follows "n".
        let mut bytes = encode(&Frame::Describe(describe())).unwrap();
        let at = bytes
            .windows(5)
            .position(|w| w == [0, 0, 0, 1, b'n'])
            .unwrap();
        bytes[at + 5] = 9;
        assert!(matches!(decode(&bytes), Err(Error::Malformed(_))));
    }

    #[test]
    fn read_frame_ends_cleanly() {
        let mut bytes = encode(&Frame::Close).unwrap();
        bytes.extend(encode(&Frame::Exit(0)).unwrap());
        let mut input = &bytes[..];
        assert_eq!(read_frame(&mut input).unwrap(), Some(Frame::Close));
        assert_eq!(read_frame(&mut input).unwrap(), Some(Frame::Exit(0)));
        assert_eq!(read_frame(&mut input).unwrap(), None);
    }
}
