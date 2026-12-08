//! One client connection: handshake, then requests in, frames out. A
//! connection is any read half and write half: a Unix socket's, or a
//! datagram stream's.

use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::rc::Rc;

use rusty_mux_core::{ClientId, Principal, Transport};
use rusty_mux_proto::{Message, decode};
use rusty_tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use rusty_tokio::sync::Notify;

use crate::outbox::{Inbox, outbox};
use crate::passed::{self, Arrival, Descriptors, Passed};
use crate::state::{Kept, Pending, PtyWrite, Shared, State};

const READ_CHUNK: usize = 64 << 10;

/// Serves one connection of `principal`, whom the server verified;
/// `on_client` learns which client it serves, and the cancel that tells
/// whether it still does.
pub(crate) async fn run<R, W>(
    state: Shared,
    mut rd: R,
    wr: W,
    principal: Principal,
    transport: Transport,
    on_client: impl FnOnce(ClientId, &Rc<Notify>),
) where
    R: AsyncRead + Descriptors + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut frames = Frames::default();

    // Descriptors sent with the Hello are closed with it.
    let (features, resume, takeover, lazy_images) = match frames.next(&mut rd).await {
        Ok(Some((
            Message::Hello {
                lazy_images,
                features,
                resume,
                takeover,
                // No client is refused for its version: the floor is none until
                // a breaking change needs one (C36, handoff D144).
                version: _,
            },
            _,
        ))) => (features, resume, takeover, lazy_images),
        Ok(Some((other, _))) => {
            return eprintln!("rusty-mux-server: expected Hello, got {other:?}");
        }
        Ok(None) => return,
        Err(err) => return eprintln!("rusty-mux-server: handshake: {err}"),
    };
    let (out, inbox, cancel) = outbox();
    let client = state.borrow_mut().connect_with(
        out,
        principal,
        transport,
        features,
        resume,
        takeover,
        lazy_images,
    );
    on_client(client, &cancel);
    // One owning future races both halves and eviction. Dropping the losing
    // futures closes both socket halves and discards the receiver/backlog,
    // including a writer currently blocked inside write_all.
    rusty_tokio::select! {
        _ = cancel.notified() => {},
        result = serve(&state, client, &cancel, &mut rd, &mut frames) => {
            if let Err(err) = result {
                eprintln!("rusty-mux-server: client {client}: {err}");
            }
        },
        _ = write_frames(inbox, wr) => {},
    }
    // A connection that took this client over owns it now; leave it be.
    let kept = state.borrow_mut().disconnect(client, &cancel);
    // Kept for a takeover, maybe for a day: the read half and its buffer
    // are not needed for that.
    drop((rd, frames));
    let wait = match kept {
        Kept::Gone => return,
        Kept::Orphan => Wait::Idle(crate::state::ORPHAN_GRACE),
        Kept::Stale(lifetimes) if lifetimes.lease < lifetimes.idle => Wait::Lease(lifetimes),
        Kept::Stale(lifetimes) => Wait::Idle(lifetimes.idle),
    };
    let mut retained = std::pin::pin!(retain(&state, client, &cancel, wait));
    loop {
        rusty_tokio::select! {
            _ = &mut retained => break,
            // A takeover ends the wait; anything else woke it by mistake.
            _ = cancel.notified() => {
                if !state.borrow().orphaned_by(client, &cancel) {
                    return;
                }
            },
        }
    }
    state.borrow_mut().expire(client, &cancel);
}

/// How long an orphan is kept for a takeover.
enum Wait {
    Idle(std::time::Duration),
    /// A stale orphan whose lease goes before it does.
    Lease(crate::state::Lifetimes),
}

/// Keeps an orphan for `wait`, releasing a stale one's lease when due.
async fn retain(state: &Shared, client: ClientId, cancel: &Rc<Notify>, wait: Wait) {
    match wait {
        Wait::Idle(idle) => rusty_tokio::time::sleep(idle).await,
        Wait::Lease(lifetimes) => {
            rusty_tokio::time::sleep(lifetimes.lease).await;
            state.borrow_mut().release_stale(client, cancel);
            rusty_tokio::time::sleep(lifetimes.idle - lifetimes.lease).await;
        }
    }
}

async fn serve(
    state: &Shared,
    client: ClientId,
    cancel: &Rc<Notify>,
    rd: &mut (impl AsyncRead + Descriptors + Unpin),
    frames: &mut Frames,
) -> io::Result<()> {
    while let Some((message, passed)) = frames.next(rd).await? {
        if !state.borrow().served_by(client, cancel) {
            return Ok(());
        }
        let write = match State::request_with(state, client, message, passed) {
            None => continue,
            Some(Pending::Write(write)) => write,
            Some(Pending::Reload(done)) => {
                // Its task answers; a dropped task has nothing to wait for.
                let _ = done.await;
                continue;
            }
        };
        let PtyWrite {
            pty,
            revoke,
            data,
            key,
            report,
        } = write;
        // A release abandons the write and drops its hold on the master,
        // so no byte reaches the program afterwards (C76). Biased, so a
        // release that came first wins before a byte is written.
        let taken = std::cell::Cell::new(0);
        rusty_tokio::select! {
            biased;
            _ = revoke.fired() => {}
            result = pty.write_counted(&data, &taken) => result?,
        }
        drop(pty);
        // What the program got, all of it unless a release cut it short.
        let mut data = data;
        data.truncate(taken.get());
        if data.is_empty() {
            continue;
        }
        if let Some(key) = key {
            let now = std::time::Instant::now();
            state.borrow_mut().written(client, cancel, key, now);
        }
        // Reported after the program has the bytes (C77), the prefix it
        // got when a release cut the write short.
        if let Some((block, from)) = report {
            state.borrow_mut().report_input(block, from, data);
        }
    }
    Ok(())
}

/// Writes queued frames until the server drops the client, then closes the
/// write side so the client sees end of stream.
async fn write_frames(mut inbox: Inbox, mut wr: impl AsyncWrite + Unpin) {
    while let Some(frame) = inbox.next().await {
        if write_all(&mut wr, &frame).await.is_err() {
            return;
        }
    }
    if let Err(err) = poll_fn(|cx| Pin::new(&mut wr).poll_shutdown(cx)).await {
        eprintln!("rusty-mux-server: closing a connection: {err}");
    }
}

// rusty_tokio's extension methods need `Send` halves; a datagram stream's
// are `Rc`-based, so these poll the traits directly.

async fn read(rd: &mut (impl AsyncRead + Unpin), buf: &mut [u8]) -> io::Result<usize> {
    poll_fn(|cx| {
        let mut buf = ReadBuf::new(buf);
        Pin::new(&mut *rd)
            .poll_read(cx, &mut buf)
            .map_ok(|()| buf.filled().len())
    })
    .await
}

async fn write_all(wr: &mut (impl AsyncWrite + Unpin), mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        let n = poll_fn(|cx| Pin::new(&mut *wr).poll_write(cx, bytes)).await?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        bytes = &bytes[n..];
    }
    Ok(())
}

/// Reassembles frames from a byte stream, with the descriptors each one
/// brought (C75). The buffer never holds more than one frame (at most
/// `MAX_FRAME`) plus one read.
struct Frames {
    buf: Vec<u8>,
    /// Bytes of `buf` already decoded; compacted before the next read.
    start: usize,
    /// The stream offset of `buf[0]`.
    base: u64,
    /// Descriptors a read brought that no frame has claimed yet.
    pending: Option<Arrival>,
    chunk: Box<[u8]>,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            buf: Vec::new(),
            start: 0,
            base: 0,
            pending: None,
            chunk: vec![0; READ_CHUNK].into_boxed_slice(),
        }
    }
}

impl Frames {
    /// The next message and what it passed, or `None` at a clean end of
    /// stream.
    async fn next(
        &mut self,
        rd: &mut (impl AsyncRead + Descriptors + Unpin),
    ) -> io::Result<Option<(Message, Passed)>> {
        loop {
            let decoded = decode(&self.buf[self.start..])
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            if let Some((message, used)) = decoded {
                let at = self.base + self.start as u64;
                self.start += used;
                let passed = passed::claim(&mut self.pending, at, at + used as u64);
                return Ok(Some((message, passed)));
            }
            self.buf.drain(..self.start);
            self.base += self.start as u64;
            self.start = 0;
            let n = read(rd, &mut self.chunk).await?;
            if let Some((fds, truncated)) = rd.take() {
                let start = self.base + self.buf.len() as u64;
                // Replacing descriptors no frame claimed closes them.
                self.pending = Some(Arrival {
                    fds,
                    truncated,
                    start,
                    end: start + n as u64,
                });
            }
            if n == 0 {
                return match self.buf.is_empty() {
                    true => Ok(None),
                    false => Err(io::ErrorKind::UnexpectedEof.into()),
                };
            }
            self.buf.extend_from_slice(&self.chunk[..n]);
        }
    }
}

// Windows has no anonymous AF_UNIX pair.
#[cfg(all(test, unix))]
mod regression {
    use super::*;
    use crate::{Config, ConsoleHost};
    use rusty_mux_proto::{Features, encode};
    use rusty_tokio::io::UnixStream;
    use rusty_tokio::{Builder, LocalOptions};
    use std::time::Duration;

    #[test]
    fn eviction_releases_blocked_writer_reader_socket_and_backlog() {
        let rt = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .unwrap();
        rt.block_on(async {
            let state = State::shared(
                Config {
                    program: "/bin/sh".into(),
                    args: vec![],
                    cwd: "/".into(),
                    console_host: ConsoleHost::default(),
                    state_dir: None,
                    protected: Default::default(),
                    git_bases: Default::default(),
                    park_after: None,
                    controls: Default::default(),
                    plugins: Default::default(),
                    grapheme_clustering: false,
                    config_file: None,
                },
                None,
            );
            let (peer, server) = UnixStream::pair().unwrap();
            peer.write_all(
                &encode(&Message::Hello {
                    lazy_images: false,
                    version: None,
                    features: Features::CHECKPOINT_V6,
                    resume: None,
                    takeover: None,
                })
                .unwrap(),
            )
            .await
            .unwrap();
            let (rd, wr) = server.into_split();
            let task = rusty_tokio::task::spawn_local(run(
                state.clone(),
                rd,
                wr,
                crate::state::test_owner(),
                Transport::Socket,
                |_, _| {},
            ));
            rusty_tokio::task::yield_now().await;
            let client = state.borrow().test_client();
            // The peer stops reading. Force the writer into a pending write_all,
            // then overfill its queue while the reader waits for another request.
            state.borrow().test_checkpoint(client, vec![0; 17 << 20]);
            rusty_tokio::task::yield_now().await;
            let queued = state.borrow().test_queue(client);
            assert_eq!(
                queued.get(),
                0,
                "writer must have dequeued the large checkpoint"
            );
            assert!(
                !task.is_finished(),
                "non-reading peer must keep connection pending"
            );
            let weak = Rc::downgrade(&queued);
            for _ in 0..10 {
                state.borrow_mut().test_send(client, vec![0; 1 << 20]);
            }
            drop(queued);
            rusty_tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .unwrap()
                .unwrap();
            assert!(!state.borrow().has_client(client));
            assert!(
                weak.upgrade().is_none(),
                "receiver and queued backlog retained"
            );
            // Drain bytes already in the kernel, then observe the socket close.
            let mut buf = [0; 8192];
            rusty_tokio::time::timeout(Duration::from_secs(2), async {
                while peer.read(&mut buf).await.unwrap() != 0 {}
            })
            .await
            .unwrap();
        });
    }

    use std::rc::Rc;
}

#[cfg(all(test, unix))]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use rusty_mux_proto::{Features, Takeover, encode};
    use rusty_tokio::io::UnixStream;
    use rusty_tokio::{Builder, LocalOptions};

    use super::*;
    use crate::outbox::outbox;
    use crate::{Config, ConsoleHost};

    /// An orphan's connection waits out its grace holding nothing, and
    /// stops waiting once the client is taken over, rather than for the
    /// whole grace (a day, for a stale UDP client).
    #[test]
    fn a_takeover_ends_the_orphans_wait() {
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime");
        runtime.block_on(async {
            let config = Config {
                program: "/bin/sh".into(),
                args: Vec::new(),
                cwd: "/".into(),
                console_host: ConsoleHost::default(),
                state_dir: None,
                protected: Default::default(),
                git_bases: Default::default(),
                park_after: None,
                controls: Default::default(),
                plugins: Default::default(),
                grapheme_clustering: false,
                config_file: None,
            };
            let state = State::shared(config, None);
            let (theirs, ours) = UnixStream::pair().expect("pair");
            let (rd, wr) = ours.into_split();
            let served = Rc::new(Cell::new(None));
            let seen = served.clone();
            let task = rusty_tokio::task::spawn_local(run(
                state.clone(),
                rd,
                wr,
                crate::state::test_owner(),
                Transport::Socket,
                move |c, _| {
                    seen.set(Some(c));
                },
            ));
            let features = Features::CHECKPOINT_V6.union(Features::TAKEOVER);
            let hello = Message::Hello {
                lazy_images: false,
                version: None,
                features,
                resume: None,
                takeover: None,
            };
            theirs
                .write_all(&encode(&hello).expect("encode"))
                .await
                .expect("hello");
            let client = loop {
                if let Some(client) = served.get() {
                    break client;
                }
                rusty_tokio::time::sleep(Duration::from_millis(10)).await;
            };
            // The connection ends: an orphan, kept for ORPHAN_GRACE.
            drop(theirs);
            rusty_tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!task.is_finished());

            let token = state.borrow().test_token(client);
            let (out, _inbox, _) = outbox();
            let takeover = Some(Takeover { client, token });
            state.borrow_mut().connect(
                out,
                crate::state::test_owner(),
                Transport::Socket,
                features,
                None,
                takeover,
            );
            rusty_tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .expect("the wait outlived the takeover")
                .expect("join");
            assert!(state.borrow().has_client(client));
        });
    }

    /// Reads one message from `theirs`, with what is buffered in `buf`.
    async fn next_message(theirs: &mut UnixStream, buf: &mut Vec<u8>) -> Message {
        loop {
            if let Some((message, used)) = decode(buf).expect("a frame") {
                buf.drain(..used);
                return message;
            }
            let mut chunk = [0u8; 4096];
            let n = theirs.read(&mut chunk).await.expect("read");
            assert!(n > 0, "the server hung up");
            buf.extend_from_slice(&chunk[..n]);
        }
    }

    /// The next answer to a request, past any events.
    async fn next_answer(theirs: &mut UnixStream, buf: &mut Vec<u8>) -> Message {
        loop {
            let message = next_message(theirs, buf).await;
            if matches!(message, Message::Done { .. } | Message::Failed { .. }) {
                return message;
            }
        }
    }

    /// Requests on one connection finish in order: a `sync` sent after a
    /// reload whose read stalls is answered only after the reload, and a
    /// block then starts with the reloaded defaults.
    #[test]
    fn a_sync_after_a_stalled_reload_waits_for_it() {
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime");
        runtime.block_on(async {
            let config = Config {
                program: "/bin/sh".into(),
                args: Vec::new(),
                cwd: "/".into(),
                console_host: ConsoleHost::default(),
                state_dir: None,
                protected: Default::default(),
                git_bases: Default::default(),
                park_after: None,
                controls: Default::default(),
                plugins: Default::default(),
                grapheme_clustering: false,
                config_file: Some("/stalled.json".into()),
            };
            let state = State::shared(config, None);
            let (loader, go) = crate::settings::stalled();
            state.borrow_mut().loader = loader;
            let (mut theirs, ours) = UnixStream::pair().expect("pair");
            let (rd, wr) = ours.into_split();
            rusty_tokio::task::spawn_local(run(
                state.clone(),
                rd,
                wr,
                crate::state::test_owner(),
                Transport::Socket,
                |_, _| {},
            ));
            let hello = Message::Hello {
                lazy_images: false,
                version: None,
                features: Features::CONFIG_RELOAD,
                resume: None,
                takeover: None,
            };
            let mut bytes = encode(&hello).expect("encode");
            bytes.extend(encode(&Message::ReloadConfig { req: 1 }).expect("encode"));
            bytes.extend(encode(&Message::Sync { req: 2 }).expect("encode"));
            theirs.write_all(&bytes).await.expect("send");
            let mut buf = Vec::new();
            assert!(matches!(
                next_message(&mut theirs, &mut buf).await,
                Message::Welcome { .. }
            ));
            let early = rusty_tokio::time::timeout(
                Duration::from_millis(200),
                next_answer(&mut theirs, &mut buf),
            )
            .await;
            assert!(early.is_err(), "answered before the reload: {early:?}");

            go.send(()).expect("go");
            let mut answered = Vec::new();
            while answered.len() < 2 {
                if let Message::Done { req, .. } = next_answer(&mut theirs, &mut buf).await {
                    answered.push(req);
                }
            }
            assert_eq!(answered, [1, 2]);
            assert_eq!(state.borrow().test_cwd(), "/tmp");
        });
    }
}
