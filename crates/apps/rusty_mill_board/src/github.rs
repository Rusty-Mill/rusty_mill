//! GitHub adapter for the [`Forge`] port (REST v3, issues only).
//!
//! Blocking: see [`crate::http`] (call it from a plain thread).

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::backfill::{Lookup, Merged, plain};
use crate::http::Http;
use crate::mergewatch::{MergedPr, MergedPulls, Recent};
use crate::refs::{Ref, Versions};
use crate::repos::{Observed, Owner, RepoSource, SourceError};
use crate::sync::{Draft, Forge, Issue, SyncError};

const PAGE: usize = 100;
/// Most bytes read of one response. A page of [`PAGE`] pull requests or issues with their
/// bodies runs to several MiB.
const MAX_BODY: u64 = 32 * 1024 * 1024;
/// Longest slice of an error body kept in a message.
const BODY_SNIPPET: usize = 200;

/// A repository and the token to reach it.
#[derive(Clone)]
pub struct GithubConfig {
    api: String,
    repo: String,
    token: String,
}

impl fmt::Debug for GithubConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GithubConfig")
            .field("api", &self.api)
            .field("repo", &self.repo)
            .field("token", &"***redacted***")
            .finish()
    }
}

impl GithubConfig {
    /// `repo` is `owner/name`; `api` is the REST base, e.g. `https://api.github.com`.
    ///
    /// # Errors
    /// If the repo is not `owner/name` of plain name characters (it goes into
    /// a URL path), the API base is not http(s), or the token is empty.
    pub fn new(api: &str, repo: &str, token: &str) -> Result<Self, String> {
        match repo.split_once('/') {
            Some((owner, name)) if plain(owner) && plain(name) => {}
            _ => return Err("repo must look like owner/name".into()),
        }
        let (api, token) = base(api, token)?;
        Ok(Self {
            api,
            repo: repo.to_owned(),
            token,
        })
    }
}

impl GithubConfig {
    /// The merge watch's reader, with this config's API base and token.
    ///
    /// # Errors
    /// If the HTTP client cannot start.
    pub fn merged(&self) -> Result<GithubMerged, String> {
        GithubMerged::new(&self.api, &self.token)
    }
}

/// A checked API base (no trailing `/`) and token.
fn base(api: &str, token: &str) -> Result<(String, String), String> {
    if !(api.starts_with("https://") || api.starts_with("http://")) {
        return Err("API base must start with https:// or http://".into());
    }
    if token.trim().is_empty() {
        return Err("GitHub token is empty".into());
    }
    Ok((
        api.trim_end_matches('/').to_owned(),
        token.trim().to_owned(),
    ))
}

/// `(status, body)` of one GitHub REST request.
fn send(
    http: &Http,
    token: &str,
    method: &str,
    url: &str,
    body: Option<String>,
) -> Result<(u16, String), String> {
    let auth = format!("Bearer {token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/vnd.github+json"),
        ("X-GitHub-Api-Version", "2022-11-28"),
        ("User-Agent", "rusty_mill_board"),
    ];
    http.send(method, url, &headers, body)
}

/// The REST base for `https://github.com/` links (the backfill only builds those).
pub const GITHUB_COM_API: &str = "https://api.github.com";

/// The backfill's merge check over `GET /repos/OWNER/NAME/pulls/N` (read-only; the token
/// needs pull requests read on each repository).
pub struct GithubMerged {
    api: String,
    token: String,
    http: Http,
}

impl fmt::Debug for GithubMerged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GithubMerged")
            .field("api", &self.api)
            .field("token", &"***redacted***")
            .finish()
    }
}

#[derive(Deserialize)]
struct RawPull {
    merged: bool,
}

impl GithubMerged {
    /// `api` is the REST base, e.g. `https://api.github.com`.
    ///
    /// # Errors
    /// If the API base is not http(s), the token is empty, or the runtime cannot start.
    pub fn new(api: &str, token: &str) -> Result<Self, String> {
        let (api, token) = base(api, token)?;
        Ok(Self {
            api,
            token,
            http: Http::with_max_body(Duration::from_secs(30), MAX_BODY)?,
        })
    }
}

/// The version source for pinned documents (card #1783): a repo file's version is the last commit
/// that touched its path on the default branch (`GET /repos/O/N/commits?path=P&per_page=1`, no
/// `sha`, so never the branch head). Artifacts and Docs have no source here: `Ok(None)`.
pub struct GithubVersions(GithubMerged);

impl GithubVersions {
    /// `api` is the REST base, e.g. `https://api.github.com`.
    ///
    /// # Errors
    /// If the API base is not http(s), the token is empty, or the client cannot start.
    pub fn new(api: &str, token: &str) -> Result<Self, String> {
        GithubMerged::new(api, token).map(Self)
    }
}

impl GithubConfig {
    /// The pinned-document version source, with this config's API base and token.
    ///
    /// # Errors
    /// If the HTTP client cannot start.
    pub fn versions(&self) -> Result<GithubVersions, String> {
        GithubVersions::new(&self.api, &self.token)
    }
}

/// Percent-encode a query value: everything but unreserved characters.
fn query_value(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

/// A repo path for a URL path: each segment encoded, the `/` between them kept.
fn path_value(path: &str) -> String {
    path.split('/')
        .map(query_value)
        .collect::<Vec<_>>()
        .join("/")
}

#[derive(Deserialize)]
struct RawCommit {
    sha: String,
}

impl GithubVersions {
    /// The body of a GET: `Some` on 200, `None` on 404, an error on anything else.
    fn get(&self, url: &str) -> Result<Option<String>, String> {
        match send(&self.0.http, &self.0.token, "GET", url, None)? {
            (200, text) => Ok(Some(text)),
            (404, _) => Ok(None),
            (status, text) => {
                let snippet: String = text.chars().take(BODY_SNIPPET).collect();
                Err(format!("GET {} -> {status}: {snippet}", url_path(url)))
            }
        }
    }

    /// The first commit of a commit list.
    fn first_sha(&self, url: &str) -> Result<Option<String>, String> {
        let Some(text) = self.get(url)? else {
            return Ok(None);
        };
        let commits: Vec<RawCommit> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(commits.into_iter().next().map(|c| c.sha))
    }
}

/// Whether a `contents` answer describes one file (a directory is an array; a symlink or
/// submodule has another `type`).
fn is_file(text: &str) -> Result<bool, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(v.get("type").and_then(|t| t.as_str()) == Some("file"))
}

impl Versions for GithubVersions {
    /// Three bounded reads, all at one commit of the default branch, so a push between them
    /// cannot mix two states: that commit (the snapshot), the path's `contents` there (it must
    /// be a file, since history still holds the commit that deleted or renamed a path), and the
    /// last commit touching the path as of the snapshot. `Ok(None)` is absence; a failed read
    /// is an error.
    fn current(&self, r: &Ref) -> Result<Option<String>, String> {
        let Ref::File { repo, path, .. } = r else {
            return Ok(None);
        };
        let Some((owner, name)) = repo.split_once('/').filter(|(o, n)| plain(o) && plain(n)) else {
            return Err(format!("{repo}: not a repository"));
        };
        let base = format!("{}/repos/{owner}/{name}", self.0.api);
        let Some(snapshot) = self.first_sha(&format!("{base}/commits?per_page=1"))? else {
            return Ok(None);
        };
        let Some(entry) = self.get(&format!(
            "{base}/contents/{}?ref={snapshot}",
            path_value(path)
        ))?
        else {
            return Ok(None);
        };
        if !is_file(&entry)? {
            return Ok(None);
        }
        self.first_sha(&format!(
            "{base}/commits?sha={snapshot}&path={}&per_page=1",
            query_value(path)
        ))
    }
}

/// Pages of closed pull requests the merge watch reads per repository (newest activity first).
const WATCH_PAGES: usize = 5;

#[derive(Deserialize)]
struct RawClosed {
    html_url: String,
    body: Option<String>,
    merged_at: Option<String>,
    updated_at: Option<String>,
    author_association: Option<String>,
    base: Option<RawBase>,
}

#[derive(Deserialize)]
struct RawBase {
    #[serde(rename = "ref")]
    branch: String,
    repo: Option<RawBaseRepo>,
}

#[derive(Deserialize)]
struct RawBaseRepo {
    default_branch: String,
}

/// Seconds a pull request may change after its merge and still count as unedited: the merge
/// itself touches it.
const MERGE_SLACK_SECS: i64 = 60;

impl RawClosed {
    /// May a `Closes card #N` in this body close a card? Only if it merged into the repository's
    /// default branch (a merge into a feature branch has not shipped), its author may merge here
    /// (owner, member or collaborator), and nothing touched it after the merge. The body is read
    /// as it is now and the API gives no edit history, so a later change of any kind (an edit,
    /// but also a comment or label) withholds the right to close: the card stays listed for a
    /// person. This is evidence, not authentication: it cannot tell who wrote the text.
    fn may_close(&self) -> bool {
        let on_default = self.base.as_ref().is_some_and(|b| {
            b.repo
                .as_ref()
                .is_some_and(|r| r.default_branch == b.branch)
        });
        let trusted = matches!(
            self.author_association.as_deref(),
            Some("OWNER" | "MEMBER" | "COLLABORATOR")
        );
        let untouched = match (
            self.merged_at.as_deref().and_then(epoch_secs),
            self.updated_at.as_deref().and_then(epoch_secs),
        ) {
            (Some(merged), Some(updated)) => updated <= merged + MERGE_SLACK_SECS,
            _ => false,
        };
        on_default && trusted && untouched
    }
}

/// Unix seconds of a GitHub timestamp, `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn epoch_secs(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        s.get(from..from + len)?.parse::<u32>().ok().map(i64::from)
    };
    if b.len() != 20 || b[4] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        return None;
    }
    let (y, m, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (hh, mm, ss) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days from civil (Hinnant): the proleptic Gregorian calendar.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400 + hh * 3600 + mm * 60 + ss)
}

impl MergedPulls for GithubMerged {
    fn recent_merged(&self, slug: &str) -> Result<Recent, String> {
        let Some((owner, name)) = slug.split_once('/').filter(|(o, n)| plain(o) && plain(n)) else {
            return Err(format!("{slug}: not a repository"));
        };
        let mut out = Recent::default();
        for page in 1..=WATCH_PAGES {
            let url = format!(
                "{}/repos/{owner}/{name}/pulls?state=closed&sort=updated&direction=desc&per_page={PAGE}&page={page}",
                self.api
            );
            let (status, text) = send(&self.http, &self.token, "GET", &url, None)?;
            if status != 200 {
                let snippet: String = text.chars().take(BODY_SNIPPET).collect();
                return Err(format!("GET {} -> {status}: {snippet}", url_path(&url)));
            }
            let raw: Vec<RawClosed> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let n = raw.len();
            out.prs.extend(
                raw.into_iter()
                    .filter(|p| p.merged_at.is_some())
                    .map(|p| MergedPr {
                        repo: slug.to_owned(),
                        may_close: p.may_close(),
                        url: p.html_url,
                        body: p.body.unwrap_or_default(),
                    }),
            );
            if n < PAGE {
                break;
            }
            out.truncated = page == WATCH_PAGES;
        }
        Ok(out)
    }
}

impl Merged for GithubMerged {
    fn merged(&self, owner: &str, name: &str, number: u64) -> Result<bool, Lookup> {
        if !plain(owner) || !plain(name) {
            return Err(Lookup::Failed(format!("{owner}/{name}: not a repository")));
        }
        let url = format!("{}/repos/{owner}/{name}/pulls/{number}", self.api);
        let (status, text) =
            send(&self.http, &self.token, "GET", &url, None).map_err(Lookup::Failed)?;
        match status {
            200 => serde_json::from_str::<RawPull>(&text)
                .map(|p| p.merged)
                .map_err(|e| Lookup::Failed(e.to_string())),
            404 => Err(Lookup::Missing),
            _ => {
                let snippet: String = text.chars().take(BODY_SNIPPET).collect();
                Err(Lookup::Failed(format!(
                    "GET {} -> {status}: {snippet}",
                    url_path(&url)
                )))
            }
        }
    }
}

/// The forge over GitHub issues.
pub struct GithubForge {
    config: GithubConfig,
    http: Http,
}

#[derive(Deserialize)]
struct RawLabel {
    name: String,
}

#[derive(Deserialize)]
struct RawIssue {
    number: u64,
    title: String,
    body: Option<String>,
    labels: Vec<RawLabel>,
    state: String,
    pull_request: Option<serde_json::Value>,
}

impl RawIssue {
    fn into_issue(self) -> Issue {
        Issue {
            number: self.number,
            title: self.title,
            body: self.body.unwrap_or_default(),
            labels: self.labels.into_iter().map(|l| l.name).collect(),
            closed: self.state == "closed",
        }
    }
}

fn forge(why: impl fmt::Display) -> SyncError {
    SyncError::Forge(why.to_string())
}

impl GithubForge {
    /// Build the client. Nothing connects until the first call.
    ///
    /// # Errors
    /// If the private runtime cannot start.
    pub fn new(config: GithubConfig) -> Result<Self, SyncError> {
        Ok(Self {
            config,
            http: Http::with_max_body(Duration::from_secs(30), MAX_BODY).map_err(forge)?,
        })
    }

    fn url(&self, tail: &str) -> String {
        format!(
            "{}/repos/{}/issues{tail}",
            self.config.api, self.config.repo
        )
    }

    /// One request; returns the body of a 2xx, else an error naming the status.
    fn call(&self, method: &str, url: &str, body: Option<String>) -> Result<String, SyncError> {
        let (status, text) =
            send(&self.http, &self.config.token, method, url, body).map_err(forge)?;
        if (200..300).contains(&status) {
            return Ok(text);
        }
        let snippet: String = text.chars().take(BODY_SNIPPET).collect();
        Err(SyncError::Forge(format!(
            "{method} {} -> {status}: {snippet}",
            url_path(url)
        )))
    }

    fn one(&self, method: &str, url: &str, body: serde_json::Value) -> Result<Issue, SyncError> {
        let text = self.call(method, url, Some(body.to_string()))?;
        Ok(serde_json::from_str::<RawIssue>(&text)
            .map_err(forge)?
            .into_issue())
    }
}

/// Path part of a URL, for messages (keeps host details out of them).
fn url_path(url: &str) -> &str {
    url.split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|i| &rest[i..]))
        .unwrap_or(url)
}

fn payload(d: &Draft) -> serde_json::Value {
    json!({ "title": d.title, "body": d.body, "labels": d.labels, "state": if d.closed { "closed" } else { "open" } })
}

impl Forge for GithubForge {
    fn list_issues(&self) -> Result<Vec<Issue>, SyncError> {
        let mut out = Vec::new();
        for page in 1.. {
            let text = self.call(
                "GET",
                &self.url(&format!("?state=all&per_page={PAGE}&page={page}")),
                None,
            )?;
            let raw: Vec<RawIssue> = serde_json::from_str(&text).map_err(forge)?;
            let n = raw.len();
            out.extend(
                raw.into_iter()
                    .filter(|i| i.pull_request.is_none())
                    .map(RawIssue::into_issue),
            );
            if n < PAGE {
                break;
            }
        }
        Ok(out)
    }

    fn create_issue(&self, draft: &Draft) -> Result<Issue, SyncError> {
        // `state` is not accepted on create; a Done card without an issue is created, then closed.
        let created = self.one(
            "POST",
            &self.url(""),
            json!({ "title": draft.title, "body": draft.body, "labels": draft.labels }),
        )?;
        if draft.closed {
            self.update_issue(created.number, draft)
        } else {
            Ok(created)
        }
    }

    fn update_issue(&self, number: u64, draft: &Draft) -> Result<Issue, SyncError> {
        self.one("PATCH", &self.url(&format!("/{number}")), payload(draft))
    }
}

/// Pages read per owner, so a runaway listing cannot loop forever (100 repositories a page).
const REPO_PAGES: usize = 50;

/// The repository list over `GET /orgs/ORG/repos` and `GET /user/repos` (read-only; a
/// fine-grained token with Metadata read is enough, and should be a token of its own).
pub struct GithubRepos {
    api: String,
    token: String,
    http: Http,
}

impl fmt::Debug for GithubRepos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GithubRepos")
            .field("api", &self.api)
            .field("token", &"***redacted***")
            .finish_non_exhaustive()
    }
}

impl GithubRepos {
    /// # Errors
    /// If the API base is not http(s), the token is empty, or the runtime cannot start.
    pub fn new(api: &str, token: &str) -> Result<Self, String> {
        let (api, token) = base(api, token)?;
        Ok(Self {
            api,
            token,
            http: Http::with_max_body(Duration::from_secs(30), MAX_BODY)?,
        })
    }

    fn pages(&self, path: &str, owner: &str) -> Result<Vec<Observed>, SourceError> {
        let mut out = Vec::new();
        for page in 1..=REPO_PAGES {
            let url = format!("{}{path}per_page={PAGE}&page={page}", self.api);
            let (status, text) =
                send(&self.http, &self.token, "GET", &url, None).map_err(SourceError)?;
            if status != 200 {
                let snippet: String = text.chars().take(BODY_SNIPPET).collect();
                return Err(SourceError(format!(
                    "GET {} -> {status}: {snippet}",
                    url_path(&url)
                )));
            }
            let got = parse_repos(&text)?;
            let n = got.len();
            out.extend(got.into_iter().filter(|r| owned_by(&r.slug, owner)));
            if n < PAGE {
                return Ok(out);
            }
        }
        Err(SourceError(format!(
            "{owner}: more than {REPO_PAGES} pages of repositories"
        )))
    }
}

impl GithubRepos {
    /// The login of the account the token belongs to (`GET /user`), or `None` when GitHub
    /// will not say (an app or installation token).
    fn token_login(&self) -> Result<Option<String>, SourceError> {
        let url = format!("{}/user", self.api);
        let (status, text) =
            send(&self.http, &self.token, "GET", &url, None).map_err(SourceError)?;
        if status != 200 {
            return Ok(None);
        }
        #[derive(Deserialize)]
        struct Me {
            login: String,
        }
        let me: Me = serde_json::from_str(&text).map_err(|e| SourceError(e.to_string()))?;
        Ok(Some(me.login))
    }
}

impl RepoSource for GithubRepos {
    fn list(&self, owners: &[Owner]) -> Result<Vec<Observed>, SourceError> {
        // `/user/repos` lists whoever the token belongs to, not the owner named here, so it is
        // read only when they are the same account; any other user is read from their public
        // list (`/users/{o}/repos`), never through someone else's account (#1716).
        let login = if owners.iter().any(|o| matches!(o, Owner::User(_))) {
            self.token_login()?
        } else {
            None
        };
        let mut out = Vec::new();
        for owner in owners {
            match owner {
                Owner::Org(o) if plain(o) => {
                    out.extend(self.pages(&format!("/orgs/{o}/repos?type=all&"), o)?);
                }
                Owner::User(o)
                    if plain(o) && login.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(o)) =>
                {
                    out.extend(self.pages("/user/repos?affiliation=owner&", o)?);
                }
                Owner::User(o) if plain(o) => {
                    out.extend(self.pages(&format!("/users/{o}/repos?type=owner&"), o)?);
                }
                Owner::Org(o) | Owner::User(o) => {
                    return Err(SourceError(format!("{o}: not an owner name")));
                }
            }
        }
        Ok(out)
    }
}

fn owned_by(slug: &str, owner: &str) -> bool {
    slug.split_once('/')
        .is_some_and(|(o, _)| o.eq_ignore_ascii_case(owner))
}

#[derive(Deserialize)]
struct RawRepo {
    id: u64,
    full_name: String,
    default_branch: Option<String>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    private: bool,
}

/// One page of repositories. Anything unexpected (a bad name, a missing field) fails the
/// whole page: a list is all or an error.
fn parse_repos(text: &str) -> Result<Vec<Observed>, SourceError> {
    let raw: Vec<RawRepo> = serde_json::from_str(text).map_err(|e| SourceError(e.to_string()))?;
    raw.into_iter()
        .map(|r| match r.full_name.split_once('/') {
            Some((o, n)) if plain(o) && plain(n) => Ok(Observed {
                id: r.id,
                slug: r.full_name,
                default_branch: r.default_branch.unwrap_or_default(),
                archived: r.archived,
                private: r.private,
                former: Vec::new(),
            }),
            _ => Err(SourceError("a repository with a bad name".into())),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_validates_inputs_and_redacts_token() {
        assert!(GithubConfig::new("https://api.github.com/", "owner/name", "t").is_ok());
        assert!(GithubConfig::new("https://api.github.com", "owner", "t").is_err());
        assert!(GithubConfig::new("https://api.github.com", "a/b/c", "t").is_err());
        assert!(GithubConfig::new("https://api.github.com", "../x", "t").is_err());
        assert!(GithubConfig::new("https://api.github.com", "x/..", "t").is_err());
        assert!(GithubConfig::new("https://api.github.com", "x/.github", "t").is_ok());
        assert!(GithubConfig::new("ftp://x", "a/b", "t").is_err());
        assert!(GithubConfig::new("https://x", "a/b", " ").is_err());
        let shown = format!(
            "{:?}",
            GithubConfig::new("https://x", "a/b", "hunter2").expect("config")
        );
        assert!(!shown.contains("hunter2"));
    }

    const HEAD: &str = r#"[{"sha":"5aa9"}]"#;
    const FILE: &str = r#"{"type":"file","name":"d.md"}"#;
    const DENIED: &str = r#"{"message":"API rate limit exceeded"}"#;

    /// `current()` of `file:o/r/docs/a&b.md` against canned replies, with the request lines seen.
    fn lookup(replies: &[(u16, &str)]) -> (Result<Option<String>, String>, Vec<String>) {
        let (base, server) = serve(replies);
        let v = GithubVersions::new(&base, "hunter2").expect("client");
        let r = Ref::parse("file:o/r/docs/a&b.md").expect("ref");
        let got = v.current(&r);
        (got, server.join().expect("server"))
    }

    #[test]
    fn all_three_reads_are_bound_to_one_snapshot_of_the_default_branch() {
        let (got, seen) = lookup(&[(200, HEAD), (200, FILE), (200, r#"[{"sha":"c0ffee"}]"#)]);
        assert_eq!(got, Ok(Some("c0ffee".into())));
        // A push after the first read cannot change what the next two see: both name the
        // commit the first returned, not the moving branch.
        assert_eq!(
            seen,
            [
                "GET /repos/o/r/commits?per_page=1 HTTP/1.1",
                "GET /repos/o/r/contents/docs/a%26b.md?ref=5aa9 HTTP/1.1",
                "GET /repos/o/r/commits?sha=5aa9&path=docs%2Fa%26b.md&per_page=1 HTTP/1.1",
            ]
        );
    }

    #[test]
    fn a_removed_renamed_or_non_file_path_has_no_version() {
        // Deleted or renamed: history holds a commit, but nothing is there at the snapshot.
        let (got, seen) = lookup(&[(200, HEAD), (404, r#"{"message":"Not Found"}"#)]);
        assert_eq!((got, seen.len()), (Ok(None), 2), "no history read");
        // A directory answers with an array, a symlink or submodule with another type.
        for body in [
            r#"[{"type":"file"}]"#,
            r#"{"type":"dir"}"#,
            r#"{"type":"symlink"}"#,
        ] {
            let (got, seen) = lookup(&[(200, HEAD), (200, body)]);
            assert_eq!((got, seen.len()), (Ok(None), 2), "{body}");
        }
        // A file nothing touched at the snapshot, and a repository with no commits.
        assert_eq!(lookup(&[(200, HEAD), (200, FILE), (200, "[]")]).0, Ok(None));
        assert_eq!(lookup(&[(200, "[]")]).0, Ok(None));
    }

    #[test]
    fn a_failed_read_is_an_error_not_absence() {
        for (replies, last) in [
            (vec![(403, DENIED)], 1),
            (vec![(200, HEAD), (403, DENIED)], 2),
            (vec![(200, HEAD), (200, FILE), (500, DENIED)], 3),
            (vec![(200, HEAD), (200, "not json")], 2),
        ] {
            let (got, seen) = lookup(&replies);
            assert!(got.is_err(), "{replies:?}: {got:?}");
            assert_eq!(seen.len(), last, "stops at the failure: {replies:?}");
        }
    }

    #[test]
    fn only_files_are_looked_up_and_only_in_a_plain_repository() {
        let v = GithubVersions::new("http://127.0.0.1:9", "hunter2").expect("client");
        let doc = Ref::parse("doc:abc").expect("ref");
        assert_eq!(v.current(&doc), Ok(None), "no source for a Doc: no call");
        let bad = Ref::File {
            repo: "../x".into(),
            path: "p".into(),
            pin: crate::refs::Pin::Latest,
        };
        assert!(v.current(&bad).is_err());
    }

    #[test]
    fn query_values_are_percent_encoded() {
        assert_eq!(query_value("a/b c&d.md"), "a%2Fb%20c%26d.md");
    }

    #[test]
    fn url_path_hides_host() {
        assert_eq!(
            url_path("https://api.github.com/repos/a/b/issues?x=1"),
            "/repos/a/b/issues?x=1"
        );
    }

    /// Serve one canned response per connection, in order, on a loopback port; returns the
    /// API base and the request lines seen.
    fn serve(replies: &[(u16, &str)]) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let replies: Vec<(u16, String)> = replies.iter().map(|(c, b)| (*c, (*b).into())).collect();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (code, body) in replies {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let mut line = String::new();
                reader.read_line(&mut line).expect("request line");
                seen.push(line.trim().to_owned());
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).expect("header");
                    if header.trim().is_empty() {
                        break;
                    }
                    if header.to_ascii_lowercase().starts_with("authorization:") {
                        assert_eq!(header.trim(), "Authorization: Bearer hunter2");
                    }
                }
                let reply = format!(
                    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).expect("reply");
            }
            seen
        });
        (base, handle)
    }

    #[test]
    fn merged_reads_the_pull_request_and_tells_missing_from_failed() {
        let (base, server) = serve(&[
            (200, r#"{"number":1,"merged":true}"#),
            (200, r#"{"number":2,"merged":false}"#),
            (404, r#"{"message":"Not Found"}"#),
            (403, r#"{"message":"API rate limit exceeded"}"#),
        ]);
        let forge = GithubMerged::new(&base, "hunter2").expect("client");
        assert!(!format!("{forge:?}").contains("hunter2"), "token redacted");
        assert_eq!(forge.merged("o", "r", 1), Ok(true));
        assert_eq!(forge.merged("o", "r", 2), Ok(false));
        assert_eq!(forge.merged("o", "r", 3), Err(Lookup::Missing));
        match forge.merged("o", "r", 4) {
            Err(Lookup::Failed(e)) => assert!(e.contains("403") && e.contains("rate limit"), "{e}"),
            other => panic!("expected a failure, got {other:?}"),
        }
        assert!(matches!(forge.merged("..", "r", 5), Err(Lookup::Failed(_))));
        let seen = server.join().expect("server");
        assert_eq!(seen[0], "GET /repos/o/r/pulls/1 HTTP/1.1");
        assert_eq!(seen.len(), 4, "the bad repository never left the process");
    }

    #[test]
    fn recent_merged_keeps_merged_pulls_only() {
        let (base, server) = serve(&[(
            200,
            r#"[{"html_url":"https://github.com/o/r/pull/1","body":"Closes card #5","merged_at":"2026-11-20T00:00:00Z","updated_at":"2026-11-20T00:00:05Z","base":{"ref":"main","repo":{"default_branch":"main"}},"author_association":"MEMBER"},
                {"html_url":"https://github.com/o/r/pull/2","body":null,"merged_at":null},
                {"html_url":"https://github.com/o/r/pull/3","body":null,"merged_at":"2026-11-21T00:00:00Z"}]"#,
        )]);
        let forge = GithubMerged::new(&base, "hunter2").expect("client");
        let recent = forge.recent_merged("o/r").expect("merged");
        assert!(!recent.truncated);
        let got = recent.prs;
        let urls: Vec<&str> = got.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://github.com/o/r/pull/1",
                "https://github.com/o/r/pull/3"
            ]
        );
        assert_eq!(got[0].body, "Closes card #5");
        assert_eq!(got[0].repo, "o/r");
        assert!(got[1].body.is_empty());
        // Pull 3 lacks what the right to close needs, but stays listed.
        assert_eq!((got[0].may_close, got[1].may_close), (true, false));
        assert!(forge.recent_merged("not a slug").is_err());
        assert!(server.join().expect("server")[0].starts_with("GET /repos/o/r/pulls?state=closed"));
    }

    /// One closed pull request, merged at 2026-11-20T00:00:00Z.
    fn closed(branch: &str, assoc: &str, updated: &str) -> RawClosed {
        serde_json::from_str(&format!(
            r#"{{"html_url":"https://github.com/o/r/pull/1","body":"b","merged_at":"2026-11-20T00:00:00Z","updated_at":"{updated}","base":{{"ref":"{branch}","repo":{{"default_branch":"main"}}}},"author_association":"{assoc}"}}"#
        ))
        .expect("pull request")
    }

    #[test]
    fn only_untouched_default_branch_work_by_someone_who_may_merge_can_close() {
        assert!(closed("main", "MEMBER", "2026-11-20T00:00:30Z").may_close());
        assert!(closed("main", "OWNER", "2026-11-20T00:01:00Z").may_close());
        assert!(closed("main", "COLLABORATOR", "2026-11-19T23:59:00Z").may_close());
        // Each condition alone withholds it: a feature branch, an outsider, a later touch.
        assert!(!closed("feature", "MEMBER", "2026-11-20T00:00:00Z").may_close());
        for assoc in ["CONTRIBUTOR", "NONE", "FIRST_TIME_CONTRIBUTOR"] {
            assert!(!closed("main", assoc, "2026-11-20T00:00:00Z").may_close());
        }
        assert!(!closed("main", "OWNER", "2026-11-27T00:00:00Z").may_close());
        // Unreadable or missing times, or no base, never allow it.
        assert!(!closed("main", "OWNER", "yesterday").may_close());
        let bare: RawClosed = serde_json::from_str(
            r#"{"html_url":"u","merged_at":"2026-11-20T00:00:00Z","author_association":"OWNER"}"#,
        )
        .expect("pull request");
        assert!(!bare.may_close());
    }

    #[test]
    fn timestamps_become_unix_seconds() {
        assert_eq!(epoch_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_secs("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(epoch_secs("2026-11-20T01:02:03Z"), Some(1_795_136_523));
        for bad in [
            "",
            "2026-11-20",
            "2026-13-20T00:00:00Z",
            "2026-11-20T00:00:00+01:00",
        ] {
            assert_eq!(epoch_secs(bad), None, "{bad}");
        }
    }

    const BASE: &str =
        r#","base":{"ref":"main","repo":{"default_branch":"main"}},"author_association":"MEMBER""#;

    fn page(n: usize, merged: bool) -> String {
        let merged_at = if merged {
            r#""2026-11-20T00:00:00Z""#
        } else {
            "null"
        };
        let items: Vec<String> = (0..n)
            .map(|i| {
                format!(r#"{{"html_url":"https://github.com/o/r/pull/{i}","body":"b","merged_at":{merged_at}{BASE}}}"#)
            })
            .collect();
        format!("[{}]", items.join(","))
    }

    #[test]
    fn recent_merged_reads_pages_and_flags_a_cut_off_read() {
        let (full, short) = (page(PAGE, true), page(3, true));
        // Two full pages then a short one: 203 merged, not truncated.
        let (base, server) = serve(&[(200, &full), (200, &full), (200, &short)]);
        let forge = GithubMerged::new(&base, "hunter2").expect("client");
        let got = forge.recent_merged("o/r").expect("merged");
        assert_eq!((got.prs.len(), got.truncated), (2 * PAGE + 3, false));
        assert_eq!(server.join().expect("server").len(), 3);
        // Five full pages: stops at the page cap and says so.
        let replies = vec![(200, full.as_str()); WATCH_PAGES];
        let (base, server) = serve(&replies);
        let forge = GithubMerged::new(&base, "hunter2").expect("client");
        let got = forge.recent_merged("o/r").expect("merged");
        assert_eq!((got.prs.len(), got.truncated), (WATCH_PAGES * PAGE, true));
        assert_eq!(server.join().expect("server").len(), WATCH_PAGES);
    }

    #[test]
    fn recent_merged_fails_on_a_bad_status_or_body() {
        let (base, server) = serve(&[(404, r#"{"message":"Not Found"}"#), (200, "not json")]);
        let forge = GithubMerged::new(&base, "hunter2").expect("client");
        assert!(forge.recent_merged("o/r").expect_err("404").contains("404"));
        assert!(forge.recent_merged("o/r").is_err());
        server.join().expect("server");
    }

    #[test]
    fn parses_a_page_and_rejects_bad_names_whole() {
        let ok = r#"[{"id":7,"full_name":"a/b","default_branch":"main","archived":true,"private":false}]"#;
        let got = parse_repos(ok).expect("parses");
        assert_eq!(
            (got[0].id, got[0].archived, got[0].default_branch.as_str()),
            (7, true, "main")
        );
        let bad = r#"[{"id":1,"full_name":"a/b","default_branch":"m"},{"id":2,"full_name":"../x","default_branch":"m"}]"#;
        assert!(parse_repos(bad).is_err(), "one bad name fails the page");
        assert!(parse_repos("{}").is_err());
    }

    #[test]
    fn a_user_owner_is_read_through_the_token_only_when_it_is_their_token() {
        let page = r#"[{"id":1,"full_name":"me/a","default_branch":"main"},{"id":2,"full_name":"other/b","default_branch":"main"}]"#;
        let (base, server) = serve(&[(200, r#"{"login":"Me"}"#), (200, page)]);
        let lister = GithubRepos::new(&base, "hunter2").expect("client");
        let got = lister.list(&[Owner::User("me".into())]).expect("list");
        assert_eq!(
            got.iter().map(|r| r.slug.as_str()).collect::<Vec<_>>(),
            ["me/a"]
        );
        let seen = server.join().expect("server");
        assert!(seen[0].starts_with("GET /user "), "{seen:?}");
        assert!(
            seen[1].starts_with("GET /user/repos?affiliation=owner&"),
            "{seen:?}"
        );
    }

    #[test]
    fn another_users_repositories_are_never_read_through_this_token() {
        let page = r#"[{"id":3,"full_name":"other/b","default_branch":"main"}]"#;
        let (base, server) = serve(&[(200, r#"{"login":"me"}"#), (200, page)]);
        let lister = GithubRepos::new(&base, "hunter2").expect("client");
        let got = lister.list(&[Owner::User("other".into())]).expect("list");
        assert_eq!(
            got.iter().map(|r| r.slug.as_str()).collect::<Vec<_>>(),
            ["other/b"]
        );
        let seen = server.join().expect("server");
        assert!(
            seen[1].starts_with("GET /users/other/repos?type=owner&"),
            "{seen:?}"
        );
        assert!(
            !seen.iter().any(|l| l.starts_with("GET /user/repos")),
            "{seen:?}"
        );
    }

    #[test]
    fn a_token_that_names_no_user_reads_only_public_lists() {
        let (base, server) = serve(&[
            (
                403,
                r#"{"message":"Resource not accessible by integration"}"#,
            ),
            (200, "[]"),
        ]);
        let lister = GithubRepos::new(&base, "hunter2").expect("client");
        assert!(
            lister
                .list(&[Owner::User("me".into())])
                .expect("list")
                .is_empty()
        );
        let seen = server.join().expect("server");
        assert!(
            seen[1].starts_with("GET /users/me/repos?type=owner&"),
            "{seen:?}"
        );
    }

    #[test]
    fn owner_filter_and_token_redaction() {
        assert!(owned_by("Rusty-Mill/x", "rusty-mill"));
        assert!(!owned_by("other/x", "rusty-mill"));
        let r = GithubRepos::new("https://api.github.com", "hunter2").expect("client");
        assert!(!format!("{r:?}").contains("hunter2"));
        assert!(GithubRepos::new("https://api.github.com", " ").is_err());
    }
}
