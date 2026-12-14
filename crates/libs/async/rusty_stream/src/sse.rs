//! A server-sent events (SSE) decoder over a stream of byte chunks.
//!
//! [`events`] turns any `Stream<Item = Result<impl AsRef<[u8]>, E>>` (an HTTP
//! body, a test fixture) into a stream of [`Event`]s, following the WHATWG
//! "Server-sent events" parsing rules: `\n`, `\r\n` and `\r` line ends, `:`
//! comments, multi-line `data`, `event`/`id`/`retry` fields, a leading BOM, and
//! chunks that split a line or a UTF-8 sequence anywhere. Transport-agnostic and
//! runtime-agnostic; the dependency-free replacement for `eventsource-stream`.
//!
//! An event is dispatched only by its blank line, and one with no `data` lines
//! is dropped, as the spec says. A trailing event the body ends in the middle
//! of is discarded. A transport error is yielded once and ends the stream.
//!
//! This is a decoder of data events, not an `EventSource`: it keeps no
//! reconnection state and has no reconnect loop. `retry` is exposed only on
//! the data event whose block carried it; a `retry`-only block is dropped
//! with its value, so it never updates a reconnection time. `id` persists
//! across events as a convenience for callers that track it themselves.

use std::pin::Pin;
use std::task::{Context, Poll};

use crate::Stream;

/// One dispatched server-sent event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The `event` field; `"message"` when the event named none.
    pub event: String,
    /// The `data` lines joined by `\n`.
    pub data: String,
    /// The last `id` seen on the stream so far (it persists across events);
    /// empty when none was sent.
    pub id: String,
    /// The `retry` field (milliseconds) of this event's own block, when valid.
    /// Never carried over from a block that dispatched no event.
    pub retry: Option<u64>,
}

/// Incremental line/event parser. Feed it bytes; it appends finished events.
#[derive(Debug, Default)]
pub struct Parser {
    line: Vec<u8>,
    /// The previous byte was `\r`, so a following `\n` belongs to it.
    after_cr: bool,
    started: bool,
    event: String,
    data: String,
    has_data: bool,
    last_id: String,
    retry: Option<u64>,
}

impl Parser {
    /// A parser at the start of a stream.
    pub fn new() -> Self {
        Self::default()
    }

    /// Consumes bytes from the front of `input` up to and including the one
    /// that completes the next event, and returns it; `None` once `input` is
    /// used up without completing one. Stopping at the first event keeps the
    /// pending output to one event (an `id` persists, so each is a copy of it).
    pub fn next_event(&mut self, input: &mut &[u8]) -> Option<Event> {
        while let Some((&b, rest)) = input.split_first() {
            *input = rest;
            // `\n`, `\r` and `\r\n` never occur inside a UTF-8 multibyte
            // sequence, so splitting on bytes is safe.
            match b {
                b'\n' if self.after_cr => self.after_cr = false,
                b'\n' | b'\r' => {
                    self.after_cr = b == b'\r';
                    if let Some(event) = self.end_line() {
                        return Some(event);
                    }
                }
                _ => {
                    self.after_cr = false;
                    self.line.push(b);
                }
            }
        }
        None
    }

    fn end_line(&mut self) -> Option<Event> {
        let raw = std::mem::take(&mut self.line);
        let mut line = String::from_utf8_lossy(&raw);
        if !self.started {
            self.started = true;
            if let Some(rest) = line.strip_prefix('\u{feff}') {
                line = rest.to_owned().into();
            }
        }
        if line.is_empty() {
            return self.dispatch();
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = line.split_once(':').unwrap_or((&line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.event = value.to_owned(),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
                self.has_data = true;
            }
            "id" if !value.contains('\0') => self.last_id = value.to_owned(),
            "retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                self.retry = value.parse().ok();
            }
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<Event> {
        let event = std::mem::take(&mut self.event);
        let mut data = std::mem::take(&mut self.data);
        let retry = self.retry.take();
        if !std::mem::take(&mut self.has_data) {
            return None;
        }
        data.pop(); // the `\n` after the last data line
        Some(Event {
            event: if event.is_empty() {
                "message".into()
            } else {
                event
            },
            data,
            id: self.last_id.clone(),
            retry,
        })
    }
}

/// Decodes `bytes` into SSE [`Event`]s. See the [module docs](self).
pub fn events<S, B, E>(bytes: S) -> Events<S, B>
where
    S: Stream<Item = Result<B, E>> + Unpin,
    B: AsRef<[u8]>,
{
    Events {
        bytes,
        parser: Parser::new(),
        chunk: None,
        pos: 0,
        done: false,
    }
}

/// The stream returned by [`events`]. Decodes one event per poll.
#[must_use = "streams do nothing unless polled"]
#[derive(Debug)]
pub struct Events<S, B> {
    bytes: S,
    parser: Parser,
    /// The chunk being decoded, and how much of it is consumed.
    chunk: Option<B>,
    pos: usize,
    done: bool,
}

impl<S: Unpin, B> Unpin for Events<S, B> {}

impl<S, B, E> Stream for Events<S, B>
where
    S: Stream<Item = Result<B, E>> + Unpin,
    B: AsRef<[u8]> + Unpin,
{
    type Item = Result<Event, E>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            if let Some(chunk) = &this.chunk {
                let mut rest = &chunk.as_ref()[this.pos..];
                let before = rest.len();
                let event = this.parser.next_event(&mut rest);
                this.pos += before - rest.len();
                if let Some(event) = event {
                    return Poll::Ready(Some(Ok(event)));
                }
                this.chunk = None;
            }
            if this.done {
                return Poll::Ready(None);
            }
            match Pin::new(&mut this.bytes).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Ok(chunk))) => {
                    this.chunk = Some(chunk);
                    this.pos = 0;
                }
                Poll::Ready(Some(Err(e))) => {
                    this.done = true;
                    return Poll::Ready(Some(Err(e)));
                }
                Poll::Ready(None) => this.done = true,
            }
        }
    }
}
