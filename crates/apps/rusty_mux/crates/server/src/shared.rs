//! Shared mode (C26, D232): one server, run by one account, that also
//! serves the other users named in an allowlist.
//!
//! `rusty-mux-server --shared ALLOW <socket>` binds its socket open to
//! every local user, like the login front door, and the allowlist decides:
//! the server's own user is always served, and so is any peer whose uid the
//! list names. Each connection carries the principal the kernel verified
//! for it (`uid:N` and the user's name), never what the client says. The
//! blocks run as the server's account, so a name on the list is account-level
//! power, as an entry in a login map is.
//!
//! The list has one entry per line, `uid:N` or `user:NAME`, or, for tailnet
//! peers (C27), `ts:LOGIN` or `ts-node:NAME`, or, for TLS tokens (#506), `token:NAME`; `#` starts a
//! comment and blank lines are skipped. There is no wildcard, so root is
//! served only when an entry names it (`uid:0` or `user:root`). A file
//! with no entries lets in the server's own user alone. A repeated user,
//! an unknown account or any other line refuses the whole file. The file
//! has the same checks as the login map: a regular file of root's or the
//! server user's that no one else can write, at most [`MAX_MAP`] bytes.
//!
//! Names are looked up when the file is read, on a thread of its own, so
//! admitting a peer costs no lookup that could block the server. SIGHUP
//! reads the file again; a bad file keeps the old list, and a good one
//! closes only the connections of principals it no longer names.
//!
//! What a guest may do once in is the rest of the C33 and C77 rules: it
//! sees every session, may disconnect and rename only what C33 allows, and
//! may take an open block's input lease only if it is the block's creator's
//! principal or was granted it (`Mux::share_leases`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use rusty_mux_core::{Principal, TailscaleState, Transport};
use rusty_tokio::io::{TcpListener, UnixListener};
use rusty_tokio::sync::{Notify, mpsc::UnboundedReceiver};

use crate::enroll::Pairing;
use crate::login::{Reload, read_identified};
use crate::tailnet::{Whois, is_tailnet_addr};
use crate::tls::{Tls, read_tokens};
use crate::{Config, Peer, conn, state};
use rusty_mux_script::token;

/// Who a shared server serves besides its own user: uid to user name.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Allow {
    users: HashMap<u32, Option<String>>,
    /// Principals named by id: tailnet (`ts:LOGIN`, `ts-node:NAME`) and
    /// token (`token:NAME`).
    named: HashSet<String>,
    /// Tailnet principals a pairing token admitted (C57); they are kept in
    /// the pairing file, not the allowlist, and survive a reload of it.
    paired: HashSet<String>,
}

impl Allow {
    /// The list `text` says, looking each name up with `account`, which
    /// maps a user name to its uid, and `name` for a uid's user name.
    pub(crate) fn parse(
        text: &str,
        account: impl Fn(&str) -> Option<u32>,
        name: impl Fn(u32) -> Option<String>,
    ) -> Result<Self, String> {
        let mut users = HashMap::new();
        let mut named = HashSet::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let at = |why: String| format!("line {}: {why}", n + 1);
            let uid = match line.split_once(':') {
                Some(("ts" | "ts-node", name)) if !name.is_empty() => {
                    if !named.insert(line.to_string()) {
                        return Err(at(format!("{line} is listed already")));
                    }
                    continue;
                }
                Some(("token", name)) => {
                    token::check_name(name).map_err(&at)?;
                    if !named.insert(line.to_string()) {
                        return Err(at(format!("{line} is listed already")));
                    }
                    continue;
                }
                Some(("uid", id)) => id.parse().map_err(|_| at(format!("{id:?} is not a uid")))?,
                Some(("user", user)) => {
                    account(user).ok_or_else(|| at(format!("no account {user}")))?
                }
                _ => {
                    return Err(at(format!(
                        "{line:?} is not `uid:N`, `user:NAME`, `ts:LOGIN`, `ts-node:NAME` or `token:NAME` (there is no wildcard)"
                    )));
                }
            };
            if users.insert(uid, name(uid)).is_some() {
                return Err(at(format!("uid {uid} is listed already")));
            }
        }
        Ok(Self {
            users,
            named,
            paired: HashSet::new(),
        })
    }

    /// The principal of the listed `uid`, or `None` if it is not listed.
    pub(crate) fn principal(&self, uid: u32) -> Option<Principal> {
        let user = self.users.get(&uid)?;
        Principal::unix(uid, user.clone())
            .inspect_err(|err| eprintln!("rusty-mux-server: shared: uid {uid}: {err}"))
            .ok()
    }

    /// Makes `ids` the paired principals (C57), in place of the old ones.
    pub(crate) fn set_paired(&mut self, ids: Vec<String>) {
        self.paired = ids.into_iter().collect();
    }

    /// Whether `principal` is still listed.
    pub(crate) fn names(&self, principal: &Principal) -> bool {
        self.named.contains(principal.id())
            || self.paired.contains(principal.id())
            || self
                .users
                .keys()
                .any(|uid| format!("uid:{uid}") == principal.id())
    }
}

/// Whether the peer `uid` is served: the server's own user (`owner`), or a
/// listed one as the principal the list gives it.
pub(crate) fn admit(owner: u32, uid: u32, allow: &Allow) -> Peer {
    if uid == owner {
        return Peer::Allowed;
    }
    match allow.principal(uid) {
        Some(principal) => Peer::Guest(principal),
        None => Peer::Refused(format!("uid {uid}")),
    }
}

/// A guest's connection: its principal, and the notice that closes it.
type Connection = (Principal, Weak<Notify>);

/// The connections of guests, so a reload can close the ones it revokes,
/// and the list in force, so a connection that registers after a reload
/// is checked against it (it registers only once it has sent `Hello`).
#[derive(Clone, Default)]
pub(crate) struct Guests {
    open: Rc<RefCell<Vec<Connection>>>,
    listed: Rc<RefCell<Option<Allow>>>,
    /// The tailnet listener, until the server takes it to serve.
    tailnet: Rc<RefCell<Option<Tailnet>>>,
    /// The TLS listener, until the server takes it to serve.
    tls: Rc<RefCell<Option<Tls>>>,
}

impl Guests {
    /// Takes the tailnet listener, if there is one and it was not taken.
    pub(crate) fn take_tailnet(&self) -> Option<Tailnet> {
        self.tailnet.borrow_mut().take()
    }

    /// Takes the TLS listener, if there is one and it was not taken.
    pub(crate) fn take_tls(&self) -> Option<Tls> {
        self.tls.borrow_mut().take()
    }

    /// Closes every connection of the tokens `names`: rotated or revoked.
    pub(crate) fn revoke_tokens(&self, names: &[&str]) {
        let gone: Vec<String> = names.iter().map(|n| format!("token:{n}")).collect();
        self.open.borrow_mut().retain(|(principal, cancel)| {
            let Some(cancel) = cancel.upgrade() else {
                return false;
            };
            let revoked = gone.iter().any(|id| id == principal.id());
            if revoked {
                cancel.notify_one();
            }
            !revoked
        });
    }

    /// Remembers a connection of `principal`; `cancel` closes it. A
    /// principal the list in force no longer names is closed at once.
    pub(crate) fn add(&self, principal: Principal, cancel: &Rc<Notify>) {
        if self
            .listed
            .borrow()
            .as_ref()
            .is_some_and(|allow| !allow.names(&principal))
        {
            return cancel.notify_one();
        }
        let mut all = self.open.borrow_mut();
        all.retain(|(_, c)| c.strong_count() > 0);
        all.push((principal, Rc::downgrade(cancel)));
    }

    /// Adds the paired principals to the list in force (a peer just paired).
    pub(crate) fn set_paired(&self, ids: Vec<String>) {
        if let Some(listed) = self.listed.borrow_mut().as_mut() {
            listed.set_paired(ids);
        }
    }

    /// Makes `allow` the list in force and closes every connection whose
    /// principal it does not name.
    pub(crate) fn revoke_unlisted(&self, allow: &Allow) {
        *self.listed.borrow_mut() = Some(allow.clone());
        let mut all = self.open.borrow_mut();
        all.retain(|(principal, cancel)| {
            let Some(cancel) = cancel.upgrade() else {
                return false;
            };
            let listed = allow.names(principal);
            if !listed {
                cancel.notify_one();
            }
            listed
        });
    }
}

/// The tailnet side of a shared server (C27): a TCP listener on a tailnet
/// address, and the `tailscaled` that says who each peer is.
pub struct Tailnet {
    listener: TcpListener,
    whois: Whois,
    allow: Rc<RefCell<Allow>>,
    status_every: std::time::Duration,
    /// The pairing file (C57), if peers may pair; opened when serving starts.
    pairing_file: Option<PathBuf>,
    enroll: Option<Rc<Pairing>>,
}

impl Tailnet {
    /// A listener for `listener`, which must be bound to a tailnet address:
    /// WireGuard authenticates the peer only there, and `whois` of any other
    /// address means nothing.
    pub fn new(listener: TcpListener, whois: Whois) -> io::Result<Self> {
        let addr = listener.local_addr()?;
        if !is_tailnet_addr(addr.ip()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{addr} is not a tailnet address (100.64.0.0/10 or fd7a:115c:a1e0::/48)"),
            ));
        }
        Ok(Self {
            listener,
            whois,
            allow: Rc::default(),
            status_every: STATUS_EVERY,
            pairing_file: None,
            enroll: None,
        })
    }
}

impl Tailnet {
    /// [`Tailnet::new`] without the address check, for tests that listen on
    /// loopback. The server's own start-up never calls it.
    #[doc(hidden)]
    pub fn unchecked(listener: TcpListener, whois: Whois) -> Self {
        Self {
            listener,
            whois,
            allow: Rc::default(),
            status_every: STATUS_EVERY,
            pairing_file: None,
            enroll: None,
        }
    }

    /// Lets an unlisted peer pair (C57): it may send a live pairing token
    /// from `file` as its first 32 bytes, and is then kept in that file.
    #[must_use]
    pub fn pairing(mut self, file: PathBuf) -> Self {
        self.pairing_file = Some(file);
        self
    }

    /// Asks `tailscaled` for the node's status every `every` instead of
    /// [`STATUS_EVERY`], so a test need not wait seconds.
    #[doc(hidden)]
    #[must_use]
    pub fn status_every(mut self, every: std::time::Duration) -> Self {
        self.status_every = every;
        self
    }

    /// The listener and the `tailscaled` client, for a front door (C27)
    /// that applies its own map instead of an allowlist.
    pub(crate) fn into_parts(self) -> (TcpListener, Whois) {
        (self.listener, self.whois)
    }
}

/// Peers being looked up at once; more are closed unlooked-up.
const LOOKUPS: usize = 16;
/// How long the tailnet listener waits after a failed accept.
pub(crate) const ACCEPT_RETRY: std::time::Duration = std::time::Duration::from_millis(250);

/// How many peers are being asked of `tailscaled` at once, for a tailnet
/// listener (shared mode's and login mode's alike).
#[derive(Clone, Default)]
pub(crate) struct Lookups(Rc<std::cell::Cell<usize>>);

/// One lookup in progress; dropping it, however the task ends, frees it.
pub(crate) struct Slot(Rc<std::cell::Cell<usize>>);

impl Lookups {
    pub(crate) fn full(&self) -> bool {
        self.0.get() >= LOOKUPS
    }

    pub(crate) fn take(&self) -> Slot {
        self.0.set(self.0.get() + 1);
        Slot(self.0.clone())
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

/// Serves tailnet peers: each is asked of `tailscaled` before it says
/// anything, and served as the principal it names if the list in force
/// names it too. A guest like any other: no descriptors (C75), no UDP.
pub(crate) async fn accept_tailnet(
    tailnet: Tailnet,
    state: state::Shared,
    guests: Guests,
) -> io::Result<()> {
    rusty_tokio::task::spawn_local(watch_status(
        tailnet.whois.clone(),
        state.clone(),
        tailnet.status_every,
    ));
    let looking = Lookups::default();
    let mut dropped = 0u64;
    loop {
        // An error here is not fatal: accept(2) also reports a network that
        // went away (ENETDOWN, EHOSTUNREACH, ...) and a full descriptor table,
        // and `tailscaled` restarting must not end the account's server, with
        // every local session on it. Log, wait a moment so a persistent
        // failure doesn't spin, and go on.
        let (stream, peer) = match tailnet.listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                eprintln!("rusty-mux-server: tailnet: accept: {err}");
                rusty_tokio::time::sleep(ACCEPT_RETRY).await;
                continue;
            }
        };
        if looking.full() {
            // One line for the first, then one per hundred, so a flood
            // doesn't fill the log.
            if dropped.is_multiple_of(100) {
                eprintln!(
                    "rusty-mux-server: tailnet: too many lookups, closing {peer} ({dropped} closed before)"
                );
            }
            dropped += 1;
            continue;
        }
        let slot = looking.take();
        let (state, guests) = (state.clone(), guests.clone());
        let (whois, allow) = (tailnet.whois.clone(), tailnet.allow.clone());
        let enroll = tailnet.enroll.clone();
        rusty_tokio::task::spawn_local(async move {
            let who = whois.principal(peer).await;
            drop(slot);
            let mut stream = stream;
            let principal = match who {
                Ok(principal) if allow.borrow().names(&principal) => principal,
                Ok(principal) => {
                    let Some(pairing) = enroll else {
                        return eprintln!("rusty-mux-server: tailnet: refusing {}", principal.id());
                    };
                    let paired = pair(&pairing, &mut stream, peer, &principal).await;
                    // What is now durable is in force, whether or not this
                    // token redeemed (a recovered state may name the peer).
                    allow.borrow_mut().set_paired(pairing.paired());
                    guests.set_paired(pairing.paired());
                    if !paired || !allow.borrow().names(&principal) {
                        return;
                    }
                    principal
                }
                Err(err) => return eprintln!("rusty-mux-server: tailnet: {peer}: {err}"),
            };
            let (rd, wr) = stream.into_split();
            let who = principal.clone();
            conn::run(
                state,
                rd,
                wr,
                principal,
                Transport::Socket,
                move |_, cancel| guests.add(who, cancel),
            )
            .await;
        });
    }
}

/// How long an unlisted peer has to send its pairing token.
const PREFACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Reads the pairing token an unlisted peer sends first and redeems it for
/// `principal`; true if the peer is now paired. A listed peer never gets
/// here, so it sends none and sees nothing new. The token is never logged.
async fn pair(
    pairing: &Pairing,
    stream: &mut rusty_tokio::io::TcpStream,
    peer: std::net::SocketAddr,
    principal: &Principal,
) -> bool {
    let mut token = [0u8; token::LEN];
    match rusty_tokio::time::timeout(PREFACE, stream.read_exact(&mut token)).await {
        Ok(Ok(_)) => {}
        _ => {
            eprintln!("rusty-mux-server: tailnet: refusing {}", principal.id());
            return false;
        }
    }
    match pairing
        .redeem(peer.ip(), token, principal.id().to_owned())
        .await
    {
        Ok(()) => {
            eprintln!("rusty-mux-server: tailnet: paired {}", principal.id());
            true
        }
        Err(denied) => {
            eprintln!(
                "rusty-mux-server: tailnet: refusing {}: {denied}",
                principal.id()
            );
            false
        }
    }
}

/// How often the server asks `tailscaled` where its node stands.
const STATUS_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// Tells clients when the tailnet node changes state or name (C27): asks
/// `tailscaled` every [`STATUS_EVERY`] and announces only a change. A
/// `tailscaled` that cannot be reached twice running reads as `Other` with
/// no name, so clients learn it went away without one lost poll flapping
/// the state. The failure is logged once, as it starts, and again when it
/// ends. Runs until the server stops.
async fn watch_status(whois: Whois, state: state::Shared, every: std::time::Duration) {
    let mut last = None;
    let mut failures = 0u32;
    loop {
        let now = match whois.status().await {
            Ok(now) => {
                if failures > 0 {
                    eprintln!("rusty-mux-server: tailnet: status: tailscaled answers again");
                }
                failures = 0;
                Some(now)
            }
            Err(err) => {
                failures = failures.saturating_add(1);
                if failures == 1 {
                    eprintln!("rusty-mux-server: tailnet: status: {err}");
                }
                (failures >= 2).then_some((TailscaleState::Other, None))
            }
        };
        if let Some(now) = now.filter(|now| last.as_ref() != Some(now)) {
            state.borrow_mut().tailscale_status(now.0, now.1.clone());
            last = Some(now);
        }
        rusty_tokio::time::sleep(every).await;
    }
}

/// How a shared server is set up.
pub struct Sharing {
    /// The allowlist file.
    pub allow: PathBuf,
    /// A listener for tailnet peers, if any.
    pub tailnet: Option<Tailnet>,
    /// A TLS listener for peers with a token, if any.
    pub tls: Option<Tls>,
}

/// Reads the list at `path` on a thread of its own: a file on a hung file
/// system, or a directory service that is slow, stalls only reloads.
async fn load(path: PathBuf) -> io::Result<(Allow, crate::FileId)> {
    let (tx, rx) = rusty_tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("rusty-mux-allow".into())
        .spawn(move || {
            let _ = tx.send(read(&path));
        })?;
    rx.await
        .map_err(|_| io::Error::other("the allowlist reader stopped"))?
}

fn read(path: &std::path::Path) -> io::Result<(Allow, crate::FileId)> {
    let (text, id) = read_identified(path, "allowlist")?;
    let allow = Allow::parse(
        &text,
        |user| platform_linux::account(user).map(|a| a.uid),
        platform_linux::user_name,
    )
    .map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", path.display()),
        )
    })?;
    Ok((allow, id))
}

/// Reads the token file again, if there is one. A bad file is refused and
/// keeps the old tokens; a good one closes only the connections of tokens it
/// rotated or revoked.
fn reload_tokens(
    tokens: &Option<(PathBuf, Rc<RefCell<rusty_mux_script::token::Tokens>>)>,
    guests: &Guests,
    protected: &crate::Protected,
) -> io::Result<()> {
    let Some((file, kept)) = tokens else {
        return Ok(());
    };
    let (fresh, id) = read_tokens(file).inspect_err(|err| {
        eprintln!("rusty-mux-server: tls: keeping the old tokens: {err}");
    })?;
    guests.revoke_tokens(&kept.borrow().changed(&fresh));
    *kept.borrow_mut() = fresh;
    protected.loaded(file, id);
    Ok(())
}

/// Reads the pairing file again, if there is one (C57). A file that cannot
/// be confirmed durable or is bad keeps the old state.
async fn reload_pairing(
    pairing: &Option<(PathBuf, Rc<Pairing>)>,
    protected: &crate::Protected,
) -> io::Result<()> {
    let Some((file, opened)) = pairing else {
        return Ok(());
    };
    let id = opened.reload().await.inspect_err(|err| {
        eprintln!("rusty-mux-server: pairing: keeping the old state: {err}");
    })?;
    if let Some(id) = id {
        protected.loaded(file, id);
    }
    Ok(())
}

/// [`crate::serve_until`] for a shared server: serves its own user and the
/// users `sharing.allow` lists, until `stop` resolves. A bad list stops it
/// before it serves anyone. Each [`Reload`] on `reloads` reads the list
/// again; a bad one is refused, keeps the old list, and closes nothing.
pub async fn serve_shared(
    listener: UnixListener,
    config: Config,
    sharing: Sharing,
    mut reloads: UnboundedReceiver<Reload>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    // What the server serves from is kept out of downloads, by path and by
    // the identity of the descriptor it was read from; a reload replaces it.
    let protected = config.protected.clone();
    protected.require(sharing.allow.clone());
    let (first, allow_id) = load(sharing.allow.clone()).await?;
    protected.loaded(&sharing.allow, allow_id);
    let mut first = first;
    let mut tailnet = sharing.tailnet;
    let mut pairing = None;
    if let Some(file) = tailnet.as_mut().and_then(|t| t.pairing_file.clone()) {
        // The file is kept out of downloads, and made durable before it is
        // trusted (docs/projects/mux/PAIRING.md, P7).
        protected.require(file.clone());
        let (opened, id) = Pairing::open(file.clone()).await?;
        if let Some(id) = id {
            protected.loaded(&file, id);
        }
        first.set_paired(opened.paired());
        let opened = Rc::new(opened);
        if let Some(t) = tailnet.as_mut() {
            t.enroll = Some(opened.clone());
        }
        pairing = Some((file, opened));
    }
    let allow = Rc::new(RefCell::new(first));
    let tailnet = tailnet.map(|mut tailnet| {
        tailnet.allow = allow.clone();
        tailnet
    });
    let tls = sharing.tls.map(|mut tls| {
        tls.allow = allow.clone();
        tls
    });
    if let Some(tls) = &tls {
        protected.loaded(&tls.key_file, tls.key_id);
        protected.loaded(&tls.tokens_file, tls.tokens_id);
    }
    let tokens = tls
        .as_ref()
        .map(|tls| (tls.tokens_file.clone(), tls.tokens.clone()));
    let guests = Guests::default();
    *guests.tailnet.borrow_mut() = tailnet;
    *guests.tls.borrow_mut() = tls;
    guests.revoke_unlisted(&allow.borrow());
    let owner = rusty_libc::process::geteuid();
    let admitting = allow.clone();
    let allowed = move |stream: &rusty_tokio::io::UnixStream| {
        let uid = stream.peer_cred()?.uid();
        Ok(admit(owner, uid, &admitting.borrow()))
    };
    let reload = async {
        while let Some(answer) = reloads.recv().await {
            let paired = reload_pairing(&pairing, &protected).await;
            let result = load(sharing.allow.clone()).await.inspect_err(|err| {
                eprintln!("rusty-mux-server: shared: keeping the old allowlist: {err}");
            });
            // No await between the swap and the closing: nobody is admitted
            // on the old list in between. A list kept or a pairing file
            // refused still gets the paired principals in force now.
            let mut fresh = allow.borrow().clone();
            if let Ok((list, id)) = result.as_ref() {
                fresh = list.clone();
                protected.loaded(&sharing.allow, *id);
            }
            if let Some((_, opened)) = &pairing {
                fresh.set_paired(opened.paired());
            }
            guests.revoke_unlisted(&fresh);
            *allow.borrow_mut() = fresh;
            // The TLS tokens reload whatever the other two did.
            let tls = reload_tokens(&tokens, &guests, &protected);
            let result = result.and(paired).and(tls);
            let _ = answer.send(result);
        }
        std::future::pending::<()>().await;
    };
    let stop = async {
        rusty_tokio::select! {
            () = stop => {},
            () = reload => {},
        }
    };
    crate::serve_for(
        listener,
        config,
        None,
        allowed,
        None,
        Some(guests.clone()),
        stop,
    )
    .await
}

#[cfg(test)]
mod tests;
