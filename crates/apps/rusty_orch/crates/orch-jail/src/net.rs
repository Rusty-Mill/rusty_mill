//! Gateway-only egress (LEL #1412 S2; 726-sandbox-design.md §9 step 4).
//!
//! With `jail.json`'s `net`, `lel-jail` forks a **forwarder** before it
//! enters any namespace ([`spawn`]). The forwarder keeps the host's network
//! and nothing of the jail but one end of a socketpair. The jail's init then
//! enters a new network namespace, which has only a loopback, brings it up,
//! and listens on `127.0.0.1:<listen>` there ([`enter`]). It sends that
//! listener to the forwarder and closes its own copy, so the agent inherits
//! no listener. The forwarder accepts on it and connects each connection to
//! the one gateway address, copying bytes both ways: no TLS, no parsing, no
//! name to resolve. Nothing else inside the jail leads out. The kernel ties
//! a socket to the namespace it was made in, which is how one process can
//! accept in the jail's namespace and connect in the host's.
//!
//! The forwarder is a process of its own for two reasons. A process that
//! has unshared a PID namespace can no longer start threads, which rules
//! out the launcher. And `setns` into the jail's network would need
//! privileges the launcher lacks. It holds no descriptor but its socketpair
//! end, ignores the block's group signals as the launcher does, and dies
//! with the launcher.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rusty_libc::mount::{unshare, CLONE_NEWNET};

use crate::spec::Net;

/// How long the forwarder waits for the gateway to accept a connection.
const CONNECT: Duration = Duration::from_secs(10);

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
    serve(from_init, net);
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
    })?;
    let listener = TcpListener::bind(("127.0.0.1", listen))
        .map_err(|e| format!("listening on the jail's 127.0.0.1:{listen}: {e}"))?;
    rusty_libc::socket::send_with_fds(to_forwarder.as_raw_fd(), b"L", &[listener.as_raw_fd()], 0)
        .map(drop)
        .map_err(|e| {
            format!(
                "handing the listener to the forwarder: {}",
                std::io::Error::from(e)
            )
        })
}

/// Takes the listener the init sends and forwards from it until the
/// forwarder is killed. Returns at once when the init sent nothing: it
/// failed, and its status file says why.
fn serve(from_init: &UnixStream, net: Net) {
    let mut byte = [0u8; 1];
    let got = match rusty_libc::socket::recv_with_fds(from_init.as_raw_fd(), &mut byte, 0) {
        Ok(got) => got,
        Err(e) => {
            return warn(&format!(
                "receiving the jail's listener: {}",
                std::io::Error::from(e)
            ))
        }
    };
    let Some(&fd) = got.fds().first() else {
        return;
    };
    // SAFETY: the kernel just installed `fd` for this process, and nothing
    // else owns it.
    let listener = unsafe { TcpListener::from_raw_fd(fd) };
    accept_loop(&listener, net.gateway);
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
    use super::Budget;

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
