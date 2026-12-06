//! Gateway-only egress (LEL #1412 S2; 726-sandbox-design.md §9 step 4).
//!
//! With `jail.json`'s `net`, `lel-jail` forks a **forwarder** before it
//! enters any namespace ([`spawn`]). The forwarder keeps the host's network
//! and nothing of the jail but one end of a socketpair. The jail's init then
//! enters a new network namespace, which has only a loopback, brings it up,
//! and listens on `127.0.0.1:<listen>` there ([`enter`]). It sends that
//! listener to the forwarder and closes its own copy, so the agent inherits
//! no listener. The init forks the agent only once the forwarder says it
//! has taken the listener ([`ACK`]); without that word in time the launch
//! fails. That confirms the handoff, not that the gateway answers or that
//! the forwarder stays up. The forwarder accepts on the listener and
//! connects each connection to the one gateway address, copying bytes both
//! ways: no TLS, no parsing, no name to resolve. Nothing else inside the
//! jail leads out. The kernel ties a socket to the namespace it was made
//! in, which is how one process can accept in the jail's namespace and
//! connect in the host's.
//!
//! The forwarder is a process of its own for two reasons. A process that
//! has unshared a PID namespace can no longer start threads, which rules
//! out the launcher. And `setns` into the jail's network would need
//! privileges the launcher lacks. It holds no descriptor but its socketpair
//! end, ignores the block's group signals as the launcher does, and dies
//! with the launcher.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rusty_libc::mount::{unshare, CLONE_NEWNET};

use crate::spec::Net;

/// How long the forwarder waits for the gateway to accept a connection.
const CONNECT: Duration = Duration::from_secs(10);

/// How long the init waits for the forwarder to say it holds the listener.
/// The forwarder has nothing to do first but read one message.
const HANDOFF: Duration = Duration::from_secs(10);

/// The forwarder's one-byte answer once the listener is its own.
const ACK: u8 = b'A';

/// The init's one byte that carries the listener.
const LISTENER: u8 = b'L';

/// Most connections the forwarder carries at once. Each costs two threads
/// and four descriptors outside the jail's `RLIMIT_NPROC`/`RLIMIT_NOFILE`
/// (the forwarder forks before they apply), so past it a new connection is
/// closed at once rather than given workers. A model client needs a few.
const MAX_CONNECTIONS: usize = 64;

/// Forks the forwarder for `net` and returns the end of its socketpair
/// that the jail's init sends the listener through. Call it while the
/// launcher is still single-threaded and in no namespace of its own.
///
/// # Errors
/// The socketpair or the fork failed.
pub fn spawn(net: Net) -> Result<UnixStream, String> {
    let (to_forwarder, ours) =
        UnixStream::pair().map_err(|e| format!("pairing with the forwarder: {e}"))?;
    let launcher = rusty_libc::process::getpid();
    // SAFETY: the launcher is single-threaded here, so no lock is held.
    let pid = unsafe { rusty_libc::process::fork() }
        .map_err(|e| format!("starting the forwarder: {}", std::io::Error::from(e)))?;
    if pid != 0 {
        return Ok(to_forwarder);
    }
    drop(to_forwarder);
    std::process::exit(forwarder(launcher, &ours, net))
}

/// The forwarder's life; its exit code.
fn forwarder(launcher: i32, from_init: &UnixStream, net: Net) -> i32 {
    let ready = rusty_libc::process::set_pdeathsig(rusty_libc::signal::SIGKILL)
        .map_err(|e| {
            format!(
                "tying the forwarder to the launcher: {}",
                std::io::Error::from(e)
            )
        })
        .and_then(|()| {
            if rusty_libc::process::getppid() == launcher {
                Ok(())
            } else {
                Err("the launcher is gone".to_owned())
            }
        })
        .and_then(|()| crate::init::ignore_group_signals())
        .and_then(|()| keep_only(from_init.as_raw_fd()));
    if let Err(e) = ready {
        warn(&format!("forwarder: {e}"));
        return 125;
    }
    match take_listener(from_init) {
        Ok(listener) => accept_loop(&listener, net.gateway),
        Err(e) => warn(&format!("forwarder: {e}")),
    }
    0
}

/// Closes every descriptor from 3 up but `keep`: the forwarder must not
/// hold the slot lock, the ACP socket or the pinned paths.
fn keep_only(keep: i32) -> Result<(), String> {
    let close = |from: u32, to: u32| {
        if from > to {
            return Ok(());
        }
        rusty_libc::fd::close_range(from, to, 0)
            .map_err(|e| format!("closing descriptors: {}", std::io::Error::from(e)))
    };
    let keep = u32::try_from(keep).map_err(|_| "a negative descriptor".to_owned())?;
    close(3, keep.saturating_sub(1))?;
    close(keep + 1, u32::MAX)
}

/// In the init: a network namespace with only an up loopback, and the
/// listener on `listen`, sent to the forwarder through `to_forwarder`.
///
/// # Errors
/// Any step, with its context.
pub fn enter(listen: u16, to_forwarder: &UnixStream) -> Result<(), String> {
    isolate()?;
    let listener = TcpListener::bind(("127.0.0.1", listen))
        .map_err(|e| format!("listening on the jail's 127.0.0.1:{listen}: {e}"))?;
    hand_over(&listener, to_forwarder, HANDOFF)
}

/// In the init: a network namespace with only an up loopback and nothing
/// leading out. Without `net` this is the jail's whole network (D322 item
/// 6): no internet, no host loopback.
///
/// # Errors
/// Any step, with its context.
pub fn isolate() -> Result<(), String> {
    unshare(CLONE_NEWNET).map_err(|e| {
        format!(
            "creating the network namespace: {}",
            std::io::Error::from(e)
        )
    })?;
    let probe = std::net::UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("opening a socket in the jail's network: {e}"))?;
    rusty_libc::socket::set_interface_up(probe.as_raw_fd(), b"lo").map_err(|e| {
        format!(
            "bringing up the jail's loopback: {}",
            std::io::Error::from(e)
        )
    })
}

/// Sends `listener` to the forwarder and waits up to `within` for its
/// [`ACK`]. That confirms the forwarder took the listener; it says nothing
/// of whether the gateway answers or the forwarder stays up. Our copy closes
/// when the caller drops `listener`.
///
/// # Errors
/// The send failed, or the forwarder closed, answered anything else, or
/// stayed silent past `within`.
fn hand_over(listener: &TcpListener, to: &UnixStream, within: Duration) -> Result<(), String> {
    let context = |what: &str| format!("handing the listener to the forwarder: {what}");
    rusty_libc::socket::send_with_fds(to.as_raw_fd(), &[LISTENER], &[listener.as_raw_fd()], 0)
        .map_err(|e| context(&std::io::Error::from(e).to_string()))?;
    to.set_read_timeout(Some(within))
        .map_err(|e| context(&e.to_string()))?;
    let mut answer = [0u8; 1];
    let read = (&*to).read(&mut answer);
    to.set_read_timeout(None)
        .map_err(|e| context(&e.to_string()))?;
    match read {
        Ok(1) if answer[0] == ACK => Ok(()),
        Ok(0) => Err(context("it ended before taking it")),
        Ok(_) => Err(context(&format!("unexpected answer {:?}", answer[0]))),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            Err(context(&format!("no answer within {within:?}")))
        }
        Err(e) => Err(context(&e.to_string())),
    }
}

/// Takes the one listener the init sends, then tells the init with [`ACK`]
/// that it is ours. No answer on any failure: the init's wait then fails
/// the launch.
///
/// # Errors
/// Nothing or more than one descriptor came, the byte was wrong, or the
/// answer could not be sent.
fn take_listener(from_init: &UnixStream) -> Result<TcpListener, String> {
    let mut byte = [0u8; 1];
    let got = rusty_libc::socket::recv_with_fds(from_init.as_raw_fd(), &mut byte, 0)
        .map_err(|e| format!("receiving the jail's listener: {}", std::io::Error::from(e)))?;
    // SAFETY: the kernel just installed these descriptors for this process,
    // and nothing else owns them.
    let mut fds: Vec<OwnedFd> = got
        .fds()
        .iter()
        .map(|&fd| unsafe { OwnedFd::from_raw_fd(fd) })
        .collect();
    if got.bytes != 1 || byte[0] != LISTENER || fds.len() != 1 || got.truncated {
        return Err("the init sent no listener".to_owned());
    }
    let listener = TcpListener::from(fds.remove(0));
    (&*from_init)
        .write_all(&[ACK])
        .map_err(|e| format!("telling the init the listener is taken: {e}"))?;
    Ok(listener)
}

fn accept_loop(listener: &TcpListener, gateway: SocketAddr) {
    let budget = Budget::new(MAX_CONNECTIONS);
    for conn in listener.incoming() {
        let agent = match conn {
            Ok(agent) => agent,
            Err(e) => {
                warn(&format!("accepting in the jail: {e}"));
                continue;
            }
        };
        let Some(slot) = budget.take() else {
            warn(&format!(
                "refusing a connection: {MAX_CONNECTIONS} already open"
            ));
            continue;
        };
        let spawned = std::thread::Builder::new()
            .name("lel-jail-conn".into())
            .spawn(move || {
                forward(agent, gateway);
                drop(slot);
            });
        if let Err(e) = spawned {
            warn(&format!("forwarding a connection: {e}"));
        }
    }
}

/// A count of open connections with a ceiling.
struct Budget {
    open: Arc<AtomicUsize>,
    max: usize,
}

/// One connection's place in its [`Budget`], given back when dropped.
struct Slot(Arc<AtomicUsize>);

impl Budget {
    fn new(max: usize) -> Self {
        Self {
            open: Arc::new(AtomicUsize::new(0)),
            max,
        }
    }

    /// A slot, or `None` when `max` are open.
    fn take(&self) -> Option<Slot> {
        self.open
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < self.max).then_some(n + 1)
            })
            .ok()
            .map(|_| Slot(Arc::clone(&self.open)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// One agent connection: to the gateway, then bytes both ways until each
/// side closes. A gateway that can't be reached closes the agent's side.
fn forward(agent: TcpStream, gateway: SocketAddr) {
    let upstream = match TcpStream::connect_timeout(&gateway, CONNECT) {
        Ok(upstream) => upstream,
        Err(e) => {
            warn(&format!("connecting to the gateway {gateway}: {e}"));
            return;
        }
    };
    let (Ok(agent_in), Ok(upstream_in)) = (agent.try_clone(), upstream.try_clone()) else {
        warn("duplicating a forwarded connection");
        return;
    };
    let up = std::thread::spawn(move || pump(agent_in, upstream));
    pump(upstream_in, agent);
    if up.join().is_err() {
        warn("a forwarding thread panicked");
    }
}

/// Copies `from` to `to` until `from` ends or `to` fails, then ends `to`'s
/// writing side so the far end sees the close.
fn pump(mut from: TcpStream, mut to: TcpStream) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) if to.write_all(&buf[..n]).is_err() => break,
            Ok(_) => {}
        }
    }
    // Fails only when the far end is already gone, which is the same end.
    let _ = to.shutdown(Shutdown::Write);
}

/// The pty is the only place the launcher can report; a forwarding error
/// ends one connection, never the session.
fn warn(what: &str) {
    eprintln!("lel-jail: {what}");
}

#[cfg(test)]
mod tests {
    use super::{hand_over, take_listener, Budget, ACK};
    use std::io::Write;
    use std::net::TcpListener;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    const WITHIN: Duration = Duration::from_secs(5);

    fn listener() -> TcpListener {
        TcpListener::bind("127.0.0.1:0").expect("a loopback listener")
    }

    #[test]
    fn the_handoff_succeeds_once_the_forwarder_holds_the_listener() {
        let (init, forwarder) = UnixStream::pair().expect("pair");
        let ours = listener();
        let addr = ours.local_addr().expect("addr");
        let taker = std::thread::spawn(move || take_listener(&forwarder));
        hand_over(&ours, &init, WITHIN).expect("acknowledged");
        drop(ours);
        let theirs = taker.join().expect("join").expect("taken");
        assert_eq!(theirs.local_addr().expect("addr"), addr, "the same socket");
    }

    #[test]
    fn the_handoff_fails_when_the_forwarder_is_gone() {
        let (init, forwarder) = UnixStream::pair().expect("pair");
        drop(forwarder);
        assert!(hand_over(&listener(), &init, WITHIN).is_err());
    }

    #[test]
    fn the_handoff_fails_when_the_forwarder_closes_without_answering() {
        let (init, forwarder) = UnixStream::pair().expect("pair");
        let closer = std::thread::spawn(move || {
            let mut byte = [0u8; 1];
            let got = rusty_libc::socket::recv_with_fds(
                std::os::fd::AsRawFd::as_raw_fd(&forwarder),
                &mut byte,
                0,
            )
            .expect("the listener arrives");
            // SAFETY: the kernel just installed these for this process.
            let owned: Vec<OwnedFd> = got
                .fds()
                .iter()
                .map(|&fd| unsafe { OwnedFd::from_raw_fd(fd) })
                .collect();
            assert_eq!(owned.len(), 1, "one listener");
            drop(owned);
            drop(forwarder);
        });
        let err = hand_over(&listener(), &init, WITHIN).expect_err("no answer");
        closer.join().expect("join");
        assert!(err.contains("ended before taking it"), "{err}");
    }

    #[test]
    fn the_handoff_fails_on_a_wrong_answer() {
        let (init, mut forwarder) = UnixStream::pair().expect("pair");
        forwarder.write_all(b"X").expect("write");
        let err = hand_over(&listener(), &init, WITHIN).expect_err("bad answer");
        assert!(err.contains("unexpected answer"), "{err}");
    }

    #[test]
    fn the_handoff_fails_when_the_forwarder_stays_silent() {
        let (init, _forwarder) = UnixStream::pair().expect("pair");
        let err = hand_over(&listener(), &init, Duration::from_millis(50)).expect_err("timed out");
        assert!(err.contains("no answer within"), "{err}");
    }

    #[test]
    fn the_forwarder_does_not_answer_a_message_without_a_listener() {
        let (mut init, forwarder) = UnixStream::pair().expect("pair");
        init.write_all(b"L").expect("write");
        assert!(take_listener(&forwarder).is_err());
        drop(forwarder);
        let mut answer = Vec::new();
        std::io::Read::read_to_end(&mut init, &mut answer).expect("read");
        assert!(!answer.contains(&ACK), "no acknowledgment");
    }

    #[test]
    fn the_budget_refuses_past_its_ceiling_and_frees_a_place_on_drop() {
        let budget = Budget::new(2);
        let first = budget.take().expect("first");
        let _second = budget.take().expect("second");
        assert!(
            budget.take().is_none(),
            "a third connection must be refused"
        );
        drop(first);
        assert!(
            budget.take().is_some(),
            "a closed connection frees its place"
        );
    }
}
