//! A schema-driven client: connects to a server/query-layer instance,
//! calls `Request::DescribeSchema` once at connect time, and drives every
//! subsequent request by field *name* rather than a compile-time-known
//! `FieldRef` constant — the client half of ADR-0011's own "genuinely
//! usable, not just descriptive" bar. `tests/server_dog_integration.rs`'s,
//! `tests/server_order_integration.rs`'s, and
//! `tests/server_employee_integration.rs`'s own schema-driven tests each
//! proved this is possible with test-local, one-off code; this module is
//! that logic promoted into real, reusable library API, so a future
//! caller (or those same tests) doesn't have to reimplement it by hand.
//!
//! # What "doesn't know a domain at compile time" means here
//!
//! [`SchemaDrivenClient`] never imports a `FIELD_*` constant from
//! [`super::dog`]/[`super::order`]/[`super::employee`] — every field is
//! addressed by the `&str` name [`Request::DescribeSchema`]'s response
//! names it. [`SchemaDrivenClient::get`] returns `(String, ScanValue)`
//! pairs, not `(FieldRef, ScanValue)`, for the same reason: a caller with
//! no compile-time schema knowledge has nothing useful to do with a bare
//! `u16` tag on its own.
//!
//! # Capability checks happen client-side first
//!
//! [`DomainSchema`]'s own `FieldCapabilities`/`RelationCapabilities` are
//! already trustworthy — every `ConnectionStore` implementor's
//! `describe()` is required to report its real, honest shape
//! (`SERVER-001-FR-010`). [`SchemaDrivenClient::filter_eq`]/`scan`/
//! `update`/`parent`/`children`/`neighbors` all check the relevant
//! capability locally before sending anything, returning
//! [`ClientError::Unsupported`] without paying a round trip for something
//! the schema already ruled out. This is an optimization, not a trust
//! boundary: the server's own `dispatch` (`src/server/mod.rs`) still
//! enforces the identical rules independently, so a client that skipped
//! this check (or a different, buggy client) would still get back a
//! typed `Response::Err`, never undefined behavior.
//!
//! # Protocol version (`Hello`), ADR-0022
//!
//! [`SchemaDrivenClient::connect`] says `Request::Hello` with this build's
//! [`PROTOCOL_VERSION`] before its `DescribeSchema` (`PROTO-FR-007`) and
//! keeps the negotiated version — `min(client, server)` — behind
//! [`SchemaDrivenClient::server_protocol_version`], and gates its own
//! version-3 API ([`SchemaDrivenClient::begin`]) on it (compatibility
//! rule 4 in [`super::protocol`]'s docs). A server that predates the hello
//! (any `SERVER-001` v0.9.1 or earlier build) does not answer it: it
//! closes the connection with no reply. Since `SERVER-001` FR-026 (the
//! reconnect-without-hello fallback ADR-0022 named as a revisit trigger,
//! taken at the owner's call as default-on) [`SchemaDrivenClient::connect_with`]
//! treats exactly that — the peer closing the connection under the
//! `Hello` frame, before any reply — as a pre-hello server: it opens a
//! second connection, sends no `Hello`, reports the version as 1, and
//! every version-gated API refuses from there. The heuristic fires once
//! per `connect_with`, only on an end-of-stream/reset/abort-class I/O
//! error under the `Hello`, never on a reply (a server that answers
//! anything is a versioned server, and `Malformed` still means what it
//! did). The cost is one extra connect when a server genuinely dies
//! under the first frame — the second attempt then fails the same way
//! and that error is the one returned. *Since v0.89.0 (`RVW-FR-003`,
//! ADR-0110) the fallback is off by default*: a close under the `Hello`
//! is also what a server at its connection cap does once its refusal
//! pool is full (`ADR-0104`), and re-dialing it at version 1 would run
//! a whole session without the wire this client was built for.
//! [`ConnectOptions::allow_pre_hello_fallback`] turns it back on;
//! [`ConnectOptions::require_hello`] names the default.
//!
//! # Authentication (`ServeOptions`), `SERVER-001-FR-021`
//!
//! A `ServeOptions`-configured server rejects every request but
//! `Authenticate` — `DescribeSchema` included (`AUTH-FR-002`) — until a
//! recognized token is presented, so on such a server the schema fetch
//! [`SchemaDrivenClient::connect`] does cannot succeed and `connect` fails
//! with `ClientError::Server(ErrorCode::Unauthenticated, ..)`. That is why
//! the token goes into a *constructor*,
//! [`SchemaDrivenClient::connect_authenticated`], which sends
//! `Request::Authenticate` between the `Hello` and the `DescribeSchema`,
//! rather than only into a post-connect method. The method exists too —
//! [`SchemaDrivenClient::authenticate`] re-presents a token on an already
//! usable connection (changing a `ReadOnly` connection to `ReadWrite`,
//! for instance, or a no-op on a server with no tokens configured,
//! `AUTH-FR-007`). Neither learns the granted [`super::TokenClass`]: the
//! server answers `Authenticate` with a bare `Response::Ok`, and a wrong
//! token is `ErrorCode::Unauthenticated`, indistinguishable from never
//! having authenticated (`AUTH-FR-001`). Against a `TlsConfig`-configured
//! server the token has to travel inside TLS — see the next section; a
//! plaintext `connect_authenticated` there fails at the `Hello`, before
//! any token is written, so it never leaks the token.
//!
//! # `JOIN` over a declared relation (`Request::Join`), `SERVER-001-FR-045`
//!
//! `JOIN-FR-005`/`006` (ADR-0044, protocol 12): [`SchemaDrivenClient::query`]
//! accepts `SELECT a.label, b.label FROM entity a JOIN entity b ON
//! relates_to WHERE a.kind = 'person'` — a join of this domain's one
//! table with *itself* over one declared relation (`neighbors`, a
//! symmetric label, `parent`, `children`), never a column predicate. It
//! compiles to `Request::Join` and answers [`QueryResult::Joined`]: one
//! [`JoinedRowNamed`] per (left, right) pair, both ids kept, every field
//! alias-qualified (`"a.label"`) in `SELECT`-list order. The `ON` name is
//! resolved against `Request::DescribeRelations`, fetched once at connect
//! when the negotiated version is ≥ 12 ([`SchemaDrivenClient::relations`]);
//! an unknown relation, an unqualified name, a `GROUP BY`/aggregate with
//! `JOIN`, or a right table that is not the `FROM` table (ADR-0045, not
//! yet) is [`ClientError::Sql`] with no frame sent. Below protocol 12 a
//! `JOIN` query is [`ClientError::Unsupported`]`("sql join")`, the
//! identical gate `GROUP BY` has at 9 (compatibility rule 4). Cost on the
//! server is Σ degree `get`s over the filtered left side — the same work
//! [`SchemaDrivenClient::traverse`] plus a `get` per id does today across
//! N+1 round trips, in one.
//!
//! # Transaction sessions (`Begin`/`Commit`/`Rollback`), `SERVER-001-FR-024`
//!
//! [`SchemaDrivenClient::begin`] opens a server-side session (ADR-0024,
//! `docs/design/SERVER-TRANSACTION-SESSION-DESIGN.md` Part A) and hands
//! back a [`Session`]: [`Session::update`] *stages* a write — the server
//! answers with its index in the eventual batch and applies nothing —
//! and [`Session::commit`] applies every staged write as one batch,
//! exactly the all-or-nothing `Request::Transaction` gives, or fails as
//! [`ClientError::TransactionFailed`] naming that index with nothing
//! applied; [`Session::rollback`] discards, and dropping a `Session`
//! without either sends a best-effort `Rollback`. No lock is held on the
//! server between round trips, so a stalled session costs nobody else
//! anything. Reads made while a session is open — through the client
//! that owns it or any other — see committed state only; a write is
//! never visible before `commit` returns `Ok`. The session requests are
//! protocol version 3, so `begin` is the client's first version-gated
//! API (compatibility rule 4): against a server that negotiated below 3
//! it is [`ClientError::Unsupported`] with no frame sent.
//!
//! [`SchemaDrivenClient::begin_read_your_writes`] (`SERVER-001-FR-028`,
//! ADR-0027, protocol version 5) opens the one exception: on that
//! session, [`Session::get`] — the session's own point read — returns
//! the committed record with the session's staged writes laid over it
//! (last write per field wins; a write the server would refuse at commit
//! is not shown). Scans, filters, and every other connection still see
//! committed state. [`Session::get`] exists on every session, since a
//! `Session` borrows the client mutably and no other read is reachable
//! while one is open; on a plain session it reads committed state.
//!
//! [`SchemaDrivenClient::begin_with`] takes [`SessionOptions`] — the
//! same read-your-writes, and (`SERVER-001-FR-030`, protocol version 6)
//! `validate_on_stage`: each [`Session::update`] is validated by the
//! server as it is staged and refused with the code `commit` would have
//! reported, nothing staged, so a bad write is learned at its own round
//! trip rather than by index at `commit`.
//!
//! # Transport encryption (`TlsConfig`), `SERVER-001-FR-022`
//!
//! A `TlsConfig`-configured server completes a TLS handshake before it
//! reads a single frame (`TLS-FR-002`), so a plaintext client's `Hello`
//! is garbage to it and the connection is closed — `connect` fails with
//! `ClientError::Frame(..)`. [`SchemaDrivenClient::connect_with`] takes
//! [`ConnectOptions`], whose [`ConnectOptions::tls`] carries a
//! [`ClientTlsConfig`]: the server name the certificate must match (and
//! the SNI sent) plus a `rusty_tls` [`TrustPolicy`] — the OS trust store,
//! pinned anchors, or, for a throwaway self-signed certificate,
//! `DangerNoVerification` — exactly the explicit client-side trust
//! configuration ADR-0014's Consequences said a self-signed certificate
//! would need. The client-side half is `rusty_tls::TlsStream`, the same
//! ecosystem-wide `rustls` wrapper the server's `TlsConfig` uses, so this
//! crate still never touches `rustls` directly (ADR-0014's seam); the
//! `TrustPolicy` type is re-exported here so a caller does not have to
//! depend on `rusty_tls` to name one. `rusty_tls::TlsStream::new` performs
//! no I/O — the handshake runs lazily under the first frame — so a policy
//! or server-name the library rejects outright is
//! [`ClientError::Tls`] before anything is sent, while a certificate the
//! policy rejects, or a server that does not speak TLS at all, surfaces
//! under the `Hello` as `ClientError::Frame(FrameError::Io(..))`. Named,
//! not mitigated: a TLS client against a *plaintext* server can block
//! rather than fail, since the server reads the ClientHello as a
//! length-prefixed frame and waits for a payload the client never sends —
//! the same for any `rusty_tls` client, not specific to this one. Every
//! request after the handshake, `Authenticate` included, travels
//! encrypted, and nothing else about the client changes: the `Hello`,
//! the token, the schema fetch, and every method are transport-agnostic
//! (the private `Transport` enum is the only place the two differ).

use super::framing::{self, FrameError};
use super::protocol::{
    predicate_matches, AggregateFn, AggregateSpec, CompareOp, DomainSchema, ErrorCode,
    FieldDescriptor, FieldRef, JoinSpec, ParentLookup, Predicate, RecordId, RelationDescriptor,
    Request, Response, ScanValue, Selection, ValueKind, WriteOp, WriteResult, MAX_CHUNK_BYTES,
    PROTOCOL_VERSION, SESSION_MVCC_ISOLATION, SESSION_READ_YOUR_WRITES, SESSION_SNAPSHOT_ISOLATION,
    SESSION_STRICT_COMMIT, SESSION_VALIDATE_ON_STAGE,
};
use super::sql;
use super::{pem, TlsConfigError};
use crate::generic::CompactionReport;
use sha2::{Digest, Sha256};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::fmt;
use std::io::{self, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;

/// The client-side trust policy for [`ClientTlsConfig`], re-exported
/// from `rusty_tls` so a caller can name one without depending on
/// `rusty_tls` itself (`FR-022`).
pub use rusty_tls::TrustPolicy;

/// Everything that can go wrong driving a [`SchemaDrivenClient`]: framing/
/// I/O failure, a field name the discovered schema doesn't have, an
/// operation this domain's schema doesn't support (checked locally before
/// sending — see this module's own doc comment), the server's own typed
/// [`ErrorCode`], or a response shape that doesn't match what the request
/// kind should have produced (a `dispatch` bug, not something a correct
/// server should ever send).
#[derive(Debug)]
pub enum ClientError {
    Frame(FrameError),
    /// `rusty_tls` rejected the [`ClientTlsConfig`] before any I/O — an
    /// invalid server name, or a [`TrustPolicy`] that could not be built
    /// (no usable OS trust anchors, for instance). Handshake failures
    /// happen later, under the first frame, and are `Frame(Io(..))`; see
    /// this module's own "Transport encryption" section (`FR-022`).
    Tls(rusty_tls::Error),
    UnknownField(String),
    Unsupported(&'static str),
    Server(ErrorCode, String),
    /// A session's [`Session::commit`] was rejected: `index` names the
    /// first staged write that failed its precondition (the value
    /// [`Session::update`] returned for it) and nothing was applied
    /// (`SESS-FR-002`, `FR-024`).
    TransactionFailed {
        index: usize,
        code: ErrorCode,
        message: String,
    },
    UnexpectedResponse(&'static str),
    /// A SQL string given to [`SchemaDrivenClient::query`] failed to
    /// parse, or resolved to something invalid against this domain's
    /// schema — an unresolvable column name (reported as
    /// [`ClientError::UnknownField`] instead, matching every other
    /// name-addressed method), a `WHERE` literal that doesn't match its
    /// field's real type, or an ordering comparator (`<`/`<=`/`>`/`>=`)
    /// against a `Str`/`Bool` field. Never a round trip — the server
    /// never sees invalid SQL (`SQL-FR-001`/`002`, ADR-0034).
    Sql(String),
    /// A chunked snapshot download failed a local check or write
    /// (`CSN-FR-005`, ADR-0136): a file name that is not a plain file name,
    /// a chunk of the wrong size, a SHA-256 or length that does not match
    /// the manifest, or an I/O error writing it.
    Snapshot(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Frame(e) => write!(f, "framing error: {e}"),
            ClientError::Tls(e) => write!(f, "tls configuration error: {e}"),
            ClientError::UnknownField(name) => {
                write!(f, "no field named {name:?} in this domain's schema")
            }
            ClientError::Unsupported(what) => {
                write!(f, "{what} is not supported by this domain's schema")
            }
            ClientError::Server(code, message) => write!(f, "server error {code:?}: {message}"),
            ClientError::TransactionFailed {
                index,
                code,
                message,
            } => write!(
                f,
                "transaction rejected at staged write {index}: {code:?}: {message}"
            ),
            ClientError::UnexpectedResponse(expected) => {
                write!(f, "expected a {expected} response, got a different shape")
            }
            ClientError::Sql(message) => write!(f, "invalid SQL query: {message}"),
            ClientError::Snapshot(message) => write!(f, "snapshot download failed: {message}"),
        }
    }
}

impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ClientError::Frame(e) => Some(e),
            ClientError::Tls(e) => Some(e),
            _ => None,
        }
    }
}

impl From<FrameError> for ClientError {
    fn from(e: FrameError) -> Self {
        ClientError::Frame(e)
    }
}

/// How [`SchemaDrivenClient::connect_with`] should reach a server whose
/// `serve` was given a `TlsConfig` (`FR-022`; see this module's own
/// "Transport encryption" section): the name the server's certificate
/// must carry (also sent as SNI) and the [`TrustPolicy`] it is verified
/// under. A self-signed development certificate needs
/// `TrustPolicy::DangerNoVerification` or `PinnedAnchors`; a real one
/// works under `TrustPolicy::System`. Against a server built with
/// `TlsConfig::new_with_client_auth` (mutual TLS, `FR-023`, ADR-0023)
/// the client must also present an identity — see
/// [`ClientTlsConfig::with_identity`].
#[derive(Clone)]
pub struct ClientTlsConfig {
    server_name: String,
    trust: TrustPolicy,
    /// `MTLS-FR-003`: a DER certificate chain (leaf first) and DER private
    /// key presented during the handshake. Never printed — see the
    /// `Debug` impl.
    identity: Option<(Vec<Vec<u8>>, Vec<u8>)>,
}

/// Hand-written so the identity's private key never reaches a log:
/// prints whether an identity is present, not its bytes (the same
/// never-echo-a-secret rule `ServeOptions` follows for tokens).
impl fmt::Debug for ClientTlsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientTlsConfig")
            .field("server_name", &self.server_name)
            .field("trust", &self.trust)
            .field("identity", &self.identity.is_some())
            .finish()
    }
}

impl ClientTlsConfig {
    pub fn new(server_name: impl Into<String>, trust: TrustPolicy) -> Self {
        Self {
            server_name: server_name.into(),
            trust,
            identity: None,
        }
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn trust(&self) -> &TrustPolicy {
        &self.trust
    }

    /// Present this DER-encoded certificate chain (leaf first) and DER
    /// private key (PKCS#8, PKCS#1, or SEC1) during the handshake
    /// (`MTLS-FR-003`, `FR-023`) — what a server built with
    /// `TlsConfig::new_with_client_auth` requires. Mechanism:
    /// `rusty_tls::TlsStream::new_with_client_identity`. A key that does
    /// not match the certificate, or malformed DER, is
    /// [`ClientError::Tls`] at connect time before any I/O; an identity
    /// the server's roots reject fails under the `Hello` as
    /// `ClientError::Frame(FrameError::Io(..))`, like any other handshake
    /// failure. Against a server that does not require a certificate the
    /// identity is simply never asked for.
    pub fn with_identity(mut self, cert_chain_der: Vec<Vec<u8>>, private_key_der: Vec<u8>) -> Self {
        self.identity = Some((cert_chain_der, private_key_der));
        self
    }

    /// [`ClientTlsConfig::with_identity`] from PEM files — the chain file
    /// may hold the leaf followed by intermediates, the key file exactly
    /// one block — decoded by the same `pem` module and reporting the same
    /// [`TlsConfigError`] shapes (`Io`, `Pem`) as `TlsConfig::from_pem_files`.
    pub fn with_identity_pem_files(
        self,
        cert_chain_path: impl AsRef<Path>,
        private_key_path: impl AsRef<Path>,
    ) -> Result<Self, TlsConfigError> {
        let cert_chain_pem =
            std::fs::read_to_string(cert_chain_path).map_err(TlsConfigError::Io)?;
        let private_key_pem =
            std::fs::read_to_string(private_key_path).map_err(TlsConfigError::Io)?;
        let cert_chain_der = pem::decode_blocks(&cert_chain_pem).map_err(TlsConfigError::Pem)?;
        let private_key_blocks =
            pem::decode_blocks(&private_key_pem).map_err(TlsConfigError::Pem)?;
        let [private_key_der] = <[Vec<u8>; 1]>::try_from(private_key_blocks)
            .map_err(|_| TlsConfigError::Pem(pem::PemError::UnterminatedBlock))?;
        Ok(self.with_identity(cert_chain_der, private_key_der))
    }

    /// Whether an identity will be presented — see [`ClientTlsConfig::with_identity`].
    pub fn has_identity(&self) -> bool {
        self.identity.is_some()
    }
}

/// Everything [`SchemaDrivenClient::connect_with`] can be told beyond the
/// address: an `Authenticate` token (`FR-021`) and a [`ClientTlsConfig`]
/// (`FR-022`), each optional and independent. `ConnectOptions::new()`
/// (or `default()`) is exactly [`SchemaDrivenClient::connect`].
#[derive(Debug, Clone)]
pub struct ConnectOptions {
    token: Option<String>,
    tls: Option<ClientTlsConfig>,
    /// `FR-026` as amended by `RVW-FR-003` (ADR-0110): when set, a
    /// server that closes under the `Hello` is an error. **Default on
    /// since v0.89.0**: a close without a reply is what a server at its
    /// connection cap does once its refusal pool is full (`ADR-0104`),
    /// and re-dialing it at version 1 would silently run a whole session
    /// without the wire the client was built for. Pre-hello servers
    /// (protocol 1, `SERVER-001` v0.9.1) no longer exist to fall back
    /// to; [`Self::allow_pre_hello_fallback`] restores the old behaviour.
    require_hello: bool,
    /// `NLC-FR-007` (ADR-0128): the highest protocol version to offer.
    /// Default [`PROTOCOL_VERSION`]. A client that does not want a nullable
    /// column reported as `Null` (protocol 32) connects with 31.
    max_protocol_version: u32,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            token: None,
            tls: None,
            require_hello: true,
            max_protocol_version: PROTOCOL_VERSION,
        }
    }
}

impl ConnectOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Present `token` between the `Hello` and the `DescribeSchema`, as
    /// [`SchemaDrivenClient::connect_authenticated`] does.
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    /// Complete a TLS handshake (as `tls` describes) before the `Hello`.
    pub fn tls(mut self, tls: ClientTlsConfig) -> Self {
        self.tls = Some(tls);
        self
    }

    /// Offer at most protocol `version` in the `Hello` (`NLC-FR-007`,
    /// ADR-0128): the server answers the lower of this and its own, so a
    /// client written before protocol 32 keeps seeing a nullable column's
    /// sentinel by connecting with `31`.
    pub fn max_protocol_version(mut self, version: u32) -> Self {
        self.max_protocol_version = version.min(PROTOCOL_VERSION);
        self
    }

    /// Require a `Hello` reply — the default since v0.89.0 (`RVW-FR-003`,
    /// ADR-0110): a server that closes the connection under the `Hello`
    /// is reported as `ClientError::Frame(FrameError::Io(..))`, never
    /// reconnected to without one. Kept for callers that set it
    /// explicitly before it became the default.
    pub fn require_hello(mut self) -> Self {
        self.require_hello = true;
        self
    }

    /// `FR-026`'s pre-hello fallback, opt-in since v0.89.0 (`RVW-FR-003`,
    /// ADR-0110): a server that closes the connection under the `Hello`
    /// with no reply is reconnected to once without a `Hello` and spoken
    /// to at protocol version 1. Only for a `SERVER-001` v0.9.1 server,
    /// which no shipped binary is; against a current server this turns a
    /// refused connect (`ADR-0104`, a silent close past the refusal
    /// pool) into a version-1 session with no error.
    pub fn allow_pre_hello_fallback(mut self) -> Self {
        self.require_hello = false;
        self
    }
}

/// The one place plaintext and TLS differ. `rusty_tls::TlsStream` cannot
/// be split into independent read/write halves the way `TcpStream::try_clone`
/// allows (the same finding `src/server/mod.rs`'s `ReadHalf`/`WriteHalf`
/// resolved server-side), so the client keeps a single stream and writes
/// each frame through the `BufReader`'s `get_mut` — a request/response
/// protocol never reads and writes at once, and each frame is assembled
/// into one buffer first so the stream sees one `write_all` per request,
/// exactly what the pre-v0.12.0 `BufWriter` + `flush` produced.
enum Transport {
    Plain(TcpStream),
    Tls(Box<rusty_tls::TlsStream<TcpStream>>),
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Transport::Plain(s) => s.read(buf),
            Transport::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Transport::Plain(s) => s.write(buf),
            Transport::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Transport::Plain(s) => s.flush(),
            Transport::Tls(s) => s.flush(),
        }
    }
}

/// An open transaction session on a [`SchemaDrivenClient`] (`FR-024`,
/// ADR-0024) — see this module's own "Transaction sessions" section.
/// Borrows the client for its lifetime; [`Session::commit`] and
/// [`Session::rollback`] consume it, and `Drop` rolls back a session
/// neither was called on (best effort: an I/O error there is ignored,
/// since the server discards the session on disconnect anyway).
pub struct Session<'a> {
    client: &'a mut SchemaDrivenClient,
    open: bool,
    read_your_writes: bool,
    validate_on_stage: bool,
    snapshot_isolation: bool,
    mvcc_isolation: bool,
}

/// How to open a session with [`SchemaDrivenClient::begin_with`]: each
/// option is a `Request::BeginWith` flag bit and is gated on the protocol
/// version that introduced it (compatibility rule 4) — `read_your_writes`
/// on 5 (`FR-028`), `validate_on_stage` on 6 (`FR-030`),
/// `snapshot_isolation` on 7 (`ISO-FR-001`), `mvcc_isolation` on 27
/// (`MVCC2-FR-004`/`011`, `ADR-0072`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionOptions {
    read_your_writes: bool,
    validate_on_stage: bool,
    snapshot_isolation: bool,
    mvcc_isolation: bool,
    strict_commit: bool,
}

impl SessionOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// The session's own point reads see its staged writes (`RYW-FR-002`).
    pub fn read_your_writes(mut self) -> Self {
        self.read_your_writes = true;
        self
    }

    /// Each write is validated as it is staged and refused with the code
    /// `commit` would have reported, nothing staged (`STV-FR-001`).
    pub fn validate_on_stage(mut self) -> Self {
        self.validate_on_stage = true;
        self
    }

    /// Every `GetById` on this session records the value it returned;
    /// `commit` fails with `ErrorCode::Conflict` if any of them changed
    /// under another connection's commit since (`ISO-FR-001`–`003`).
    pub fn snapshot_isolation(mut self) -> Self {
        self.snapshot_isolation = true;
        self
    }

    /// Real multi-version concurrency control (`MVCC2-FR-004`/`005`,
    /// `ADR-0072`) — `Memory`/`Entity`/`Relation` only, `ErrorCode::
    /// Unsupported` on any other table. `GetById` on this session answers
    /// as of the snapshot taken at `Begin`, unaffected by any later
    /// commit from another connection — a session or an ordinary
    /// single-shot/atomic-batch write. `commit` fails with
    /// `ErrorCode::Conflict` if any key this session staged was written
    /// by anyone else since that snapshot.
    pub fn mvcc_isolation(mut self) -> Self {
        self.mvcc_isolation = true;
        self
    }

    /// A strict session (`STC-FR-003`, `ADR-0133`, protocol 35): record
    /// writes and updates stage in one list, `get` answers the record as
    /// that list would leave it, and `commit` applies it all or nothing
    /// including soft outcomes — the first op that would be `Duplicate`,
    /// `NotFound`, `GuardFailed` or `AlreadyLinked` fails it with
    /// `ClientError::TransactionFailed` and nothing is written. Stands
    /// alone: combined with another option the server answers
    /// `ErrorCode::Unsupported`.
    pub fn strict_commit(mut self) -> Self {
        self.strict_commit = true;
        self
    }

    fn flags(self) -> u32 {
        (if self.read_your_writes {
            SESSION_READ_YOUR_WRITES
        } else {
            0
        }) | (if self.validate_on_stage {
            SESSION_VALIDATE_ON_STAGE
        } else {
            0
        }) | (if self.snapshot_isolation {
            SESSION_SNAPSHOT_ISOLATION
        } else {
            0
        }) | (if self.mvcc_isolation {
            SESSION_MVCC_ISOLATION
        } else {
            0
        }) | (if self.strict_commit {
            SESSION_STRICT_COMMIT
        } else {
            0
        })
    }

    /// The protocol version the chosen options need.
    fn required_version(self) -> u32 {
        if self.strict_commit {
            35
        } else if self.mvcc_isolation {
            27
        } else if self.snapshot_isolation {
            7
        } else if self.validate_on_stage {
            6
        } else if self.read_your_writes {
            5
        } else {
            3
        }
    }
}

impl Session<'_> {
    /// Stage a write (`SESS-FR-002`): the same client-side capability
    /// checks as [`SchemaDrivenClient::update`], then `Request::UpdateField`
    /// answered `Response::Staged` — the returned index is the write's
    /// position in the batch [`Session::commit`] will apply, and the one a
    /// `TransactionFailed` would name. Nothing is applied here; the
    /// server validates at commit. `ErrorCode::SessionFull` once
    /// `MAX_STAGED_OPS` are staged (the session stays open).
    pub fn update(
        &mut self,
        id: RecordId,
        field_name: &str,
        value: ScanValue,
    ) -> Result<u32, ClientError> {
        let field = self.client.field(field_name)?;
        if !field.capabilities.update {
            return Err(ClientError::Unsupported("update on this field"));
        }
        let tag = field.tag;
        match self.client.roundtrip(Request::UpdateField {
            id,
            field: tag,
            value,
        })? {
            Response::Staged { index } => Ok(index),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Staged")),
        }
    }

    /// Stage one whole-record write beside the session's updates
    /// (`TXS-FR-003`, ADR-0130, protocol 33): the request is the same
    /// single-shot one, and the server stages it, answering `Staged`. On a
    /// session that asked for read-your-writes, snapshot isolation or
    /// real MVCC it is `Server(Unsupported, _)` (whole-record overlays are a
    /// later phase). [`ClientError::Unsupported`]`("session record writes")`
    /// below 33, no frame sent.
    fn stage_record_write(&mut self, request: Request) -> Result<u32, ClientError> {
        if self.client.server_protocol_version() < 33 {
            return Err(ClientError::Unsupported("session record writes"));
        }
        match self.client.roundtrip(request)? {
            Response::Staged { index } => Ok(index),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Staged")),
        }
    }

    /// Stage an insert (`TXS-FR-003`); fields named as
    /// [`SchemaDrivenClient::insert`] names them.
    pub fn insert(
        &mut self,
        id: RecordId,
        fields: &[(&str, ScanValue)],
    ) -> Result<u32, ClientError> {
        let fields = self.client.tag_fields(fields)?;
        self.stage_record_write(Request::Insert { id, fields })
    }

    /// Stage a whole-record replace (`TXS-FR-003`).
    pub fn replace(
        &mut self,
        id: RecordId,
        fields: &[(&str, ScanValue)],
    ) -> Result<u32, ClientError> {
        let fields = self.client.tag_fields(fields)?;
        self.stage_record_write(Request::Replace { id, fields })
    }

    /// Stage a delete (`TXS-FR-003`). A batch does not cascade into other
    /// tables (`WriteBatch`'s own rule).
    pub fn delete(&mut self, id: RecordId) -> Result<u32, ClientError> {
        self.stage_record_write(Request::Delete { id })
    }

    /// Stage an edge under a relation label (`TXS-FR-003`).
    pub fn link(
        &mut self,
        left: RecordId,
        right: RecordId,
        relation: &str,
    ) -> Result<u32, ClientError> {
        self.stage_record_write(Request::Link {
            left,
            right,
            relation: relation.to_string(),
        })
    }

    /// [`Session::commit`], returning what a session with record writes
    /// reports per staged op (`TXS-FR-004`): one [`WriteResult`] each, in
    /// staged order. Empty for a session that staged only updates. A
    /// `Duplicate`/`NotFound`/`GuardFailed` outcome is a result, not an
    /// error, exactly as in an atomic `WriteBatch`: the ops beside it still
    /// applied — unless the session was opened with
    /// [`SessionOptions::strict_commit`] (`ADR-0133`), where any of them
    /// fails the commit and nothing is written.
    pub fn commit_results(mut self) -> Result<Vec<WriteResult>, ClientError> {
        self.open = false;
        match self.client.roundtrip(Request::Commit)? {
            Response::Ok => Ok(Vec::new()),
            Response::BatchResults { results } => Ok(results),
            Response::TransactionFailed {
                index,
                code,
                message,
            } => Err(ClientError::TransactionFailed {
                index,
                code,
                message,
            }),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse(
                "Ok, BatchResults or TransactionFailed",
            )),
        }
    }

    /// Apply every staged write in one batch and close the session.
    ///
    /// `Ok(())` means the batch was applied, not that every write was: a
    /// session that staged record writes gets one outcome per op back, and
    /// `commit` discards them. A write whose outcome was
    /// `Duplicate`/`NotFound`/`GuardFailed` did not apply, while the ops
    /// beside it did. Call [`Session::commit_results`] to see those
    /// outcomes, or open the session with [`SessionOptions::strict_commit`]
    /// (`ADR-0133`) so any of them fails the whole commit.
    /// [`ClientError::TransactionFailed`] means nothing was written.
    pub fn commit(mut self) -> Result<(), ClientError> {
        self.open = false;
        match self.client.roundtrip(Request::Commit)? {
            Response::Ok => Ok(()),
            // `TXS-FR-004`: a session that staged record writes answers its
            // per-op results; `commit` drops them, `commit_results` keeps them.
            Response::BatchResults { .. } => Ok(()),
            Response::TransactionFailed {
                index,
                code,
                message,
            } => Err(ClientError::TransactionFailed {
                index,
                code,
                message,
            }),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse(
                "Ok, BatchResults or TransactionFailed",
            )),
        }
    }

    /// Full-record read through this session (`RYW-FR-007`): on a
    /// session opened by [`SchemaDrivenClient::begin_read_your_writes`]
    /// the record carries this session's staged writes (`RYW-FR-002`);
    /// on a plain [`SchemaDrivenClient::begin`] session it is committed
    /// state, exactly [`SchemaDrivenClient::get`]. Fields come back named.
    pub fn get(&mut self, id: RecordId) -> Result<Option<Vec<(String, ScanValue)>>, ClientError> {
        self.client.get(id)
    }

    /// [`SchemaDrivenClient::query`] through this session — a `Session`
    /// borrows the client mutably, so this is the only way to run a
    /// `Query`/`Aggregate` while one is open. Unlike [`Session::get`],
    /// this is **never** overlaid with the session's own staged writes
    /// and **never** tracked into a snapshot-isolated session's read set
    /// — both are set-shaped reads, the same "only `GetById`" line
    /// `RYW-FR`/`ISO-FR-002` already draw (`SQL-FR-009`/`AGG-FR-009`,
    /// ADR-0034/ADR-0035): always committed state, on every session kind.
    pub fn query(&mut self, sql: &str) -> Result<QueryResult, ClientError> {
        self.client.query(sql)
    }

    /// Whether this session was opened with read-your-writes.
    pub fn read_your_writes(&self) -> bool {
        self.read_your_writes
    }

    /// Whether this session validates each write as it is staged — on
    /// such a session [`Session::update`] returns [`ClientError::Server`]
    /// with the code `commit` would have reported, and stages nothing.
    pub fn validate_on_stage(&self) -> bool {
        self.validate_on_stage
    }

    /// Whether this session tracks a read set for `commit` to re-check
    /// (`ISO-FR-001`) — on such a session, [`Session::commit`] can fail
    /// with `ErrorCode::Conflict` if a tracked `get` changed under
    /// another connection's commit before this one landed.
    pub fn snapshot_isolation(&self) -> bool {
        self.snapshot_isolation
    }

    /// Whether this session uses real MVCC (`MVCC2-FR-004`, `ADR-0072`)
    /// — on such a session, [`Session::get`] answers as of the snapshot
    /// taken at `Begin`, and [`Session::commit`] can fail with
    /// `ErrorCode::Conflict` if a key this session staged was written by
    /// anyone else since.
    pub fn mvcc_isolation(&self) -> bool {
        self.mvcc_isolation
    }

    /// Discard every staged write and close the session.
    pub fn rollback(mut self) -> Result<(), ClientError> {
        self.open = false;
        let resp = self.client.roundtrip(Request::Rollback)?;
        SchemaDrivenClient::expect_ok(resp)
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        if self.open {
            let _ = self.client.roundtrip(Request::Rollback);
        }
    }
}

/// One [`QueryResult::Rows`] row: the record's id and its selected
/// fields, named not tagged — named purely to keep that variant's own
/// shape readable, not a type a caller needs to spell out.
pub type QueryRow = (RecordId, Vec<(String, ScanValue)>);

/// One write in a [`SchemaDrivenClient::write_batch`] call (`WBT-FR-004`,
/// ADR-0060) — the name-keyed analogue of the wire [`WriteOp`]: field
/// names (and a `ReplaceIf` guard by field name) that the client
/// resolves to tags before sending. Borrows its field slices so a caller
/// building a batch pays no owned allocation per op.
pub enum BatchOp<'a> {
    Insert {
        id: RecordId,
        fields: &'a [(&'a str, ScanValue)],
    },
    Replace {
        id: RecordId,
        fields: &'a [(&'a str, ScanValue)],
    },
    ReplaceIf {
        id: RecordId,
        fields: &'a [(&'a str, ScanValue)],
        guard: (&'a str, CompareOp, ScanValue),
    },
    Delete {
        id: RecordId,
    },
    Link {
        left: RecordId,
        right: RecordId,
        relation: &'a str,
    },
    /// `TXS-FR-002` (ADR-0130, protocol 33): one field update, named as
    /// [`SchemaDrivenClient::update`] names it.
    UpdateField {
        id: RecordId,
        field: &'a str,
        value: ScanValue,
    },
}

/// [`SchemaDrivenClient::fetch_snapshot_at`]'s answer (`CHL-FR-005`,
/// ADR-0131): the table's files and, for a table with a change log, the
/// log's `(epoch, seq)` at the instant they were copied.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotAt {
    pub files: Vec<(String, Vec<u8>)>,
    pub position: Option<(u64, u64)>,
}

/// Whether a file name a server sent is safe to join under any directory on any
/// platform (`CSN-FR-005`, `RGM-FR-008`): one plain component that no operating
/// system's path syntax can turn into something else. Decided on the text, not by
/// the host's `Path` parser, so a Windows-style name is refused on Linux too and
/// the answer is the same everywhere. Refused: the empty name, `.` and `..`; the
/// separators `/` and `\\`; `:` (a drive prefix such as `C:escape`, or a
/// stream); the wildcards and reserved characters `* ? " < > |`; control
/// characters; a trailing `.` or space (Windows strips them, so `..` is not the
/// only dot entry); a name over 255 bytes; and a Windows device name (`CON`,
/// `NUL`, `COM1`, ... with or without an extension).
pub fn is_plain_file_name(name: &str) -> bool {
    const RESERVED: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    if name.is_empty() || name == "." || name == ".." || name.len() > 255 {
        return false;
    }
    if name
        .chars()
        .any(|c| c.is_control() || RESERVED.contains(&c))
        || name.ends_with(['.', ' '])
    {
        return false;
    }
    // Windows reads `CON.txt` and `CON .txt` as the device too.
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let numbered = |prefix: &str| {
        let Some((head, digit)) = stem.split_at_checked(prefix.len()) else {
            return false;
        };
        let mut digit = digit.chars();
        head.eq_ignore_ascii_case(prefix)
            && matches!(
                (digit.next(), digit.next()),
                (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
            )
    };
    !(DEVICES.iter().any(|d| stem.eq_ignore_ascii_case(d)) || numbered("COM") || numbered("LPT"))
}

/// [`SchemaDrivenClient::fetch_snapshot_chunked`]'s answer (`CSN-FR-005`,
/// ADR-0136): what was written, and the change log's `(epoch, seq)` the copy
/// agrees with (`None` for a table with no log).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotDownload {
    pub files: u64,
    pub bytes: u64,
    pub position: Option<(u64, u64)>,
}

/// [`SchemaDrivenClient::fetch_since`]'s answer (`CHL-FR-004`, ADR-0131):
/// `entries` are consecutive commit units, the first being sequence number
/// `first`; `head` is the log's last sequence number now. A standby applies
/// each entry as one atomic `WriteBatch`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeBatch {
    pub epoch: u64,
    pub first: u64,
    pub head: u64,
    pub entries: Vec<Vec<WriteOp>>,
}

/// One [`QueryResult::Groups`] row: one group's `GROUP BY` key values and
/// computed aggregate values, named and ordered exactly as the original
/// `SELECT` list — not the wire's own `key`/`values` split, which the
/// SQL text never has to mirror (`SELECT breed, COUNT(*) FROM dog GROUP
/// BY breed` puts `breed` before `COUNT(*)` in the output regardless of
/// which order `Request::Aggregate` carries them in). `AGG-FR-002`,
/// ADR-0035.
pub type AggregateRow = Vec<(String, ScanValue)>;

/// [`SchemaDrivenClient::query`]'s result. A parsed query with no
/// aggregate column and no `GROUP BY` clause compiles to
/// `Request::Query` and answers [`QueryResult::Rows`], exactly as
/// `ADR-0034` already does; one using either compiles to
/// `Request::Aggregate` and answers [`QueryResult::Groups`] instead. The
/// two response shapes genuinely differ — a group has no [`RecordId`],
/// so there is no honest way to force it into a [`QueryRow`] — this is a
/// real sum type, not a synthetic id or a second method duplicating this
/// one's own name resolution. `AGG-FR-002`, ADR-0035.
#[derive(Debug, Clone, PartialEq)]
pub enum QueryResult {
    Rows(Vec<QueryRow>),
    Groups(Vec<AggregateRow>),
    /// `JOIN-FR-006` (ADR-0044, protocol 12): a `JOIN` query's rows —
    /// two records per row, so a third shape rather than a synthetic
    /// fold into [`QueryResult::Rows`].
    Joined(Vec<JoinedRowNamed>),
}

/// What [`SchemaDrivenClient::replace_if`] did (`GRD-FR-006`, ADR-0054):
/// the three normal outcomes of a guarded replace, kept apart so a
/// last-writer-wins merge can insert on `NotFound`, move on after
/// `Refused`, and count `Replaced` — none of them is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardedReplace {
    /// The guard held; the record is the new version.
    Replaced,
    /// The guard did not hold against the stored record; nothing written.
    Refused,
    /// `id` has no record; nothing written, the guard never evaluated.
    NotFound,
}

/// One [`QueryResult::Joined`] row: both records' ids, and the selected
/// fields of both sides named `alias.field` in `SELECT`-list order
/// (`"a.label"`, `"b.label"`; for `SELECT *`, every left field then every
/// right field). `JOIN-FR-006`, ADR-0044.
#[derive(Debug, Clone, PartialEq)]
pub struct JoinedRowNamed {
    pub left_id: RecordId,
    pub right_id: RecordId,
    pub fields: Vec<(String, ScanValue)>,
}

/// The SQL keyword an [`AggregateFn`] parses from — used to build a
/// synthesized output column label (`SUM(amount)`) and error messages,
/// the same text a caller would have typed. `AGG-FR-002`, ADR-0035.
fn aggregate_fn_name(func: AggregateFn) -> &'static str {
    match func {
        AggregateFn::Count => "COUNT",
        AggregateFn::Sum => "SUM",
        AggregateFn::Avg => "AVG",
        AggregateFn::Min => "MIN",
        AggregateFn::Max => "MAX",
    }
}

/// [`SchemaDrivenClient::query`]'s own resolution step (`SQL-FR-002`):
/// turn one parsed `WHERE`-clause literal into the [`ScanValue`] its
/// field's real [`ValueKind`] demands — `U32`/`I64`/`Bool`/`Str` each
/// accept exactly one [`sql::Literal`] shape; `StrList` accepts none (a
/// list-kinded field is read-only, `ENT4-FR-004`); anything else,
/// including a `U32` literal too large to fit, is a client-side
/// `ClientError::Sql`, never a round trip.
fn resolve_literal(
    field_name: &str,
    kind: ValueKind,
    literal: &sql::Literal,
) -> Result<ScanValue, ClientError> {
    match (kind, literal) {
        (ValueKind::U32, sql::Literal::Number(n)) => {
            u32::try_from(*n).map(ScanValue::U32).map_err(|_| {
                ClientError::Sql(format!(
                    "{field_name}: {n} does not fit in this field's u32 type"
                ))
            })
        }
        (ValueKind::I64, sql::Literal::Number(n)) => Ok(ScanValue::I64(*n)),
        (ValueKind::Bool, sql::Literal::Bool(b)) => Ok(ScanValue::Bool(*b)),
        (ValueKind::Str, sql::Literal::Str(s)) => Ok(ScanValue::Str(s.clone())),
        // `NLC-FR-006` (ADR-0128): `IS [NOT] NULL` — any kind; the server
        // says whether the field is nullable.
        (_, sql::Literal::Null) => Ok(ScanValue::Null),
        _ => Err(ClientError::Sql(format!(
            "{field_name}: this literal does not match the field's type ({kind:?})"
        ))),
    }
}

/// A real client to one server/query-layer domain, built entirely from
/// what [`Request::DescribeSchema`] reports at connect time — see this
/// module's own doc comment.
pub struct SchemaDrivenClient {
    stream: BufReader<Transport>,
    schema: DomainSchema,
    /// `JOIN-FR-006`: what `ON` may name — fetched at connect when the
    /// negotiated version is ≥ 12, empty otherwise.
    relations: Vec<RelationDescriptor>,
    server_protocol_version: u32,
    /// `TBL-FR-009` (ADR-0050): the table this connection selected with
    /// [`Self::use_table`] — `None` until then (the server's primary,
    /// whose name the client does not need to know).
    current_table: Option<String>,
    /// `TBL-FR-009`: other tables' schemas, fetched once each for a
    /// cross-table `JOIN` (see [`Self::schema_of`]).
    table_schemas: HashMap<String, DomainSchema>,
    /// `WCB-FR-001` (ADR-0103): the row cap the most recent `Query`'s
    /// answer was clamped to, when the server said it was — see
    /// [`Self::last_clamp`].
    last_clamp: Option<u64>,
}

impl SchemaDrivenClient {
    /// Connects, disables Nagle's algorithm (`SERVER-001-FR-006` — see
    /// `src/server/mod.rs`'s own doc comment for why this isn't optional
    /// for this protocol's synchronous request/response shape), sends
    /// `Request::Hello` as the very first frame and keeps the negotiated
    /// protocol version (`PROTO-FR-007`; see this module's own doc
    /// comment for what a pre-hello server looks like from here), then
    /// immediately sends `Request::DescribeSchema` and keeps the result
    /// for every subsequent field-name lookup this client does.
    ///
    /// Against a `ServeOptions`-configured server this fails with
    /// `ClientError::Server(ErrorCode::Unauthenticated, ..)` — the schema
    /// fetch itself is gated (`AUTH-FR-002`); use
    /// [`SchemaDrivenClient::connect_authenticated`] there.
    pub fn connect<A: ToSocketAddrs>(addr: A) -> Result<Self, ClientError> {
        Self::connect_with(addr, ConnectOptions::new())
    }

    /// [`SchemaDrivenClient::connect`] with `Request::Authenticate { token }`
    /// sent between the `Hello` and the `DescribeSchema` (`FR-021`), so the
    /// schema fetch runs on an authenticated connection. A token the
    /// server does not recognize fails here with
    /// `ClientError::Server(ErrorCode::Unauthenticated, ..)`; on a server
    /// with no tokens configured the `Authenticate` is a no-op
    /// (`AUTH-FR-007`) and this is exactly `connect`. See this module's
    /// own "Authentication" doc section.
    pub fn connect_authenticated<A: ToSocketAddrs>(
        addr: A,
        token: &str,
    ) -> Result<Self, ClientError> {
        Self::connect_with(addr, ConnectOptions::new().token(token))
    }

    /// The general constructor (`FR-022`): [`SchemaDrivenClient::connect`]
    /// and [`SchemaDrivenClient::connect_authenticated`] are this with
    /// `ConnectOptions::new()` and `ConnectOptions::new().token(..)`.
    /// With [`ConnectOptions::tls`] set, the TCP connection is wrapped in
    /// a `rusty_tls::TlsStream` first, so the `Hello`, any token, the
    /// schema fetch, and every later request travel encrypted; the
    /// handshake itself runs under the `Hello` (see this module's own
    /// "Transport encryption" section for how each failure surfaces).
    pub fn connect_with<A: ToSocketAddrs>(
        addr: A,
        options: ConnectOptions,
    ) -> Result<Self, ClientError> {
        let mut stream = Self::open_transport(&addr, &options)?;

        let server_protocol_version = match Self::exchange(
            &mut stream,
            &Request::Hello {
                protocol_version: options.max_protocol_version,
            },
        ) {
            Ok(Response::Hello { protocol_version }) => protocol_version,
            // `WCB-FR-002` (ADR-0103): a server at its connection cap
            // answers the connect itself with `Err { Busy }` and closes.
            Ok(Response::Err { code, message }) => return Err(ClientError::Server(code, message)),
            Ok(_) => return Err(ClientError::UnexpectedResponse("Hello")),
            // `FR-026`: the peer closed the connection under the `Hello`
            // with no reply — what a pre-hello server does. Reconnect
            // once, say nothing, and speak version 1 (see this module's
            // own "Protocol version" section for the heuristic's bounds).
            Err(ClientError::Frame(FrameError::Io(e)))
                if !options.require_hello && Self::peer_closed(&e) =>
            {
                stream = Self::open_transport(&addr, &options)?;
                1
            }
            Err(e) => return Err(e),
        };

        if let Some(token) = options.token {
            Self::expect_ok(Self::exchange(
                &mut stream,
                &Request::Authenticate { token },
            )?)?;
        }

        let schema = match Self::exchange(&mut stream, &Request::DescribeSchema)? {
            Response::Schema(schema) => schema,
            Response::Err { code, message } => return Err(ClientError::Server(code, message)),
            _ => return Err(ClientError::UnexpectedResponse("Schema")),
        };
        // `JOIN-FR-006` (ADR-0044): the relation list is protocol 12 —
        // never asked for below it (rule 4), so an older server is never
        // sent a frame it cannot decode.
        let relations = if server_protocol_version >= 12 {
            match Self::exchange(&mut stream, &Request::DescribeRelations)? {
                Response::Relations { relations } => relations,
                Response::Err { code, message } => return Err(ClientError::Server(code, message)),
                _ => return Err(ClientError::UnexpectedResponse("Relations")),
            }
        } else {
            Vec::new()
        };

        Ok(Self {
            stream,
            schema,
            relations,
            server_protocol_version,
            current_table: None,
            table_schemas: HashMap::new(),
            last_clamp: None,
        })
    }

    /// The TCP connection, `TCP_NODELAY`, and the TLS wrap `options`
    /// asks for — everything before the first frame. Called once, or
    /// twice when the `FR-026` fallback reconnects.
    fn open_transport<A: ToSocketAddrs>(
        addr: &A,
        options: &ConnectOptions,
    ) -> Result<BufReader<Transport>, ClientError> {
        let tcp = TcpStream::connect(addr).map_err(FrameError::from)?;
        tcp.set_nodelay(true).map_err(FrameError::from)?;
        let transport = match &options.tls {
            None => Transport::Plain(tcp),
            Some(tls) => {
                let stream = match &tls.identity {
                    None => rusty_tls::TlsStream::new(tcp, &tls.server_name, &tls.trust),
                    Some((chain, key)) => rusty_tls::TlsStream::new_with_client_identity(
                        tcp,
                        &tls.server_name,
                        &tls.trust,
                        chain.clone(),
                        key.clone(),
                    ),
                }
                .map_err(ClientError::Tls)?;
                Transport::Tls(Box::new(stream))
            }
        };
        Ok(BufReader::new(transport))
    }

    /// The I/O errors that mean "the peer closed on us" rather than
    /// "the network failed" — the only shape the `FR-026` fallback
    /// answers. Anything else under the `Hello` is returned as is.
    fn peer_closed(e: &io::Error) -> bool {
        matches!(
            e.kind(),
            io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::BrokenPipe
        )
    }

    /// One request, one response: the frame is assembled in memory and
    /// written through the reader's underlying stream in a single
    /// `write_all` (see [`Transport`]), then the reply is read back.
    fn exchange(stream: &mut BufReader<Transport>, req: &Request) -> Result<Response, ClientError> {
        let mut frame = Vec::new();
        framing::write_message(&mut frame, req)?;
        let transport = stream.get_mut();
        transport.write_all(&frame).map_err(FrameError::from)?;
        transport.flush().map_err(FrameError::from)?;
        Ok(framing::read_message(stream)?)
    }

    /// The server's answer to `Request::Authenticate`, folded to the
    /// client's own error shape: `Ok` is success, a typed `Err` is the
    /// server's verdict (a wrong token is `Unauthenticated`), anything
    /// else is a `dispatch`-level surprise.
    fn expect_ok(resp: Response) -> Result<(), ClientError> {
        match resp {
            Response::Ok => Ok(()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Ok")),
        }
    }

    /// Present `token` on this already-usable connection (`FR-021`). The
    /// server accepts `Authenticate` at any point, so this changes the
    /// connection's class for every request that follows — a `ReadOnly`
    /// connection becomes `ReadWrite` with a write token, and the reverse
    /// — and on a server with no tokens configured it is a no-op
    /// (`AUTH-FR-007`). A rejected token leaves the connection's class as
    /// it was and returns `ClientError::Server(ErrorCode::Unauthenticated,
    /// ..)`. This cannot make a fresh connection to an auth-configured
    /// server usable — [`SchemaDrivenClient::connect`] has already failed
    /// there; use [`SchemaDrivenClient::connect_authenticated`].
    pub fn authenticate(&mut self, token: &str) -> Result<(), ClientError> {
        let resp = self.roundtrip(Request::Authenticate {
            token: token.to_string(),
        })?;
        Self::expect_ok(resp)
    }

    /// The protocol version negotiated at connect time —
    /// `min(PROTOCOL_VERSION, the server's)`, so never above this build's
    /// own [`PROTOCOL_VERSION`] and never below 1. Equal to
    /// `PROTOCOL_VERSION` against a server from the same build.
    pub fn server_protocol_version(&self) -> u32 {
        self.server_protocol_version
    }

    /// `WCB-FR-001` (ADR-0103) as amended by `RVM-FR-002`/`003`
    /// (ADR-0111): whether the most recent [`Self::query`]'s answer was
    /// cut at the server's row cap — `Some(cap)` when it holds exactly
    /// `cap` rows and more may have matched, `None` when it is complete,
    /// took a path the cap never touches (a point read, `ORDER BY`, an
    /// aggregate, a join), failed, or the server speaks a protocol below
    /// 30 and cannot say. Reset at the start of every `query`.
    pub fn last_clamp(&self) -> Option<u64> {
        self.last_clamp
    }

    /// Open a transaction session on this connection (`FR-024`; see this
    /// module's own "Transaction sessions" section). Requires a server
    /// that negotiated protocol version 3 or later —
    /// `ClientError::Unsupported("session")` otherwise, before any frame is
    /// sent (compatibility rule 4). The server refuses a second `Begin`
    /// while one is open (`ErrorCode::SessionOpen`); the returned
    /// [`Session`] borrows this client mutably, so that cannot happen from
    /// safe use of this API.
    pub fn begin(&mut self) -> Result<Session<'_>, ClientError> {
        if self.server_protocol_version < 3 {
            return Err(ClientError::Unsupported("session"));
        }
        let resp = self.roundtrip(Request::Begin)?;
        Self::expect_ok(resp)?;
        Ok(Session {
            client: self,
            open: true,
            read_your_writes: false,
            validate_on_stage: false,
            snapshot_isolation: false,
            mvcc_isolation: false,
        })
    }

    /// Open a transaction session with [`SessionOptions`] (`FR-028`,
    /// `FR-030`) — `Request::BeginWith { flags }`. Each option is gated on
    /// the protocol version that introduced it:
    /// `ClientError::Unsupported("session options")` with no frame sent
    /// when the server negotiated below it (compatibility rule 4). With no
    /// options this is [`SchemaDrivenClient::begin`].
    pub fn begin_with(&mut self, options: SessionOptions) -> Result<Session<'_>, ClientError> {
        if self.server_protocol_version < options.required_version() {
            return Err(ClientError::Unsupported("session options"));
        }
        let flags = options.flags();
        let resp = if flags == 0 {
            self.roundtrip(Request::Begin)?
        } else {
            self.roundtrip(Request::BeginWith { flags })?
        };
        Self::expect_ok(resp)?;
        Ok(Session {
            client: self,
            open: true,
            read_your_writes: options.read_your_writes,
            validate_on_stage: options.validate_on_stage,
            snapshot_isolation: options.snapshot_isolation,
            mvcc_isolation: options.mvcc_isolation,
        })
    }

    /// Open a transaction session whose own point reads see its staged
    /// writes (`FR-028`, ADR-0027; see this module's own "Transaction
    /// sessions" section) — `Request::BeginWith { SESSION_READ_YOUR_WRITES }`.
    /// Requires a server that negotiated protocol version 5 or later —
    /// `ClientError::Unsupported("read-your-writes session")` otherwise,
    /// before any frame is sent (compatibility rule 4). Everything else is
    /// [`SchemaDrivenClient::begin`].
    pub fn begin_read_your_writes(&mut self) -> Result<Session<'_>, ClientError> {
        if self.server_protocol_version < 5 {
            return Err(ClientError::Unsupported("read-your-writes session"));
        }
        let resp = self.roundtrip(Request::BeginWith {
            flags: SESSION_READ_YOUR_WRITES,
        })?;
        Self::expect_ok(resp)?;
        Ok(Session {
            client: self,
            open: true,
            read_your_writes: true,
            validate_on_stage: false,
            snapshot_isolation: false,
            mvcc_isolation: false,
        })
    }

    /// The schema discovered at connect time — every field's name, wire
    /// type, and per-operation capability, plus which relation kinds this
    /// domain supports.
    pub fn schema(&self) -> &DomainSchema {
        &self.schema
    }

    /// `JOIN-FR-002`/`006` (ADR-0044): every relation a `JOIN … ON` may
    /// name on this domain, as the server reported at connect — empty on
    /// a server below protocol 12, and for a domain with no joinable
    /// relation (`Reminder`; `Order`, whose parent is another table).
    pub fn relations(&self) -> &[RelationDescriptor] {
        &self.relations
    }

    fn field(&self, name: &str) -> Result<&FieldDescriptor, ClientError> {
        Self::field_in(&self.schema, name)
    }

    /// Field names resolved to tags, in order (`TXS-FR-003`).
    fn tag_fields(
        &self,
        fields: &[(&str, ScanValue)],
    ) -> Result<Vec<(FieldRef, ScanValue)>, ClientError> {
        fields
            .iter()
            .map(|(name, value)| Ok((self.field(name)?.tag, value.clone())))
            .collect()
    }

    /// [`Self::field`] against an arbitrary schema — another table's,
    /// for the right side of a cross-table `JOIN` (`TBL-FR-009`).
    fn field_in<'s>(
        schema: &'s DomainSchema,
        name: &str,
    ) -> Result<&'s FieldDescriptor, ClientError> {
        schema
            .fields
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| ClientError::UnknownField(name.to_string()))
    }

    fn roundtrip(&mut self, req: Request) -> Result<Response, ClientError> {
        // `RGM-FR-005` (ADR-0121), compatibility rule 4: a value variant
        // is never sent to a server negotiated below the version that
        // added it — an older server closes the connection on an unknown
        // index with no reply, which is worse than a local error.
        if self.server_protocol_version < 31 && carries_null(&req) {
            return Err(ClientError::Unsupported("a Null value needs protocol 31"));
        }
        Self::exchange(&mut self.stream, &req)
    }

    /// Full-record read, `None` if `id` has no record. Fields come back
    /// named, not tagged — `(name, value)` pairs, in whatever order the
    /// server returned them (fixed per adapter, not re-sorted here).
    pub fn get(&mut self, id: RecordId) -> Result<Option<Vec<(String, ScanValue)>>, ClientError> {
        match self.roundtrip(Request::GetById { id })? {
            Response::Record { fields, .. } => {
                let named = fields
                    .into_iter()
                    .map(|(tag, value)| {
                        let name = self
                            .schema
                            .fields
                            .iter()
                            .find(|f| f.tag == tag)
                            .map(|f| f.name.clone())
                            .unwrap_or_else(|| tag.to_string());
                        (name, value)
                    })
                    .collect();
                Ok(Some(named))
            }
            Response::NotFound => Ok(None),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Record or NotFound")),
        }
    }

    /// Equality filter by field name. Checked against the discovered
    /// schema first — `Err(ClientError::Unsupported)`, no round trip, if
    /// this field isn't `filter_eq`-capable.
    pub fn filter_eq(
        &mut self,
        field_name: &str,
        value: ScanValue,
    ) -> Result<Vec<RecordId>, ClientError> {
        let field = self.field(field_name)?;
        if !field.capabilities.filter_eq {
            return Err(ClientError::Unsupported("filter_eq on this field"));
        }
        let tag = field.tag;
        match self.roundtrip(Request::FilterEq { field: tag, value })? {
            Response::RecordList { records } => Ok(records),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("RecordList")),
        }
    }

    /// Every record's value for a scannable field, by name.
    pub fn scan(&mut self, field_name: &str) -> Result<Vec<ScanValue>, ClientError> {
        let field = self.field(field_name)?;
        if !field.capabilities.scan {
            return Err(ClientError::Unsupported("scan on this field"));
        }
        let tag = field.tag;
        match self.roundtrip(Request::ScanField { field: tag })? {
            Response::ScanValues { values } => Ok(values),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("ScanValues")),
        }
    }

    /// A real, minimal SQL `SELECT`/`GROUP BY`/aggregate-function/
    /// `ORDER BY` query — tokenized and parsed entirely client-side,
    /// never sent as text on the wire (`SQL-FR-001`/`002`/`003`,
    /// ADR-0034; `AGG-FR-001`–`003`, ADR-0035; `OBY-FR-001`–`004`,
    /// ADR-0061; see `src/server/sql.rs`'s own grammar and each design
    /// document). A parsed query with no `ORDER BY`, no aggregate
    /// column, and no `GROUP BY` clause compiles to `Request::Query`
    /// and answers [`QueryResult::Rows`], exactly as `ADR-0034` already
    /// does — zero change to that path; one using `GROUP BY`/an
    /// aggregate function compiles to `Request::Aggregate` and answers
    /// [`QueryResult::Groups`] instead (`AGG-FR-002`); one using `ORDER
    /// BY` — mutually exclusive with `WHERE`/`JOIN`/`GROUP BY`/an
    /// aggregate column, refused at parse time otherwise
    /// (`OBY-FR-002`) — compiles to one or more `Request::Page` calls
    /// and still answers [`QueryResult::Rows`] (`OBY-FR-004`,
    /// `docs/design/SERVER-SQL-ORDER-BY-DESIGN.md`). A syntax error
    /// (`ClientError::Sql`), an unknown column (`ClientError::
    /// UnknownField`, matching every other name-addressed method), a
    /// `WHERE`/aggregate-argument literal or field kind that doesn't
    /// fit, an ordering comparator against a `Str`/`Bool` field, a
    /// plain `SELECT`-list column missing from `GROUP BY`, `SELECT *`
    /// alongside `GROUP BY`/an aggregate column, or an `ORDER BY` field
    /// that isn't `U32`/`I64` are each resolved — and rejected, where
    /// invalid — entirely client-side, no round trip. A plain query
    /// needs protocol version 8 or later; `GROUP BY`/an aggregate
    /// function needs version 9; `ORDER BY` needs version 20 —
    /// `ClientError::Unsupported("sql query"/"sql aggregate"/"order
    /// by")`, no frame sent, otherwise (`SQL-FR-010`, `AGG-FR-010`,
    /// `OBY-FR-003`).
    pub fn query(&mut self, sql: &str) -> Result<QueryResult, ClientError> {
        let parsed = sql::parse(sql).map_err(|e| ClientError::Sql(e.to_string()))?;
        // `RVM-FR-003` (ADR-0111): every `query` starts unclamped; only a
        // `RowsClamped` answer on the wire path sets it.
        self.last_clamp = None;
        if parsed.join.is_some() {
            return self.query_join(parsed).map(QueryResult::Joined);
        }
        if parsed.order_by.is_some() {
            return self.query_ordered(parsed).map(QueryResult::Rows);
        }
        let is_aggregate = !parsed.group_by.is_empty()
            || matches!(&parsed.columns, sql::ParsedColumns::Named(items)
                if items.iter().any(|item| matches!(item, sql::ParsedColumnItem::Aggregate { .. })));

        if is_aggregate {
            self.query_aggregate(parsed).map(QueryResult::Groups)
        } else {
            if self.server_protocol_version < 8 {
                return Err(ClientError::Unsupported("sql query"));
            }
            self.query_rows(parsed).map(QueryResult::Rows)
        }
    }

    fn query_rows(&mut self, parsed: sql::ParsedQuery) -> Result<Vec<QueryRow>, ClientError> {
        let select = match parsed.columns {
            sql::ParsedColumns::All => Selection::All,
            sql::ParsedColumns::Named(items) => {
                let mut tags: Vec<FieldRef> = Vec::with_capacity(items.len());
                for item in &items {
                    // A qualifier on a non-`JOIN` query was validated by the
                    // parser to be the `FROM` alias — the same field.
                    let name = match item {
                        sql::ParsedColumnItem::Plain(name)
                        | sql::ParsedColumnItem::Qualified { name, .. } => name,
                        sql::ParsedColumnItem::Aggregate { .. } => {
                            unreachable!("query() routes any aggregate column to query_aggregate")
                        }
                    };
                    tags.push(self.field(name)?.tag);
                }
                Selection::Fields(tags)
            }
        };
        // `SID-FR-001`/`002` (ADR-0090): `WHERE id = '<uuid>'` is a point
        // read — one `GetById`, the other predicates re-checked here with
        // the server's own evaluator, the `SELECT` list applied — with no
        // wire change; `id` is never a schema field of any shipped domain.
        let (by_id, rest) = self.split_id_conditions(&parsed.conditions)?;
        let filter = self.resolve_filter(&rest)?;
        if let Some(id) = by_id {
            if parsed.limit == Some(0) {
                return Ok(Vec::new());
            }
            return match self.roundtrip(Request::GetById { id })? {
                Response::Record { id, fields }
                    if filter.iter().all(|p| predicate_matches(&fields, p)) =>
                {
                    let named = fields
                        .into_iter()
                        .filter(|(tag, _)| match &select {
                            Selection::All => true,
                            Selection::Fields(tags) => tags.contains(tag),
                        })
                        .map(|(tag, value)| (self.field_name(tag), value))
                        .collect();
                    Ok(vec![(id, named)])
                }
                Response::Record { .. } | Response::NotFound => Ok(Vec::new()),
                Response::Err { code, message } => Err(ClientError::Server(code, message)),
                _ => Err(ClientError::UnexpectedResponse("Record")),
            };
        }

        // `WCB-FR-001` (ADR-0103): `RowsClamped` is `Rows` plus the cap;
        // the cap is kept for `last_clamp`, the rows go the same way.
        let rows = match self.roundtrip(Request::Query {
            select,
            filter,
            limit: parsed.limit,
        })? {
            Response::Rows { rows } => {
                self.last_clamp = None;
                rows
            }
            Response::RowsClamped { rows, cap } => {
                self.last_clamp = Some(cap);
                rows
            }
            Response::Err { code, message } => return Err(ClientError::Server(code, message)),
            _ => return Err(ClientError::UnexpectedResponse("Rows")),
        };
        Ok(rows
            .into_iter()
            .map(|(id, fields)| {
                let named = fields
                    .into_iter()
                    .map(|(tag, value)| (self.field_name(tag), value))
                    .collect();
                (id, named)
            })
            .collect())
    }

    /// `OBY-FR-003`/`004` (ADR-0061); `FPG-FR-005`/`006` (ADR-0068):
    /// compiles an `ORDER BY`-bearing `ParsedQuery` — mutually exclusive
    /// with `JOIN`/`GROUP BY`/an aggregate column, enforced at parse
    /// time (`OBY-FR-002`) — to one or more `Request::Page` calls
    /// (ADR-0055, protocol 20) when `conditions` is empty, or
    /// `Request::FilteredPage` calls (ADR-0068, protocol 26) when it
    /// isn't, projecting each full row down to the `SELECT` list before
    /// returning, since neither request has a `Selection` argument of
    /// its own. `LIMIT n` compiles to exactly one round trip; no
    /// `LIMIT` walks the whole table in fixed-size pages until one
    /// returns fewer rows than requested (the walk's own exhaustion
    /// signal, `docs/design/SERVER-PAGE-DESIGN.md`'s "the empty page
    /// ends a walk" generalized to "a short page ends a walk") — a
    /// materially different, multi-round-trip cost from every other
    /// `SELECT`, named in `docs/design/SERVER-SQL-ORDER-BY-DESIGN.md`/
    /// `SERVER-FILTERED-PAGE-DESIGN.md` rather than hidden.
    /// `ClientError::Unsupported("order by")` for a non-`U32`/`I64`
    /// field or below protocol 20 (rule 4), `("order by with filter")`
    /// for a non-empty `WHERE` below protocol 26, `("order by limit")`
    /// for `LIMIT 0` — all client-side, no frame sent — and
    /// `ClientError::UnknownField` for an unknown `ORDER BY`, `WHERE`,
    /// or `SELECT`-list field, matching `query_rows`'s own posture.
    fn query_ordered(&mut self, parsed: sql::ParsedQuery) -> Result<Vec<QueryRow>, ClientError> {
        const ORDER_BY_PAGE_CHUNK: u64 = 1_000;

        if self.server_protocol_version < 20 {
            return Err(ClientError::Unsupported("order by"));
        }
        let order_by_name = parsed
            .order_by
            .as_ref()
            .expect("query() routes only ORDER-BY-bearing queries here")
            .clone();
        let descriptor = self.field(&order_by_name)?;
        if !matches!(descriptor.value_kind, ValueKind::U32 | ValueKind::I64) {
            return Err(ClientError::Unsupported("order by"));
        }
        let order_by_tag = descriptor.tag;
        // `FPG-FR-005`/`006` (ADR-0068): resolved client-side, no round
        // trip, matching `query_rows`'s own posture — empty when the
        // query has no `WHERE` clause, the identical `Vec::new()` shape
        // `fetch_page` always effectively had.
        let filter = self.resolve_filter(&parsed.conditions)?;

        // Resolve the SELECT list now, before any round trip, matching
        // `query_rows`'s own posture — `Page` returns every field, so
        // this is a client-side projection applied after each page.
        let projected_names: Option<Vec<String>> = match &parsed.columns {
            sql::ParsedColumns::All => None,
            sql::ParsedColumns::Named(items) => {
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    let name = match item {
                        sql::ParsedColumnItem::Plain(name)
                        | sql::ParsedColumnItem::Qualified { name, .. } => name,
                        sql::ParsedColumnItem::Aggregate { .. } => unreachable!(
                            "validate_order_by refuses an aggregate column alongside ORDER BY"
                        ),
                    };
                    self.field(name)?;
                    names.push(name.clone());
                }
                Some(names)
            }
        };

        // `PGD-FR-006` (ADR-0089): `DESC` needs protocol 28, refused
        // client-side with no frame sent, `order by`'s own posture.
        let descending = parsed.descending;
        if descending && self.server_protocol_version < 28 {
            return Err(ClientError::Unsupported("order by desc"));
        }
        let mut rows: Vec<QueryRow> = Vec::new();
        match parsed.limit {
            Some(0) => return Err(ClientError::Unsupported("order by limit")),
            Some(limit) => {
                rows.extend(self.fetch_ordered_page(
                    order_by_tag,
                    None,
                    limit as u64,
                    &filter,
                    descending,
                )?);
            }
            None => {
                let mut after = None;
                loop {
                    let page = self.fetch_ordered_page(
                        order_by_tag,
                        after.take(),
                        ORDER_BY_PAGE_CHUNK,
                        &filter,
                        descending,
                    )?;
                    let page_len = page.len() as u64;
                    if let Some((id, fields)) = page.last() {
                        let value = fields
                            .iter()
                            .find(|(name, _)| *name == order_by_name)
                            .map(|(_, v)| v.clone())
                            .expect("Page/FilteredPage return every field of each record");
                        after = Some((value, *id));
                    }
                    rows.extend(page);
                    if page_len < ORDER_BY_PAGE_CHUNK {
                        break;
                    }
                }
            }
        }

        if let Some(names) = projected_names {
            rows = rows
                .into_iter()
                .map(|(id, fields)| {
                    let projected = names
                        .iter()
                        .filter_map(|name| {
                            fields
                                .iter()
                                .find(|(field_name, _)| field_name == name)
                                .cloned()
                        })
                        .collect();
                    (id, projected)
                })
                .collect();
        }
        Ok(rows)
    }

    /// One `Request::Page` round trip translated to named fields —
    /// shared by `query_ordered`'s `LIMIT` and no-`LIMIT` paths.
    fn fetch_page(
        &mut self,
        order_by: FieldRef,
        after: Option<(ScanValue, RecordId)>,
        limit: u64,
    ) -> Result<Vec<QueryRow>, ClientError> {
        match self.roundtrip(Request::Page {
            order_by,
            after,
            limit,
        })? {
            Response::Rows { rows } => Ok(rows
                .into_iter()
                .map(|(id, fields)| {
                    let named = fields
                        .into_iter()
                        .map(|(tag, value)| (self.field_name(tag), value))
                        .collect();
                    (id, named)
                })
                .collect()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Rows")),
        }
    }

    /// `FPG-FR-006` (ADR-0068): `query_ordered`'s single call site for
    /// one page — routes to [`Self::fetch_page`] when `filter` is empty
    /// (the exact call `query_ordered` always made before this round;
    /// the unfiltered fast path is untouched) or
    /// [`Self::fetch_filtered_page`] when it isn't. Both signal
    /// exhaustion identically: a page shorter than requested.
    fn fetch_ordered_page(
        &mut self,
        order_by: FieldRef,
        cursor: Option<(ScanValue, RecordId)>,
        limit: u64,
        filter: &[Predicate],
        descending: bool,
    ) -> Result<Vec<QueryRow>, ClientError> {
        // `PGD-FR-006` (ADR-0089): the descending twins carry the same
        // fields under `before`; `Rows` back either way.
        let request = match (filter.is_empty(), descending) {
            (true, false) => return self.fetch_page(order_by, cursor, limit),
            (false, false) => {
                return self.fetch_filtered_page(order_by, cursor, limit, filter.to_vec())
            }
            (true, true) => Request::PageDesc {
                order_by,
                before: cursor,
                limit,
            },
            (false, true) => Request::FilteredPageDesc {
                order_by,
                before: cursor,
                limit,
                filter: filter.to_vec(),
            },
        };
        match self.roundtrip(request)? {
            Response::Rows { rows } => Ok(rows
                .into_iter()
                .map(|(id, fields)| {
                    let named = fields
                        .into_iter()
                        .map(|(tag, value)| (self.field_name(tag), value))
                        .collect();
                    (id, named)
                })
                .collect()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Rows")),
        }
    }

    /// One `Request::FilteredPage` round trip translated to named
    /// fields — `fetch_page`'s own shape plus `filter`. `FPG-FR-007`
    /// (ADR-0068): `ClientError::Unsupported("order by with filter")`
    /// below protocol 26, client-side, no frame sent — `query_ordered`'s
    /// own version-gate posture for `order by` itself.
    fn fetch_filtered_page(
        &mut self,
        order_by: FieldRef,
        after: Option<(ScanValue, RecordId)>,
        limit: u64,
        filter: Vec<Predicate>,
    ) -> Result<Vec<QueryRow>, ClientError> {
        if self.server_protocol_version < 26 {
            return Err(ClientError::Unsupported("order by with filter"));
        }
        match self.roundtrip(Request::FilteredPage {
            order_by,
            after,
            limit,
            filter,
        })? {
            Response::Rows { rows } => Ok(rows
                .into_iter()
                .map(|(id, fields)| {
                    let named = fields
                        .into_iter()
                        .map(|(tag, value)| (self.field_name(tag), value))
                        .collect();
                    (id, named)
                })
                .collect()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Rows")),
        }
    }

    /// `JOIN-FR-005`/`006` (ADR-0044): compiles a `JOIN`-bearing
    /// `ParsedQuery` to `Request::Join` and translates
    /// `Response::JoinedRows` back to [`JoinedRowNamed`]s with
    /// alias-qualified names in `SELECT`-list order. Every refusal below
    /// is client-side with no frame sent: the version gate (rule 4), a
    /// right table that is not the `FROM` table (ADR-0045 territory), an
    /// `ON` name the server did not list, and a listed relation whose
    /// rows live in another table.
    fn query_join(&mut self, parsed: sql::ParsedQuery) -> Result<Vec<JoinedRowNamed>, ClientError> {
        if self.server_protocol_version < 12 {
            return Err(ClientError::Unsupported("sql join"));
        }
        let join = parsed
            .join
            .expect("query() routes only JOIN-bearing queries here");
        // `TBL-FR-009` (ADR-0050): a `JOIN` naming another table is a
        // cross-table join — the relation's descriptor must name exactly
        // that table, and the right side compiles against *its* schema.
        let cross_table = !join.table.eq_ignore_ascii_case(&parsed.table);
        let descriptor = match self.relations.iter().find(|r| r.name == join.relation) {
            Some(r) => r.clone(),
            None => {
                return Err(ClientError::Sql(format!(
                    "ON {}: not a relation this domain lists (see SchemaDrivenClient::relations)",
                    join.relation
                )))
            }
        };
        let relation = descriptor.kind.clone();
        let right_table = match (&descriptor.target_table, cross_table) {
            (None, false) => None,
            (None, true) => {
                return Err(ClientError::Sql(format!(
                    "JOIN {}: ON {} joins rows of the FROM table ({}), not another table",
                    join.table, join.relation, parsed.table
                )))
            }
            (Some(target), false) => {
                return Err(ClientError::Sql(format!(
                    "ON {}: this relation's rows live in another table ({target}) — JOIN {target} to reach them",
                    join.relation
                )))
            }
            (Some(target), true) if *target == join.table => Some(target.clone()),
            (Some(target), true) => {
                return Err(ClientError::Sql(format!(
                    "JOIN {}: ON {} joins rows of the {target} table, not {}",
                    join.table, join.relation, join.table
                )))
            }
        };
        let right_schema = match &right_table {
            Some(table) => self.schema_of(table)?,
            None => self.schema.clone(),
        };

        let left_alias = parsed.alias.clone().unwrap_or_else(|| parsed.table.clone());
        let right_alias = join.alias.clone().unwrap_or_else(|| join.table.clone());
        let is_left = |qualifier: &str| qualifier.eq_ignore_ascii_case(&left_alias);

        // The output plan: which side, which tag, and the qualified label.
        enum Side {
            Left,
            Right,
        }
        let (left, right, plan): (Selection, Selection, Vec<(Side, FieldRef, String)>) =
            match parsed.columns {
                sql::ParsedColumns::All => {
                    let mut plan = Vec::new();
                    for f in &self.schema.fields {
                        plan.push((Side::Left, f.tag, format!("{left_alias}.{}", f.name)));
                    }
                    for f in &right_schema.fields {
                        plan.push((Side::Right, f.tag, format!("{right_alias}.{}", f.name)));
                    }
                    (Selection::All, Selection::All, plan)
                }
                sql::ParsedColumns::Named(items) => {
                    let mut left_tags = Vec::new();
                    let mut right_tags = Vec::new();
                    let mut plan = Vec::with_capacity(items.len());
                    for item in items {
                        let sql::ParsedColumnItem::Qualified { qualifier, name } = item else {
                            unreachable!("the parser requires qualified, non-aggregate columns in a JOIN query")
                        };
                        let label = format!("{qualifier}.{name}");
                        if is_left(&qualifier) {
                            let tag = self.field(&name)?.tag;
                            left_tags.push(tag);
                            plan.push((Side::Left, tag, label));
                        } else {
                            let tag = Self::field_in(&right_schema, &name)?.tag;
                            right_tags.push(tag);
                            plan.push((Side::Right, tag, label));
                        }
                    }
                    (
                        Selection::Fields(left_tags),
                        Selection::Fields(right_tags),
                        plan,
                    )
                }
            };

        let (left_conditions, right_conditions): (Vec<_>, Vec<_>) = parsed
            .conditions
            .into_iter()
            .partition(|c| c.qualifier.as_deref().is_some_and(is_left));
        let left_filter = self.resolve_filter(&left_conditions)?;
        let right_filter = Self::resolve_filter_in(&right_schema, &right_conditions)?;

        match self.roundtrip(Request::Join(JoinSpec {
            relation,
            right_table,
            left,
            right,
            left_filter,
            right_filter,
            limit: parsed.limit,
        }))? {
            Response::JoinedRows { rows } => Ok(rows
                .into_iter()
                .map(|row| {
                    let fields = plan
                        .iter()
                        .filter_map(|(side, tag, label)| {
                            let source = match side {
                                Side::Left => &row.left,
                                Side::Right => &row.right,
                            };
                            source
                                .iter()
                                .find(|(t, _)| t == tag)
                                .map(|(_, v)| (label.clone(), v.clone()))
                        })
                        .collect();
                    JoinedRowNamed {
                        left_id: row.left_id,
                        right_id: row.right_id,
                        fields,
                    }
                })
                .collect()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("JoinedRows")),
        }
    }

    /// `AGG-FR-002`/`003`/`010`: compiles a `GROUP BY`/aggregate-bearing
    /// `ParsedQuery` to `Request::Aggregate` and translates
    /// `Response::Groups` back to [`AggregateRow`]s in the original
    /// `SELECT`-list order — not the wire's own `key`/`values` split.
    fn query_aggregate(
        &mut self,
        parsed: sql::ParsedQuery,
    ) -> Result<Vec<AggregateRow>, ClientError> {
        if self.server_protocol_version < 9 {
            return Err(ClientError::Unsupported("sql aggregate"));
        }
        let items = match parsed.columns {
            sql::ParsedColumns::Named(items) => items,
            sql::ParsedColumns::All => {
                return Err(ClientError::Sql(
                    "SELECT * cannot be combined with GROUP BY or an aggregate function".into(),
                ))
            }
        };

        let mut group_by = Vec::with_capacity(parsed.group_by.len());
        for name in &parsed.group_by {
            let descriptor = self.field(name)?;
            // `ENT4-FR-004` (ADR-0041): a list is never a group key — the
            // server would answer `Malformed`; refuse here, no round trip.
            if descriptor.value_kind == ValueKind::StrList {
                return Err(ClientError::Sql(format!(
                    "{name}: GROUP BY needs a scalar field, not StrList"
                )));
            }
            group_by.push(descriptor.tag);
        }

        enum OutputColumn {
            Key(String, FieldRef),
            Agg(String, usize),
        }
        let mut aggregates: Vec<AggregateSpec> = Vec::new();
        let mut plan: Vec<OutputColumn> = Vec::with_capacity(items.len());
        for item in items {
            match item {
                sql::ParsedColumnItem::Plain(name)
                | sql::ParsedColumnItem::Qualified { name, .. } => {
                    if !parsed.group_by.contains(&name) {
                        return Err(ClientError::Sql(format!(
                            "{name}: every non-aggregated column must also appear in GROUP BY"
                        )));
                    }
                    let tag = self.field(&name)?.tag;
                    plan.push(OutputColumn::Key(name, tag));
                }
                sql::ParsedColumnItem::Aggregate { func, arg } => {
                    let (arg_label, field) = match arg {
                        sql::AggregateArg::Star => ("*".to_string(), None),
                        sql::AggregateArg::Field(name) => {
                            let descriptor = self.field(&name)?;
                            let kind = descriptor.value_kind;
                            if !matches!(kind, ValueKind::U32 | ValueKind::I64) {
                                return Err(ClientError::Sql(format!(
                                    "{name}: {} needs a U32 or I64 field, not {kind:?}",
                                    aggregate_fn_name(func)
                                )));
                            }
                            (name.clone(), Some(descriptor.tag))
                        }
                    };
                    let label = format!("{}({arg_label})", aggregate_fn_name(func));
                    let index = aggregates.len();
                    aggregates.push(AggregateSpec { func, field });
                    plan.push(OutputColumn::Agg(label, index));
                }
            }
        }

        let filter = self.resolve_filter(&parsed.conditions)?;

        match self.roundtrip(Request::Aggregate {
            group_by,
            filter,
            aggregates,
            limit: parsed.limit,
        })? {
            Response::Groups { groups } => Ok(groups
                .into_iter()
                .map(|group| {
                    plan.iter()
                        .map(|column| match column {
                            OutputColumn::Key(label, tag) => {
                                let value = group
                                    .key
                                    .iter()
                                    .find(|(t, _)| t == tag)
                                    .map(|(_, v)| v.clone())
                                    .expect(
                                        "evaluate_aggregate echoes every requested group_by field",
                                    );
                                (label.clone(), value)
                            }
                            OutputColumn::Agg(label, index) => {
                                (label.clone(), group.values[*index].clone())
                            }
                        })
                        .collect()
                })
                .collect()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Groups")),
        }
    }

    /// Shared by [`SchemaDrivenClient::query_rows`] and
    /// [`SchemaDrivenClient::query_aggregate`]: `WHERE`-clause resolution
    /// is identical either way (`SQL-FR-002`) — `Request::Aggregate`
    /// reuses `Predicate`/`CompareOp` from `Request::Query` unchanged.
    fn resolve_filter(
        &self,
        conditions: &[sql::ParsedCondition],
    ) -> Result<Vec<Predicate>, ClientError> {
        Self::resolve_filter_in(&self.schema, conditions)
    }

    /// `SID-FR-001` (ADR-0090): the one `id = '<uuid>'` condition, if
    /// written, split from the rest — only when the schema has no field
    /// called `id` (none shipped does; a domain that had one would keep
    /// it). `id` takes `=` and a UUID string literal only, at most once;
    /// anything else is [`ClientError::Sql`] with no frame sent.
    fn split_id_conditions(
        &self,
        conditions: &[sql::ParsedCondition],
    ) -> Result<(Option<RecordId>, Vec<sql::ParsedCondition>), ClientError> {
        if self.field("id").is_ok() {
            return Ok((None, conditions.to_vec()));
        }
        let mut by_id = None;
        let mut rest = Vec::with_capacity(conditions.len());
        for condition in conditions {
            if condition.name != "id" {
                rest.push(condition.clone());
                continue;
            }
            if condition.op != CompareOp::Eq {
                return Err(ClientError::Sql(
                    "id: only = is supported (a point read)".into(),
                ));
            }
            let sql::Literal::Str(text) = &condition.value else {
                return Err(ClientError::Sql(
                    "id: expected a UUID string literal".into(),
                ));
            };
            let id = RecordId::parse_str(text)
                .map_err(|_| ClientError::Sql(format!("id: {text:?} is not a UUID")))?;
            if by_id.replace(id).is_some() {
                return Err(ClientError::Sql("id: at most one id predicate".into()));
            }
        }
        Ok((by_id, rest))
    }

    /// [`Self::resolve_filter`] against an arbitrary schema
    /// (`TBL-FR-009`).
    fn resolve_filter_in(
        schema: &DomainSchema,
        conditions: &[sql::ParsedCondition],
    ) -> Result<Vec<Predicate>, ClientError> {
        let mut filter = Vec::with_capacity(conditions.len());
        for condition in conditions {
            let field = Self::field_in(schema, &condition.name)?;
            let tag = field.tag;
            let kind = field.value_kind;
            if condition.op.is_ordering() && !matches!(kind, ValueKind::U32 | ValueKind::I64) {
                return Err(ClientError::Sql(format!(
                    "{}: an ordering comparator (<, <=, >, >=) needs a U32 or I64 field, not {kind:?}",
                    condition.name
                )));
            }
            let value = resolve_literal(&condition.name, kind, &condition.value)?;
            filter.push(Predicate {
                field: tag,
                op: condition.op,
                value,
            });
        }
        Ok(filter)
    }

    /// A field's name, for a tag [`DomainSchema`] describes — falls back
    /// to the bare tag only for a tag the schema doesn't (which never
    /// happens through a real server, since every returned tag came from
    /// this same schema).
    fn field_name(&self, tag: FieldRef) -> String {
        self.schema
            .fields
            .iter()
            .find(|f| f.tag == tag)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| tag.to_string())
    }

    /// `Ok(true)` if `id` was found and updated, `Ok(false)` if `id` has
    /// no record.
    pub fn update(
        &mut self,
        id: RecordId,
        field_name: &str,
        value: ScanValue,
    ) -> Result<bool, ClientError> {
        let field = self.field(field_name)?;
        if !field.capabilities.update {
            return Err(ClientError::Unsupported("update on this field"));
        }
        let tag = field.tag;
        match self.roundtrip(Request::UpdateField {
            id,
            field: tag,
            value,
        })? {
            Response::Ok => Ok(true),
            Response::NotFound => Ok(false),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Ok or NotFound")),
        }
    }

    /// Add one record (`INS-FR-008`, ADR-0046, protocol 13): `id` is the
    /// caller's — the consumer mints its own on every path, and
    /// [`crate::generic::entity::entity_id`] exists for a derived one —
    /// and `fields` names every field of the domain by its schema name.
    /// Names are resolved through the discovered schema, so an unknown
    /// name is [`ClientError::UnknownField`] locally with no frame sent;
    /// no capability flag is consulted, because `update`/`scan`/
    /// `filter_eq` describe what can be done *to* a stored field, not
    /// whether it can be set at creation — every field can. A missing,
    /// repeated, or wrong-kind field, or a domain rule (`Reminder`'s
    /// `status` discriminant), is the server's `Malformed`; an id that
    /// already has a record is [`ClientError::Server`] with
    /// [`ErrorCode::Duplicate`]; a domain with no insert (`Dog`) is
    /// `Server(Unsupported, _)`. [`ClientError::Unsupported`]`("insert")`
    /// below 13 with no frame sent (rule 4). Never inside a
    /// [`Session`] — the server answers `SessionOpen`.
    pub fn insert(
        &mut self,
        id: RecordId,
        fields: &[(&str, ScanValue)],
    ) -> Result<(), ClientError> {
        if self.server_protocol_version() < 13 {
            return Err(ClientError::Unsupported("insert"));
        }
        let mut tagged = Vec::with_capacity(fields.len());
        for (name, value) in fields {
            tagged.push((self.field(name)?.tag, value.clone()));
        }
        match self.roundtrip(Request::Insert { id, fields: tagged })? {
            Response::Ok => Ok(()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Ok")),
        }
    }

    /// The server's table names and its primary (`TBL-FR-009`, ADR-0050,
    /// protocol 16). [`ClientError::Unsupported`]`("list_tables")` below
    /// 16 with no frame sent; a one-table server lists its one table.
    pub fn list_tables(&mut self) -> Result<(Vec<String>, String), ClientError> {
        if self.server_protocol_version < 16 {
            return Err(ClientError::Unsupported("list_tables"));
        }
        match self.roundtrip(Request::ListTables)? {
            Response::Tables { names, primary } => Ok((names, primary)),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Tables")),
        }
    }

    /// Select which of the server's tables every following request is
    /// served from (`TBL-FR-009`, ADR-0050, protocol 16). On `Ok` the
    /// schema and relation list are re-fetched, so [`Self::schema`],
    /// [`Self::relations`], and every name-resolving method describe the
    /// new table. An unknown name is `Server(Malformed, _)` with the
    /// table unchanged; inside a [`Session`] the server answers
    /// `SessionOpen`. [`ClientError::Unsupported`]`("use_table")` below
    /// 16 with no frame sent.
    pub fn use_table(&mut self, table: &str) -> Result<(), ClientError> {
        if self.server_protocol_version < 16 {
            return Err(ClientError::Unsupported("use_table"));
        }
        self.select_table(table)?;
        self.schema = match self.roundtrip(Request::DescribeSchema)? {
            Response::Schema(schema) => schema,
            Response::Err { code, message } => return Err(ClientError::Server(code, message)),
            _ => return Err(ClientError::UnexpectedResponse("Schema")),
        };
        self.relations = match self.roundtrip(Request::DescribeRelations)? {
            Response::Relations { relations } => relations,
            Response::Err { code, message } => return Err(ClientError::Server(code, message)),
            _ => return Err(ClientError::UnexpectedResponse("Relations")),
        };
        self.table_schemas
            .insert(table.to_string(), self.schema.clone());
        self.current_table = Some(table.to_string());
        Ok(())
    }

    /// The table selected with [`Self::use_table`], or `None` while the
    /// connection is on the server's primary (`TBL-FR-009`).
    pub fn table(&self) -> Option<&str> {
        self.current_table.as_deref()
    }

    /// One `Use` frame, nothing else — the connection's table changes,
    /// the cached schema does not.
    fn select_table(&mut self, table: &str) -> Result<(), ClientError> {
        match self.roundtrip(Request::Use {
            table: table.to_string(),
        })? {
            Response::Ok => Ok(()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Ok")),
        }
    }

    /// Another table's schema, for the right side of a cross-table
    /// `JOIN` (`TBL-FR-009`): fetched once by switching to it, describing
    /// it, and switching back (to the selected table, or to the primary
    /// by name), then cached for the connection's life.
    fn schema_of(&mut self, table: &str) -> Result<DomainSchema, ClientError> {
        if let Some(schema) = self.table_schemas.get(table) {
            return Ok(schema.clone());
        }
        if self.server_protocol_version < 16 {
            return Err(ClientError::Unsupported("cross-table join"));
        }
        let back_to = match &self.current_table {
            Some(current) => current.clone(),
            None => self.list_tables()?.1,
        };
        self.select_table(table)?;
        let described = self.roundtrip(Request::DescribeSchema);
        self.select_table(&back_to)?;
        let schema = match described? {
            Response::Schema(schema) => schema,
            Response::Err { code, message } => return Err(ClientError::Server(code, message)),
            _ => return Err(ClientError::UnexpectedResponse("Schema")),
        };
        self.table_schemas.insert(table.to_string(), schema.clone());
        Ok(schema)
    }

    /// Replace one record whole (`REP-FR-007`, ADR-0049, protocol 15):
    /// [`Self::insert`]'s exact shape over an id that already has a
    /// record — every field of the domain by schema name, resolved
    /// through the discovered schema ([`ClientError::UnknownField`]
    /// locally, no frame). `Ok(true)` when replaced, `Ok(false)` when
    /// `id` has no record (nothing written) — [`Self::update`]'s own
    /// shape. A missing, repeated, or wrong-kind field, or a domain rule,
    /// is the server's `Malformed`; a domain with no replace (`Dog`) is
    /// `Server(Unsupported, _)`. [`ClientError::Unsupported`]`("replace")`
    /// below 15 with no frame sent (rule 4). Never inside a [`Session`] —
    /// the server answers `SessionOpen`. Relation edges survive: a
    /// replaced record keeps every neighbor it had.
    pub fn replace(
        &mut self,
        id: RecordId,
        fields: &[(&str, ScanValue)],
    ) -> Result<bool, ClientError> {
        if self.server_protocol_version() < 15 {
            return Err(ClientError::Unsupported("replace"));
        }
        let mut tagged = Vec::with_capacity(fields.len());
        for (name, value) in fields {
            tagged.push((self.field(name)?.tag, value.clone()));
        }
        match self.roundtrip(Request::Replace { id, fields: tagged })? {
            Response::Ok => Ok(true),
            Response::NotFound => Ok(false),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Ok or NotFound")),
        }
    }

    /// Insert-or-replace (`REP-FR-007`, ADR-0049): the consumer's
    /// `entity_upsert` shape, built client-side from [`Self::insert`] and
    /// [`Self::replace`] with no wire primitive of its own — an insert
    /// first, and only on [`ErrorCode::Duplicate`] a replace. `Ok(true)`
    /// when the record was created, `Ok(false)` when an existing one was
    /// replaced. Two round trips at most and not atomic across them; the
    /// second call's `NotFound` is unreachable (this library has no
    /// runtime deletion) and reported as
    /// [`ClientError::UnexpectedResponse`] if it ever occurs.
    pub fn upsert(
        &mut self,
        id: RecordId,
        fields: &[(&str, ScanValue)],
    ) -> Result<bool, ClientError> {
        match self.insert(id, fields) {
            Ok(()) => Ok(true),
            Err(ClientError::Server(ErrorCode::Duplicate, _)) => {
                if self.replace(id, fields)? {
                    Ok(false)
                } else {
                    Err(ClientError::UnexpectedResponse("Ok after Duplicate"))
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Remove one record (`DEL-FR-008`, ADR-0051, protocol 17): `Ok(true)`
    /// when it is gone — durable before the reply, every edge touching it
    /// in its own table and in every other table's relation that targets
    /// this one gone with it — `Ok(false)` when `id` has no record
    /// ([`Self::update`]'s shape). A domain with no delete (`Dog`) is
    /// `Server(Unsupported, _)`. [`ClientError::Unsupported`]`("delete")`
    /// below 17 with no frame sent (rule 4). Never inside a [`Session`] —
    /// the server answers `SessionOpen`. The id may be inserted again.
    pub fn delete(&mut self, id: RecordId) -> Result<bool, ClientError> {
        if self.server_protocol_version() < 17 {
            return Err(ClientError::Unsupported("delete"));
        }
        match self.roundtrip(Request::Delete { id })? {
            Response::Ok => Ok(true),
            Response::NotFound => Ok(false),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Ok or NotFound")),
        }
    }

    /// Replace one record whole **only if `guard` holds against the
    /// stored record** (`GRD-FR-006`, ADR-0054, protocol 19):
    /// [`Self::replace`]'s exact shape plus a guard `(field, op, value)`
    /// resolved through the discovered schema — the comparison and the
    /// write happen under the server's write lock, so this is the atomic
    /// compare-and-replace a client-side get-then-`replace` is not. The
    /// consumer's last-writer-wins merge is `("updated_at_unix_ms",
    /// CompareOp::Lt, ScanValue::I64(mine))`; a compare-and-swap on a
    /// version field is `CompareOp::Eq`. An ordering comparator on a
    /// field that is not `U32`/`I64` is refused locally
    /// ([`ClientError::Unsupported`]`("ordering guard")`, the `SQL-FR-010`
    /// rule), an unknown field [`ClientError::UnknownField`], both with
    /// no frame. [`ClientError::Unsupported`]`("replace_if")` below 19
    /// (rule 4). Server refusals as for `replace`, plus the server's
    /// `Malformed` for a guard value of the wrong kind.
    pub fn replace_if(
        &mut self,
        id: RecordId,
        fields: &[(&str, ScanValue)],
        guard: (&str, CompareOp, ScanValue),
    ) -> Result<GuardedReplace, ClientError> {
        if self.server_protocol_version() < 19 {
            return Err(ClientError::Unsupported("replace_if"));
        }
        let mut tagged = Vec::with_capacity(fields.len());
        for (name, value) in fields {
            tagged.push((self.field(name)?.tag, value.clone()));
        }
        let (guard_field, op, value) = guard;
        let descriptor = self.field(guard_field)?;
        let orderable = matches!(descriptor.value_kind, ValueKind::U32 | ValueKind::I64);
        if op.is_ordering() && !orderable {
            return Err(ClientError::Unsupported("ordering guard"));
        }
        let guard = Predicate {
            field: descriptor.tag,
            op,
            value,
        };
        match self.roundtrip(Request::ReplaceIf {
            id,
            fields: tagged,
            guard,
        })? {
            Response::Ok => Ok(GuardedReplace::Replaced),
            Response::NotFound => Ok(GuardedReplace::NotFound),
            Response::Err {
                code: ErrorCode::GuardFailed,
                ..
            } => Ok(GuardedReplace::Refused),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse(
                "Ok, NotFound, or GuardFailed",
            )),
        }
    }

    /// One ordered keyset page (`PAG-FR-005`, ADR-0055, protocol 20):
    /// every record of the selected table sorted ascending by `order_by`
    /// (a `U32`/`I64` field, by schema name) with the id as the
    /// tie-break, strictly after `after` (`None` for the first page), at
    /// most `limit` rows, each with every field named. The last row's
    /// `(order_by value, id)` is the next call's `after`; a puller
    /// wanting everything after time *t* starts at `(t,
    /// RecordId::max())`. An unknown field is
    /// [`ClientError::UnknownField`], a non-orderable one
    /// [`ClientError::Unsupported`]`("page order")`, a zero `limit`
    /// [`ClientError::Unsupported`]`("page limit")`, all with no frame;
    /// [`ClientError::Unsupported`]`("page")` below 20 (rule 4). The
    /// server's `Malformed` for a cursor value of the wrong kind.
    pub fn page(
        &mut self,
        order_by: &str,
        after: Option<(ScanValue, RecordId)>,
        limit: usize,
    ) -> Result<Vec<QueryRow>, ClientError> {
        if self.server_protocol_version() < 20 {
            return Err(ClientError::Unsupported("page"));
        }
        let descriptor = self.field(order_by)?;
        if !matches!(descriptor.value_kind, ValueKind::U32 | ValueKind::I64) {
            return Err(ClientError::Unsupported("page order"));
        }
        if limit == 0 {
            return Err(ClientError::Unsupported("page limit"));
        }
        match self.roundtrip(Request::Page {
            order_by: descriptor.tag,
            after,
            limit: limit as u64,
        })? {
            Response::Rows { rows } => Ok(rows
                .into_iter()
                .map(|(id, fields)| {
                    let named = fields
                        .into_iter()
                        .map(|(tag, value)| (self.field_name(tag), value))
                        .collect();
                    (id, named)
                })
                .collect()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Rows")),
        }
    }

    /// `PGD-FR-006` (ADR-0089): [`Self::page`] walked the other way —
    /// every record sorted *descending* by `order_by` with the id as the
    /// tie-break, strictly before `before` (`None` for the first page,
    /// which starts at the greatest value), at most `limit` rows; the
    /// consumer's "latest N". The same client-side refusals as `page`;
    /// [`ClientError::Unsupported`]`("page desc")` below 28 (rule 4).
    pub fn page_desc(
        &mut self,
        order_by: &str,
        before: Option<(ScanValue, RecordId)>,
        limit: usize,
    ) -> Result<Vec<QueryRow>, ClientError> {
        if self.server_protocol_version() < 28 {
            return Err(ClientError::Unsupported("page desc"));
        }
        let descriptor = self.field(order_by)?;
        if !matches!(descriptor.value_kind, ValueKind::U32 | ValueKind::I64) {
            return Err(ClientError::Unsupported("page order"));
        }
        if limit == 0 {
            return Err(ClientError::Unsupported("page limit"));
        }
        self.fetch_ordered_page(descriptor.tag, before, limit as u64, &[], true)
    }

    /// How many edges the selected table holds under `relation`
    /// (`CNT-FR-004`, ADR-0057, protocol 21) — each undirected edge once,
    /// a cross-table label included; one round trip. A label the table
    /// has no relation under is the server's `Malformed`; a domain with no
    /// labelled relations `Server(Unsupported, _)`.
    /// [`ClientError::Unsupported`]`("count_edges")` below 21 (rule 4).
    pub fn count_edges(&mut self, relation: &str) -> Result<u64, ClientError> {
        if self.server_protocol_version() < 21 {
            return Err(ClientError::Unsupported("count_edges"));
        }
        match self.roundtrip(Request::CountEdges {
            relation: relation.to_string(),
        })? {
            Response::Count { count } => Ok(count),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Count")),
        }
    }

    /// The names of the selected table's nullable fields (`NLC-FR-005`,
    /// ADR-0128, protocol 32): fields a connection at 32 reads and writes
    /// as [`ScanValue::Null`] (SQL `IS NULL` tests them). One round trip;
    /// a table with none answers an empty list.
    /// [`ClientError::Unsupported`]`("describe_nullable")` below 32, no
    /// frame sent (rule 4).
    pub fn describe_nullable(&mut self) -> Result<Vec<String>, ClientError> {
        if self.server_protocol_version() < 32 {
            return Err(ClientError::Unsupported("describe_nullable"));
        }
        match self.roundtrip(Request::DescribeNullable)? {
            Response::NullableFields { tags } => Ok(tags
                .into_iter()
                .filter_map(|tag| self.schema.fields.iter().find(|f| f.tag == tag))
                .map(|f| f.name.clone())
                .collect()),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("NullableFields")),
        }
    }

    /// A batch of runtime writes in one request (`WBT-FR-004`, ADR-0060,
    /// protocol 22): the five single-shot writes carried together, field
    /// names resolved to tags here, answered one [`WriteResult`] per op
    /// in order. `atomic` selects the guarantee: `false` pipelined (each
    /// op stands on its own), `true` atomic (nothing applies unless every
    /// op passes precondition validation, and the batch is isolated under
    /// one write lock — not crash-atomic across the batch). An atomic
    /// precondition failure is [`ClientError::TransactionFailed`], naming
    /// the first failing op. [`ClientError::Unsupported`]`("write_batch")`
    /// below 22, [`ClientError::Unsupported`]`("write_batch size")` over
    /// `MAX_BATCH_OPS` ops, both with no frame; an unknown field name is
    /// [`ClientError::UnknownField`].
    pub fn write_batch(
        &mut self,
        ops: &[BatchOp],
        atomic: bool,
    ) -> Result<Vec<WriteResult>, ClientError> {
        if self.server_protocol_version() < 22 {
            return Err(ClientError::Unsupported("write_batch"));
        }
        if ops.len() > super::protocol::MAX_BATCH_OPS {
            return Err(ClientError::Unsupported("write_batch size"));
        }
        // `TXS-FR-002` (ADR-0130): `UpdateField` is a protocol-33 op (rule 4).
        if self.server_protocol_version() < 33
            && ops
                .iter()
                .any(|op| matches!(op, BatchOp::UpdateField { .. }))
        {
            return Err(ClientError::Unsupported("write_batch update"));
        }
        let mut wire = Vec::with_capacity(ops.len());
        for op in ops {
            wire.push(self.to_wire_op(op)?);
        }
        match self.roundtrip(Request::WriteBatch { ops: wire, atomic })? {
            Response::BatchResults { results } => Ok(results),
            Response::TransactionFailed {
                index,
                code,
                message,
            } => Err(ClientError::TransactionFailed {
                index,
                code,
                message,
            }),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("BatchResults")),
        }
    }

    /// Resolve one [`BatchOp`]'s field names (and a `ReplaceIf` guard) to
    /// tags, building the wire [`WriteOp`].
    fn to_wire_op(&self, op: &BatchOp) -> Result<WriteOp, ClientError> {
        let tagged = |this: &Self,
                      fields: &[(&str, ScanValue)]|
         -> Result<Vec<(FieldRef, ScanValue)>, ClientError> {
            let mut out = Vec::with_capacity(fields.len());
            for (name, value) in fields {
                out.push((this.field(name)?.tag, value.clone()));
            }
            Ok(out)
        };
        Ok(match op {
            BatchOp::Insert { id, fields } => WriteOp::Insert {
                id: *id,
                fields: tagged(self, fields)?,
            },
            BatchOp::Replace { id, fields } => WriteOp::Replace {
                id: *id,
                fields: tagged(self, fields)?,
            },
            BatchOp::ReplaceIf { id, fields, guard } => {
                let (guard_field, gop, gvalue) = guard;
                let descriptor = self.field(guard_field)?;
                let orderable = matches!(descriptor.value_kind, ValueKind::U32 | ValueKind::I64);
                if gop.is_ordering() && !orderable {
                    return Err(ClientError::Unsupported("ordering guard"));
                }
                WriteOp::ReplaceIf {
                    id: *id,
                    fields: tagged(self, fields)?,
                    guard: Predicate {
                        field: descriptor.tag,
                        op: *gop,
                        value: gvalue.clone(),
                    },
                }
            }
            BatchOp::Delete { id } => WriteOp::Delete { id: *id },
            BatchOp::UpdateField { id, field, value } => {
                let descriptor = self.field(field)?;
                if !descriptor.capabilities.update {
                    return Err(ClientError::Unsupported("update on this field"));
                }
                WriteOp::UpdateField {
                    id: *id,
                    field: descriptor.tag,
                    value: value.clone(),
                }
            }
            BatchOp::Link {
                left,
                right,
                relation,
            } => WriteOp::Link {
                left: *left,
                right: *right,
                relation: (*relation).to_string(),
            },
        })
    }

    /// Compact the selected table's files in place (`CMP-FR-007`,
    /// ADR-0052, protocol 18) and report what was reclaimed. Every other
    /// connection waits while it runs — an operator's call, not a
    /// per-write one. A domain with no compaction (`Dog`) is
    /// `Server(Unsupported, _)`. [`ClientError::Unsupported`]`("compact")`
    /// below 18 with no frame sent (rule 4). Never inside a [`Session`] —
    /// the server answers `SessionOpen`.
    pub fn compact(&mut self) -> Result<CompactionReport, ClientError> {
        if self.server_protocol_version() < 18 {
            return Err(ClientError::Unsupported("compact"));
        }
        match self.roundtrip(Request::Compact)? {
            Response::Compacted {
                records,
                slots_reclaimed,
                log_entries_folded,
                edge_logs_folded,
            } => {
                // `CompactionReport` is `#[non_exhaustive]` (paged-records
                // phase 3); the wire carries these four fields only.
                let mut report = CompactionReport::default();
                report.records = records as usize;
                report.slots_reclaimed = slots_reclaimed as usize;
                report.log_entries_folded = log_entries_folded as usize;
                report.edge_logs_folded = edge_logs_folded as usize;
                Ok(report)
            }
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Compacted")),
        }
    }

    /// Process-wide observability counters (`MET-FR-001`, ADR-0064,
    /// protocol 23) as Prometheus text exposition format. Any
    /// authenticated class, not just `ReadWrite` — observing process
    /// health is not a data write. [`ClientError::Unsupported`]`("metrics")`
    /// below 23, with no frame sent (rule 4).
    pub fn metrics(&mut self) -> Result<String, ClientError> {
        if self.server_protocol_version() < 23 {
            return Err(ClientError::Unsupported("metrics"));
        }
        match self.roundtrip(Request::Metrics)? {
            Response::Metrics { text } => Ok(text),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Metrics")),
        }
    }

    /// A live, lock-consistent snapshot copy of the selected table's
    /// files into the server's `SERVER_BACKUP_ROOT`-relative `name`
    /// (`BAK-FR-001`, ADR-0065, protocol 24) — `(files, bytes)` copied
    /// on success. `Server(Unsupported, _)` when the server has no
    /// backup root configured or this table has no known data
    /// directory; `Server(Storage, _)` for an existing target or an I/O
    /// failure mid-copy. [`ClientError::Unsupported`]`("backup")` below
    /// 24, with no frame sent (rule 4). Never inside a [`Session`] — the
    /// server answers `SessionOpen`.
    pub fn backup(&mut self, name: &str) -> Result<(u64, u64), ClientError> {
        if self.server_protocol_version() < 24 {
            return Err(ClientError::Unsupported("backup"));
        }
        match self.roundtrip(Request::Backup {
            name: name.to_string(),
        })? {
            Response::BackedUp { files, bytes } => Ok((files, bytes)),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("BackedUp")),
        }
    }

    /// A network-transferable, lock-consistent snapshot of every file
    /// the selected table's on-disk stack owns (`RPL-FR-001`/`RPL-FR-004`,
    /// ADR-0067, protocol 25) — `(file name, bytes)` pairs, ready to
    /// write into a fresh directory on this side of the wire.
    /// `Server(Unauthorized, _)` unless this connection authenticated
    /// with the server's `SERVER_AUTH_REPLICATION_TOKEN`, distinct from
    /// every `ReadOnly`/`ReadWrite` token — `ADR-0067` reopens
    /// `ADR-0065`'s own declined "ship bytes over the wire" option only
    /// behind this separate, opt-in credential. `Server(TooLarge, _)`
    /// when the table's on-disk size exceeds the server's configured
    /// ceiling, refused before any byte is read. [`ClientError::Unsupported`]`("fetch_snapshot")`
    /// below 25, with no frame sent (rule 4).
    pub fn fetch_snapshot(&mut self) -> Result<Vec<(String, Vec<u8>)>, ClientError> {
        if self.server_protocol_version() < 25 {
            return Err(ClientError::Unsupported("fetch_snapshot"));
        }
        match self.roundtrip(Request::FetchSnapshot)? {
            Response::Snapshot { files } | Response::SnapshotAt { files, .. } => Ok(files),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Snapshot")),
        }
    }

    /// [`Self::fetch_snapshot`] with the change log's position at the
    /// instant of the copy (`CHL-FR-005`, ADR-0131, protocol 34): a standby
    /// restored from `files` tails with [`Self::fetch_since`] from `seq` in
    /// `epoch`. `position` is `None` for a table with no change log (or a
    /// server below 34), which is a plain snapshot.
    pub fn fetch_snapshot_at(&mut self) -> Result<SnapshotAt, ClientError> {
        if self.server_protocol_version() < 25 {
            return Err(ClientError::Unsupported("fetch_snapshot"));
        }
        match self.roundtrip(Request::FetchSnapshot)? {
            Response::Snapshot { files } => Ok(SnapshotAt {
                files,
                position: None,
            }),
            Response::SnapshotAt { files, epoch, seq } => Ok(SnapshotAt {
                files,
                position: Some((epoch, seq)),
            }),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Snapshot")),
        }
    }

    /// [`Self::fetch_snapshot`] for a table of any size (`CSN-FR-005`,
    /// ADR-0136, protocol 36): the server stages a copy, and each file is
    /// streamed in chunks of at most [`MAX_CHUNK_BYTES`] straight into the
    /// existing directory `dir`, checked against the manifest's length and
    /// SHA-256 and synced. Memory is one chunk. A partial download leaves
    /// whatever was written for the caller to remove.
    /// `Server(Unauthorized, _)` without the replication token;
    /// `Server(Unsupported, _)` when the server has no `SERVER_SNAPSHOT_DIR`;
    /// `Server(TooLarge | Busy, _)` over the server's ceiling or while the
    /// table's one staged copy is held; [`ClientError::Snapshot`] for a local
    /// check or write failure; [`ClientError::Unsupported`] below 36.
    pub fn fetch_snapshot_chunked(&mut self, dir: &Path) -> Result<SnapshotDownload, ClientError> {
        if self.server_protocol_version() < 36 {
            return Err(ClientError::Unsupported("fetch_snapshot_chunked"));
        }
        let (snapshot, position, files) = match self.roundtrip(Request::BeginSnapshot)? {
            Response::SnapshotManifest {
                snapshot,
                position,
                files,
            } => (snapshot, position, files),
            Response::Err { code, message } => return Err(ClientError::Server(code, message)),
            _ => return Err(ClientError::UnexpectedResponse("SnapshotManifest")),
        };
        let downloaded = self.download_staged(snapshot, &files, dir);
        // Best effort: the server frees the copy when the connection closes.
        let _ = self.roundtrip(Request::EndSnapshot { snapshot });
        Ok(SnapshotDownload {
            files: files.len() as u64,
            bytes: downloaded?,
            position,
        })
    }

    fn download_staged(
        &mut self,
        snapshot: u64,
        files: &[(String, u64, [u8; 32])],
        dir: &Path,
    ) -> Result<u64, ClientError> {
        let local = |e: std::io::Error| ClientError::Snapshot(e.to_string());
        // Every name is checked before the first file is created or truncated:
        // the manifest is the server's word and decides where bytes land.
        if let Some((name, _, _)) = files.iter().find(|(name, _, _)| !is_plain_file_name(name)) {
            return Err(ClientError::Snapshot(format!(
                "the manifest names {name:?}, which is not a plain file name"
            )));
        }
        let mut total = 0u64;
        for (index, (name, len, digest)) in files.iter().enumerate() {
            let mut file = std::fs::File::create(dir.join(name)).map_err(local)?;
            let mut hasher = Sha256::new();
            let mut offset = 0u64;
            while offset < *len {
                let want = (*len - offset).min(u64::from(MAX_CHUNK_BYTES)) as u32;
                let request = Request::FetchChunk {
                    snapshot,
                    file: index as u32,
                    offset,
                    len: want,
                };
                let bytes = match self.roundtrip(request)? {
                    Response::Chunk { bytes } => bytes,
                    Response::Err { code, message } => {
                        return Err(ClientError::Server(code, message))
                    }
                    _ => return Err(ClientError::UnexpectedResponse("Chunk")),
                };
                if bytes.is_empty() || bytes.len() > want as usize {
                    return Err(ClientError::Snapshot(format!(
                        "{name}: a chunk of {} bytes where 1..={want} were due",
                        bytes.len()
                    )));
                }
                hasher.update(&bytes);
                file.write_all(&bytes).map_err(local)?;
                offset += bytes.len() as u64;
            }
            if <[u8; 32]>::from(hasher.finalize()) != *digest {
                return Err(ClientError::Snapshot(format!(
                    "{name}: the SHA-256 differs from the manifest's"
                )));
            }
            file.sync_all().map_err(local)?;
            total += len;
        }
        Ok(total)
    }

    /// The committed writes after sequence number `after` in the change log's
    /// `epoch` (`CHL-FR-004`, ADR-0131, protocol 34), at most `limit`.
    /// `Server(Unauthorized, _)` without the replication token;
    /// `Server(Unsupported, _)` for a table with no change log;
    /// `Server(Gone, _)` when the epoch is another or `after` is older than
    /// the log holds — resync from [`Self::fetch_snapshot_at`].
    /// [`ClientError::Unsupported`]`("fetch_since")` below 34, no frame sent.
    pub fn fetch_since(
        &mut self,
        epoch: u64,
        after: u64,
        limit: u32,
    ) -> Result<ChangeBatch, ClientError> {
        if self.server_protocol_version() < 34 {
            return Err(ClientError::Unsupported("fetch_since"));
        }
        match self.roundtrip(Request::FetchSince {
            epoch,
            after,
            limit,
        })? {
            Response::Changes {
                epoch,
                first,
                head,
                entries,
            } => Ok(ChangeBatch {
                epoch,
                first,
                head,
                entries,
            }),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Changes")),
        }
    }

    /// Add one edge between two records under a symmetric relation label
    /// (`LNK-FR-012`, ADR-0047, protocol 14). `Ok(())` whether the edge is
    /// new or was already present — insert-or-ignore, so a retry is
    /// safe. On an open-label domain (`Entity`) a label the server has
    /// not seen is created by this call; on a fixed-label domain
    /// (`Employee`) it must be one [`Self::relations`] lists, else the
    /// server's `Malformed`. A missing endpoint is `Server(RecordNotFound,
    /// _)`; a self-loop or an invalid label `Server(Malformed, _)`.
    /// [`ClientError::Unsupported`]`("Link on this domain")` locally when
    /// the schema reports `relations.neighbors: false`, and
    /// `Unsupported("link")` below 14, both with no frame sent. After a
    /// link under a label absent from the cached relation list, the list
    /// is re-fetched so a following `JOIN … ON <label>` compiles.
    pub fn link(
        &mut self,
        left: RecordId,
        right: RecordId,
        relation: &str,
    ) -> Result<(), ClientError> {
        if !self.schema.relations.neighbors {
            return Err(ClientError::Unsupported("Link on this domain"));
        }
        if self.server_protocol_version() < 14 {
            return Err(ClientError::Unsupported("link"));
        }
        match self.roundtrip(Request::Link {
            left,
            right,
            relation: relation.to_string(),
        })? {
            Response::Ok => {}
            Response::Err { code, message } => return Err(ClientError::Server(code, message)),
            _ => return Err(ClientError::UnexpectedResponse("Ok")),
        }
        if !self.relations.iter().any(|r| r.name == relation) {
            self.relations = match self.roundtrip(Request::DescribeRelations)? {
                Response::Relations { relations } => relations,
                Response::Err { code, message } => return Err(ClientError::Server(code, message)),
                _ => return Err(ClientError::UnexpectedResponse("Relations")),
            };
        }
        Ok(())
    }

    /// The directed relation's "one hop up" — see [`ParentLookup`]'s own
    /// doc comment for the three-way not-found/no-parent/parent
    /// distinction this preserves. `Err(ClientError::Unsupported)`
    /// locally if this domain has no directed relation at all.
    pub fn parent(&mut self, id: RecordId) -> Result<ParentLookup, ClientError> {
        if !self.schema.relations.parent_children {
            return Err(ClientError::Unsupported("Parent on this domain"));
        }
        match self.roundtrip(Request::Parent { id })? {
            Response::Id { id } => Ok(ParentLookup::Parent(id)),
            Response::NoParent => Ok(ParentLookup::NoParent),
            Response::NotFound => Ok(ParentLookup::ChildNotFound),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("Id, NoParent, or NotFound")),
        }
    }

    /// The directed relation's "one hop down".
    pub fn children(&mut self, id: RecordId) -> Result<Vec<RecordId>, ClientError> {
        if !self.schema.relations.parent_children {
            return Err(ClientError::Unsupported("Children on this domain"));
        }
        match self.roundtrip(Request::Children { id })? {
            Response::RecordList { records } => Ok(records),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("RecordList")),
        }
    }

    /// The symmetric relation.
    pub fn neighbors(&mut self, id: RecordId) -> Result<Vec<RecordId>, ClientError> {
        if !self.schema.relations.neighbors {
            return Err(ClientError::Unsupported("Neighbors on this domain"));
        }
        match self.roundtrip(Request::Neighbors { id })? {
            Response::RecordList { records } => Ok(records),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("RecordList")),
        }
    }

    /// `ENT2-FR-004` (ADR-0039, protocol 10): the symmetric relation,
    /// filtered to one named label — for a domain with more than one
    /// `SymmetricRelation`. `Err(ClientError::Server(ErrorCode::
    /// Malformed, ..))` for a label this domain doesn't have.
    /// `Err(ClientError::Unsupported)` locally, no round trip, on a
    /// connection negotiated below 10 or a domain with no symmetric
    /// relation at all — the same client-side gate [`Self::neighbors`]
    /// already uses.
    pub fn neighbors_by_relation(
        &mut self,
        id: RecordId,
        relation: &str,
    ) -> Result<Vec<RecordId>, ClientError> {
        if !self.schema.relations.neighbors {
            return Err(ClientError::Unsupported(
                "NeighborsByRelation on this domain",
            ));
        }
        if self.server_protocol_version < 10 {
            return Err(ClientError::Unsupported("neighbors_by_relation"));
        }
        match self.roundtrip(Request::NeighborsByRelation {
            id,
            relation: relation.to_string(),
        })? {
            Response::RecordList { records } => Ok(records),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("RecordList")),
        }
    }

    /// `ENT2-FR-005` (ADR-0039, protocol 10): every relation label this
    /// domain knows. `Err(ClientError::Unsupported)` locally, no round
    /// trip, on a connection negotiated below 10 or a domain with no
    /// symmetric relation at all.
    pub fn list_relation_kinds(&mut self) -> Result<Vec<String>, ClientError> {
        if !self.schema.relations.neighbors {
            return Err(ClientError::Unsupported("ListRelationKinds on this domain"));
        }
        if self.server_protocol_version < 10 {
            return Err(ClientError::Unsupported("list_relation_kinds"));
        }
        match self.roundtrip(Request::ListRelationKinds)? {
            Response::RelationKinds { kinds } => Ok(kinds),
            Response::Err { code, message } => Err(ClientError::Server(code, message)),
            _ => Err(ClientError::UnexpectedResponse("RelationKinds")),
        }
    }

    /// `ENT-FR-007`/`ENT-FR-008` (ADR-0037): bounded breadth-first graph
    /// walking from `id` (included at depth `0`), built entirely
    /// client-side over the existing [`Self::neighbors`] — no new
    /// `Request`/`Response`, the same "new client-side capability, zero
    /// new wire primitive" shape [`Self::query`]'s SQL parsing already
    /// established (ADR-0034). Stops at `max_depth` hops or `max_nodes`
    /// total visited ids, whichever comes first; both are caller-
    /// supplied with no crate-side default, since a traversal's right
    /// bound depends entirely on the caller's own graph and use case.
    ///
    /// The returned `visited: HashSet`-equivalent guard is required for
    /// correctness, not just efficiency: a symmetric relation trivially
    /// cycles (`A` relates to `B` relates to `A`), so an unguarded walk
    /// never terminates. Each id's hop distance is its true shortest
    /// path from `id`, since BFS visits ids in non-decreasing depth
    /// order and a later, deeper rediscovery of an already-visited id
    /// is simply skipped.
    ///
    /// `Err(ClientError::Unsupported("traverse"))` locally, no round
    /// trip, if this domain's schema reports `relations.neighbors:
    /// false` — the identical client-side gate [`Self::neighbors`]
    /// already uses. A [`Self::neighbors`] failure mid-walk is
    /// surfaced immediately, aborting the walk with whatever nodes it
    /// had already collected discarded — a partial BFS result is never
    /// returned as if complete.
    ///
    /// `relation` (`ENT2-FR-006`, ADR-0039, protocol 10): `None` walks
    /// every relation this domain has, unchanged from `ADR-0037`'s own
    /// behavior; `Some(label)` routes each hop through
    /// [`Self::neighbors_by_relation`] instead, following only that one
    /// named relation.
    pub fn traverse(
        &mut self,
        id: RecordId,
        max_depth: usize,
        max_nodes: usize,
        relation: Option<&str>,
    ) -> Result<Vec<(RecordId, usize)>, ClientError> {
        if !self.schema.relations.neighbors {
            return Err(ClientError::Unsupported("traverse"));
        }
        let mut visited: HashMap<RecordId, usize> = HashMap::new();
        visited.insert(id, 0);
        let mut frontier = vec![id];
        for depth in 0..max_depth {
            if visited.len() >= max_nodes {
                break;
            }
            let mut next_frontier = Vec::new();
            for node in frontier {
                if visited.len() >= max_nodes {
                    break;
                }
                let neighbors = match relation {
                    Some(label) => self.neighbors_by_relation(node, label)?,
                    None => self.neighbors(node)?,
                };
                for neighbor in neighbors {
                    if visited.len() >= max_nodes {
                        break;
                    }
                    if let Entry::Vacant(e) = visited.entry(neighbor) {
                        e.insert(depth + 1);
                        next_frontier.push(neighbor);
                    }
                }
            }
            frontier = next_frontier;
        }
        let mut result: Vec<(RecordId, usize)> = visited.into_iter().collect();
        result.sort_by_key(|(_, depth)| *depth);
        Ok(result)
    }
}

/// `RGM-FR-005` (ADR-0121): whether `req` carries a [`ScanValue::Null`]
/// anywhere a value can sit — a field list, a predicate, a transaction
/// op, a guard, a page cursor. Every value-bearing request variant is
/// listed; a variant with no value is `false`.
fn carries_null(req: &Request) -> bool {
    fn null(v: &ScanValue) -> bool {
        matches!(v, ScanValue::Null)
    }
    fn fields(fields: &[(FieldRef, ScanValue)]) -> bool {
        fields.iter().any(|(_, v)| null(v))
    }
    fn preds(filter: &[Predicate]) -> bool {
        filter.iter().any(|p| null(&p.value))
    }
    fn cursor(c: &Option<(ScanValue, RecordId)>) -> bool {
        c.as_ref().is_some_and(|(v, _)| null(v))
    }
    match req {
        Request::Insert { fields: f, .. } | Request::Replace { fields: f, .. } => fields(f),
        Request::ReplaceIf {
            fields: f, guard, ..
        } => fields(f) || null(&guard.value),
        Request::UpdateField { value, .. } | Request::FilterEq { value, .. } => null(value),
        Request::Transaction { updates } => updates.iter().any(|op| null(&op.value)),
        Request::WriteBatch { ops, .. } => ops.iter().any(|op| match op {
            WriteOp::Insert { fields: f, .. } | WriteOp::Replace { fields: f, .. } => fields(f),
            WriteOp::ReplaceIf {
                fields: f, guard, ..
            } => fields(f) || null(&guard.value),
            WriteOp::UpdateField { value, .. } => null(value),
            WriteOp::Delete { .. } | WriteOp::Link { .. } => false,
        }),
        Request::Query { filter, .. } | Request::Aggregate { filter, .. } => preds(filter),
        Request::Page { after, .. } => cursor(after),
        Request::PageDesc { before, .. } => cursor(before),
        Request::FilteredPage { after, filter, .. } => cursor(after) || preds(filter),
        Request::FilteredPageDesc { before, filter, .. } => cursor(before) || preds(filter),
        Request::Join(spec) => preds(&spec.left_filter) || preds(&spec.right_filter),
        _ => false,
    }
}

#[cfg(test)]
mod carries_null_tests {
    use super::*;
    use crate::server::protocol::{CompareOp, TransactionOp};

    /// `CSN-FR-005`/`RGM-FR-008`: a server-sent file name is one plain name on
    /// every platform, decided on the text — a Windows-style name is refused on
    /// Linux too — and every ordinary snapshot name passes.
    #[test]
    fn a_plain_file_name_is_portable() {
        for ok in [
            "memories.mmap",
            "memories.mmap.records",
            "memories.mmap.inserts",
            "memories.mmap.relations",
            "memories.mmap.works-with_2.edges",
            "entities.mmap.mentioned_with.edges",
            "a b.c",
            "x.pad",
            "CONSOLE",
            "COM10",
            "Ünïcode.mmap",
            &"a".repeat(255),
        ] {
            assert!(is_plain_file_name(ok), "{ok:?}");
        }
        for bad in [
            "",
            ".",
            "..",
            "...",
            "C:escape",
            "C:",
            "c:x",
            "C:\\escape",
            "\\\\server\\share\\x",
            "\\\\?\\C:\\x",
            "/abs",
            "a/b",
            "a\\b",
            "../x",
            "..\\x",
            "x/",
            "x:stream",
            "a*b",
            "a?b",
            "a\"b",
            "a<b",
            "a>b",
            "a|b",
            "nul\0",
            "tab\t",
            "trail.",
            "trail ",
            "CON",
            "con",
            "Nul.txt",
            "AUX .log",
            "COM1",
            "com9.x",
            "LPT0",
            "COM\u{b9}",
            "CONIN$",
            "CONOUT$.x",
            &"a".repeat(256),
        ] {
            assert!(!is_plain_file_name(bad), "{bad:?}");
        }
    }

    /// `RGM-FR-005` (ADR-0121): the gate sees a `Null` wherever a value
    /// can sit, and nothing else.
    #[test]
    fn carries_null_finds_a_null_in_every_value_position() {
        let id = RecordId::from_u128(1);
        let pred = |value: ScanValue| Predicate {
            field: 1,
            op: CompareOp::Eq,
            value,
        };
        assert!(carries_null(&Request::Insert {
            id,
            fields: vec![(0, ScanValue::Str("a".into())), (1, ScanValue::Null)],
        }));
        assert!(!carries_null(&Request::Insert {
            id,
            fields: vec![(0, ScanValue::Str("a".into()))],
        }));
        assert!(carries_null(&Request::ReplaceIf {
            id,
            fields: vec![],
            guard: pred(ScanValue::Null),
        }));
        assert!(carries_null(&Request::UpdateField {
            id,
            field: 1,
            value: ScanValue::Null,
        }));
        assert!(carries_null(&Request::Transaction {
            updates: vec![TransactionOp {
                id,
                field: 1,
                value: ScanValue::Null,
            }],
        }));
        assert!(carries_null(&Request::WriteBatch {
            ops: vec![WriteOp::Replace {
                id,
                fields: vec![(2, ScanValue::Null)],
            }],
            atomic: true,
        }));
        assert!(carries_null(&Request::Query {
            select: Selection::All,
            filter: vec![pred(ScanValue::Null)],
            limit: None,
        }));
        assert!(carries_null(&Request::Page {
            order_by: 1,
            after: Some((ScanValue::Null, id)),
            limit: 1,
        }));
        assert!(!carries_null(&Request::GetById { id }));
        assert!(!carries_null(&Request::Hello {
            protocol_version: PROTOCOL_VERSION
        }));
    }
}
