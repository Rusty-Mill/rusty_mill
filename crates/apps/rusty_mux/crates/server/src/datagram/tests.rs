//! The UDP side against an in-process client association over loopback.

use std::collections::HashMap;
use std::future::poll_fn;

use rusty_mux_core::{BlockId, ClientId};
use rusty_mux_proto::{Entry, Features, Message, decode, encode};
use rusty_tokio::time::timeout;
use rusty_tokio::{Builder, LocalOptions};

use super::*;
use crate::state::{State, test_owner};
use crate::{Config, ConsoleHost};

const PATIENCE: Duration = Duration::from_secs(20);
/// The longest a test peer waits for a datagram before looking again.
const TICK: Duration = Duration::from_millis(20);

fn runtime() -> rusty_tokio::LocalRuntime {
    Builder::new_current_thread()
        .build_local(&LocalOptions::default())
        .expect("runtime")
}

/// A state offering `DATAGRAM` and a UDP side on loopback, silent
/// associations ending after `idle`.
async fn server(idle: Duration) -> (Shared, Registry, SocketAddr) {
    server_on("127.0.0.1:0", idle).await
}

/// [`server`], its UDP side bound to `bind`.
async fn server_on(bind: &str, idle: Duration) -> (Shared, Registry, SocketAddr) {
    let program = Config {
        program: "unused".into(),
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
    server_with(bind, program, idle, LEASE_SILENCE).await
}

/// A server running `program` in its blocks, whose associations end after
/// `idle` of silence and lose their leases after `silence`.
async fn server_with(
    bind: &str,
    program: Config,
    idle: Duration,
    silence: Duration,
) -> (Shared, Registry, SocketAddr) {
    server_life(bind, program, idle, silence, None).await
}

/// [`server_with`] whose associations also end `life` after they began.
async fn server_life(
    bind: &str,
    program: Config,
    idle: Duration,
    silence: Duration,
    life: Option<Duration>,
) -> (Shared, Registry, SocketAddr) {
    let state = State::shared(program, None);
    let socket = UdpSocket::bind(bind).await.expect("bind");
    let addr = socket.local_addr().expect("addr");
    let registry = Registry::new(addr.port());
    let lifetimes = crate::state::Lifetimes {
        idle,
        lease: silence,
        life,
    };
    state
        .borrow_mut()
        .offer_datagrams(registry.clone(), lifetimes);
    let udp = serve(
        Rc::new(socket),
        registry.clone(),
        state.clone(),
        idle,
        silence,
        life,
    );
    rusty_tokio::task::spawn_local(async move {
        udp.await.expect("udp side");
    });
    (state, registry, addr)
}

/// The client end of an association, pumped by hand.
struct Peer {
    socket: UdpSocket,
    assoc: Association,
    /// Bytes read from each stream and not yet decoded.
    received: HashMap<StreamId, Vec<u8>>,
}

impl Peer {
    async fn new(registry: &Registry, server: SocketAddr) -> Self {
        let (port, id, key) = registry.offer(Instant::now(), test_owner()).expect("offer");
        assert_eq!(port, server.port());
        let assoc = Association::new(Side::Client, id, &key, Instant::now(), Some(server));
        Self {
            socket: bind_for(server).await,
            assoc,
            received: HashMap::new(),
        }
    }

    /// Sends, receives and feeds the association until `done` holds.
    async fn until(&mut self, mut done: impl FnMut(&mut Association) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        let mut buf = [0; MAX_DATAGRAM];
        loop {
            let now = Instant::now();
            while let Some((to, datagram)) = self.assoc.transmit(now) {
                self.socket.send_to(&datagram, to).await.expect("send");
            }
            if done(&mut self.assoc) {
                return;
            }
            assert!(now < deadline, "timed out");
            let wait = self
                .assoc
                .timeout()
                .map_or(TICK, |at| at.saturating_duration_since(now).min(TICK));
            if let Ok(received) = timeout(wait, self.socket.recv_from(&mut buf)).await {
                let (n, from) = received.expect("recv");
                self.assoc.datagram(Instant::now(), from, &buf[..n]);
            }
        }
    }

    /// Probes until the server answers.
    async fn probe(&mut self) {
        let before = self.assoc.last_heard();
        self.assoc.probe();
        self.until(|a| a.last_heard() != before).await;
    }

    async fn send(&mut self, stream: StreamId, message: &Message) {
        let frame = encode(message).expect("encode");
        assert_eq!(self.assoc.write(stream, &frame), frame.len());
        self.until(|a| a.queued(stream) == 0).await;
    }

    async fn recv(&mut self, stream: StreamId) -> Message {
        let mut decoded = None;
        let mut received = self.received.remove(&stream).unwrap_or_default();
        self.until(|a| {
            let mut chunk = [0; 4096];
            let n = a.read(stream, &mut chunk);
            received.extend_from_slice(&chunk[..n]);
            decoded = decode(&received).expect("decode");
            decoded.is_some()
        })
        .await;
        let (message, used) = decoded.expect("a message");
        received.drain(..used);
        self.received.insert(stream, received);
        message
    }

    /// The next message on `stream` that is not an event.
    async fn reply(&mut self, stream: StreamId) -> Message {
        loop {
            match self.recv(stream).await {
                Message::Event { .. } => continue,
                other => return other,
            }
        }
    }

    /// Sends a request and returns the id its `Done` created.
    async fn request(&mut self, stream: StreamId, message: Message) -> Option<rusty_uuid::Uuid> {
        self.send(stream, &message).await;
        loop {
            match self.reply(stream).await {
                Message::Done { created, .. } => return created,
                Message::Failed { reason, .. } => panic!("{message:?} failed: {reason}"),
                // An attach's screen.
                _ => {}
            }
        }
    }

    /// Opens a stream and says Hello on it, taking `takeover` over if
    /// given; returns the stream and how to take its client over.
    async fn hello(
        &mut self,
        features: Features,
        takeover: Option<rusty_mux_proto::Takeover>,
    ) -> (StreamId, rusty_mux_proto::Takeover) {
        let stream = self.assoc.open().expect("a stream");
        let hello = Message::Hello {
            lazy_images: false,
            version: None,
            features,
            resume: None,
            takeover,
        };
        self.send(stream, &hello).await;
        match self.recv(stream).await {
            Message::Welcome {
                client,
                token: Some(token),
                ..
            } => (stream, rusty_mux_proto::Takeover { client, token }),
            other => panic!("expected Welcome with a token, got {other:?}"),
        }
    }

    /// Opens a stream and says Hello on it; returns the stream and client.
    async fn connect(&mut self, features: Features) -> (StreamId, ClientId) {
        let stream = self.assoc.open().expect("a stream");
        let hello = Message::Hello {
            lazy_images: false,
            version: None,
            features,
            resume: None,
            takeover: None,
        };
        self.send(stream, &hello).await;
        match self.recv(stream).await {
            Message::Welcome { client, .. } => (stream, client),
            other => panic!("expected Welcome, got {other:?}"),
        }
    }
}

async fn bind() -> UdpSocket {
    UdpSocket::bind("127.0.0.1:0").await.expect("bind")
}

/// A loopback socket of `server`'s address family.
async fn bind_for(server: SocketAddr) -> UdpSocket {
    let any = if server.is_ipv6() {
        "[::1]:0"
    } else {
        "127.0.0.1:0"
    };
    UdpSocket::bind(any).await.expect("bind")
}

#[test]
fn a_stream_is_served_as_a_connection_and_follows_a_roam() {
    runtime().block_on(async {
        let (_state, registry, addr) = server(PATIENCE).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        assert_eq!(registry.live(), 1);
        let features = Features::DATAGRAM.union(Features::TAKEOVER);
        let (stream, _) = peer.connect(features).await;

        // A new source port is a new address: the replies follow it.
        peer.socket = bind().await;
        peer.send(stream, &Message::Sync { req: 7 }).await;
        assert!(matches!(
            peer.reply(stream).await,
            Message::Done { req: 7, .. }
        ));

        // A second stream on the same association is its own client.
        let (_, other) = peer.connect(features).await;
        let (_, third) = peer.connect(features).await;
        assert_ne!(other, third);
    });
}

/// A client over UDP reports that transport, with the server's own
/// principal, as a socket client does (C25).
#[test]
fn a_client_over_udp_says_so_in_whoami() {
    runtime().block_on(async {
        let (_state, registry, addr) = server(PATIENCE).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let features = Features::DATAGRAM.union(Features::IDENTITY);
        let (stream, me) = peer.connect(features).await;
        peer.send(stream, &Message::Whoami { req: 3 }).await;
        match peer.reply(stream).await {
            Message::Entry {
                entry:
                    Entry::Client {
                        client,
                        principal,
                        transport,
                        ..
                    },
                ..
            } => {
                assert_eq!(client, me);
                assert_eq!(principal, Some(test_owner()));
                assert_eq!(transport, Some(Transport::Datagram));
            }
            other => panic!("expected the caller's entry, got {other:?}"),
        }
    });
}

/// A roam moves the association, not the connection: every client it
/// serves stays, and a client with `IDENTITY` hears that each one's
/// connection changed, once per new address (C26).
#[test]
fn a_roam_tells_identity_clients_the_connection_changed() {
    runtime().block_on(async {
        let (_state, registry, addr) = server(PATIENCE).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let features = Features::DATAGRAM.union(Features::IDENTITY);
        let (stream, me) = peer.connect(features).await;
        let (_, other) = peer.connect(features).await;

        peer.socket = bind().await;
        let mut moved = changes_until_synced(&mut peer, stream, 7).await;
        moved.sort();
        let mut both = vec![me, other];
        both.sort();
        assert_eq!(moved, both, "one event for each client on the association");

        // Heard again from the same address: nothing moved.
        assert_eq!(changes_until_synced(&mut peer, stream, 8).await, []);
    });
}

/// A client gone stale on the association is an orphan kept for its
/// takeover, not served there: a roam names only the clients still
/// served (C26).
#[cfg(unix)]
#[test]
fn a_roam_does_not_name_a_stale_client() {
    runtime().block_on(async {
        let (state, registry, addr) = server(PATIENCE).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let features = Features::DATAGRAM.union(Features::IDENTITY);
        let (stream, me) = peer.connect(features).await;
        let (_, stale) = peer.hello(features.union(Features::TAKEOVER), None).await;
        state.borrow_mut().test_go_stale(stale.client);
        assert!(state.borrow().is_stale(stale.client));

        peer.socket = bind().await;
        assert_eq!(changes_until_synced(&mut peer, stream, 7).await, [me]);
    });
}

/// Sends `Sync { req }` on `stream` and returns the clients named by the
/// `client-connection-changed` events seen before its `Done`; checks each
/// carries the owner's principal and the UDP transport.
async fn changes_until_synced(peer: &mut Peer, stream: StreamId, req: u64) -> Vec<ClientId> {
    peer.send(stream, &Message::Sync { req }).await;
    let mut moved = Vec::new();
    loop {
        match peer.recv(stream).await {
            Message::Done { req: done, .. } if done == req => return moved,
            Message::Event {
                event:
                    rusty_mux_core::Event::ClientConnectionChanged {
                        client,
                        principal,
                        transport,
                    },
                ..
            } => {
                assert_eq!(principal, test_owner());
                assert_eq!(transport, Transport::Datagram);
                moved.push(client);
            }
            _ => {}
        }
    }
}

#[test]
fn only_an_authentic_datagram_brings_an_offer_alive() {
    runtime().block_on(async {
        let (_state, registry, addr) = server(PATIENCE).await;
        let now = Instant::now();
        let mut peer = Peer::new(&registry, addr).await;
        peer.assoc.probe();
        let (_, mut forged) = peer.assoc.transmit(now).expect("a probe");
        *forged.last_mut().expect("a tag") ^= 1;
        // An id never offered, under a key the server never made.
        let mut stranger =
            Association::new(Side::Client, [9; ID_LEN], &[9; KEY_LEN], now, Some(addr));
        stranger.probe();
        let (_, unknown) = stranger.transmit(now).expect("a probe");
        let socket = bind().await;
        // Garbage larger than any datagram must not end the receiver.
        let oversized = vec![0xee; 4000];
        for datagram in [&forged[..], &unknown[..], &[0; 4], &oversized[..]] {
            socket.send_to(datagram, addr).await.expect("send");
        }
        rusty_tokio::time::sleep(TICK * 5).await;
        assert_eq!(
            registry.live(),
            0,
            "forged, short, oversized or unknown: nothing live"
        );

        peer.probe().await;
        assert_eq!(registry.live(), 1);
    });
}

#[test]
fn silence_past_idle_ends_the_association_and_its_connections() {
    runtime().block_on(async {
        let idle = Duration::from_millis(400);
        let (state, registry, addr) = server(idle).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        // Without TAKEOVER the client goes when its connection does.
        let (_, client) = peer.connect(Features::DATAGRAM).await;
        assert!(state.borrow().has_client(client));

        rusty_tokio::time::sleep(idle * 3).await;
        assert_eq!(registry.live(), 0);
        assert!(!state.borrow().has_client(client));
        // The server said so before it went.
        peer.until(|a| a.is_ended()).await;
    });
}

#[test]
fn a_hard_lifetime_ends_an_association_that_keeps_being_heard() {
    runtime().block_on(async {
        let life = Duration::from_millis(900);
        let program = Config {
            program: "unused".into(),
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
        let (state, registry, addr) =
            server_life("127.0.0.1:0", program, PATIENCE, LEASE_SILENCE, Some(life)).await;
        let mut peer = Peer::new(&registry, addr).await;
        let born = Instant::now();
        peer.probe().await;
        let (_, client) = peer.connect(Features::DATAGRAM).await;
        // Heard again and again, it is never silent for long.
        while born.elapsed() < life / 2 {
            peer.probe().await;
            rusty_tokio::time::sleep(TICK).await;
        }
        assert_eq!(registry.live(), 1);
        assert!(state.borrow().has_client(client));

        // Past its life it ends, though silence alone would take PATIENCE.
        rusty_tokio::time::sleep(life).await;
        assert_eq!(registry.live(), 0);
        assert!(!state.borrow().has_client(client));
    });
}

#[test]
fn a_hard_lifetime_cannot_be_renewed_over_udp() {
    runtime().block_on(async {
        let life = Duration::from_secs(60);
        let program = Config {
            program: "unused".into(),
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
        let (_, registry, addr) =
            server_life("127.0.0.1:0", program, PATIENCE, LEASE_SILENCE, Some(life)).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let (stream, _) = peer.connect(Features::DATAGRAM).await;
        peer.send(stream, &Message::OpenDatagram { req: 5 }).await;
        assert!(matches!(
            peer.reply(stream).await,
            Message::Failed { req: 5, .. }
        ));
        assert_eq!(registry.live(), 1, "no second association");
    });
}

#[test]
fn without_a_lifetime_a_udp_client_may_ask_for_another_association() {
    runtime().block_on(async {
        let (_, registry, addr) = server(PATIENCE).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let (stream, _) = peer.connect(Features::DATAGRAM).await;
        peer.send(stream, &Message::OpenDatagram { req: 6 }).await;
        assert!(matches!(
            peer.reply(stream).await,
            Message::Datagram { req: 6, .. }
        ));
    });
}

#[test]
fn closing_a_stream_ends_its_connection_only() {
    runtime().block_on(async {
        let (state, registry, addr) = server(PATIENCE).await;
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let (first, gone) = peer.connect(Features::DATAGRAM).await;
        let (second, kept) = peer.connect(Features::DATAGRAM).await;
        peer.assoc.close(Instant::now(), first);
        let deadline = Instant::now() + PATIENCE;
        while state.borrow().has_client(gone) {
            assert!(
                Instant::now() < deadline,
                "the closed stream's client stayed"
            );
            peer.until(|_| true).await;
            rusty_tokio::time::sleep(TICK).await;
        }
        assert!(state.borrow().has_client(kept));
        peer.send(second, &Message::Sync { req: 1 }).await;
        assert!(matches!(
            peer.reply(second).await,
            Message::Done { req: 1, .. }
        ));
    });
}

#[test]
fn offers_not_taken_up_expire() {
    let registry = Registry::new(1);
    let start = Instant::now();
    let (_, first, _) = registry.offer(start, test_owner()).expect("offer");
    let (_, second, _) = registry
        .offer(start + OFFER_TTL / 2, test_owner())
        .expect("offer");
    assert_ne!(first, second, "fresh ids");
    registry
        .offer(start + OFFER_TTL, test_owner())
        .expect("offer");
    let slots = registry.slots.borrow();
    assert!(!slots.contains_key(&first));
    assert!(slots.contains_key(&second));
}

/// A live link on loopback with no connections served, for driving a
/// stream's halves by hand.
async fn bare_link(peer: &mut Peer, server: Rc<UdpSocket>, registry: Registry) -> Rc<Link> {
    peer.assoc.probe();
    peer.until(|_| true).await;
    let mut buf = [0; MAX_DATAGRAM];
    let (n, from) = server.recv_from(&mut buf).await.expect("recv");
    let Received::New(link) = registry.datagram(Instant::now(), from, &buf[..n]) else {
        panic!("the probe should bring the offer alive");
    };
    let state = State::shared(
        Config {
            program: "unused".into(),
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
        },
        None,
    );
    let timers = Timers {
        idle: PATIENCE,
        silence: LEASE_SILENCE,
        life: None,
    };
    let driver = drive(link.clone(), server.clone(), registry, state, timers);
    rusty_tokio::task::spawn_local(driver);
    let feed = link.clone();
    rusty_tokio::task::spawn_local(async move {
        let mut buf = [0; MAX_DATAGRAM];
        while let Ok((n, from)) = server.recv_from(&mut buf).await {
            feed.datagram(Instant::now(), from, &buf[..n]);
        }
    });
    link
}

#[test]
fn shutting_a_stream_down_delivers_everything_written_first() {
    runtime().block_on(async {
        let socket = Rc::new(bind().await);
        let addr = socket.local_addr().expect("addr");
        let registry = Registry::new(addr.port());
        let mut peer = Peer::new(&registry, addr).await;
        let link = bare_link(&mut peer, socket, registry).await;
        let stream = peer.assoc.open().expect("a stream");
        assert_eq!(peer.assoc.write(stream, b"hi"), 2);
        peer.until(|a| a.queued(stream) == 0).await;
        let id = link.accept().expect("the peer's stream");

        let sent: Vec<u8> = (0..300_000u32).map(|i| i as u8).collect();
        let mut wr = StreamWriter {
            link: link.clone(),
            id,
        };
        let bytes = sent.clone();
        let writer = rusty_tokio::task::spawn_local(async move {
            let mut rest = &bytes[..];
            while !rest.is_empty() {
                let n = poll_fn(|cx| Pin::new(&mut wr).poll_write(cx, rest)).await;
                rest = &rest[n.expect("write")..];
            }
            poll_fn(|cx| Pin::new(&mut wr).poll_shutdown(cx))
                .await
                .expect("shutdown");
        });

        let mut received = Vec::new();
        peer.until(|a| {
            let mut chunk = [0; 4096];
            loop {
                let n = a.read(stream, &mut chunk);
                if n == 0 {
                    break;
                }
                received.extend_from_slice(&chunk[..n]);
            }
            !a.is_open(stream) && a.readable(stream) == 0
        })
        .await;
        writer.await.expect("writer");
        assert_eq!(received.len(), sent.len());
        assert!(received == sent, "every byte, in order, before the close");
    });
}

#[test]
fn an_offer_past_its_lifetime_cannot_be_taken_up() {
    let registry = Registry::new(1);
    let start = Instant::now();
    let (_, id, key) = registry.offer(start, test_owner()).expect("offer");
    let mut client = Association::new(Side::Client, id, &key, start, Some(addr_of(1)));
    client.probe();
    let (_, probe) = client.transmit(start).expect("a probe");
    let late = start + OFFER_TTL;
    let received = registry.datagram(late, addr_of(2), &probe);
    assert!(matches!(received, Received::Nothing));
    assert!(!registry.slots.borrow().contains_key(&id), "forgotten");
}

#[test]
fn offers_stop_at_the_association_limit_until_one_expires() {
    let registry = Registry::new(1);
    let start = Instant::now();
    for _ in 0..MAX_ASSOCIATIONS {
        registry.offer(start, test_owner()).expect("offer");
    }
    assert!(
        registry.offer(start, test_owner()).is_err(),
        "one past the limit"
    );
    registry
        .offer(start + OFFER_TTL, test_owner())
        .expect("room once they expire");
}

fn addr_of(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

#[test]
fn the_largest_ipv6_datagram_is_dropped_and_the_server_goes_on() {
    runtime().block_on(async {
        // Skipped where the host has no IPv6 loopback.
        if std::net::UdpSocket::bind("[::1]:0").is_err() {
            return;
        }
        let (_state, registry, addr) = server_on("[::1]:0", PATIENCE).await;
        let mut peer = Peer::new(&registry, addr).await;
        // The largest IPv6 UDP payload: past any IPv4 one.
        let oversized = vec![0xee; 65_527];
        peer.socket.send_to(&oversized, addr).await.expect("send");
        peer.probe().await;
        assert_eq!(registry.live(), 1);
    });
}

/// A block on its own session and window, created by the client on
/// `stream`, which attaches to it and takes its lease.
async fn leased_block(peer: &mut Peer, stream: StreamId) -> BlockId {
    use rusty_mux_core::{SessionId, Size, WindowId};
    let name = "s".to_owned();
    let created = peer
        .request(stream, Message::CreateSession { req: 1, name })
        .await;
    let session = SessionId::from_uuid(created.expect("a session"));
    let name = "w".to_owned();
    let window = Message::CreateWindow {
        req: 2,
        session,
        name,
    };
    let window = WindowId::from_uuid(peer.request(stream, window).await.expect("a window"));
    let size = Size::new(80, 24).expect("size");
    let launch = rusty_mux_proto::Launch::default();
    let block = Message::CreateBlock {
        req: 3,
        window,
        size,
        launch,
    };
    let block = BlockId::from_uuid(peer.request(stream, block).await.expect("a block"));
    peer.request(stream, Message::Attach { req: 4, block })
        .await;
    peer.request(stream, Message::AcquireLease { req: 5, block })
        .await;
    block
}

/// A shell for blocks to run.
fn shell() -> Config {
    if cfg!(windows) {
        Config {
            program: "cmd.exe".into(),
            args: vec!["/Q".into()],
            cwd: std::env::temp_dir().into_os_string(),
            console_host: ConsoleHost::from_env().expect("RUSTY_CONSOLE_HOST"),
            state_dir: None,
            protected: Default::default(),
            git_bases: Default::default(),
            park_after: None,
            controls: Default::default(),
            plugins: Default::default(),
            grapheme_clustering: false,
            config_file: None,
        }
    } else {
        Config {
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
        }
    }
}

#[test]
fn silence_releases_the_lease_and_being_heard_gives_it_back_if_free() {
    runtime().block_on(async {
        let silence = Duration::from_millis(600);
        let (state, registry, addr) = server_with("127.0.0.1:0", shell(), PATIENCE, silence).await;
        let features = Features::DATAGRAM
            .union(Features::TAKEOVER)
            .union(Features::CHECKPOINT_V6);
        let mut away = Peer::new(&registry, addr).await;
        away.probe().await;
        let (stream, client) = away.connect(features).await;
        let block = leased_block(&mut away, stream).await;
        assert_eq!(state.borrow().lease_of(block), Some(client));

        // Silent past `silence`: the lease is free, the client still there.
        rusty_tokio::time::sleep(silence * 2).await;
        assert_eq!(state.borrow().lease_of(block), None);
        assert!(state.borrow().has_client(client));
        // Heard again: the lease comes back. A request's answer proves the
        // server heard it; a probe's could be any datagram of the server's.
        away.request(stream, Message::Sync { req: 6 }).await;
        assert_eq!(state.borrow().lease_of(block), Some(client));

        // Silent again, and someone else takes the lease meanwhile.
        rusty_tokio::time::sleep(silence * 2).await;
        let mut other = Peer::new(&registry, addr).await;
        other.probe().await;
        let (theirs, typist) = other.connect(features).await;
        other
            .request(theirs, Message::Attach { req: 1, block })
            .await;
        other
            .request(theirs, Message::AcquireLease { req: 2, block })
            .await;
        away.request(stream, Message::Sync { req: 7 }).await;
        assert_eq!(state.borrow().lease_of(block), Some(typist), "taken back");
        assert!(state.borrow().has_client(client));
    });
}

/// A client taken over by another association after silence released its
/// lease is not given the lease back when the first association is heard
/// again: the lease is its new connection's to take.
#[test]
fn a_released_lease_is_not_regained_for_a_client_taken_over_meanwhile() {
    runtime().block_on(async {
        let silence = Duration::from_millis(600);
        let (state, registry, addr) = server_with("127.0.0.1:0", shell(), PATIENCE, silence).await;
        let features = Features::DATAGRAM
            .union(Features::TAKEOVER)
            .union(Features::CHECKPOINT_V6);
        let mut away = Peer::new(&registry, addr).await;
        away.probe().await;
        let (stream, me) = away.hello(features, None).await;
        let block = leased_block(&mut away, stream).await;
        rusty_tokio::time::sleep(silence * 2).await;
        assert_eq!(state.borrow().lease_of(block), None);

        let mut moved = Peer::new(&registry, addr).await;
        moved.probe().await;
        moved.hello(features, Some(me)).await;
        // A Welcome on a new stream proves the old association was heard.
        away.connect(features).await;
        assert_eq!(
            state.borrow().lease_of(block),
            None,
            "regained for the old path"
        );
        assert!(state.borrow().has_client(me.client));
    });
}

#[cfg(unix)]
#[test]
fn a_stream_over_budget_leaves_a_stale_orphan_that_a_takeover_resumes() {
    runtime().block_on(async {
        let lease = Duration::from_millis(600);
        let (state, registry, addr) = server_with("127.0.0.1:0", shell(), PATIENCE, lease).await;
        let features = Features::DATAGRAM
            .union(Features::TAKEOVER)
            .union(Features::CHECKPOINT_V6);
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let (stream, me) = peer.hello(features, None).await;
        let block = leased_block(&mut peer, stream).await;
        // Far more than the budget, printed while the peer reads nothing.
        let data = b"head -c 30000000 /dev/zero | tr '\\0' x\n".to_vec();
        let input = Message::Input {
            req: 9,
            block,
            data,
        };
        let frame = encode(&input).expect("encode");
        assert_eq!(peer.assoc.write(stream, &frame), frame.len());
        peer.until(|a| a.queued(stream) == 0).await;
        let deadline = Instant::now() + PATIENCE;
        while !state.borrow().is_stale(me.client) {
            assert!(Instant::now() < deadline, "never over budget");
            rusty_tokio::time::sleep(TICK).await;
        }
        assert!(!state.borrow().has_client(me.client));
        // Its lease goes after `lease`; the client stays for `idle`.
        rusty_tokio::time::sleep(lease * 2).await;
        assert_eq!(state.borrow().lease_of(block), None);

        // Back with a new stream: the same client, its lease and a screen.
        let (again, back) = peer.hello(features, Some(me)).await;
        assert_eq!(back.client, me.client);
        assert!(!state.borrow().is_stale(me.client));
        assert_eq!(state.borrow().lease_of(block), Some(me.client));
        loop {
            match peer.recv(again).await {
                Message::Checkpoint { block: b, .. } if b == block => break,
                _ => {}
            }
        }
    });
}

/// Going stale partway through a silence does not restart its clock: the
/// lease is free by the silence deadline, someone else can take it, and
/// the stale client's takeover does not take it back.
///
/// The client is made stale directly rather than by printing past its
/// budget, so the test does not race the shell's throughput against the
/// silence; the overflow itself is covered by
/// `a_stream_over_budget_leaves_a_stale_orphan_that_a_takeover_resumes`.
#[cfg(unix)]
#[test]
fn going_stale_mid_silence_keeps_the_silence_deadline() {
    runtime().block_on(async {
        let silence = Duration::from_millis(1500);
        let (state, registry, addr) = server_with("127.0.0.1:0", shell(), PATIENCE, silence).await;
        // A stale lease time far past the patience below, as if the clock
        // restarted when the client went stale.
        let lifetimes = crate::state::Lifetimes {
            idle: PATIENCE * 6,
            lease: PATIENCE * 3,
            life: None,
        };
        state.borrow_mut().test_lifetimes(lifetimes);
        let features = Features::DATAGRAM
            .union(Features::TAKEOVER)
            .union(Features::CHECKPOINT_V6);
        let mut peer = Peer::new(&registry, addr).await;
        peer.probe().await;
        let (stream, me) = peer.hello(features, None).await;
        let block = leased_block(&mut peer, stream).await;
        // Nothing heard from the peer after this. Going stale with no await
        // since, so the driver cannot have released the lease yet.
        let quiet = Instant::now();
        state.borrow_mut().test_go_stale(me.client);
        assert!(state.borrow().is_stale(me.client));
        assert_eq!(
            state.borrow().lease_of(block),
            Some(me.client),
            "released before going stale"
        );
        // Released by the silence deadline, long before the stale lease time.
        while state.borrow().lease_of(block).is_some() {
            assert!(quiet.elapsed() < PATIENCE, "held past the silence");
            rusty_tokio::time::sleep(TICK).await;
        }
        assert!(quiet.elapsed() < lifetimes.lease);

        let mut other = Peer::new(&registry, addr).await;
        other.probe().await;
        let (theirs, typist) = other.connect(features).await;
        other
            .request(theirs, Message::Attach { req: 1, block })
            .await;
        other
            .request(theirs, Message::AcquireLease { req: 2, block })
            .await;
        assert_eq!(state.borrow().lease_of(block), Some(typist));

        let (_, back) = peer.hello(features, Some(me)).await;
        assert_eq!(back.client, me.client);
        assert_eq!(state.borrow().lease_of(block), Some(typist), "taken back");
    });
}

#[cfg(unix)]
#[test]
fn a_stale_orphan_not_taken_over_goes_after_idle() {
    let (lease, idle) = (Duration::from_millis(300), Duration::from_millis(900));
    runtime().block_on(stale_orphan_goes_after_idle(lease, idle));
}

/// An idle shorter than the lease time still ends the orphan on time.
#[cfg(unix)]
#[test]
fn a_stale_orphan_goes_after_idle_even_before_its_lease_time() {
    let (lease, idle) = (Duration::from_secs(5), Duration::from_millis(300));
    runtime().block_on(stale_orphan_goes_after_idle(lease, idle));
}

#[cfg(unix)]
async fn stale_orphan_goes_after_idle(lease: Duration, idle: Duration) {
    let (state, registry, addr) = server_with("127.0.0.1:0", shell(), PATIENCE, lease).await;
    state.borrow_mut().test_lifetimes(crate::state::Lifetimes {
        idle,
        lease,
        life: None,
    });
    let features = Features::DATAGRAM
        .union(Features::TAKEOVER)
        .union(Features::CHECKPOINT_V6);
    let mut peer = Peer::new(&registry, addr).await;
    peer.probe().await;
    let (stream, me) = peer.hello(features, None).await;
    let block = leased_block(&mut peer, stream).await;
    let data = b"head -c 30000000 /dev/zero | tr '\\0' x\n".to_vec();
    let input = Message::Input {
        req: 9,
        block,
        data,
    };
    let frame = encode(&input).expect("encode");
    assert_eq!(peer.assoc.write(stream, &frame), frame.len());
    peer.until(|a| a.queued(stream) == 0).await;
    // The association stays alive, so only going stale lets the client go:
    // served, then stale, then gone. Polled for gone, not for the stale
    // moment: with the output pumping on this thread, a tick can outlast a
    // short idle.
    let sent = Instant::now();
    let known =
        |state: &crate::state::State| state.has_client(me.client) || state.is_stale(me.client);
    while known(&state.borrow()) {
        // Well short of the 5 s lease of the case that checks idle wins.
        assert!(
            sent.elapsed() < idle + Duration::from_secs(4),
            "not gone after idle"
        );
        rusty_tokio::time::sleep(TICK).await;
    }
    // The token no longer takes anything over.
    let (_, fresh) = peer.hello(features, Some(me)).await;
    assert_ne!(fresh.client, me.client);
}
