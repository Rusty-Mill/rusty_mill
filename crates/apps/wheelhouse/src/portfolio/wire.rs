//! Portfolio Intelligence's wire format: the requests Wheelhouse sends and
//! the replies it reads (contracts/v2 `AGENT-QUERY.md` and `QUERIES.md`, read
//! at PI `51a2f4d`). Pure parsing, no I/O. Every reply fails closed: a wrong
//! contract or `schema_version`, or a missing field, is an error, never a
//! guess.

use super::{Basis, Entity, EntityKind, Finding, FindingKind, Page, SCHEMA_VERSION, SourceError};
use rusty_json::Value;

const AGENT_CONTRACT: &str = "portfolio-agent-query-v2";
const REGISTRY_CONTRACT: &str = "portfolio-registry-query-v1";
/// PI's page limit ceiling; the first page is all the tab reads.
const LIMIT: u64 = 100;

/// The times every request carries (the caller reads the clock).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub knowledge: String,
    pub effective: String,
    /// Evidence retrieved before this instant is labelled stale by PI.
    pub stale_before: String,
}

/// A query the tab sends. Each is one PI call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    Entities(EntityKind),
    Duplicates,
    Consolidation,
    Activity,
}

impl Query {
    /// The `portfolio-cli` subcommand that serves it.
    pub fn command(self) -> &'static str {
        match self {
            Query::Entities(_) => "registry-query",
            _ => "agent-query",
        }
    }

    fn contract(self) -> &'static str {
        match self {
            Query::Entities(_) => REGISTRY_CONTRACT,
            _ => AGENT_CONTRACT,
        }
    }

    fn query(self) -> Value {
        let mut q = Value::object();
        let (name, kind) = match self {
            Query::Entities(EntityKind::Project) => ("entities", Some("project")),
            Query::Entities(EntityKind::Repository) => ("entities", Some("repository")),
            Query::Duplicates => ("identify_duplicates", None),
            Query::Consolidation => ("recommend_consolidation", None),
            Query::Activity => ("get_activity_candidates", None),
        };
        q.insert("type", name);
        match self {
            Query::Entities(_) => q.insert("kind", kind),
            Query::Activity => q.insert("project", Value::Null),
            _ => &mut q,
        };
        q
    }
}

/// The REQUEST_JSON document for `query`, first page.
pub fn request(query: Query, scope: &Scope) -> String {
    let mut r = Value::object();
    r.insert("contract", query.contract());
    r.insert("knowledge", scope.knowledge.as_str());
    r.insert("effective", scope.effective.as_str());
    r.insert("stale_before", scope.stale_before.as_str());
    r.insert("limit", LIMIT);
    r.insert("cursor", Value::Null);
    r.insert("query", query.query());
    r.to_json_string()
}

fn bad(what: &str) -> SourceError {
    SourceError::Failed(format!("unreadable reply: {what}"))
}

fn root(stdout: &str, contract: &str) -> Result<Value, SourceError> {
    let v = Value::parse(stdout).map_err(|_| bad("not JSON"))?;
    if v.get("contract").and_then(Value::as_str) != Some(contract) {
        return Err(bad("wrong contract"));
    }
    Ok(v)
}

fn items(v: &Value) -> Result<&Vec<Value>, SourceError> {
    v.get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("items"))
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, SourceError> {
    v.get(key).and_then(Value::as_str).ok_or_else(|| bad(key))
}

/// The strings of an optional array field; non-strings are an error.
fn strings(v: &Value, key: &str) -> Result<Vec<String>, SourceError> {
    let Some(a) = v.get(key) else {
        return Ok(vec![]);
    };
    let a = a.as_array().ok_or_else(|| bad(key))?;
    a.iter()
        .map(|s| s.as_str().map(str::to_owned).ok_or_else(|| bad(key)))
        .collect()
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool) == Some(true)
}

fn more(v: &Value) -> bool {
    v.get("next_cursor").is_some_and(|c| !c.is_null())
}

/// A `registry-query entities` reply. It has no `partial` and no
/// `schema_version`; `truncated` or a cursor means more pages exist.
pub fn entities(stdout: &str) -> Result<Page<Entity>, SourceError> {
    let v = root(stdout, REGISTRY_CONTRACT)?;
    let list = items(&v)?
        .iter()
        .map(|i| {
            let e = i.get("entity").ok_or_else(|| bad("entity"))?;
            let kind = match text(e, "kind")? {
                "project" => EntityKind::Project,
                "repository" => EntityKind::Repository,
                _ => return Err(bad("entity kind")),
            };
            Ok(Entity {
                id: text(e, "id")?.to_owned(),
                kind,
                label: text(e, "label")?.to_owned(),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Page {
        items: list,
        partial: false,
        more: flag(&v, "truncated") || more(&v),
    })
}

/// An `agent-query` reply for `query`. `exit_partial` is the CLI's exit 2.
pub fn findings(
    query: Query,
    stdout: &str,
    exit_partial: bool,
) -> Result<Page<Finding>, SourceError> {
    let v = root(stdout, AGENT_CONTRACT)?;
    match v.get("schema_version").and_then(Value::as_u64) {
        Some(n) if n == u64::from(SCHEMA_VERSION) => {}
        Some(n) => return Err(SourceError::Schema(u32::try_from(n).unwrap_or(u32::MAX))),
        None => return Err(bad("schema_version")),
    }
    let list = items(&v)?
        .iter()
        .map(|i| match query {
            Query::Duplicates => candidate(FindingKind::Duplicate, i),
            Query::Consolidation => candidate(FindingKind::Consolidation, i),
            Query::Activity => activity(i),
            Query::Entities(_) => Err(bad("not an agent query")),
        })
        .collect::<Result<_, _>>()?;
    Ok(Page {
        items: list,
        partial: flag(&v, "partial") || exit_partial,
        more: more(&v),
    })
}

/// A duplicate row is hedged by `verified_duplicate: false`; a consolidation
/// row also needs `decision_required` and `advisory_only`.
fn candidate(kind: FindingKind, i: &Value) -> Result<Finding, SourceError> {
    let mut evidence = vec![];
    for p in i
        .get("provisions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        evidence.extend(strings(p, "evidence_ids")?);
    }
    // The hedge each kind must carry; a row without it is not an insight.
    let unverified = i.get("verified_duplicate").and_then(Value::as_bool) == Some(false);
    let hedged = match kind {
        FindingKind::Consolidation => {
            unverified && flag(i, "decision_required") && flag(i, "advisory_only")
        }
        _ => unverified,
    };
    Ok(Finding {
        kind,
        subject: text(i, "label")?.to_owned(),
        repositories: strings(i, "repositories")?,
        evidence,
        basis: None,
        hedged,
        since: None,
        window_days: None,
    })
}

/// An activity observation, link candidate or dormancy candidate. PI marks
/// each `advisory` and `decision_required`; both are the hedge.
fn activity(i: &Value) -> Result<Finding, SourceError> {
    let d = i.get("detail").ok_or_else(|| bad("detail"))?;
    let repo = text(d, "repository")?;
    let basis = match text(i, "basis")? {
        "observed" => Basis::Observed,
        "inferred" => Basis::Inferred,
        _ => return Err(bad("basis")),
    };
    let (kind, subject) = match text(i, "kind")? {
        "activity_observation" => (FindingKind::Activity, repo.to_owned()),
        "dormancy_candidate" => (FindingKind::Dormancy, repo.to_owned()),
        "link_candidate" => (
            FindingKind::Link,
            format!("{repo} / {}", text(d, "project")?),
        ),
        _ => return Err(bad("activity kind")),
    };
    let dormant = kind == FindingKind::Dormancy;
    Ok(Finding {
        kind,
        subject,
        repositories: vec![repo.to_owned()],
        evidence: strings(d, "evidence")?,
        basis: Some(basis),
        hedged: flag(i, "advisory") && flag(i, "decision_required"),
        since: dormant
            .then(|| text(d, "last_work_at").map(str::to_owned))
            .transpose()?,
        window_days: dormant
            .then(|| {
                d.get("window_days")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
            })
            .flatten(),
    })
}
