//! The HTTP surface: the UI page, `POST /api/<op>`, and `/mcp`, behind one
//! guard (allowed `Host`, optional bearer token, JSON-only writes), plus
//! OAuth sign-in when an issuer is set ([`Web::with_oauth`]).
//!
//! With OAuth, the consent page takes one of the board's own tokens and the
//! grant acts as its holder: the actor's current credential (role and
//! projects as they are now) under `--identities`, or the shared token's
//! caller under `--auth-token`. Removing an agent suspends their grants;
//! rotating their token does not touch them. An actor named by more than one
//! credential can neither approve a grant nor use one.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use rusty_crypto_key::constant_time_eq;
use rusty_http::{Method, StatusCode};
use rusty_mcp_server::HttpHandler;
use rusty_mcp_server::json::Value as WireValue;
use rusty_serve::{Request, Response, SharedHandler};
use serde_json::{Value, json};

use crate::api::{CallError, Identity, Op, Shared};
use crate::domain::BoardError;
use crate::drain::InFlight;
use crate::identities::Credentials;
use crate::settings::Settings;
use rusty_oauth_server::{
    Branding, Endpoints, Issuer, Provider, StateStore, Subject, Verify, now_unix,
};

const UI_SRC: &str = include_str!("ui.html");
const STRETCHTEXT: &str = include_str!("stretchtext.js");

/// The page: `ui.html` with the vendored StretchText file (#765) put where it marks `/*STRETCHTEXT*/`.
fn ui() -> &'static str {
    static PAGE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PAGE.get_or_init(|| UI_SRC.replace("/*STRETCHTEXT*/", STRETCHTEXT))
}

/// The UI's typefaces (SIL OFL 1.1; licences beside them in `fonts/`), served from the binary so
/// the page fetches nothing from elsewhere.
const FONTS: [(&str, &[u8]); 2] = [
    (
        "/ui/fonts/hanken-grotesk.woff2",
        include_bytes!("fonts/hanken-grotesk.woff2"),
    ),
    (
        "/ui/fonts/barlow-condensed-700.woff2",
        include_bytes!("fonts/barlow-condensed-700.woff2"),
    ),
];

/// The subject of a grant approved with the shared `--auth-token`.
const SHARED_SUBJECT: &str = "shared";

const BRANDING: Branding = Branding {
    resource_name: "Mill Board",
    resource_description: "your Mill Board",
    token_label: "Your Mill Board token",
};

/// Refuse to serve an unauthenticated board beyond loopback. The `Host`
/// check is not client authentication: any remote client can send
/// `Host: localhost` and claim any role, so a reachable board needs
/// credentials (or an explicit, clearly named override).
///
/// # Errors
/// A message naming the fix, when `addr` is not loopback, `auth` is
/// [`Auth::Open`] and `accept_unauthenticated` is false.
pub fn check_bind(
    addr: std::net::SocketAddr,
    auth: &Auth,
    accept_unauthenticated: bool,
) -> Result<(), String> {
    if addr.ip().is_loopback() || !matches!(auth, Auth::Open) || accept_unauthenticated {
        return Ok(());
    }
    Err(format!(
        "refusing to serve an unauthenticated board on {addr}: anyone who can reach it can act as any role \
         (the Host check is not authentication). Use --identities FILE (a token per model) or --auth-token, \
         bind to loopback, or pass --accept-unauthenticated-public if you really mean it"
    ))
}

/// The `Host` names that reach the board at `issuer`: its host, and for an
/// IPv6 address also its bracketed form. The web guard compares a `Host`
/// with its port removed but brackets kept (`[2001:db8::1]`), the MCP
/// handler without brackets, so both forms are needed for both to agree.
pub fn issuer_hosts(issuer: &Issuer) -> Vec<String> {
    let host = issuer.host();
    if host.contains(':') {
        vec![format!("[{host}]"), host]
    } else {
        vec![host]
    }
}

/// How callers of `/api` and `/mcp` are authenticated.
pub enum Auth {
    /// No credential required (loopback use).
    Open,
    /// One shared bearer token; callers state their own actor and role.
    Shared(String),
    /// A token per model, each bound to an actor and role. Shared with the settings, which
    /// add and remove agents while the board serves.
    Credentials(Arc<RwLock<Credentials>>),
}

impl From<Option<&str>> for Auth {
    fn from(token: Option<&str>) -> Self {
        token.map_or(Self::Open, |t| Self::Shared(t.to_owned()))
    }
}

/// The combined handler.
pub struct Web {
    board: Arc<Shared>,
    ops: Vec<Op>,
    mcp: HttpHandler,
    mcp_path: String,
    hosts: Vec<String>,
    auth: Auth,
    settings: Arc<Settings>,
    in_flight: Arc<InFlight>,
    /// OAuth's endpoints, when an issuer is set.
    oauth: Option<Endpoints>,
    /// Their provider, which the settings list and revoke apps through.
    provider: Option<Arc<Provider>>,
    /// The board page's folder, served under `/board/` ([`crate::webdir`]).
    page_dir: Option<PathBuf>,
}

impl Web {
    /// `hosts` are accepted `Host` values (port ignored); `auth` governs
    /// `/api/*` and `/mcp`.
    pub fn new(
        board: Arc<Shared>,
        mcp: HttpHandler,
        mcp_path: String,
        hosts: Vec<String>,
        auth: Auth,
    ) -> Self {
        Self {
            settings: Arc::new(Settings::read_only(Arc::clone(&board))),
            board,
            ops: crate::api::ops(),
            mcp,
            mcp_path,
            hosts,
            auth,
            in_flight: Arc::default(),
            oauth: None,
            provider: None,
            page_dir: None,
        }
    }

    /// Serve the files of `dir` under `/board/` (`--web-dir`).
    #[must_use]
    pub fn with_page_dir(mut self, dir: PathBuf) -> Self {
        self.page_dir = Some(dir);
        self
    }

    /// Serve OAuth sign-in under `issuer`, with grants kept in `state_file`,
    /// and accept the access tokens it issues on `/api` and `/mcp`. The
    /// issuer's host must be among the accepted hosts.
    ///
    /// `state_file` is bound to `issuer` on first use, so another board
    /// pointed at it later is refused rather than honouring this one's grants.
    ///
    /// # Errors
    /// On an open board (with no token to paste there is nothing to consent
    /// with), and when `state_file` belongs to another issuer or is unreadable.
    pub fn with_oauth(mut self, issuer: Issuer, state_file: PathBuf) -> Result<Self, String> {
        let verify: Verify = match &self.auth {
            Auth::Open => {
                return Err(
                    "OAuth needs credentials to approve with: use --identities or --auth-token"
                        .into(),
                );
            }
            Auth::Shared(expected) => {
                let expected = expected.clone();
                Box::new(move |token: &str| {
                    constant_time_eq(token.as_bytes(), expected.as_bytes())
                        .then(|| Subject::new(SHARED_SUBJECT))
                })
            }
            Auth::Credentials(all) => {
                let all = Arc::clone(all);
                Box::new(move |token: &str| {
                    let all = all.read().unwrap_or_else(PoisonError::into_inner);
                    let actor = &all.identify(token)?.actor;
                    // The grant names only the actor: refuse one that names several credentials.
                    all.by_actor(actor).map(|i| Subject::new(i.actor.as_str()))
                })
            }
        };
        let store = StateStore::bound(state_file, issuer.as_str())
            .map_err(|e| format!("OAuth state: {e}"))?;
        let provider = Arc::new(Provider::new(verify, store));
        self.settings.attach_oauth(Arc::clone(&provider));
        self.oauth = Some(Endpoints::new(Arc::clone(&provider), issuer, BRANDING));
        self.provider = Some(provider);
        Ok(self)
    }

    /// Count requests in `flight`, the counter the MCP tools share, so one stop
    /// waits for all of them and, once it has closed, every request is answered 503 unrun.
    #[must_use]
    pub fn with_in_flight(mut self, flight: Arc<InFlight>) -> Self {
        self.in_flight = flight;
        self
    }

    /// The counter requests are counted in.
    pub fn in_flight(&self) -> Arc<InFlight> {
        Arc::clone(&self.in_flight)
    }

    /// Serve `/api/settings_*` from `settings` (read-only settings by default).
    #[must_use]
    pub fn with_settings(mut self, settings: Arc<Settings>) -> Self {
        if let Some(provider) = &self.provider {
            settings.attach_oauth(Arc::clone(provider));
        }
        self.settings = settings;
        self
    }

    fn host_ok(&self, request: &Request<'_>) -> bool {
        let Some(host) = request.headers.get("host") else {
            return false;
        };
        let name = match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => host,
        };
        self.hosts.iter().any(|h| h == name)
    }

    /// `Err` when the request must be refused; `Ok(None)` when no identity applies.
    fn identify(&self, request: &Request<'_>) -> Result<Option<Identity>, ()> {
        let presented = request
            .authorization
            .and_then(rusty_oauth::bearer::token_from_authorization);
        self.own_identity(presented)
            .or_else(|()| self.oauth_identity(presented).ok_or(()))
    }

    /// The identity an OAuth access token acts as now, if it is live and its
    /// holder still is.
    fn oauth_identity(&self, presented: Option<&str>) -> Option<Option<Identity>> {
        let endpoints = self.oauth.as_ref()?;
        let subject = endpoints.provider().subject_of(presented?, now_unix())?;
        match &self.auth {
            Auth::Open => None,
            Auth::Shared(_) => (subject.as_str() == SHARED_SUBJECT).then_some(None),
            Auth::Credentials(all) => all
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .by_actor(subject.as_str())
                .cloned()
                .map(|i| {
                    Some(Identity {
                        connector: true,
                        ..i
                    })
                }),
        }
    }

    /// Whether the request carries one of the board's own tokens, not an OAuth access token.
    fn holds_own_token(&self, request: &Request<'_>) -> bool {
        let presented = request
            .authorization
            .and_then(rusty_oauth::bearer::token_from_authorization);
        matches!(self.own_identity(presented), Ok(Some(_)))
    }

    /// The board's own credentials: `Err` for a missing or wrong one.
    fn own_identity(&self, presented: Option<&str>) -> Result<Option<Identity>, ()> {
        match &self.auth {
            Auth::Open => Ok(None),
            Auth::Shared(expected) => presented
                .filter(|got| constant_time_eq(got.as_bytes(), expected.as_bytes()))
                .map(|_| None)
                .ok_or(()),
            Auth::Credentials(all) => presented
                .and_then(|got| {
                    all.read()
                        .unwrap_or_else(PoisonError::into_inner)
                        .identify(got)
                        .cloned()
                })
                .map(Some)
                .ok_or(()),
        }
    }

    /// The refusal of `/mcp`: with OAuth, a challenge naming its metadata.
    fn unauthorized(&self) -> Response {
        match &self.oauth {
            Some(endpoints) => rusty_oauth_server::serve::unauthorized(endpoints),
            None => reply(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"})),
        }
    }

    fn api(&self, name: &str, identity: Option<&Identity>, request: &Request<'_>) -> Response {
        let json_body = request
            .headers
            .get("content-type")
            .is_some_and(|c| c.starts_with("application/json"));
        if request.method != &Method::Post || !json_body {
            return reply(
                StatusCode::BAD_REQUEST,
                json!({"error": "POST application/json required"}),
            );
        }
        let args: Value = serde_json::from_slice(request.body).unwrap_or(Value::Null);
        if let Some(result) = self.settings.call(name, identity, args.clone()) {
            return answer(result);
        }
        let Some(op) = self.ops.iter().find(|o| o.name == name) else {
            return reply(StatusCode::NOT_FOUND, json!({"error": "no such operation"}));
        };
        let out = op.call(&self.board, identity, args.clone());
        if let Err(e) = &out {
            self.settings.audit_refusal(identity, name, &args, e);
        }
        answer(out)
    }
}

fn answer(result: Result<Value, CallError>) -> Response {
    match result {
        Ok(out) => reply(StatusCode::OK, out),
        Err(CallError::BadArgs(why)) => reply(StatusCode::BAD_REQUEST, json!({"error": why})),
        Err(CallError::Board(e)) => {
            let mut body = json!({"error": e.to_string()});
            // What a client needs to tell a partial save from a refused one.
            if let BoardError::PartlySaved { rev, .. } = &e {
                body["saved_rev"] = json!(rev);
            }
            reply(status_of(&e), body)
        }
    }
}

/// The identity as the MCP layer's principal, which tools read from the call context.
fn principal(identity: &Identity) -> Option<WireValue> {
    WireValue::from_json_str(&serde_json::to_string(identity).ok()?).ok()
}

fn status_of(e: &BoardError) -> StatusCode {
    match e {
        BoardError::NotFound(_) => StatusCode::NOT_FOUND,
        BoardError::Conflict
        | BoardError::StaleRev { .. }
        | BoardError::Claimed(_)
        | BoardError::PartlySaved { .. } => StatusCode::CONFLICT,
        BoardError::Forbidden(_)
        | BoardError::ForbiddenAny(_)
        | BoardError::NotClaimant
        | BoardError::OutOfScope(_) => StatusCode::FORBIDDEN,
        BoardError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        BoardError::Terminal
        | BoardError::NoSuchMove { .. }
        | BoardError::Invalid(_)
        | BoardError::InvalidOwned(_)
        | BoardError::Refused(_) => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

fn reply(status: StatusCode, body: Value) -> Response {
    Response::json(status, body.to_string().into_bytes())
}

impl SharedHandler for Web {
    fn handle(&self, request: &Request<'_>) -> Response {
        let Some(_running) = self.in_flight.enter() else {
            return reply(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error": "shutting down"}),
            );
        };
        let path = request.target.split('?').next().unwrap_or("");
        if path == self.mcp_path {
            return match self.identify(request) {
                Ok(identity) => self
                    .mcp
                    .handle_with(request, identity.and_then(|i| principal(&i))),
                Err(()) => self.unauthorized(),
            };
        }
        if path == "/health" && request.method == &Method::Get {
            // Open to probes on any Host: it says only whether the store can still commit.
            return match self.board.health() {
                Ok(()) => reply(StatusCode::OK, json!({"ok": true})),
                Err(e) => reply(
                    StatusCode::SERVICE_UNAVAILABLE,
                    json!({"ok": false, "error": e.to_string()}),
                ),
            };
        }
        if !self.host_ok(request) {
            return reply(StatusCode::FORBIDDEN, json!({"error": "host not allowed"}));
        }
        let oauth = self.oauth.as_ref();
        if let Some(response) = oauth.and_then(|e| rusty_oauth_server::serve::handle(e, request)) {
            return response;
        }
        // `/inbox` is the same page, opened on the decisions view.
        if matches!(path, "/" | "/inbox") && request.method == &Method::Get {
            // The page holds no data; it reads the token from the URL fragment.
            return Response::stream(
                "text/html; charset=utf-8",
                std::iter::once(ui().as_bytes().to_vec()),
            );
        }
        if request.method == &Method::Get
            && let Some((_, font)) = FONTS.iter().find(|(p, _)| *p == path)
        {
            return Response::stream("font/woff2", std::iter::once(font.to_vec()));
        }
        if request.method == &Method::Get
            && let Some(dir) = &self.page_dir
            && let Some((kind, bytes)) = crate::webdir::lookup(dir, path)
        {
            return Response::stream(kind, std::iter::once(bytes));
        }
        let Some(name) = path.strip_prefix("/api/") else {
            return reply(StatusCode::NOT_FOUND, json!({"error": "not found"}));
        };
        match self.identify(request) {
            // Minting credentials takes the agent's own token: an OAuth app it approved must not
            // be able to mint raw tokens that revoking the app would not take back.
            Ok(_) if name.starts_with("agent_enrol") && !self.holds_own_token(request) => reply(
                StatusCode::FORBIDDEN,
                json!({"error": "agent_enrol needs the agent's own token, not an OAuth sign-in"}),
            ),
            Ok(identity) => self.api(name, identity.as_ref(), request),
            Err(()) => reply(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"})),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> std::net::SocketAddr {
        s.parse().expect("addr")
    }

    #[test]
    fn the_page_asks_only_for_fonts_the_binary_serves() {
        for (path, bytes) in FONTS {
            assert!(bytes.starts_with(b"wOF2"), "{path} is not woff2");
            assert!(
                ui().contains(&format!("url({path})")),
                "ui.html does not use {path}"
            );
        }
        assert_eq!(ui().matches("url(/ui/fonts/").count(), FONTS.len());
    }

    #[test]
    fn open_boards_stay_on_loopback() {
        for ok in ["127.0.0.1:8787", "[::1]:8787", "127.9.9.9:1"] {
            assert!(check_bind(addr(ok), &Auth::Open, false).is_ok(), "{ok}");
        }
        for bad in [
            "0.0.0.0:8787",
            "[::]:8787",
            "192.168.1.5:8787",
            "10.0.0.1:80",
        ] {
            let e = check_bind(addr(bad), &Auth::Open, false).expect_err(bad);
            assert!(
                e.contains("--identities") && e.contains("--accept-unauthenticated-public"),
                "{e}"
            );
        }
    }

    #[test]
    fn credentials_or_an_explicit_override_allow_a_public_bind() {
        let public = addr("0.0.0.0:8787");
        assert!(check_bind(public, &Auth::Shared("t".into()), false).is_ok());
        assert!(check_bind(public, &Auth::Open, true).is_ok());
    }
}
