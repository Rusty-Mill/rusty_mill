//! One reference grammar for everything a card points at (card #1781, `docs/cross-linking-design.md`).
//!
//! `<kind>:<id>[@<pin>]`, except decisions and questions, which keep the log's own `D1004`,
//! `Q1007` or `<project> D44`. Nothing is stored for this: [`view`] reads the pointers a card
//! already has (parent, deps, related, evidence, external refs, log refs) as one list, so no data
//! migrates. State is looked up per caller and never copied.
//!
//! Visibility: a target the caller may not read resolves as `unknown`, with no state, url or
//! version, the same as a target that does not exist.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{Card, is_pull_link};
use crate::external::{ExternalRef, Provider};
use crate::logref::LogRef;

const MAX_LEN: usize = 300;

/// Which version a document ref means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pin {
    /// Whatever is current. Never stale. (`@latest`, or no pin at all.)
    Latest,
    /// An intentional historical pin: the item's own revision then.
    Rev(String),
}

/// A card named by number or by id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardId {
    /// `card:1716`.
    Number(u64),
    /// `card:<uuid>`.
    Id(Uuid),
}

/// A typed pointer. Stored and sent as its canonical string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Ref {
    /// `card:1716`.
    Card(CardId),
    /// `pr:owner/repo#2202`.
    Pr {
        /// `owner/repo`.
        repo: String,
        /// The pull request number.
        number: u64,
    },
    /// `D1004`, `Q1007`, `<project> D44`.
    Log(LogRef),
    /// `file:<repo>/<path>@<rev|latest>`: a path on the default branch.
    File {
        /// `owner/repo`.
        repo: String,
        /// Path inside the repo.
        path: String,
        /// Version pin.
        pin: Pin,
    },
    /// `artifact:<slug>@<version|latest>`.
    Artifact {
        /// The artifact's slug.
        slug: String,
        /// Version pin.
        pin: Pin,
    },
    /// `doc:<id>@<version|latest>`.
    Doc {
        /// The Claude Doc id.
        id: String,
        /// Version pin.
        pin: Pin,
    },
    /// `url:https://...`: a page that shows the work (evidence).
    Url(String),
    /// `codex:<thread>`: a Codex Cloud thread.
    Codex(String),
    /// `run:<id>`: a GitHub Actions run.
    Run(String),
}

fn token(s: &str, what: &str) -> Result<(), String> {
    if s.is_empty() || s.len() > MAX_LEN || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!("{what} is empty, too long or has spaces"));
    }
    Ok(())
}

fn repo_ok(s: &str) -> Result<(), String> {
    let plain = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    match s.split_once('/') {
        Some((o, r)) if plain(o) && plain(r) => Ok(()),
        _ => Err(format!("`{s}` is not `owner/repo`")),
    }
}

fn split_pin(s: &str) -> Result<(&str, Pin), String> {
    // `@` only ever starts the pin: one inside the id or path would change the target when
    // the canonical form (which drops `@latest`) is read back.
    if s.matches('@').count() > 1 {
        return Err("`@` may appear once, before the pin".to_owned());
    }
    match s.rsplit_once('@') {
        None => Ok((s, Pin::Latest)),
        Some((_, "")) => Err("an empty pin after `@`".to_owned()),
        Some((head, "latest")) => Ok((head, Pin::Latest)),
        Some((head, rev)) => {
            token(rev, "the pin")?;
            Ok((head, Pin::Rev(rev.to_owned())))
        }
    }
}

impl Ref {
    /// Parse a ref.
    ///
    /// # Errors
    /// Why the text is not a ref, in plain words.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        // A `url:` ref carries an evidence link, which may be up to MAX_EVIDENCE_BYTES.
        let max = if text.starts_with("url:") {
            crate::domain::MAX_EVIDENCE_BYTES + 4
        } else {
            MAX_LEN
        };
        if text.len() > max {
            return Err(format!("a ref is at most {max} bytes"));
        }
        let Some((kind, rest)) = text.split_once(':') else {
            return LogRef::parse(text).map(Self::Log);
        };
        if kind.contains(char::is_whitespace) {
            return LogRef::parse(text).map(Self::Log); // `<project> D44`
        }
        match kind {
            "card" => parse_card(rest),
            "pr" => parse_pr(rest),
            "file" => parse_file(rest),
            "artifact" | "doc" => {
                let (id, pin) = split_pin(rest)?;
                token(id, "the id")?;
                let id = id.to_owned();
                Ok(if kind == "doc" {
                    Self::Doc { id, pin }
                } else {
                    Self::Artifact { slug: id, pin }
                })
            }
            "url" => {
                if !crate::domain::evidence_link_ok(rest) {
                    return Err("`url:` needs an http(s) link".to_owned());
                }
                Ok(Self::Url(rest.to_owned()))
            }
            "codex" | "run" => {
                token(rest, "the id")?;
                Ok(if kind == "codex" {
                    Self::Codex(rest.to_owned())
                } else {
                    Self::Run(rest.to_owned())
                })
            }
            other => Err(format!(
                "`{other}:` is not a ref kind: use card, pr, file, artifact, doc, url, codex, run, or D1004 / Q1007"
            )),
        }
    }
}

fn parse_card(rest: &str) -> Result<Ref, String> {
    if let Ok(n) = rest.parse::<u64>()
        && n > 0
        && !rest.starts_with('0')
    {
        return Ok(Ref::Card(CardId::Number(n)));
    }
    Uuid::parse_str(rest)
        .map(|u| Ref::Card(CardId::Id(u)))
        .map_err(|_| format!("`card:{rest}`: a card number or a UUID"))
}

fn parse_pr(rest: &str) -> Result<Ref, String> {
    let (repo, n) = rest
        .split_once('#')
        .ok_or_else(|| "a pull request is `pr:owner/repo#123`".to_owned())?;
    repo_ok(repo)?;
    let number = Some(n)
        .filter(|n| !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<u64>().ok())
        .ok_or_else(|| format!("`{n}` is not a pull request number"))?;
    Ok(Ref::Pr {
        repo: repo.to_owned(),
        number,
    })
}

fn parse_file(rest: &str) -> Result<Ref, String> {
    let (head, pin) = split_pin(rest)?;
    let mut parts = head.splitn(3, '/');
    let (Some(owner), Some(name), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
        return Err("a file is `file:owner/repo/path@rev`".to_owned());
    };
    let repo = format!("{owner}/{name}");
    repo_ok(&repo)?;
    token(path, "the path")?;
    if path.starts_with('/')
        || path
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err("the path must be relative, with no `.` or `..`".to_owned());
    }
    Ok(Ref::File {
        repo,
        path: path.to_owned(),
        pin,
    })
}

fn pin_suffix(f: &mut fmt::Formatter<'_>, pin: &Pin) -> fmt::Result {
    match pin {
        Pin::Latest => Ok(()),
        Pin::Rev(r) => write!(f, "@{r}"),
    }
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Card(CardId::Number(n)) => write!(f, "card:{n}"),
            Self::Card(CardId::Id(u)) => write!(f, "card:{u}"),
            Self::Pr { repo, number } => write!(f, "pr:{repo}#{number}"),
            Self::Log(l) => write!(f, "{l}"),
            Self::File { repo, path, pin } => {
                write!(f, "file:{repo}/{path}")?;
                pin_suffix(f, pin)
            }
            Self::Artifact { slug, pin } => {
                write!(f, "artifact:{slug}")?;
                pin_suffix(f, pin)
            }
            Self::Doc { id, pin } => {
                write!(f, "doc:{id}")?;
                pin_suffix(f, pin)
            }
            Self::Url(u) => write!(f, "url:{u}"),
            Self::Codex(id) => write!(f, "codex:{id}"),
            Self::Run(id) => write!(f, "run:{id}"),
        }
    }
}

impl From<Ref> for String {
    fn from(r: Ref) -> Self {
        r.to_string()
    }
}

impl TryFrom<String> for Ref {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Self::parse(&s)
    }
}

impl Ref {
    /// The pin, for the kinds that carry one.
    #[must_use]
    pub fn pin(&self) -> Option<&Pin> {
        match self {
            Self::File { pin, .. } | Self::Artifact { pin, .. } | Self::Doc { pin, .. } => {
                Some(pin)
            }
            _ => None,
        }
    }
}

/// Whether a pinned ref is stale: the item's *own* current revision differs from the pin.
/// `@latest` and unpinned refs are never stale, and an unknown current revision is not stale
/// (it is `unknown`, not wrong).
#[must_use]
pub fn is_stale(pin: &Pin, current: Option<&str>) -> bool {
    match (pin, current) {
        (Pin::Rev(pinned), Some(now)) => pinned != now,
        _ => false,
    }
}

/// The current revision of a document: for a file, the last commit that touched that path on
/// the default branch (never the branch head); for an artifact or Doc, its version id.
pub trait Versions: Send + Sync {
    /// `Ok(None)`: the source does not know it, or the caller may not read it.
    ///
    /// # Errors
    /// The source could not be reached.
    fn current(&self, r: &Ref) -> Result<Option<String>, String>;
}

/// How far a lookup got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Listed from what the card stores; the target was not looked up (a card read stays within
    /// its read ceilings: one store read per linked card is not allowed).
    Listed,
    /// Found, and visible to the caller.
    Resolved,
    /// Not known, or not readable by the caller: the two look the same.
    Unknown,
    /// The owner could not be reached.
    Unreachable,
}

/// How a card relates to the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// The card it was split from.
    Parent,
    /// A card it waits on.
    Dep,
    /// A loosely related card.
    Related,
    /// Proof the work shipped.
    Evidence,
    /// Execution outside Orch.
    Execution,
    /// A decision or question in the log.
    Log,
}

/// One entry of a card's `refs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefView {
    /// The canonical ref.
    #[serde(rename = "ref")]
    pub reference: String,
    /// How the card relates to it.
    pub relation: Relation,
    /// Whether the lookup found it.
    pub status: Status,
    /// The owner's own word for its state: a column, `merged`, `live`, `open`...
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// A link, when the owner gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The current version of a pinned document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// A pinned ref whose item has since changed. Left out unless true.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
}

impl RefView {
    fn new(r: &Ref, relation: Relation) -> Self {
        Self {
            reference: r.to_string(),
            relation,
            status: Status::Unknown,
            state: None,
            url: None,
            version: None,
            stale: false,
        }
    }
}

/// What [`view`] needs from the board, already limited to what the caller may read.
pub struct Lookup<'a> {
    /// A card by id: the inner `None` when missing or out of the caller's scope. The outer
    /// `None` lists linked cards without looking them up ([`Status::Listed`]).
    pub card: Option<&'a dyn Fn(Uuid) -> Option<Card>>,
    /// A card's log refs as `card_get` shows them (`ref`, `status`, `url`).
    pub logs: &'a [Value],
    /// Document versions, if a source is configured.
    pub versions: Option<&'a dyn Versions>,
}

/// Every pointer `card` already holds, as one list. Never fails: a ref that cannot be
/// resolved is listed as `unknown` or `unreachable`.
#[must_use]
pub fn view(card: &Card, look: &Lookup<'_>) -> Vec<RefView> {
    let mut out = Vec::new();
    let mut cards = |ids: &mut dyn Iterator<Item = Uuid>, rel: Relation| {
        for id in ids {
            out.push(card_view(id, rel, look));
        }
    };
    cards(&mut card.parent.into_iter(), Relation::Parent);
    cards(&mut card.deps.iter().copied(), Relation::Dep);
    cards(&mut card.related.iter().copied(), Relation::Related);
    out.extend(card.evidence.iter().map(|l| evidence_view(l, look)));
    out.extend(card.external_refs.iter().map(execution_view));
    out.extend(card.log_refs.iter().map(|r| log_view(r, look.logs)));
    out
}

fn card_view(id: Uuid, rel: Relation, look: &Lookup<'_>) -> RefView {
    let Some(lookup) = look.card else {
        return RefView {
            status: Status::Listed,
            ..RefView::new(&Ref::Card(CardId::Id(id)), rel)
        };
    };
    let Some(target) = lookup(id) else {
        return RefView::new(&Ref::Card(CardId::Id(id)), rel);
    };
    let r = Ref::Card(target.number.map_or(CardId::Id(id), CardId::Number));
    RefView {
        status: Status::Resolved,
        state: Some(target.column.to_string()),
        ..RefView::new(&r, rel)
    }
}

fn evidence_view(link: &str, look: &Lookup<'_>) -> RefView {
    let _ = look;
    let r = pr_from_url(link).unwrap_or_else(|| Ref::Url(link.to_owned()));
    // Listed from what the card stores, not looked up: never read as an unresolved ref.
    RefView {
        status: Status::Listed,
        url: Some(link.to_owned()),
        ..RefView::new(&r, Relation::Evidence)
    }
}

fn pr_from_url(link: &str) -> Option<Ref> {
    if !is_pull_link(link) {
        return None;
    }
    let path = link
        .strip_prefix("https://github.com/")?
        .split(['?', '#'])
        .next()?;
    let mut seg = path.split('/');
    let (owner, repo, _, n) = (seg.next()?, seg.next()?, seg.next()?, seg.next()?);
    Some(Ref::Pr {
        repo: format!("{owner}/{repo}"),
        number: n.parse().ok()?,
    })
}

fn execution_view(e: &ExternalRef) -> RefView {
    let (kind, parsed) = match e.provider {
        Provider::GithubPr => ("pr", parse_pr(&e.reference)),
        Provider::CodexCloud => ("codex", Ok(Ref::Codex(e.reference.clone()))),
        Provider::GithubActions => ("run", Ok(Ref::Run(e.reference.clone()))),
    };
    // An observation stored before the grammar that does not fit it is kept as recorded.
    let mut view = match parsed {
        Ok(r) => RefView::new(&r, Relation::Execution),
        Err(_) => RefView {
            reference: format!("{kind}:{}", e.reference),
            ..RefView::new(&Ref::Codex(String::new()), Relation::Execution)
        },
    };
    // What the board recorded on this very card; no outside lookup.
    view.status = Status::Resolved;
    view.state = Some(format!("{:?}", e.state).to_lowercase());
    view.url.clone_from(&e.url);
    view
}

fn log_view(r: &LogRef, logs: &[Value]) -> RefView {
    let key = r.to_string();
    let found = logs.iter().find(|v| v["ref"] == key.as_str());
    let mut v = RefView::new(&Ref::Log(r.clone()), Relation::Log);
    let Some(found) = found else { return v };
    let status = found["status"].as_str().unwrap_or("unknown");
    v.status = match status {
        "unreachable" => Status::Unreachable,
        "unknown" => Status::Unknown,
        _ => Status::Resolved,
    };
    if v.status == Status::Resolved {
        v.state = Some(status.to_owned());
        v.url = found["url"].as_str().map(str::to_owned);
    }
    v
}

/// Resolve a document ref's current version through `versions`: the `version`, `status` and
/// `stale` of a pinned ref. For refs listed by [`view`] later slices (document homes) use this.
#[must_use]
pub fn resolve_version(r: &Ref, relation: Relation, versions: Option<&dyn Versions>) -> RefView {
    let mut v = RefView::new(r, relation);
    let (Some(pin), Some(src)) = (r.pin(), versions) else {
        return v;
    };
    match src.current(r) {
        Err(_) => v.status = Status::Unreachable,
        Ok(None) => {}
        Ok(Some(now)) => {
            v.status = Status::Resolved;
            v.stale = is_stale(pin, Some(&now));
            v.version = Some(now);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Ref {
        Ref::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    #[test]
    fn round_trips() {
        for s in [
            "card:1716",
            "card:6f1c2b7e-8f3a-4c1d-9e0b-1a2b3c4d5e6f",
            "pr:Rusty-Mill/rusty_mill#2202",
            "D1006",
            "Q1007",
            "rusty_term D44",
            "file:Rusty-Mill/rusty_mill/docs/a.md@abc123",
            "artifact:my-slug@v3",
            "doc:abc@4",
            "url:https://example.com/x",
            "codex:thread_1",
            "run:99",
        ] {
            assert_eq!(p(s).to_string(), s);
        }
    }

    #[test]
    fn latest_is_the_same_as_no_pin() {
        assert_eq!(p("doc:x@latest"), p("doc:x"));
        assert_eq!(p("doc:x@latest").to_string(), "doc:x");
    }

    #[test]
    fn bad_refs_are_refused() {
        for s in [
            "",
            "card:",
            "card:0",
            "card:012",
            "card:abc",
            "pr:a/b",
            "pr:a/b#0",
            "pr:a/b#x",
            "pr:ab#1",
            "pr:a/b/c#1",
            "file:a/b",
            "file:a/b/../c",
            "file:a/b//c",
            "file:a/b/c@",
            "doc:",
            "doc:a b",
            "url:ftp://x",
            "nope:1",
            "D12",
            "1004",
            "#2202",
        ] {
            assert!(Ref::parse(s).is_err(), "{s} should be refused");
        }
        assert!(Ref::parse(&format!("doc:{}", "x".repeat(400))).is_err());
        for ambiguous in [
            "file:a/b/foo@bar@latest",
            "file:a/b/foo@bar@v1",
            "doc:x@y@latest",
        ] {
            assert!(
                Ref::parse(ambiguous).is_err(),
                "{ambiguous} changes target on re-read"
            );
        }
    }

    #[test]
    fn stale_is_the_items_own_revision_against_a_pin() {
        assert!(is_stale(&Pin::Rev("a".into()), Some("b")));
        assert!(!is_stale(&Pin::Rev("a".into()), Some("a")));
        assert!(!is_stale(&Pin::Rev("a".into()), None));
        assert!(!is_stale(&Pin::Latest, Some("b")));
    }

    struct Fixed(Result<Option<String>, String>);
    impl Versions for Fixed {
        fn current(&self, _: &Ref) -> Result<Option<String>, String> {
            self.0.clone()
        }
    }

    #[test]
    fn version_resolution() {
        let pinned = p("file:a/b/c.md@old");
        let new = Fixed(Ok(Some("new".into())));
        let v = resolve_version(&pinned, Relation::Evidence, Some(&new));
        assert!((v.stale, v.version.as_deref(), v.status) == (true, Some("new"), Status::Resolved));
        let tracking = resolve_version(&p("file:a/b/c.md"), Relation::Evidence, Some(&new));
        assert!(!tracking.stale);
        let gone = Fixed(Ok(None));
        let v = resolve_version(&pinned, Relation::Evidence, Some(&gone));
        assert!(v.status == Status::Unknown && v.version.is_none() && !v.stale);
        let down = Fixed(Err("x".into()));
        assert_eq!(
            resolve_version(&pinned, Relation::Evidence, Some(&down)).status,
            Status::Unreachable
        );
        assert_eq!(
            resolve_version(&pinned, Relation::Evidence, None).status,
            Status::Unknown
        );
    }
}

#[cfg(test)]
mod view_tests {
    #[test]
    fn evidence_urls_round_trip_up_to_their_own_limit() {
        let link = format!("https://example.com/{}", "a".repeat(512 - 20));
        assert_eq!(link.len(), 512);
        let r = Ref::parse(&format!("url:{link}")).expect("a full-length evidence link");
        assert_eq!(r.to_string(), format!("url:{link}"));
        assert!(Ref::parse(&format!("url:{link}a")).is_err());
    }

    #[test]
    fn an_old_execution_observation_that_does_not_fit_the_grammar_is_kept() {
        use crate::external::{ExternalRef, RefState};
        let e = ExternalRef {
            provider: Provider::GithubPr,
            reference: "1".into(),
            url: None,
            state: RefState::Running,
            observed_at_ms: 1,
            by: "x".into(),
        };
        let mut c = card();
        c.external_refs = vec![e];
        let look = Lookup {
            card: None,
            logs: &[],
            versions: None,
        };
        let got = view(&c, &look);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].reference, "pr:1");
        assert_eq!(got[0].relation, Relation::Execution);
    }

    use super::*;
    use crate::domain::Card;
    use serde_json::json;

    fn card() -> Card {
        Card::new("t", "", vec![], 0).expect("valid")
    }

    #[test]
    fn lists_every_existing_pointer_in_one_list() {
        let (parent, dep) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut c = card();
        c.parent = Some(parent);
        c.deps = vec![dep];
        c.evidence = vec![
            "https://github.com/Rusty-Mill/rusty_mill/pull/2278".into(),
            "https://example.com/proof".into(),
        ];
        c.log_refs = vec![LogRef::parse("D1004").expect("ref")];
        let logs = [json!({"ref": "D1004", "status": "live", "url": "https://x/d"})];
        let look = |id: Uuid| {
            let mut k = card();
            k.number = Some(id.as_u128() as u64 * 10);
            Some(k)
        };
        let got = view(
            &c,
            &Lookup {
                card: Some(&look),
                logs: &logs,
                versions: None,
            },
        );
        let refs: Vec<_> = got.iter().map(|v| v.reference.as_str()).collect();
        assert_eq!(
            refs,
            [
                "card:10",
                "card:20",
                "pr:Rusty-Mill/rusty_mill#2278",
                "url:https://example.com/proof",
                "D1004"
            ]
        );
        assert_eq!(got[4].state.as_deref(), Some("live"));
        assert_eq!(got[4].url.as_deref(), Some("https://x/d"));
    }

    #[test]
    fn a_card_the_caller_cannot_read_reveals_nothing() {
        let hidden = Uuid::from_u128(7);
        let mut c = card();
        c.related = vec![hidden];
        let look = |_: Uuid| None;
        let got = view(
            &c,
            &Lookup {
                card: Some(&look),
                logs: &[],
                versions: None,
            },
        );
        assert_eq!(got.len(), 1);
        let v = &got[0];
        assert_eq!(v.status, Status::Unknown);
        assert!(v.state.is_none() && v.url.is_none() && v.version.is_none());
    }

    #[test]
    fn unreachable_log_is_kept_and_carries_no_detail() {
        let mut c = card();
        c.log_refs = vec![LogRef::parse("Q1007").expect("ref")];
        let logs = [json!({"ref": "Q1007", "status": "unreachable", "detail": "secret host down"})];
        let look = |_: Uuid| None;
        let v = &view(
            &c,
            &Lookup {
                card: Some(&look),
                logs: &logs,
                versions: None,
            },
        )[0];
        assert_eq!(v.status, Status::Unreachable);
        assert!(v.state.is_none());
    }
}
