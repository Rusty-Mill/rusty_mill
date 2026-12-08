//! A blocking framed connection to the server.

use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;

#[cfg(windows)]
use platform_windows::WindowsUnixStream as UnixStream;
use rusty_mux_proto::{Message, decode, encode};

#[cfg(any(unix, windows))]
pub(crate) use rusty_mux_client::dial::connect;
use rusty_mux_client::stop::{Stop, is_wait};
use rusty_mux_client::trace::{self, Way};

/// What [`connect`] returns.
#[cfg(any(unix, windows))]
pub(crate) type Stream = UnixStream;

/// A connection whose reads and writes give up when `stop` says so; the
/// stream must time out (see [`crate::stop::POLL`]) for a silent server to
/// be noticed.
pub(crate) struct Conn<S> {
    stream: S,
    buf: Vec<u8>,
    stop: Stop,
}

impl<S: Read + Write> Conn<S> {
    pub(crate) fn new(stream: S, stop: Stop) -> Self {
        Self {
            stream,
            buf: Vec::new(),
            stop,
        }
    }

    pub(crate) fn send(&mut self, message: &Message) -> io::Result<()> {
        let frame = encode(message).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        trace::note(Way::Sent, message, frame.len());
        let mut rest = frame.as_slice();
        while !rest.is_empty() {
            self.stop.check()?;
            match self.stream.write(rest) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => rest = &rest[n..],
                // Winsock's timed-out send may have sent part of the
                // frame: the connection is done, so report the stop.
                Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::TimedOut => {
                    return Err(self.stop.check().err().unwrap_or(e));
                }
                Err(e) if is_wait(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// The next message; `UnexpectedEof` when the server closes,
    /// `InvalidData` for a frame that does not decode, and the
    /// [`Stop::check`] error once stopped.
    pub(crate) fn recv(&mut self) -> io::Result<Message> {
        loop {
            if let Some(message) = self.poll()? {
                return Ok(message);
            }
        }
    }

    /// As [`Conn::recv`], but `None` once a read times out with no whole
    /// message, so a caller can do other work between reads.
    pub(crate) fn poll(&mut self) -> io::Result<Option<Message>> {
        let mut chunk = [0u8; 65536];
        loop {
            let decoded =
                decode(&self.buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            if let Some((message, used)) = decoded {
                trace::note(Way::Received, &message, used);
                self.buf.drain(..used);
                return Ok(Some(message));
            }
            self.stop.check()?;
            let n = match self.stream.read(&mut chunk) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => n,
                Err(e) if is_wait(&e) => return Ok(None),
                Err(e) => return Err(e),
            };
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

#[cfg(any(unix, windows))]
impl Conn<Stream> {
    /// Two handles to the stream, for a reader and a writer of their own,
    /// and the bytes read from it that no frame has used. The bytes leave
    /// this connection; use it for nothing after.
    pub(crate) fn split(&mut self) -> io::Result<(Stream, Stream, Vec<u8>)> {
        let (reader, writer) = (self.stream.try_clone()?, self.stream.try_clone()?);
        Ok((reader, writer, std::mem::take(&mut self.buf)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A stream whose every write times out, counting the attempts.
    struct Stuck(usize);

    impl Read for Stuck {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
    }

    impl Write for Stuck {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            self.0 += 1;
            Err(io::ErrorKind::TimedOut.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// On Windows a timed-out write ends the send at once; elsewhere it is
    /// a poll tick, retried until the stop.
    #[test]
    fn a_timed_out_write_is_retried_only_off_windows() {
        let stop = Stop::after(Duration::from_millis(200));
        let mut conn = Conn::new(Stuck(0), stop);
        let err = conn
            .send(&Message::Shutdown { req: 1 })
            .expect_err("every write times out");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        if cfg!(windows) {
            assert_eq!(conn.stream.0, 1);
        } else {
            assert!(conn.stream.0 > 1);
        }
    }
}
