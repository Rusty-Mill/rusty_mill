//! Login mode (C26, Rex delta D9): the front door maps each peer to an
//! account through the map file, relays it to that account's own server
//! (started on first use) with the principal it verified, and a reload
//! closes only the connections it revokes.
//!
//! The front door runs as the test's own user, so it serves only that
//! user's account; `a_root_front_door_starts_the_server_as_the_account`
//! needs root and an account named `claude`, and is ignored elsewhere.

#![cfg(target_os = "linux")]

mod common;

use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{Client, PATIENCE, bridge, shell};
use rusty_mux_core::SessionId;
use rusty_mux_proto::{Entry, Features, Message};
use rusty_mux_server::{
    Limits, Login, MAX_MAP, Reload, Tailnet, UdpPorts, bind_front_door, serve_forwarded,
    serve_login_with, tailnet::Whois,
};
use rusty_tokio::io::UnixListener;
use rusty_tokio::sync::{mpsc, oneshot};
use rusty_tokio::{Builder, LocalOptions};

const IDENTITY: Features = Features::CHECKPOINT_V6
    .union(Features::EVENT_SEQ)
    .union(Features::INSPECT)
    .union(Features::LABELS)
    .union(Features::IDENTITY);

fn me() -> (u32, String) {
    let uid = rusty_libc::process::geteuid();
    (
        uid,
        platform_linux::user_name(uid).expect("this user has a name"),
    )
}

/// A fresh scratch directory: the map, the sockets and the runtime.
fn scratch() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rusty-mux-login-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).expect("scratch");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    dir
}

fn write_map(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("accounts");
    std::fs::write(&path, text).expect("map");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    path
}

/// A running front door: its socket, a way to reload it, and its stop.
struct Front {
    socket: PathBuf,
    reload: mpsc::UnboundedSender<Reload>,
    stop: Option<oneshot::Sender<()>>,
    ended: std::sync::mpsc::Receiver<std::io::Result<()>>,
}

/// The front door's settings for a test in `dir`.
fn login(dir: &Path) -> Login {
    Login {
        map: dir.join("accounts"),
        runtime: dir.join("run"),
        server: PathBuf::from(env!("CARGO_BIN_EXE_rusty-mux-server")),
        limits: Limits::default(),
        udp: None,
        pam: None,
    }
}

impl Front {
    fn start(dir: &Path, name: &str) -> Self {
        Self::with(dir, name, login(dir))
    }

    fn with(dir: &Path, name: &str, login: Login) -> Self {
        Self::with_tailnet(dir, name, login, None).0
    }

    /// The front door, also listening for tailnet peers on loopback (a
    /// test cannot bind a tailnet address) with `tailscaled` at `whois`;
    /// the address it listens on is returned.
    fn with_tailnet(
        dir: &Path,
        name: &str,
        login: Login,
        whois: Option<PathBuf>,
    ) -> (Self, Option<std::net::SocketAddr>) {
        let socket = dir.join(name);
        let (reload, reloads) = mpsc::unbounded_channel();
        let (stop, stopped) = oneshot::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Option<std::net::SocketAddr>>();
        let (ended_tx, ended) = std::sync::mpsc::channel();
        let bind = socket.clone();
        std::thread::spawn(move || {
            let runtime = Builder::new_current_thread()
                .build_local(&LocalOptions::default())
                .expect("runtime");
            let result = runtime.block_on(async move {
                let listener = UnixListener::bind(&bind).expect("bind");
                let (tailnet, addr) = match whois {
                    None => (None, None),
                    Some(socket) => {
                        let tcp = rusty_tokio::io::TcpListener::bind("127.0.0.1:0")
                            .await
                            .expect("bind tailnet");
                        let addr = tcp.local_addr().expect("addr");
                        (
                            Some(Tailnet::unchecked(tcp, Whois::new(socket))),
                            Some(addr),
                        )
                    }
                };
                ready_tx.send(addr).expect("ready");
                rusty_tokio::select! {
                    result = serve_login_with(listener, login, tailnet, reloads) => result,
                    _ = stopped => Ok(()),
                }
            });
            let _ = ended_tx.send(result);
        });
        let addr = ready_rx.recv_timeout(PATIENCE).expect("front door bound");
        let front = Self {
            socket,
            reload,
            stop: Some(stop),
            ended,
        };
        (front, addr)
    }

    /// Reads the map again; whether it took.
    fn reload(&self) -> std::io::Result<()> {
        let (answer, answered) = oneshot::channel();
        self.reload.send(answer).expect("front door running");
        Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime")
            .block_on(async { rusty_tokio::time::timeout(PATIENCE, answered).await })
            .expect("reload answered in time")
            .expect("reload answered")
    }

    fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.ended
            .recv_timeout(PATIENCE)
            .expect("front door stopped")
            .expect("front door ended cleanly");
    }
}

/// Ends every account server started under `dir`: they outlive the front
/// door by design, so each test stops its own.
struct Reap(PathBuf);

impl Drop for Reap {
    fn drop(&mut self) {
        let needle = self.0.join("run").into_os_string().into_encoded_bytes();
        let Ok(procs) = std::fs::read_dir("/proc") else {
            return;
        };
        for entry in procs.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<i32>().ok())
            else {
                continue;
            };
            let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
            if cmdline
                .windows(needle.len())
                .any(|w| w == needle.as_slice())
            {
                let _ = rusty_libc::process::kill(pid, rusty_libc::signal::SIGKILL);
            }
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn whoami(client: &mut Client) -> (String, String) {
    let answer = client.answer(|req| Message::Whoami { req });
    match answer.as_slice() {
        [
            Message::Entry {
                entry: Entry::Client {
                    principal: Some(p), ..
                },
                ..
            },
            ..,
        ] => (p.id().to_owned(), p.user().to_owned()),
        other => panic!("expected the caller's entry, got {other:?}"),
    }
}

fn sessions(client: &mut Client) -> Vec<SessionId> {
    client
        .answer(|req| Message::List { req })
        .into_iter()
        .filter_map(|m| match m {
            Message::Entry {
                entry: Entry::Session { session, .. },
                ..
            } => Some(session),
            _ => None,
        })
        .collect()
}

/// Connects and says Hello, and reports whether the connection was closed
/// without a Welcome.
fn closed_unheard(socket: &Path) -> bool {
    let mut stream = UnixStream::connect(socket).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    let hello = Message::Hello {
        lazy_images: false,
        version: None,
        features: IDENTITY,
        resume: None,
        takeover: None,
    };
    // The front door may have closed already, before reading it.
    let _ = stream.write_all(&rusty_mux_proto::encode(&hello).expect("encode"));
    ended(&mut stream)
}

/// Whether the peer closed `stream`: end of stream, or a reset when it
/// closed with our bytes unread.
fn ended(stream: &mut UnixStream) -> bool {
    match common::read_again(stream, &mut [0u8; 64]) {
        Ok(0) => true,
        Err(e) => e.kind() == std::io::ErrorKind::ConnectionReset,
        Ok(_) => false,
    }
}

/// The front door as its own process, as an administrator runs it.
struct FrontProcess {
    socket: PathBuf,
    child: std::process::Child,
}

impl FrontProcess {
    fn start(dir: &Path, name: &str) -> Self {
        let socket = dir.join(name);
        let child = std::process::Command::new(env!("CARGO_BIN_EXE_rusty-mux-server"))
            .arg("--login")
            .arg(dir.join("accounts"))
            .arg("--runtime")
            .arg(dir.join("run"))
            .arg(&socket)
            .spawn()
            .expect("front door");
        let deadline = std::time::Instant::now() + PATIENCE;
        while UnixStream::connect(&socket).is_err() {
            assert!(
                std::time::Instant::now() < deadline,
                "front door never listened"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Self { socket, child }
    }

    fn signal(&self, signal: i32) {
        let pid = i32::try_from(self.child.id()).expect("pid");
        rusty_libc::process::kill(pid, signal).expect("signal");
    }
}

impl Drop for FrontProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn login_mode_maps_a_peer_to_its_account_and_forwards_who_it_is() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("# only me\nuid:{uid} {user}\n"));
    let front = Front::start(&dir, "login.sock");

    let mut first = Client::connect_with(&front.socket, IDENTITY, None);
    assert_eq!(whoami(&mut first), (format!("uid:{uid}"), user.clone()));
    // The account's server is its own, in a directory only it can open.
    let account_dir = dir.join("run").join(&user);
    let meta = std::fs::symlink_metadata(&account_dir).expect("account dir");
    assert!(meta.is_dir());
    assert_eq!((meta.uid(), meta.mode() & 0o777), (uid, 0o700));
    assert!(account_dir.join("server.sock").exists());

    // A second connection reaches the same server, and its sessions.
    let session = first.request(|req| Message::CreateSession {
        req,
        name: "work".into(),
    });
    let mut second = Client::connect_with(&front.socket, IDENTITY, None);
    let listed = sessions(&mut second);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(Some(listed[0].uuid()), session);
    front.stop();
}

#[test]
fn a_map_with_no_rule_for_the_peer_lets_it_in_nowhere() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    // Empty, as shipped; then a rule for someone else; then root through `*`.
    for map in [
        "",
        &format!("uid:{} {user}\n", uid.wrapping_add(1)),
        "* root\n",
    ] {
        if map == "* root\n" && uid != 0 {
            continue;
        }
        write_map(&dir, map);
        let front = Front::start(&dir, "login.sock");
        assert!(closed_unheard(&front.socket), "{map:?} let the peer in");
        front.stop();
        let _ = std::fs::remove_file(dir.join("login.sock"));
    }
    assert!(
        !dir.join("run").join(&user).exists(),
        "a server started for nobody"
    );
}

#[test]
fn the_account_server_outlives_the_front_door() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let front = FrontProcess::start(&dir, "login.sock");
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);
    let session = client.request(|req| Message::CreateSession {
        req,
        name: "work".into(),
    });
    drop(front);
    // The relay went with the front door ...
    client.wait_closed();
    // ... but a new front door reaches the same server and session.
    let again = FrontProcess::start(&dir, "login-2.sock");
    let mut client = Client::connect_with(&again.socket, IDENTITY, None);
    let listed = sessions(&mut client);
    assert_eq!(
        listed.iter().map(|s| Some(s.uuid())).collect::<Vec<_>>(),
        vec![session]
    );
}

/// SIGHUP is the front door's reload, as `ExecReload` sends it.
#[test]
fn a_hangup_reloads_the_map() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let front = FrontProcess::start(&dir, "login.sock");
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);
    write_map(&dir, "");
    front.signal(rusty_libc::signal::SIGHUP);
    client.wait_closed();
    assert!(closed_unheard(&front.socket));
}

#[test]
fn a_reload_closes_only_the_connections_it_revokes() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let front = Front::start(&dir, "login.sock");
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);

    // The same account by another rule keeps the connection.
    write_map(&dir, &format!("user:{user} =\n"));
    front.reload().expect("a good map");
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));

    // A bad map is refused whole, and the old one stays.
    write_map(&dir, &format!("user:{user} =\nnonsense\n"));
    assert!(front.reload().is_err());
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));
    let path = write_map(&dir, &format!("user:{user} =\n"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).expect("chmod");
    assert!(front.reload().is_err(), "a map anyone may write was taken");
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));

    // A map without the peer closes it, and lets nobody new in.
    write_map(&dir, "");
    front.reload().expect("an empty map");
    client.wait_closed();
    assert!(closed_unheard(&front.socket));
    front.stop();
}

#[test]
fn a_bad_map_stops_the_front_door_before_it_serves() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    write_map(&dir, "uid:1 two words here\n");
    let front = Front::start(&dir, "login.sock");
    let ended = front.ended.recv_timeout(PATIENCE).expect("ended");
    assert!(ended.is_err(), "a bad map was served");
}

#[test]
fn a_runtime_directory_others_can_write_stops_the_front_door() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    std::fs::create_dir(dir.join("run")).expect("run");
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o777))
        .expect("chmod");
    let front = Front::start(&dir, "login.sock");
    let ended = front.ended.recv_timeout(PATIENCE).expect("ended");
    assert!(ended.is_err(), "a world-writable runtime was used");
}

/// Its parent too: another user could rename `run` away and put their own
/// tree in its place, between the check and the front door's use of it.
#[test]
fn a_runtime_directory_in_a_parent_others_can_write_stops_the_front_door() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).expect("chmod");
    let front = Front::start(&dir, "login.sock");
    let ended = front.ended.recv_timeout(PATIENCE).expect("ended");
    assert!(
        ended.is_err(),
        "a runtime under a world-writable parent was used"
    );
}

/// A link in the path is followed again on every use, so a link in a
/// directory another user can write would let them move the runtime.
#[test]
fn a_runtime_directory_through_a_link_stops_the_front_door() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    std::fs::create_dir(dir.join("safe")).expect("safe");
    std::os::unix::fs::symlink(dir.join("safe"), dir.join("link")).expect("link");
    let socket = dir.join("login.sock");
    let login = Login {
        runtime: dir.join("link").join("run"),
        ..login(&dir)
    };
    let ended = Builder::new_current_thread()
        .build_local(&LocalOptions::default())
        .expect("runtime")
        .block_on(async move {
            let listener = UnixListener::bind(&socket).expect("bind");
            let (_reload, reloads) = mpsc::unbounded_channel();
            rusty_tokio::time::timeout(PATIENCE, serve_login_with(listener, login, None, reloads))
                .await
        })
        .expect("ended before the deadline");
    assert!(ended.is_err(), "a runtime through a link was used");
    assert!(
        !dir.join("safe").join("run").exists(),
        "created before the check"
    );
}

/// The front door's socket is open to every user as it is made, so nothing
/// changes its mode by path afterwards; and it is made only in a directory
/// no other user can change. A link planted where the socket goes never
/// changes its target.
#[test]
fn the_front_door_socket_is_open_to_all_and_only_in_a_safe_directory() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let socket = dir.join("login.sock");
    let listener = bind_front_door(&socket).expect("a safe directory");
    let meta = std::fs::symlink_metadata(&socket).expect("socket");
    assert_eq!(meta.mode() & 0o777, 0o666);
    drop(listener);
    // Left behind with nothing answering: the next front door replaces it.
    let listener = bind_front_door(&socket).expect("a stale socket replaced");
    // A live one is not.
    assert!(bind_front_door(&socket).is_err(), "a live socket replaced");
    drop(listener);

    // The harmless target another user would have the front door open up.
    let target = dir.join("target");
    std::fs::write(&target, "secret").expect("target");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let untouched = |why: &str| {
        let mode = std::fs::metadata(&target).expect("target").mode() & 0o777;
        assert_eq!(mode, 0o600, "{why}");
    };
    // A link where the socket goes.
    let planted = dir.join("planted.sock");
    std::os::unix::fs::symlink(&target, &planted).expect("link");
    assert!(bind_front_door(&planted).is_err(), "bound over a link");
    untouched("a link where the socket goes");
    // A directory others can write, where the socket could be swapped.
    let open = dir.join("open");
    std::fs::create_dir(&open).expect("open");
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).expect("chmod");
    assert!(bind_front_door(&open.join("login.sock")).is_err());
    assert!(!open.join("login.sock").exists(), "bound before the check");
    // A directory reached through a link.
    std::fs::create_dir(dir.join("safe")).expect("safe");
    std::os::unix::fs::symlink(dir.join("safe"), dir.join("link")).expect("link");
    assert!(bind_front_door(&dir.join("link").join("login.sock")).is_err());
    assert!(!dir.join("safe").join("login.sock").exists());
    // A relative path, which another directory could later mean.
    assert!(bind_front_door(Path::new("login.sock")).is_err());
    untouched("refusals");
}

/// A map that is a FIFO is refused without waiting for a writer, and one
/// over the limit is refused; either way the relays go on as before.
#[test]
fn a_reload_refuses_a_map_that_is_no_file_or_too_big_without_stalling() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    let path = write_map(&dir, &format!("uid:{uid} {user}\n"));
    let front = Front::start(&dir, "login.sock");
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);

    std::fs::remove_file(&path).expect("remove");
    let fifo = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).expect("path");
    rusty_libc::fs::mkfifo(&fifo, 0o644).expect("mkfifo");
    let err = front.reload().expect_err("a FIFO was taken");
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{err}");
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));

    std::fs::remove_file(&path).expect("remove");
    let big = usize::try_from(MAX_MAP).expect("size") + 1;
    write_map(&dir, &format!("uid:{uid} {user}\n{}", "#".repeat(big)));
    let err = front.reload().expect_err("an oversized map was taken");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData, "{err}");
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));
    front.stop();
}

/// A server revoked while it starts is still reaped when it exits: it
/// leaves no zombie behind in the front door.
#[test]
fn a_server_revoked_while_it_starts_is_reaped() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, _) = me();
    // Never listens, and exits after the revocation.
    let server = dir.join("slow-server");
    std::fs::write(&server, "#!/bin/sh\nsleep 2\n").expect("server");
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    write_map(&dir, &format!("uid:{uid} =\n"));
    let front = Front::with(
        &dir,
        "login.sock",
        Login {
            server: server.clone(),
            ..login(&dir)
        },
    );
    let mut stream = UnixStream::connect(&front.socket).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    let pid = wait_for(|| pid_running(&server)).expect("the server started");

    write_map(&dir, "");
    front.reload().expect("an empty map");
    assert!(ended(&mut stream), "the revoked relay went on");
    let stat = Path::new("/proc").join(pid.to_string()).join("stat");
    let reaped = wait_for(|| {
        let state = std::fs::read_to_string(&stat).ok();
        // Gone, not a zombie (state `Z`, after the name in parentheses).
        state.is_none().then_some(())
    });
    assert!(
        reaped.is_some(),
        "{pid} left as {:?}",
        std::fs::read_to_string(&stat)
    );
    front.stop();
}

/// One uid holds at most its share of the front door's connections, idle
/// ones included; those over it are closed at once, the rest go on, and a
/// slot freed is taken again. The whole front door has a limit too.
#[test]
fn one_uid_cannot_hold_more_than_its_share() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let limits = Limits {
        total: 4,
        per_peer: 2,
    };
    let front = Front::with(
        &dir,
        "login.sock",
        Login {
            limits,
            ..login(&dir)
        },
    );
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);
    // Never says Hello: holds its slot.
    let idle = UnixStream::connect(&front.socket).expect("connect");
    assert!(closed_unheard(&front.socket), "a third connection got in");
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));
    drop(idle);
    let admitted = wait_for(|| (!closed_unheard(&front.socket)).then_some(()));
    assert!(admitted.is_some(), "the freed slot was not taken again");
    front.stop();
    let _ = std::fs::remove_file(dir.join("login.sock"));

    let limits = Limits {
        total: 1,
        per_peer: 2,
    };
    let front = Front::with(
        &dir,
        "login.sock",
        Login {
            limits,
            ..login(&dir)
        },
    );
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);
    assert!(closed_unheard(&front.socket), "over the total got in");
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));
    front.stop();
}

/// Out of descriptors, the front door stops accepting for a while; it does
/// not end, so the connections it holds go on and new ones get in later.
#[test]
fn running_out_of_descriptors_pauses_the_front_door() {
    use rusty_libc::rlimit::{RLIMIT_NOFILE, Rlimit, prlimit};
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let mut front = FrontProcess::start(&dir, "login.sock");
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);
    let pid = i32::try_from(front.child.id()).expect("pid");
    let open = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .expect("fds")
        .count();
    let mut was = Rlimit { cur: 0, max: 0 };
    prlimit(pid, RLIMIT_NOFILE, None, Some(&mut was)).expect("limit");
    let tight = Rlimit {
        cur: u64::try_from(open).expect("count") + 2,
        max: was.max,
    };
    prlimit(pid, RLIMIT_NOFILE, Some(&tight), None).expect("tighten");
    let idle: Vec<UnixStream> = (0..8)
        .map(|_| UnixStream::connect(&front.socket).expect("connect"))
        .collect();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(
        front.child.try_wait().expect("wait").is_none(),
        "the front door ended"
    );
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));

    drop(idle);
    prlimit(pid, RLIMIT_NOFILE, Some(&was), None).expect("loosen");
    let admitted = wait_for(|| (!closed_unheard(&front.socket)).then_some(()));
    assert!(admitted.is_some(), "no one got in after the pause");
}

/// The pid of a process whose command line names `path`.
fn pid_running(path: &Path) -> Option<i32> {
    let needle = path.as_os_str().as_encoded_bytes();
    std::fs::read_dir("/proc")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let pid = entry.file_name().to_str()?.parse::<i32>().ok()?;
            let cmdline = std::fs::read(entry.path().join("cmdline")).ok()?;
            cmdline
                .windows(needle.len())
                .any(|w| w == needle)
                .then_some(pid)
        })
}

/// `look`'s first answer within [`PATIENCE`].
fn wait_for<T>(mut look: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        if let Some(found) = look() {
            return Some(found);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// An account server trusts a preface only from the forwarder's uid, and
/// closes a forwarder's connection whose preface is missing or bad.
#[test]
fn an_account_server_needs_the_preface_from_the_forwarder() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let path = dir.join("server.sock");
    start_forwarded(&path, me().0);
    // A Hello where the preface belongs, and a preface of another version.
    for bytes in [
        &b"\0\0\0\x10hello, no preface"[..],
        b"RMXFWD2\0\0\x05uid:0\0\0",
    ] {
        let mut stream = UnixStream::connect(&path).expect("connect");
        stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
        stream.write_all(bytes).expect("write");
        assert!(ended(&mut stream), "{bytes:?} served");
    }
}

/// An account server behind a front door of `forwarder`'s uid, on `path`.
fn start_forwarded(path: &Path, forwarder: u32) {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let bind = path.to_owned();
    std::thread::spawn(move || {
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime");
        runtime.block_on(async move {
            let listener = UnixListener::bind(&bind).expect("bind");
            ready_tx.send(()).expect("ready");
            serve_forwarded(listener, shell(), forwarder, None, std::future::pending()).await
        })
    });
    ready_rx.recv_timeout(PATIENCE).expect("bound");
}

/// Root's front door starts the account's server as the account: its uid,
/// its directory, and the principal of who connected (root here).
#[test]
#[ignore = "needs root and an account named claude"]
fn a_root_front_door_starts_the_server_as_the_account() {
    let account = platform_linux::account("claude").expect("an account named claude");
    assert_eq!(rusty_libc::process::geteuid(), 0, "run as root");
    let dir = scratch();
    let _reap = Reap(dir.clone());
    write_map(&dir, "uid:0 claude\n");
    let front = Front::start(&dir, "login.sock");
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);
    assert_eq!(whoami(&mut client), ("uid:0".to_owned(), "root".to_owned()));
    let account_dir = dir.join("run").join("claude");
    let meta = std::fs::symlink_metadata(&account_dir).expect("account dir");
    assert_eq!(
        (meta.uid(), meta.gid(), meta.mode() & 0o777),
        (account.uid, account.gid, 0o700)
    );
    let (pid, server) = server_uid(&account_dir.join("server.sock")).expect("the account's server");
    assert_eq!(server, account.uid);
    // No descriptor of the front door's (here, the test's own stdio)
    // reaches the account: its first three are /dev/null.
    for fd in 0..3 {
        let target = std::fs::read_link(format!("/proc/{pid}/fd/{fd}")).expect("fd");
        assert_eq!(target, Path::new("/dev/null"), "fd {fd}");
    }
    front.stop();
}

/// The pid and real uid of the process whose command line names `socket`.
fn server_uid(socket: &Path) -> Option<(u32, u32)> {
    let needle = socket.as_os_str().as_encoded_bytes();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        if !cmdline.windows(needle.len()).any(|w| w == needle) {
            continue;
        }
        let status = std::fs::read_to_string(entry.path().join("status")).ok()?;
        let line = status.lines().find(|l| l.starts_with("Uid:"))?;
        let pid = entry.file_name().to_str()?.parse().ok()?;
        return Some((pid, line.split_whitespace().nth(1)?.parse().ok()?));
    }
    None
}

/// The account owns its directory, so it can swap its socket for a link to
/// another user's server. Root's front door must not follow it there.
#[test]
#[ignore = "needs root and an account named claude"]
fn a_root_front_door_refuses_a_socket_the_account_does_not_serve() {
    platform_linux::account("claude").expect("an account named claude");
    assert_eq!(rusty_libc::process::geteuid(), 0, "run as root");
    let dir = scratch();
    let _reap = Reap(dir.clone());
    write_map(&dir, "uid:0 claude\n");
    // Another account's server behind the same front door, which a link
    // in claude's directory points at: it would take the preface.
    let roots = dir.join("roots.sock");
    start_forwarded(&roots, 0);
    let account_dir = dir.join("run").join("claude");
    let front = Front::start(&dir, "login.sock");
    // The first connection makes the directory and claude's server.
    drop(Client::connect_with(&front.socket, IDENTITY, None));
    std::fs::remove_file(account_dir.join("server.sock")).expect("unlink");
    std::os::unix::fs::symlink(&roots, account_dir.join("server.sock")).expect("link");
    assert!(closed_unheard(&front.socket), "relayed to root's server");
    front.stop();
}

/// A `tailscaled` LocalAPI that names every peer `login` (a peer it does
/// not know when `login` is empty), on a socket in `dir`; its own address
/// is `own` (empty: it has none). It answers for the life of the test process.
fn fake_tailscaled(dir: &Path, login: &str, own: &str) -> PathBuf {
    use std::io::Read;
    let path = dir.join("tailscaled.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("tailscaled");
    let whois =
        format!(r#"{{"Node":{{"Name":"lap.t.ts.net."}},"UserProfile":{{"LoginName":"{login}"}}}}"#);
    let ips = if own.is_empty() {
        String::new()
    } else {
        format!(r#""{own}""#)
    };
    let status = format!(r#"{{"BackendState":"Running","TailscaleIPs":[{ips}]}}"#);
    let respond = |code: &str, body: &str| {
        format!(
            "HTTP/1.1 {code}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
            body.len()
        )
    };
    let whois = if login.is_empty() {
        respond("404 Not Found", "no such peer")
    } else {
        respond("200 OK", &whois)
    };
    let status = respond("200 OK", &status);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (mut stream, whois, status) = (stream, whois.clone(), status.clone());
            std::thread::spawn(move || {
                let mut seen = Vec::new();
                let mut buf = [0u8; 1024];
                while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => seen.extend_from_slice(&buf[..n]),
                    }
                }
                let asks_status = seen.starts_with(b"GET /localapi/v0/status");
                let _ = stream.write_all(if asks_status { &status } else { &whois }.as_bytes());
            });
        }
    });
    path
}

#[test]
fn a_tailnet_peer_the_map_names_reaches_its_account_as_its_principal() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (_, user) = me();
    write_map(&dir, &format!("ts:carol@example.com {user}\n"));
    let whois = fake_tailscaled(&dir, "carol@example.com", "100.64.0.1");
    let (front, addr) = Front::with_tailnet(&dir, "login.sock", login(&dir), Some(whois));
    let door = bridge(&dir, addr.expect("tailnet address"));

    let mut client = Client::connect_with(&door, IDENTITY, None);
    // The account's server sees the tailnet principal: its id, no user.
    assert_eq!(
        whoami(&mut client),
        ("ts:carol@example.com".into(), String::new())
    );

    // A reload that no longer names it closes the connection and lets
    // nobody new in.
    write_map(&dir, "");
    front.reload().expect("an empty map");
    client.wait_closed();
    assert!(closed_unheard(&door));
    front.stop();
}

#[test]
fn a_tailnet_peer_the_map_does_not_name_is_closed_even_with_a_star_rule() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    // Someone else, then every local user and `*`: none of it is a way in.
    write_map(
        &dir,
        &format!("ts:dave@example.com {user}\nuid:{uid} {user}\n* {user}\n"),
    );
    let whois = fake_tailscaled(&dir, "carol@example.com", "100.64.0.1");
    let (front, addr) = Front::with_tailnet(&dir, "login.sock", login(&dir), Some(whois));
    let door = bridge(&dir, addr.expect("tailnet address"));
    assert!(closed_unheard(&door), "an unlisted tailnet peer was served");
    // The local door still works.
    let mut local = Client::connect_with(&front.socket, IDENTITY, None);
    assert_eq!(whoami(&mut local).0, format!("uid:{uid}"));
    front.stop();
}

#[test]
fn a_tailnet_peer_tailscaled_does_not_know_is_closed() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (_, user) = me();
    write_map(&dir, &format!("ts:carol@example.com {user}\n"));
    let whois = fake_tailscaled(&dir, "", "100.64.0.1");
    let (front, addr) = Front::with_tailnet(&dir, "login.sock", login(&dir), Some(whois));
    let door = bridge(&dir, addr.expect("tailnet address"));
    assert!(closed_unheard(&door), "an unknown tailnet peer was served");
    front.stop();
}

/// The per-peer limit counts a tailnet peer by its principal, apart from
/// the local uids.
#[test]
fn one_tailnet_principal_cannot_hold_more_than_its_share() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(
        &dir,
        &format!("ts:carol@example.com {user}\nuid:{uid} {user}\n"),
    );
    let whois = fake_tailscaled(&dir, "carol@example.com", "100.64.0.1");
    let limits = Limits {
        total: 8,
        per_peer: 1,
    };
    let (front, addr) = Front::with_tailnet(
        &dir,
        "login.sock",
        Login {
            limits,
            ..login(&dir)
        },
        Some(whois),
    );
    let door = bridge(&dir, addr.expect("tailnet address"));
    let mut first = Client::connect_with(&door, IDENTITY, None);
    assert!(
        closed_unheard(&door),
        "a second connection of one principal got in"
    );
    // A local user is counted on its own.
    let mut local = Client::connect_with(&front.socket, IDENTITY, None);
    assert_eq!(whoami(&mut local).0, format!("uid:{uid}"));
    assert_eq!(whoami(&mut first).0, "ts:carol@example.com");
    front.stop();
}

/// A peer at the node's own address, or a node that reports none, is a
/// local process (or cannot be told from one): closed, though the map names
/// the login `tailscaled` gives it.
#[test]
fn a_tailnet_peer_at_the_nodes_own_address_is_closed() {
    for own in ["127.0.0.1", ""] {
        let dir = scratch();
        let _reap = Reap(dir.clone());
        let (_, user) = me();
        write_map(&dir, &format!("ts:carol@example.com {user}\n"));
        let whois = fake_tailscaled(&dir, "carol@example.com", own);
        let (front, addr) = Front::with_tailnet(&dir, "login.sock", login(&dir), Some(whois));
        let door = bridge(&dir, addr.expect("tailnet address"));
        assert!(
            closed_unheard(&door),
            "a local process got in (own `{own}`)"
        );
        front.stop();
    }
}

/// The port a client's `OpenDatagram` is answered with, or why not.
fn open_datagram(client: &mut Client) -> Result<u16, String> {
    const REQ: u64 = 9_000;
    client.send(&Message::OpenDatagram { req: REQ });
    loop {
        match client.recv() {
            Message::Datagram { req: REQ, port, .. } => return Ok(port),
            Message::Failed {
                req: REQ, reason, ..
            } => return Err(reason),
            _ => {}
        }
    }
}

/// A run of three UDP ports on loopback, free when asked, and the first
/// of them.
fn udp_range() -> (UdpPorts, u16) {
    let probe = std::net::UdpSocket::bind("127.0.0.1:0").expect("probe");
    let lo = probe.local_addr().expect("addr").port();
    drop(probe);
    let ports = format!("127.0.0.1:{lo}-{}", lo + 2).parse().expect("range");
    (ports, lo)
}

/// A front door that gives account servers `ports`, with this user's own
/// account mapped from itself.
fn front_with_udp(dir: &Path, ports: UdpPorts) -> Front {
    let (uid, user) = me();
    write_map(dir, &format!("uid:{uid} {user}\n"));
    let udp = Some(ports);
    Front::with(dir, "login.sock", Login { udp, ..login(dir) })
}

const WITH_UDP: Features = IDENTITY.union(Features::DATAGRAM);

#[test]
fn an_account_server_binds_the_first_free_port_of_the_range() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (ports, lo) = udp_range();
    // Someone else holds the first port: the account takes the next.
    let _held = std::net::UdpSocket::bind(("127.0.0.1", lo)).expect("hold");
    let front = front_with_udp(&dir, ports);
    let mut client = Client::connect_with(&front.socket, WITH_UDP, None);
    assert_eq!(open_datagram(&mut client), Ok(lo + 1));
    front.stop();
}

#[test]
fn an_account_server_with_no_free_port_serves_without_udp() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (ports, lo) = udp_range();
    let _held: Vec<_> = (lo..=lo + 2)
        .map(|p| std::net::UdpSocket::bind(("127.0.0.1", p)).expect("hold"))
        .collect();
    let front = front_with_udp(&dir, ports);
    let mut client = Client::connect_with(&front.socket, WITH_UDP, None);
    // Still served, and still its own principal: only UDP is missing.
    assert_eq!(whoami(&mut client).0, format!("uid:{}", me().0));
    assert!(open_datagram(&mut client).is_err());
    front.stop();
}

#[test]
fn a_front_door_without_ports_offers_no_udp() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let front = Front::start(&dir, "login.sock");
    let mut client = Client::connect_with(&front.socket, WITH_UDP, None);
    assert!(open_datagram(&mut client).is_err());
    front.stop();
}

#[test]
fn a_tailnet_peer_is_refused_a_datagram_association() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (ports, lo) = udp_range();
    let (uid, user) = me();
    write_map(
        &dir,
        &format!("uid:{uid} {user}\nts:carol@example.com {user}\n"),
    );
    let whois = fake_tailscaled(&dir, "carol@example.com", "100.64.0.1");
    let udp = Some(ports);
    let login = Login { udp, ..login(&dir) };
    let (front, addr) = Front::with_tailnet(&dir, "login.sock", login, Some(whois));
    let door = bridge(&dir, addr.expect("tailnet address"));

    let mut local = Client::connect_with(&front.socket, WITH_UDP, None);
    assert_eq!(open_datagram(&mut local), Ok(lo));
    let mut tailnet = Client::connect_with(&door, WITH_UDP, None);
    assert_eq!(whoami(&mut tailnet).0, "ts:carol@example.com");
    let why = open_datagram(&mut tailnet).expect_err("a tailnet peer has no UDP");
    assert!(why.contains("tailnet"), "{why}");
    front.stop();
}

/// What a test's PAM gate was asked: `(account, ruser)`.
type Asked = std::sync::Arc<std::sync::Mutex<Vec<(String, Option<String>)>>>;

/// A PAM gate that answers `allow`, and what it was asked.
fn gate(allow: bool) -> (rusty_mux_server::PamGate, Asked) {
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = asked.clone();
    let gate = rusty_mux_server::PamGate::new(move |account, ruser| {
        log.lock()
            .unwrap()
            .push((account.to_owned(), ruser.map(str::to_owned)));
        if allow {
            Ok(())
        } else {
            Err("account expired (13)".into())
        }
    });
    (gate, asked)
}

#[test]
fn pam_admits_an_account_it_allows_and_names_the_peer() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let (pam, asked) = gate(true);
    let pam = Some(pam);
    let front = Front::with(&dir, "login.sock", Login { pam, ..login(&dir) });
    let mut client = Client::connect_with(&front.socket, IDENTITY, None);
    assert_eq!(whoami(&mut client).0, format!("uid:{uid}"));
    assert_eq!(*asked.lock().unwrap(), [(user.clone(), Some(user))]);
    front.stop();
}

#[test]
fn pam_closes_an_account_it_refuses_before_any_server_starts() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(&dir, &format!("uid:{uid} {user}\n"));
    let (pam, asked) = gate(false);
    let pam = Some(pam);
    let front = Front::with(&dir, "login.sock", Login { pam, ..login(&dir) });
    assert!(
        closed_unheard(&front.socket),
        "a refused account was served"
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
    // No account server was started for it.
    assert!(
        !dir.join("run").join(&user).exists(),
        "a server was started"
    );
    front.stop();
}

#[test]
fn pam_gets_no_ruser_for_a_tailnet_peer() {
    let dir = scratch();
    let _reap = Reap(dir.clone());
    let (uid, user) = me();
    write_map(
        &dir,
        &format!("uid:{uid} {user}\nts:carol@example.com {user}\n"),
    );
    let whois = fake_tailscaled(&dir, "carol@example.com", "100.64.0.1");
    let (pam, asked) = gate(true);
    let login = Login {
        pam: Some(pam),
        ..login(&dir)
    };
    let (front, addr) = Front::with_tailnet(&dir, "login.sock", login, Some(whois));
    let door = bridge(&dir, addr.expect("tailnet address"));
    let mut tailnet = Client::connect_with(&door, IDENTITY, None);
    assert_eq!(whoami(&mut tailnet).0, "ts:carol@example.com");
    assert_eq!(*asked.lock().unwrap(), [(user, None)]);
    front.stop();
}
