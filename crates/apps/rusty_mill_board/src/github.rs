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

#[derive(Deserialize)]
struct RawCommit {
    sha: String,
    commit: Option<RawCommitBody>,
}

#[derive(Deserialize)]
struct RawCommitBody {
    tree: RawObject,
}

#[derive(Deserialize)]
struct RawObject {
    sha: String,
}

#[derive(Deserialize)]
struct RawTree {
    tree: Vec<RawEntry>,
    #[serde(default)]
    truncated: bool,
}

#[derive(Deserialize)]
struct RawEntry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}

/// Deepest path read, in directories: one tree read each.
const MAX_DEPTH: usize = 16;

/// Git modes of a regular file: normal and executable. A symlink is `120000`, a submodule
/// (gitlink) `160000`, a directory `040000`.
fn regular(e: &RawEntry) -> bool {
    e.kind == "blob" && matches!(e.mode.as_str(), "100644" | "100755")
}

/// A sha is hex: nothing else goes into a request path.
fn sha_ok(s: &str) -> Result<&str, String> {
    if s.is_empty() || s.len() > 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("`{s}` is not a commit or tree sha"));
    }
    Ok(s)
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
    fn first(&self, url: &str) -> Result<Option<RawCommit>, String> {
        let Some(text) = self.get(url)? else {
            return Ok(None);
        };
        let commits: Vec<RawCommit> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(commits.into_iter().next())
    }

    /// Whether `path` is a regular file in the tree `root`, walked one directory per read and
    /// never through a link: every directory on the way must be a tree, and the last entry a
    /// regular blob. Git's own modes decide, not the Contents API, which follows symlinks and
    /// reports some submodules as files. Incomplete evidence (a truncated listing) is an error.
    fn is_regular_file(&self, base: &str, root: &str, path: &str) -> Result<bool, String> {
        let names: Vec<&str> = path.split('/').collect();
        if names.len() > MAX_DEPTH
            || names
                .iter()
                .any(|n| n.is_empty() || matches!(*n, "." | ".."))
        {
            return Err(format!("{path}: not a readable path"));
        }
        let mut tree = root.to_owned();
        for (i, name) in names.iter().enumerate() {
            let Some(text) = self.get(&format!("{base}/git/trees/{}", sha_ok(&tree)?))? else {
                return Ok(false);
            };
            let listing: RawTree = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            if listing.truncated {
                return Err(format!("{path}: a directory listing was truncated"));
            }
            let Some(entry) = listing.tree.iter().find(|e| e.path == *name) else {
                return Ok(false);
            };
            if i + 1 == names.len() {
                return Ok(regular(entry));
            }
            if entry.kind != "tree" || entry.mode != "040000" {
                return Ok(false);
            }
            tree.clone_from(&entry.sha);
        }
        Ok(false)
    }
}

impl Versions for GithubVersions {
    /// Bounded reads, all at one commit of the default branch (the snapshot), so a push between
    /// them cannot mix two states: that commit and its root tree, one tree read per directory
    /// down to the path (which must be a regular file there; history still holds the commit
    /// that deleted, renamed or turned a path into a link), and the last commit touching the
    /// path as of the snapshot. `Ok(None)` is absence; a failed or incomplete read is an error.
    fn current(&self, r: &Ref) -> Result<Option<String>, String> {
        let Ref::File { repo, path, .. } = r else {
            return Ok(None);
        };
        let Some((owner, name)) = repo.split_once('/').filter(|(o, n)| plain(o) && plain(n)) else {
            return Err(format!("{repo}: not a repository"));
        };
        let base = format!("{}/repos/{owner}/{name}", self.0.api);
        let Some(head) = self.first(&format!("{base}/commits?per_page=1"))? else {
            return Ok(None);
        };
        let snapshot = sha_ok(&head.sha)?;
        let root = head
            .commit
            .ok_or_else(|| "the head commit has no tree".to_owned())?
            .tree
            .sha;
        if !self.is_regular_file(&base, &root, path)? {
            return Ok(None);
        }
        let url = format!(
            "{base}/commits?sha={snapshot}&path={}&per_page=1",
            query_value(path)
        );
        Ok(self.first(&url)?.map(|c| c.sha))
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

    const HEAD: &str = r#"[{"sha":"5aa9","commit":{"tree":{"sha":"a001"}}}]"#;
    const DENIED: &str = r#"{"message":"API rate limit exceeded"}"#;

    /// A git tree listing as GitHub shapes it.
    fn tree(name: &str, mode: &str, kind: &str, sha: &str) -> String {
        format!(
            r#"{{"sha":"x","truncated":false,"tree":[{{"path":"other","mode":"100644","type":"blob","sha":"0"}},{{"path":"{name}","mode":"{mode}","type":"{kind}","sha":"{sha}"}}]}}"#
        )
    }

    /// `current()` of `file:o/r/docs/a&b.md` against canned replies, with the request lines seen.
    fn lookup(replies: &[(u16, &str)]) -> (Result<Option<String>, String>, Vec<String>) {
        let (base, server) = serve(replies);
        let v = GithubVersions::new(&base, "hunter2").expect("client");
        let r = Ref::parse("file:o/r/docs/a&b.md").expect("ref");
        let got = v.current(&r);
        (got, server.join().expect("server"))
    }

    /// Replies for a path whose `docs` directory is a tree and whose last entry is `last`.
    fn walk(last: &str) -> Vec<(u16, String)> {
        vec![
            (200, HEAD.to_owned()),
            (200, tree("docs", "040000", "tree", "b002")),
            (200, last.to_owned()),
        ]
    }

    fn run(replies: &[(u16, String)]) -> (Result<Option<String>, String>, Vec<String>) {
        let borrowed: Vec<(u16, &str)> = replies.iter().map(|(c, b)| (*c, b.as_str())).collect();
        lookup(&borrowed)
    }

    #[test]
    fn every_read_is_bound_to_one_snapshot_and_the_entry_is_a_regular_file() {
        for mode in ["100644", "100755"] {
            let mut replies = walk(&tree("a&b.md", mode, "blob", "c003"));
            replies.push((200, r#"[{"sha":"c0ffee"}]"#.to_owned()));
            let (got, seen) = run(&replies);
            assert_eq!(got, Ok(Some("c0ffee".into())), "{mode}");
            // A push after the first read cannot change what the others see: the tree reads
            // name trees of the first commit, and the history read names that commit.
            assert_eq!(
                seen,
                [
                    "GET /repos/o/r/commits?per_page=1 HTTP/1.1",
                    "GET /repos/o/r/git/trees/a001 HTTP/1.1",
                    "GET /repos/o/r/git/trees/b002 HTTP/1.1",
                    "GET /repos/o/r/commits?sha=5aa9&path=docs%2Fa%26b.md&per_page=1 HTTP/1.1",
                ]
            );
        }
    }

    #[test]
    fn a_link_a_gitlink_a_directory_or_a_missing_entry_has_no_version() {
        // A symlink the Contents API would answer for with the target's file; a gitlink some
        // Contents shapes call a file; a directory; an entry that is not there at all.
        for (mode, kind) in [
            ("120000", "blob"),
            ("160000", "commit"),
            ("040000", "tree"),
            ("100644", "tree"),
            ("100644", "commit"),
        ] {
            let (got, seen) = run(&walk(&tree("a&b.md", mode, kind, "c003")));
            assert_eq!(
                (got, seen.len()),
                (Ok(None), 3),
                "{mode} {kind}: no history read"
            );
        }
        let (got, seen) = run(&walk(&tree("elsewhere.md", "100644", "blob", "c003")));
        assert_eq!((got, seen.len()), (Ok(None), 3), "not in the listing");
    }

    #[test]
    fn a_directory_on_the_way_must_be_a_plain_tree() {
        // `docs` is itself a symlink or a submodule: never followed.
        for (mode, kind) in [("120000", "blob"), ("160000", "commit")] {
            let r = vec![
                (200, HEAD.to_owned()),
                (200, tree("docs", mode, kind, "b002")),
            ];
            let (got, seen) = run(&r);
            assert_eq!((got, seen.len()), (Ok(None), 2), "{mode}");
        }
        assert_eq!(run(&[(200, HEAD.into()), (404, "{}".into())]).0, Ok(None));
    }

    #[test]
    fn nothing_to_read_is_absence_and_a_file_nothing_touched_has_no_version() {
        assert_eq!(lookup(&[(200, "[]")]).0, Ok(None), "no commits");
        let mut replies = walk(&tree("a&b.md", "100644", "blob", "c003"));
        replies.push((200, "[]".to_owned()));
        assert_eq!(run(&replies).0, Ok(None));
    }

    #[test]
    fn incomplete_or_failed_evidence_is_an_error_not_absence() {
        let file = tree("a&b.md", "100644", "blob", "c003");
        let cut = file.replace("\"truncated\":false", "\"truncated\":true");
        let mut cases: Vec<Vec<(u16, String)>> = vec![
            vec![(403, DENIED.into())],
            vec![(200, HEAD.into()), (403, DENIED.into())],
            walk(&cut),
            vec![(200, HEAD.into()), (200, "not json".into())],
            vec![(200, r#"[{"sha":"5aa9"}]"#.into())], // no tree on the head commit
            vec![(
                200,
                r#"[{"sha":"../x","commit":{"tree":{"sha":"a001"}}}]"#.into(),
            )],
            vec![(
                200,
                r#"[{"sha":"5aa9","commit":{"tree":{"sha":"a/../b"}}}]"#.into(),
            )],
        ];
        let mut history = walk(&file);
        history.push((500, DENIED.into()));
        cases.push(history);
        for replies in cases {
            let (got, _) = run(&replies);
            assert!(got.is_err(), "{replies:?}: {got:?}");
        }
    }

    #[test]
    fn only_plain_files_are_looked_up_in_a_plain_repository_at_a_bounded_depth() {
        let v = GithubVersions::new("http://127.0.0.1:9", "hunter2").expect("client");
        let doc = Ref::parse("doc:abc").expect("ref");
        assert_eq!(v.current(&doc), Ok(None), "no source for a Doc: no call");
        let bad = Ref::File {
            repo: "../x".into(),
            path: "p".into(),
            pin: crate::refs::Pin::Latest,
        };
        assert!(v.current(&bad).is_err());
        let (base, server) = serve(&[(200, HEAD)]);
        let v = GithubVersions::new(&base, "hunter2").expect("client");
        let deep = vec!["d"; MAX_DEPTH + 1].join("/");
        let r = Ref::parse(&format!("file:o/r/{deep}")).expect("ref");
        assert!(v.current(&r).is_err(), "too deep: no tree read");
        assert_eq!(server.join().expect("server").len(), 1);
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
