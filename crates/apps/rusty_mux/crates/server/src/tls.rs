//! The TLS listener of a shared server (#506, D235-D237).
//!
//! `--tls ADDR:PORT --tls-cert PEM --tls-key PEM --tokens FILE` serves TCP
//! peers over TLS with the certificate the user supplied. A peer proves who
//! it is by sending its token, 32 raw bytes, as the first thing after the
//! handshake; the token file ([`crate::token`]) names it `token:NAME`, and
//! the shared-mode allowlist must name that principal too. Anything else is
//! closed after [`FAIL_DELAY`], and before it says a word of the protocol.
//! A guest like any other: no descriptors (C75), no UDP.
//!
//! The certificate and key files are checked as the allowlist is (a regular
//! file of root's or this user's that no one else can write); the key is also
//! unreadable by others.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use rusty_mux_core::{Principal, Transport};
use rusty_tls::TlsAcceptor;
use rusty_tokio::io::{AsyncReadExt, TcpListener};

use crate::login::{read_checked, read_identified};
use crate::passed::Descriptors;
use crate::shared::{Allow, Guests};
use crate::ws::Ws;
use crate::{conn, pem, state};
use rusty_mux_script::token::{self, Tokens};

/// Handshakes and token reads in progress at once; more are closed.
const PENDING: usize = 64;
/// How long a peer has for its handshake and its token.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a refused peer is held before it is closed, so guessing is slow.
const FAIL_DELAY: Duration = Duration::from_secs(1);
/// How long the listener waits after a failed accept.
const ACCEPT_RETRY: Duration = Duration::from_millis(250);

/// The TLS side of a shared server.
pub struct Tls {
    listener: TcpListener,
    /// A second port whose peers speak WebSocket (C56), if asked for.
    ws: Option<TcpListener>,
    acceptor: TlsAcceptor,
    pub(crate) tokens_file: PathBuf,
    /// The private key's file, kept out of downloads.
    pub(crate) key_file: PathBuf,
    /// What the key and the tokens were read from, for [`crate::Protected`].
    pub(crate) key_id: crate::FileId,
    pub(crate) tokens_id: crate::FileId,
    pub(crate) tokens: Rc<RefCell<Tokens>>,
    pub(crate) allow: Rc<RefCell<Allow>>,
}

impl Tls {
    /// A TLS listener on `listener`, serving the certificate chain in
    /// `cert` and the key in `key`, for the tokens in `tokens_file`. A bad
    /// file stops the server before it serves anyone.
    pub fn new(
        listener: TcpListener,
        cert: &Path,
        key: &Path,
        tokens_file: PathBuf,
    ) -> io::Result<Self> {
        let bad = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
        let key_file = key.to_path_buf();
        let (key_text, key_id) = read_identified(key, "key")?;
        let (chain, key) =
            pem::identity(&read_checked(cert, "certificate")?, &key_text).map_err(bad)?;
        let acceptor =
            TlsAcceptor::new(chain, key).map_err(|e| bad(format!("certificate: {e}")))?;
        let (tokens, tokens_id) = read_tokens(&tokens_file)?;
        Ok(Self {
            listener,
            ws: None,
            acceptor,
            tokens_file,
            key_file,
            key_id,
            tokens_id,
            tokens: Rc::new(RefCell::new(tokens)),
            allow: Rc::default(),
        })
    }
}

impl Tls {
    /// Also serves peers that speak WebSocket on `listener` (C56): the same
    /// certificate, tokens and allowlist, the upgrade after the handshake.
    #[must_use]
    pub fn websocket(mut self, listener: TcpListener) -> Self {
        self.ws = Some(listener);
        self
    }
}

/// The tokens in `path`, checked as the allowlist is.
pub(crate) fn read_tokens(path: &Path) -> io::Result<(Tokens, crate::FileId)> {
    let (text, id) = read_identified(path, "token file")?;
    let tokens = Tokens::parse(&text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", path.display()),
        )
    })?;
    Ok((tokens, id))
}

/// Reads the token the peer sends first; returns its name and the bytes, if
/// they are a token's.
async fn authenticate<S>(
    stream: &mut S,
    tokens: &RefCell<Tokens>,
) -> Option<(String, [u8; token::LEN])>
where
    S: rusty_tokio::io::AsyncRead + Unpin + Send,
{
    let mut presented = [0u8; token::LEN];
    stream.read_exact(&mut presented).await.ok()?;
    let name = tokens.borrow().verify(&presented)?.to_string();
    Some((name, presented))
}

/// The TLS handshake of `stream`, if the peer completes it.
async fn tls_up(
    acceptor: &TlsAcceptor,
    stream: rusty_tokio::io::TcpStream,
) -> Option<rusty_tls::AsyncTlsServerStream<rusty_tokio::io::TcpStream>> {
    let mut tls = acceptor.accept_async(stream).ok()?;
    tls.complete_handshake().await.ok()?;
    Some(tls)
}

/// The peer's token, checked against the tokens and the allowlist: the
/// stream back with the principal and token it presented, if admitted.
async fn admit<S>(mut stream: S, tokens: &RefCell<Tokens>, allow: &RefCell<Allow>) -> Seen<S>
where
    S: rusty_tokio::io::AsyncRead + Unpin + Send,
{
    let admitted = async {
        let (name, presented) = authenticate(&mut stream, tokens).await?;
        let principal = Principal::new(format!("token:{name}"), "").ok()?;
        let listed = allow.borrow().names(&principal);
        listed.then_some((principal, presented))
    }
    .await;
    Some((stream, admitted))
}

/// What serving a peer needs besides its own tokens and allowlist.
#[derive(Clone)]
struct Serving {
    state: state::Shared,
    guests: Guests,
    pending: Rc<Cell<usize>>,
}

/// A stream after its token was read: with the principal and token it
/// presented if it was admitted.
type Seen<S> = Option<(S, Option<(Principal, [u8; token::LEN])>)>;

/// One peer: the handshake (and, for `ws`, the WebSocket upgrade), the
/// token, then the protocol as a guest.
async fn serve_peer(
    acceptor: TlsAcceptor,
    stream: rusty_tokio::io::TcpStream,
    ws: bool,
    tokens: Rc<RefCell<Tokens>>,
    allow: Rc<RefCell<Allow>>,
    serving: Serving,
) {
    // The stream comes back with its verdict, so a refusal can hold it.
    if ws {
        let seen = rusty_tokio::time::timeout(PATIENCE, async {
            let tls = tls_up(&acceptor, stream).await?;
            let sock = Ws::accept(tls).await.ok()?;
            admit(sock, &tokens, &allow).await
        })
        .await
        .ok()
        .flatten();
        return finish(seen, tokens, serving).await;
    }
    let seen = rusty_tokio::time::timeout(PATIENCE, async {
        let tls = tls_up(&acceptor, stream).await?;
        admit(tls, &tokens, &allow).await
    })
    .await
    .ok()
    .flatten();
    finish(seen, tokens, serving).await;
}

/// Holds a refused peer, or serves an admitted one.
async fn finish<S>(
    seen: Seen<S>,
    tokens: Rc<RefCell<Tokens>>,
    Serving {
        state,
        guests,
        pending,
    }: Serving,
) where
    S: rusty_tokio::io::AsyncRead + rusty_tokio::io::AsyncWrite + Unpin + Send,
    rusty_tokio::io::SplitReadHalf<S>: Descriptors,
{
    let (tls, principal, presented) = match seen {
        Some((tls, Some((principal, presented)))) => (tls, principal, presented),
        refused => {
            // Held, not answered: a refusal costs the guesser a second.
            if refused.is_some() {
                rusty_tokio::time::sleep(FAIL_DELAY).await;
            }
            return pending.set(pending.get() - 1);
        }
    };
    pending.set(pending.get() - 1);
    let (rd, wr) = rusty_tokio::io::split(tls);
    let who = principal.clone();
    conn::run(
        state,
        rd,
        wr,
        principal,
        Transport::Socket,
        move |_, cancel| {
            // The peer may have waited at `Hello` through a reload: it is
            // served only if its token is still the one it presented.
            let name = who.id().trim_start_matches("token:");
            if tokens.borrow().verify(&presented) != Some(name) {
                return cancel.notify_one();
            }
            guests.add(who.clone(), cancel)
        },
    )
    .await;
}

/// Serves TLS peers, and WebSocket peers if there is a listener for them,
/// until the server stops.
pub(crate) async fn accept_tls(tls: Tls, state: state::Shared, guests: Guests) -> io::Result<()> {
    let serving = &Serving {
        state,
        guests,
        pending: Rc::new(Cell::new(0)),
    };
    let tls = &tls;
    match &tls.ws {
        Some(wss) => rusty_tokio::select! {
            r = accept_on(&tls.listener, false, tls, serving) => r,
            r = accept_on(wss, true, tls, serving) => r,
        },
        None => accept_on(&tls.listener, false, tls, serving).await,
    }
}

/// Accepts peers on `listener` for ever; `ws` says they speak WebSocket.
async fn accept_on(
    listener: &TcpListener,
    ws: bool,
    tls: &Tls,
    serving: &Serving,
) -> io::Result<()> {
    let pending = &serving.pending;
    let mut dropped = 0u64;
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                eprintln!("rusty-mux-server: tls: accept: {err}");
                rusty_tokio::time::sleep(ACCEPT_RETRY).await;
                continue;
            }
        };
        if pending.get() >= PENDING {
            if dropped.is_multiple_of(100) {
                eprintln!(
                    "rusty-mux-server: tls: too many peers at the door, closing {peer} ({dropped} closed before)"
                );
            }
            dropped += 1;
            continue;
        }
        pending.set(pending.get() + 1);
        rusty_tokio::task::spawn_local(serve_peer(
            tls.acceptor.clone(),
            stream,
            ws,
            tls.tokens.clone(),
            tls.allow.clone(),
            serving.clone(),
        ));
    }
}
