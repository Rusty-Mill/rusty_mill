//! Pointers from a card to remind-me's global decision and question log (card #1711).
//!
//! A card stores only the reference (`D1004`, `Q1007`, or `rusty_term D44` for a legacy
//! number). The text, status and link are looked up when the card is read, through the
//! [`DecisionLog`] port, so the board cannot drift from the log. See
//! `docs/log-refs-design.md`.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::http::Http;

/// At most this many refs per card.
pub const MAX_LOG_REFS: usize = 8;
/// Numbers from here up are global; lower ones are a project's legacy numbers (D205).
pub const FIRST_GLOBAL: u32 = 1001;
const MAX_PROJECT_CHARS: usize = 64;
const MAX_DIGITS: usize = 9;

/// A decision or a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LogKind {
    /// `D<n>`.
    Decision,
    /// `Q<n>`.
    Question,
}

impl LogKind {
    const fn letter(self) -> char {
        match self {
            Self::Decision => 'D',
            Self::Question => 'Q',
        }
    }
}

/// A pointer into the log. Persisted as its canonical string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LogRef {
    /// Decision or question.
    pub kind: LogKind,
    /// The number.
    pub number: u32,
    /// The project, for a legacy number (below [`FIRST_GLOBAL`]); `None` for a global one.
    pub project: Option<String>,
}

impl LogRef {
    /// Parse `D1004`, `Q1007` or `<project> D44`.
    ///
    /// # Errors
    /// Why the text is not a ref: a legacy number needs its project and a global one must
    /// not have one, so one number never means two things.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let (project, tail) = match text.rsplit_once(char::is_whitespace) {
            Some((p, t)) => (Some(p.trim()), t),
            None => (None, text),
        };
        let mut chars = tail.chars();
        let kind = match chars.next() {
            Some('D') => LogKind::Decision,
            Some('Q') => LogKind::Question,
            _ => {
                return Err(format!(
                    "`{text}` is not a log ref: use D1004, Q1007 or `<project> D44`"
                ));
            }
        };
        let digits = chars.as_str();
        if digits.is_empty()
            || digits.len() > MAX_DIGITS
            || !digits.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(format!(
                "`{text}` is not a log ref: no number after {}",
                kind.letter()
            ));
        }
        let number: u32 = digits
            .parse()
            .map_err(|_| format!("`{text}`: number too large"))?;
        match (project, number >= FIRST_GLOBAL) {
            (None, false) => Err(format!(
                "`{text}` is a legacy number: say its project, e.g. `rusty_term {}{number}`",
                kind.letter()
            )),
            (Some(_), true) => Err(format!(
                "`{text}`: {}{number} is global; leave the project off",
                kind.letter()
            )),
            (Some(p), false)
                if p.is_empty()
                    || p.len() > MAX_PROJECT_CHARS
                    || p.chars().any(char::is_control) =>
            {
                Err(format!("`{text}`: the project name is not usable"))
            }
            (project, _) => Ok(Self {
                kind,
                number,
                project: project.map(str::to_owned),
            }),
        }
    }
}

impl fmt::Display for LogRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(p) = &self.project {
            write!(f, "{p} ")?;
        }
        write!(f, "{}{}", self.kind.letter(), self.number)
    }
}

impl From<LogRef> for String {
    fn from(r: LogRef) -> Self {
        r.to_string()
    }
}

impl TryFrom<String> for LogRef {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Self::parse(&s)
    }
}

/// Parse a card's whole list: each ref valid, none repeated, at most [`MAX_LOG_REFS`].
///
/// # Errors
/// The first bad ref, a repeat, or too many.
pub fn parse_all(texts: &[String]) -> Result<Vec<LogRef>, String> {
    if texts.len() > MAX_LOG_REFS {
        return Err(format!(
            "log_refs has {} entries; the limit is {MAX_LOG_REFS}",
            texts.len()
        ));
    }
    let mut out: Vec<LogRef> = Vec::with_capacity(texts.len());
    for t in texts {
        let r = LogRef::parse(t)?;
        if out.contains(&r) {
            return Err(format!("`{r}` is listed twice"));
        }
        out.push(r);
    }
    Ok(out)
}

/// What the log holds for one ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// The decision's or question's text.
    pub text: String,
    /// A decision: still in force. A question: not used.
    pub live: bool,
    /// The decision that replaced this one.
    pub superseded_by: Option<String>,
    /// A question: the decision that answered it.
    pub answered_by: Option<String>,
    /// A question that blocks the work it was asked about.
    pub blocking: bool,
    /// A link to the entry, if the log gave one.
    pub url: Option<String>,
}

/// Why a lookup did not reach the log.
pub type Unreachable = String;

/// The log, read-only. `Ok(None)` means the log does not know the ref.
pub trait DecisionLog: Send + Sync {
    /// Look one ref up.
    ///
    /// # Errors
    /// The log could not be reached or answered something unreadable.
    fn lookup(&self, r: &LogRef) -> Result<Option<LogEntry>, Unreachable>;

    /// A remembered answer, never a call to the log. Only a cache has one.
    fn peek(&self, _r: &LogRef) -> Option<Result<Option<LogEntry>, Unreachable>> {
        None
    }
}

/// A ref as `card_get` shows it: the pointer plus what the lookup found, never dropped.
#[must_use]
pub fn resolved(r: &LogRef, found: &Result<Option<LogEntry>, Unreachable>) -> Value {
    let base = json!({ "ref": r.to_string() });
    let (status, extra) = match found {
        Err(why) => ("unreachable", json!({ "detail": why })),
        Ok(None) => ("unknown", json!({ "detail": "the log has no such entry" })),
        Ok(Some(e)) => (status_of(r.kind, e), entry_fields(e)),
    };
    let mut out = base;
    out["status"] = status.into();
    if let (Some(o), Value::Object(x)) = (out.as_object_mut(), extra) {
        o.extend(x);
    }
    out
}

fn status_of(kind: LogKind, e: &LogEntry) -> &'static str {
    match kind {
        LogKind::Decision if e.live => "live",
        LogKind::Decision => "superseded",
        LogKind::Question if e.answered_by.is_some() => "answered",
        LogKind::Question => "open",
    }
}

fn entry_fields(e: &LogEntry) -> Value {
    json!({
        "text": e.text,
        "blocking": e.blocking,
        "superseded_by": e.superseded_by,
        "answered_by": e.answered_by,
        "url": e.url,
    })
}

/// Whether a lookup says the card is waiting on an open, blocking question.
#[must_use]
pub fn is_open_blocker(r: &LogRef, found: &Result<Option<LogEntry>, Unreachable>) -> bool {
    r.kind == LogKind::Question
        && matches!(found, Ok(Some(e)) if e.blocking && e.answered_by.is_none())
}

type Found = Result<Option<LogEntry>, Unreachable>;

/// A short-lived memory of lookups, so a card view or a list never waits on the log twice
/// for one ref.
pub struct Cached<L> {
    inner: L,
    ttl: Duration,
    seen: Mutex<HashMap<LogRef, (Instant, Found)>>,
}

impl<L: DecisionLog> Cached<L> {
    /// Cache `inner`'s answers for `ttl`.
    #[must_use]
    pub fn new(inner: L, ttl: Duration) -> Self {
        Self {
            inner,
            ttl,
            seen: Mutex::default(),
        }
    }
}

impl<L: DecisionLog> DecisionLog for Cached<L> {
    fn peek(&self, r: &LogRef) -> Option<Found> {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.get(r)
            .filter(|(at, _)| at.elapsed() < self.ttl)
            .map(|(_, f)| f.clone())
    }

    fn lookup(&self, r: &LogRef) -> Found {
        if let Some(hit) = self.peek(r) {
            return hit;
        }
        let found = self.inner.lookup(r);
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(r.clone(), (Instant::now(), found.clone()));
        found
    }
}

/// remind-me over its REST read route, `GET /api/memories?tags=<ref>`.
///
/// Every decision and question is tagged with its own ref (`D205`, `Q1004`), which is how
/// it is found; a legacy ref is also checked against the row's project.
pub struct RemindMeLog {
    http: Http,
    base: String,
    token: String,
}

impl RemindMeLog {
    /// `base` is remind-me's URL; the token is sent as a bearer. A token never goes over
    /// plain http to a host that is not loopback.
    ///
    /// # Errors
    /// An unusable URL, a token over insecure http, or no HTTP client.
    pub fn new(base: &str, token: &str) -> Result<Self, String> {
        Ok(Self {
            // No redirects: a redirect could carry the bearer to a host this check never saw.
            http: Http::without_redirects(Duration::from_secs(2))?,
            base: checked_base(base)?,
            token: token.to_owned(),
        })
    }
}

/// `base` with its trailing `/` dropped, once its host is known to be safe for the bearer:
/// `https` to any host, `http` only when the host is exactly a loopback name or address
/// (parsed out of the authority, never matched as a prefix, so `127.0.0.1.evil.example`
/// and `localhost@evil.example` are refused). No user info, query or fragment.
fn checked_base(base: &str) -> Result<String, String> {
    const MUST: &str = "--remind-me-url must be https, or http to a loopback host";
    const NO_HOST: &str = "--remind-me-url has no usable host";
    let base = base.trim_end_matches('/');
    let (tls, rest) = match base.split_once("://") {
        Some(("https", r)) => (true, r),
        Some(("http", r)) => (false, r),
        _ => return Err(MUST.to_owned()),
    };
    if rest.contains(['@', '?', '#', '\\']) {
        return Err("--remind-me-url must have no user, query or fragment".to_owned());
    }
    let authority = rest.split('/').next().unwrap_or_default();
    // `host` and, after a `:`, `port`; a bracketed IPv6 host may be followed by nothing else.
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((h, "")) => (h, None),
            Some((h, after)) => (h, Some(after.strip_prefix(':').ok_or(NO_HOST)?)),
            None => return Err(NO_HOST.to_owned()),
        },
        None => match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        },
    };
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if host.is_empty() || !port_ok {
        return Err(NO_HOST.to_owned());
    }
    if !tls && !crate::client::loopback(host) {
        return Err(MUST.to_owned());
    }
    Ok(base.to_owned())
}

impl DecisionLog for RemindMeLog {
    fn lookup(&self, r: &LogRef) -> Found {
        let tag = format!("{}{}", r.kind.letter(), r.number);
        let url = format!("{}/api/memories?tags={tag}", self.base);
        let auth = format!("Bearer {}", self.token);
        let (status, body) = self
            .http
            .send("GET", &url, &[("Authorization", &auth)], None)
            .map_err(|e| format!("remind-me: {e}"))?;
        if status != 200 {
            return Err(format!("remind-me answered {status}"));
        }
        parse_entry(r, &body, &self.base)
    }
}

/// Pick the row for `r` out of remind-me's list answer (a bare array or `{memories: [...]}`).
fn parse_entry(r: &LogRef, body: &str, base: &str) -> Found {
    let v: Value =
        serde_json::from_str(body).map_err(|e| format!("remind-me sent unreadable JSON: {e}"))?;
    let rows = v
        .get("memories")
        .unwrap_or(&v)
        .as_array()
        .ok_or("remind-me sent no list")?;
    let key = match r.kind {
        LogKind::Decision => "decision_ref",
        LogKind::Question => "question_ref",
    };
    let want = format!("{}{}", r.kind.letter(), r.number);
    let row = rows.iter().find(|row| {
        let meta = &row["metadata"];
        let same_ref = meta[key]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(&want));
        let same_project = r
            .project
            .as_deref()
            .is_none_or(|p| row["project"].as_str() == Some(p));
        same_ref && same_project && row["deleted_at"].is_null()
    });
    Ok(row.map(|row| entry_of(r.kind, row, base)))
}

fn entry_of(kind: LogKind, row: &Value, base: &str) -> LogEntry {
    let meta = &row["metadata"];
    let text = row["content"].as_str().unwrap_or_default().to_owned();
    let superseded_by = row["superseded_by"].as_str().map(str::to_owned);
    let outcome = meta["outcome"]
        .as_str()
        .or_else(|| row["outcome"].as_str())
        .unwrap_or("");
    let ended = ["superseded", "reverted", "abandoned"].contains(&outcome);
    LogEntry {
        text,
        live: superseded_by.is_none() && !ended,
        superseded_by,
        answered_by: meta["answered_by"].as_str().map(str::to_owned),
        blocking: kind == LogKind::Question
            && meta["blocking"]
                .as_str()
                .is_some_and(|b| b.eq_ignore_ascii_case("y")),
        url: row["id"].as_str().map(|id| format!("{base}/memories/{id}")),
    }
}

/// A fixed log, for tests.
#[derive(Default)]
pub struct FakeLog(pub Mutex<HashMap<LogRef, Found>>);

impl FakeLog {
    /// Make `r` answer `found`.
    ///
    /// # Errors
    /// If `r` is not a log ref.
    pub fn set(&self, r: &str, found: Found) -> Result<(), String> {
        let r = LogRef::parse(r)?;
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(r, found);
        Ok(())
    }
}

impl DecisionLog for FakeLog {
    fn lookup(&self, r: &LogRef) -> Found {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(r)
            .cloned()
            .unwrap_or(Ok(None))
    }
}

impl<L: DecisionLog + ?Sized> DecisionLog for Arc<L> {
    fn lookup(&self, r: &LogRef) -> Found {
        (**self).lookup(r)
    }
    fn peek(&self, r: &LogRef) -> Option<Found> {
        (**self).peek(r)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn entry(live: bool) -> LogEntry {
        LogEntry {
            text: "t".into(),
            live,
            superseded_by: None,
            answered_by: None,
            blocking: false,
            url: None,
        }
    }

    #[test]
    fn parses_global_and_legacy_refs() {
        assert_eq!(LogRef::parse("D1004").unwrap().to_string(), "D1004");
        assert_eq!(
            LogRef::parse(" rusty_term D44 ").unwrap().to_string(),
            "rusty_term D44"
        );
        assert_eq!(LogRef::parse("Q1007").unwrap().kind, LogKind::Question);
    }

    #[test]
    fn refuses_what_would_mean_two_things() {
        for bad in [
            "D44",
            "rusty_term D1004",
            "X12",
            "D",
            "D12a",
            "",
            "D99999999999",
        ] {
            assert!(LogRef::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn list_is_bounded_and_unique() {
        let ok: Vec<String> = (1001..1001 + 8).map(|n| format!("D{n}")).collect();
        assert_eq!(parse_all(&ok).unwrap().len(), 8);
        let many: Vec<String> = (1001..1001 + 9).map(|n| format!("D{n}")).collect();
        assert!(parse_all(&many).is_err());
        assert!(parse_all(&["D1001".into(), "D1001".into()]).is_err());
    }

    #[test]
    fn a_ref_round_trips_as_its_string() {
        let r = LogRef::parse("rusty_term D44").unwrap();
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(s, "\"rusty_term D44\"");
        assert_eq!(serde_json::from_str::<LogRef>(&s).unwrap(), r);
    }

    #[test]
    fn shows_live_superseded_open_answered() {
        let d = LogRef::parse("D1001").unwrap();
        assert_eq!(resolved(&d, &Ok(Some(entry(true))))["status"], "live");
        let mut gone = entry(false);
        gone.superseded_by = Some("D1002".into());
        let v = resolved(&d, &Ok(Some(gone)));
        assert_eq!(
            (v["status"].clone(), v["superseded_by"].clone()),
            ("superseded".into(), "D1002".into())
        );
        let q = LogRef::parse("Q1001").unwrap();
        let mut open = entry(true);
        open.blocking = true;
        assert_eq!(resolved(&q, &Ok(Some(open.clone())))["status"], "open");
        assert!(is_open_blocker(&q, &Ok(Some(open.clone()))));
        open.answered_by = Some("D1003".into());
        assert_eq!(resolved(&q, &Ok(Some(open.clone())))["status"], "answered");
        assert!(!is_open_blocker(&q, &Ok(Some(open))));
    }

    #[test]
    fn unknown_and_unreachable_are_shown_not_dropped() {
        let d = LogRef::parse("D1001").unwrap();
        assert_eq!(resolved(&d, &Ok(None))["status"], "unknown");
        let v = resolved(&d, &Err("remind-me: connection refused".into()));
        assert_eq!(v["status"], "unreachable");
        assert_eq!(v["ref"], "D1001");
        assert!(!is_open_blocker(
            &LogRef::parse("Q1001").unwrap(),
            &Err("x".into())
        ));
    }

    #[test]
    fn cache_answers_twice_with_one_lookup() {
        struct Count(Mutex<u32>);
        impl DecisionLog for Count {
            fn lookup(&self, _: &LogRef) -> Found {
                *self.0.lock().unwrap() += 1;
                Ok(None)
            }
        }
        let c = Cached::new(Count(Mutex::new(0)), Duration::from_secs(60));
        let r = LogRef::parse("D1001").unwrap();
        assert!(c.peek(&r).is_none());
        c.lookup(&r).unwrap();
        c.lookup(&r).unwrap();
        assert!(c.peek(&r).is_some());
        assert_eq!(*c.inner.0.lock().unwrap(), 1);
    }

    #[test]
    fn parses_remind_me_rows() {
        let body = r#"{"memories":[
          {"id":"mem_1","content":"adopt","project":"rusty-remind-me","deleted_at":null,
           "superseded_by":null,"metadata":{"decision_ref":"D1001"}},
          {"id":"mem_2","content":"ask","project":"p","deleted_at":null,
           "metadata":{"question_ref":"Q1002","blocking":"y"}}]}"#;
        let d = parse_entry(&LogRef::parse("D1001").unwrap(), body, "http://127.0.0.1:1")
            .unwrap()
            .unwrap();
        assert!(d.live && d.text == "adopt");
        let q = parse_entry(&LogRef::parse("Q1002").unwrap(), body, "http://x")
            .unwrap()
            .unwrap();
        assert!(q.blocking);
        assert!(
            parse_entry(&LogRef::parse("D1009").unwrap(), body, "x")
                .unwrap()
                .is_none()
        );
        assert!(parse_entry(&LogRef::parse("D1001").unwrap(), "nope", "x").is_err());
    }

    #[test]
    fn token_never_goes_over_remote_plain_http() {
        assert!(RemindMeLog::new("http://example.com", "t").is_err());
        assert!(RemindMeLog::new("http://127.0.0.1:9", "t").is_ok());
        assert!(RemindMeLog::new("https://remind.example", "t").is_ok());
    }

    #[test]
    fn loopback_and_https_bases_are_accepted() {
        for base in [
            "http://127.0.0.1",
            "http://127.0.0.1:8080/",
            "http://localhost:8080",
            "http://127.4.5.6:1/remind",
            "http://[::1]",
            "http://[::1]:8080",
            "https://remind.example",
            "https://remind.example:8443/prefix/",
        ] {
            assert!(checked_base(base).is_ok(), "{base}");
        }
        assert_eq!(
            checked_base("http://127.0.0.1:9/").as_deref(),
            Ok("http://127.0.0.1:9")
        );
    }

    #[test]
    fn a_host_that_only_starts_like_loopback_gets_no_token() {
        for base in [
            "http://127.0.0.1.evil.example",
            "http://127.0.0.1.evil.example:80",
            "http://localhost.evil.example",
            "http://localhostevil.example",
            "http://127.0.0.1@evil.example",
            "http://localhost:80@evil.example",
            "http://[::1].evil.example",
            "http://[::1]x",
            "http://127.0.0.1:80x.evil.example",
            "http://[2001:db8::1]",
            "http://10.0.0.5",
            "http://evil.example/127.0.0.1",
            "http://evil.example?h=127.0.0.1",
            "httpx://127.0.0.1",
            "ftp://127.0.0.1",
            "127.0.0.1",
            "http://",
            "http://:80",
        ] {
            assert!(checked_base(base).is_err(), "{base}");
        }
    }
}
