//! Settings: the admin operations behind the UI's settings view (`POST /api/settings_*`).
//!
//! Agents (credentials), repositories and projects, roles and the GitHub sync live in files the
//! server was pointed at (`--settings-dir`, or one flag per file). A change is validated, written
//! atomically (secrets owner-only), and only then applied to the running board, so the UI and the
//! files never disagree and every file stays human-readable. Each operation needs the `Admin`
//! capability. They are not MCP tools: a model should not mint credentials. The one exception is
//! `agent_enrol` (and `agent_enrol_revoke`), over `/api` only: it needs `Enrol`, mints only within
//! the caller's own role and projects, and only for itself (`lead.label`, at most 8).
//!
//! Apps signed in through OAuth are listed and revoked here too; their grants live in OAuth's own
//! state file. Nothing here ever returns a token except the one it just made, once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use rusty_oauth_server::Provider;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::agents::Grant;
use crate::api::{CallError, Identity, Shared, Who, acting};
use crate::board::{ProjectsSink, Roles};
use crate::domain::{Actor, BoardError, Capability, MoveRules, ProjectStatus};
use crate::github::{GithubConfig, GithubRepos};
use crate::history;
use crate::identities::{Credentials, read_private};
use crate::projects::{Projects, Statuses};
use crate::repo_feed::{self, Feed};
use crate::repos::{Owner, Snapshot};
use crate::syncer::{MIN_SECS, Syncer};
use crate::workflow::Workflow;

/// A signed-in app as the settings listing shows it (the OAuth crate has no serde).
fn client_json(c: &rusty_oauth_server::ClientSummary) -> Value {
    json!({
        "client_id": c.client_id,
        "client_name": c.client_name,
        "client_id_issued_at": c.client_id_issued_at,
        "redirect_uris": c.redirect_uris,
        "access_tokens": c.access_tokens,
        "refresh_tokens": c.refresh_tokens,
    })
}

/// What revoking an app dropped.
fn revoked_json(r: &rusty_oauth_server::RevokeSummary) -> Value {
    json!({
        "client_id": r.client_id,
        "client_name": r.client_name,
        "access_tokens": r.access_tokens,
        "refresh_tokens": r.refresh_tokens,
    })
}

const DEFAULT_API: &str = "https://api.github.com";
const DEFAULT_SECS: u64 = 60;
const HINT: &str =
    "start the board with --settings-dir DIR (or the matching file flag) to manage this here";

/// Where each kind of setting is kept. `None`: not configured, so read-only.
#[derive(Debug, Clone, Default)]
pub struct Files {
    /// Credentials: a token per agent, with its role and project limit.
    pub identities: Option<PathBuf>,
    /// Repositories and projects.
    pub projects: Option<PathBuf>,
    /// Roles and their capabilities.
    pub roles: Option<PathBuf>,
    /// The GitHub sync.
    pub github: Option<PathBuf>,
    /// Where the repository list is read from (owners, token, interval).
    pub repos: Option<PathBuf>,
    /// The repository list as last read from GitHub.
    pub repos_observed: Option<PathBuf>,
    /// Whether card movement rules are enforced.
    pub rules: Option<PathBuf>,
    /// The columns and the moves between them.
    pub workflow: Option<PathBuf>,
    /// Each project's status (active unless listed).
    pub project_status: Option<PathBuf>,
    /// The append-only record of settings calls (one JSON object a line, never a secret).
    pub audit: Option<PathBuf>,
    /// The append-only record of what each settings change altered (`history`).
    pub history: Option<PathBuf>,
}

impl Files {
    /// The settings files in one directory.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            identities: Some(dir.join("identities.json")),
            projects: Some(dir.join("projects.json")),
            roles: Some(dir.join("roles.json")),
            github: Some(dir.join("github.json")),
            repos: Some(dir.join("repos.json")),
            repos_observed: Some(dir.join("repos-observed.json")),
            rules: Some(dir.join("rules.json")),
            workflow: Some(dir.join("workflow.json")),
            project_status: Some(dir.join("project-status.json")),
            audit: Some(dir.join("settings-audit.jsonl")),
            history: Some(dir.join("settings-history.jsonl")),
        }
    }
}

/// How the server was started, shown read-only in the settings view.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ServerInfo {
    /// Where the cards are kept: a rusty_tick URL, or `None` for memory.
    pub tick: Option<String>,
    /// The public origin OAuth sign-in is served under, when on.
    pub issuer: Option<String>,
    /// Accepted `Host` names.
    pub hosts: Vec<String>,
}

/// The GitHub sync as its file holds it. The token is a secret: the file is owner-only.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GithubFile {
    /// `owner/name`.
    pub repo: String,
    /// REST base URL.
    #[serde(default = "default_api")]
    pub api: String,
    /// Seconds between runs.
    #[serde(default = "default_secs")]
    pub interval_secs: u64,
    /// The access token.
    pub token: String,
    /// Close cards a merged pull request names with `Closes card #N` (the merge watch, #1620).
    /// Off by default: the watch then only lists them in `board_metrics`.
    #[serde(default)]
    pub auto_close: bool,
    /// Mirror cards and issues both ways in `repo`: an issue is made for every card that has
    /// none, and open issues become cards. Off, only the merge watch runs. On by default, and
    /// written only when off, so a file with it on still loads in a board that predates it.
    #[serde(default = "default_issue_sync", skip_serializing_if = "is_true")]
    pub issue_sync: bool,
}

fn default_issue_sync() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_true(b: &bool) -> bool {
    *b
}

/// Where the repository list is read from. The token is a secret (read-only: Metadata read is
/// enough): the file is owner-only, and the token is not the sync's.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReposFile {
    /// REST base URL.
    #[serde(default = "default_api")]
    pub api: String,
    /// Whose repositories to list.
    pub owners: Vec<Owner>,
    /// Seconds between reads.
    #[serde(default = "default_repos_secs")]
    pub interval_secs: u64,
    /// The read-only access token.
    pub token: String,
}

fn default_repos_secs() -> u64 {
    3600
}

impl ReposFile {
    /// The lister this file describes.
    ///
    /// # Errors
    /// If the owners are empty, the interval is too short, or the API base or token is invalid.
    pub fn source(&self) -> Result<GithubRepos, String> {
        if self.owners.is_empty() {
            return Err("name at least one owner".into());
        }
        if self.interval_secs < repo_feed::MIN_SECS {
            return Err(format!(
                "the interval must be at least {} seconds",
                repo_feed::MIN_SECS
            ));
        }
        GithubRepos::new(&self.api, &self.token)
    }
}

/// The repository list's file, if there is one.
///
/// # Errors
/// If it exists but is group/world-readable, unreadable or invalid.
pub fn load_repos(path: &Path) -> Result<Option<ReposFile>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let file: ReposFile =
        serde_json::from_str(&read_private(path)?).map_err(|e| format!("repos: {e}"))?;
    file.source()?;
    Ok(Some(file))
}

fn default_api() -> String {
    DEFAULT_API.to_owned()
}

fn default_secs() -> u64 {
    DEFAULT_SECS
}

impl GithubFile {
    /// The validated client configuration.
    ///
    /// # Errors
    /// If the repo, API base or token is invalid, or the interval is too short.
    pub fn config(&self) -> Result<GithubConfig, String> {
        if self.interval_secs < MIN_SECS {
            return Err(format!("the interval must be at least {MIN_SECS} seconds"));
        }
        GithubConfig::new(&self.api, &self.repo, &self.token)
    }
}

/// Roles from a file.
///
/// # Errors
/// If it cannot be read or parsed, or no role holds `Admin` (nobody could ever change settings).
pub fn load_roles(path: &Path) -> Result<Roles, String> {
    let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let roles: Roles = serde_json::from_str(&json).map_err(|e| format!("roles: {e}"))?;
    check_roles(&roles)?;
    Ok(roles)
}

/// The rules file: `{"movement": "enforced" | "open"}`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesFile {
    /// Whether card moves follow the transition table.
    pub movement: MoveRules,
}

/// The movement rules from `path`, or the default ([`MoveRules::Enforced`]) if there is no such
/// file yet.
///
/// # Errors
/// If it exists but cannot be read or parsed.
pub fn load_rules(path: &Path) -> Result<MoveRules, String> {
    if !path.exists() {
        return Ok(MoveRules::default());
    }
    let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: RulesFile = serde_json::from_str(&json).map_err(|e| format!("rules: {e}"))?;
    Ok(file.movement)
}

/// The project statuses from `path`, or every project active if there is no such file yet.
///
/// # Errors
/// If it exists but cannot be read or parsed.
pub fn load_statuses(path: &Path) -> Result<Statuses, String> {
    if !path.exists() {
        return Ok(Statuses::default());
    }
    let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Statuses::parse(&json)
}

/// The workflow from `path`, or the default (the original seven columns) if there is no such
/// file yet.
///
/// # Errors
/// If it exists but cannot be read, parsed or validated.
pub fn load_workflow(path: &Path) -> Result<Workflow, String> {
    if !path.exists() {
        return Ok(Workflow::default());
    }
    let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&json).map_err(|e| format!("workflow: {e}"))
}

/// Roles must be plainly named, and some role must hold `Admin`.
/// Persist a project registry to the projects file at `path`, atomically.
///
/// Refuses while the file on disk is older than version 3, unreadable or invalid: saving would write version 3 and
/// so consume the marker the offline migration ([`crate::projects_v3`]) looks for, before its
/// folds and card moves have run (card #1873).
pub fn projects_sink(path: PathBuf) -> ProjectsSink {
    Box::new(move |projects: &Projects| {
        // Only a missing file may be created; anything unread or unverified is not replaced.
        match std::fs::read_to_string(&path) {
            Ok(json) => {
                let (_, legacy) = Projects::parse_versioned(&json)
                    .map_err(|e| format!("{}: not replaced: {e}", path.display()))?;
                if legacy {
                    return Err(format!(
                        "{} is older than version 3: stop the board and run --migrate-projects before changing the registry",
                        path.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: not replaced: {e}", path.display())),
        }
        write_projects(&path, projects)
    })
}

/// [`projects_sink`] without the guard: for the offline migration itself, which saves version 3
/// after the snapshots are taken.
pub fn migration_sink(path: PathBuf) -> ProjectsSink {
    Box::new(move |projects: &Projects| write_projects(&path, projects))
}

fn write_projects(path: &Path, projects: &Projects) -> Result<(), String> {
    let json = projects.file_json()?;
    rusty_atomic_file::write(path, json.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

fn check_roles(roles: &Roles) -> Result<(), String> {
    let plain = |n: &str| {
        !n.is_empty()
            && n.len() <= 40
            && n.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    };
    if let Some(bad) = roles.0.keys().find(|n| !plain(n)) {
        return Err(format!("role name {bad:?} must be 1-40 of a-z 0-9 _ -"));
    }
    if !roles
        .0
        .values()
        .any(|caps| caps.contains(&Capability::Admin))
    {
        return Err(
            "some role must hold the admin capability, or nobody could change settings".into(),
        );
    }
    Ok(())
}

/// The credentials at `path`. If there is no such file yet, one is created holding a first admin
/// (named `admin`, role `human`), and its token is returned: it is shown once and never again.
///
/// # Errors
/// If the file exists but is group/world-readable or invalid, there is no `human` role holding
/// `Admin` to give the first admin, or the file cannot be created.
pub fn open_credentials(
    path: &Path,
    roles: &Roles,
    projects: &Projects,
) -> Result<(Credentials, Option<String>), String> {
    if path.exists() {
        return Ok((Credentials::load(path, roles, projects)?, None));
    }
    if !roles
        .0
        .get("human")
        .is_some_and(|caps| caps.contains(&Capability::Admin))
    {
        return Err(format!(
            "{} does not exist, and there is no `human` role with the admin capability to give its first agent",
            path.display()
        ));
    }
    let (creds, token) = Credentials::first_admin("human")?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    creds.save(path)?;
    Ok((creds, Some(token)))
}

/// The GitHub file, if there is one.
///
/// # Errors
/// If it exists but is group/world-readable, unreadable or invalid.
pub fn load_github(path: &Path) -> Result<Option<GithubFile>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let file: GithubFile =
        serde_json::from_str(&read_private(path)?).map_err(|e| format!("github: {e}"))?;
    file.config()?;
    Ok(Some(file))
}

/// `Some(None)` when the key is present and null; `None` when absent.
fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Some(Option::deserialize(d)?))
}

/// `{"agent": {...}}`: the new agent's `role` must not be confused with the caller's own.
#[derive(Deserialize)]
struct WithAgent<A> {
    agent: A,
}

#[derive(Deserialize)]
struct AgentAdd {
    name: String,
    role: String,
    projects: Option<Vec<String>>,
    /// The model provider behind it, for separation of duties (#447).
    provider: Option<String>,
}

#[derive(Deserialize)]
struct AgentUpdate {
    name: String,
    role: Option<String>,
    /// Absent: unchanged. `null`: lift the limit. A list: limit to those projects.
    #[serde(default, deserialize_with = "present")]
    projects: Option<Option<Vec<String>>>,
    /// Absent: unchanged. `null`: unset. A name: the model provider behind it (#447).
    #[serde(default, deserialize_with = "present")]
    provider: Option<Option<String>>,
}

#[derive(Deserialize)]
struct AgentName {
    name: String,
}

/// `agent_enrol`: `agent_role` and `agent_projects`, because `role` already names the caller's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrol {
    label: String,
    agent_role: String,
    agent_projects: Option<Vec<String>>,
    // The caller's own `actor` and `role` (see `Who`), read by `acting`; refused if they differ.
    #[serde(rename = "actor")]
    _actor: Option<String>,
    #[serde(rename = "role")]
    _role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnrolLabel {
    label: String,
    #[serde(rename = "actor")]
    _actor: Option<String>,
    #[serde(rename = "role")]
    _role: Option<String>,
}

/// A registered agent's own role, projects and nickname; anything left out is cleared (the agent
/// acts as its connector again, with no nickname).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisteredAgentSet {
    id: String,
    agent_role: Option<String>,
    agent_projects: Option<Vec<String>>,
    nickname: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisteredAgentId {
    id: String,
}

/// Which registered agents to forget as stale, and whether to do it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StaleRevoke {
    /// Unused for more than this many hours (2 to 720; default 24: above the hour a last use may lag on disk).
    #[serde(default = "default_stale_hours")]
    older_than_hours: i64,
    /// Revoke them. Without it nothing changes and the answer is only the count.
    #[serde(default)]
    revoke: bool,
    /// With `revoke`: only these ids (a previewed list), and only if still stale.
    #[serde(default)]
    ids: Option<Vec<String>>,
    /// With `revoke`: release only these previewed claims (`card` and `holder` from the dry
    /// run's `claims`), each only if still held by a revoked agent. Without it, only the
    /// claims of the agents this call revokes.
    #[serde(default)]
    claims: Option<Vec<crate::board::ClaimRef>>,
}

/// The stale age the Settings view marks and its revoke-stale button uses, in hours.
fn default_stale_hours() -> i64 {
    24
}

const HOUR_MS: i64 = 3600 * 1000;

#[derive(Deserialize)]
struct AppId {
    client_id: String,
}

#[derive(Deserialize)]
struct ProjectsSet {
    /// The older listing: repository -> project -> paths (one repository per project).
    #[serde(default)]
    repos: Option<BTreeMap<String, BTreeMap<String, Vec<String>>>>,
    /// The version 2 registry (see `Projects::parse`): repositories and spanning projects.
    #[serde(default)]
    registry: Option<Value>,
}

#[derive(Deserialize)]
struct ProjectLink {
    project: String,
    repo: String,
    /// Paths the project owns in `repo` (none: all of the repository).
    #[serde(default)]
    paths: Vec<String>,
    /// Make (`true`) or stop making (`false`) the project `repo`'s catch-all: the owner of
    /// the paths no project claims. The project must already be linked.
    #[serde(default)]
    catch_all: Option<bool>,
    /// Remove the link instead of making it.
    #[serde(default)]
    unlink: bool,
    /// Make `repo` the project's default repository (it must already be linked).
    #[serde(default)]
    make_default: bool,
}

#[derive(Deserialize)]
struct ProjectAdopt {
    project: String,
    repo: String,
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct RepoSet {
    repo: String,
    /// `owner/name` on GitHub; none or blank clears it.
    github: Option<String>,
}

#[derive(Deserialize)]
struct ReposSet {
    owners: Vec<Owner>,
    api: Option<String>,
    interval_secs: Option<u64>,
    /// Absent or blank: keep the stored token, if the API base stays on its host.
    token: Option<String>,
}

#[derive(Deserialize)]
struct RolesSet {
    roles: Roles,
}

#[derive(Deserialize)]
struct RoleRename {
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct RulesSet {
    movement: MoveRules,
}

#[derive(Deserialize)]
struct ProjectStatusSet {
    project: String,
    status: ProjectStatus,
}

#[derive(Deserialize)]
struct WorkflowSet {
    workflow: Workflow,
}

#[derive(Deserialize)]
struct GithubSet {
    repo: String,
    api: Option<String>,
    interval_secs: Option<u64>,
    /// Absent: keep the stored choice (off at first).
    auto_close: Option<bool>,
    /// Absent: keep the stored choice (on at first).
    issue_sync: Option<bool>,
    /// Absent or blank: keep the stored token, if the API base stays on its host.
    token: Option<String>,
}

type Res = Result<Value, BoardError>;

/// A settings operation offered as an MCP tool.
pub struct SettingsTool {
    /// Tool name, the same as the `/api` operation.
    pub name: &'static str,
    /// Shown to agents.
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub schema: Value,
}

/// The settings operations an agent may call over MCP: every one except those that hand out or
/// take in a secret (`settings_agent_add`, `settings_agent_rotate` return a raw token;
/// `settings_github_set` takes one), which stay HTTP-only, a person's act in Settings. Each needs
/// the `admin` capability, and what it may grant is limited by the subset rule.
pub fn tools() -> Vec<SettingsTool> {
    let list = |item: Value| json!({"type": "array", "items": item});
    let text = json!({"type": "string"});
    let tool = |name, description, props: Value, required: &[&str]| {
        let mut properties = crate::api::who_properties();
        if let (Some(all), Some(mine)) = (properties.as_object_mut(), props.as_object()) {
            all.extend(mine.clone());
        }
        SettingsTool {
            name,
            description,
            schema: json!({"type": "object", "properties": properties, "required": required}),
        }
    };
    vec![
        tool(
            "settings_get",
            "Everything configurable (needs admin): agents, projects and repositories (`registry`), roles and capabilities, workflow, rules, project statuses, registered agents and files. Never a secret.",
            json!({}),
            &[],
        ),
        tool(
            "settings_audit",
            "Recent settings calls (needs admin), oldest first: who, operation, result (ok, refused, denied, failed) and why; never arguments.",
            json!({"limit": {"type": "integer", "description": "How many of the newest records (1-500, default 50)."}}),
            &[],
        ),
        tool(
            "settings_history",
            "What each settings change altered (needs admin), oldest first: when, who, operation, section, old and new value; never a secret. Keeps the newest 5000 entries within 2 MiB; a response holds at most 256 KiB (`truncated` says it was cut), and a change too large to keep whole is kept without its values (`omitted_bytes`).",
            json!({"limit": {"type": "integer", "description": "How many of the newest entries (1-500, default 50)."},
                   "section": {"type": "string", "description": "Only this section: agents, registry, roles, github, rules, workflow, project_status or registered_agents."}}),
            &[],
        ),
        tool(
            "settings_registered_agent_set",
            "Set a registered agent's own role, projects and nickname (needs admin). Anything left out is cleared, so it acts as its connector again. You can only give a role, capabilities and projects you hold; admin and enrol are never granted through a connector.",
            json!({"id": text, "agent_role": text, "agent_projects": list(text.clone()), "nickname": text}),
            &["id"],
        ),
        tool(
            "settings_registered_agent_revoke",
            "Forget a registered agent (needs admin): its key stops working at once and every card claim it held (in your projects) is released with a handoff comment (`released`; any that fail are in `not_released` and offered again by the revoke-stale preview). An unknown id changes nothing. It can register again, without its claims.",
            json!({"id": text}),
            &["id"],
        ),
        tool(
            "settings_registered_agent_revoke_stale",
            "Forget every registered agent last used (or, never used, created) more than `older_than_hours` ago (2-720), default 24 (needs admin), and release card claims of revoked agents. A dry run unless `revoke: true`: it returns `count`, the agent `ids` it would revoke, the `claims` it would release (the stale agents' claims and any left by agents revoked earlier, in your projects) and `unsaved` (a revocation that failed to write: call again with `revoke: true` to write it). Confirm with `revoke: true`, `ids` and `claims` (each `{card, holder}`) from the preview: only those are revoked and released, each only if still stale or still held by a revoked agent; without `claims`, only the claims of the agents revoked now. A real run returns the released `claims` and any `not_released`. After a board restart, a last use may count up to an hour late while registry writes succeed; if a last-use write failed, a recently used agent can look stale and must register again. Revoked agents can register again, without their claims.",
            json!({"older_than_hours": {"type": "integer", "description": "2-720, default 24."}, "revoke": {"type": "boolean", "description": "Really revoke; default false (dry run)."}, "ids": {"type": "array", "items": {"type": "string"}, "description": "With revoke: only these previewed ids, and only if still stale."}, "claims": {"type": "array", "items": {"type": "object", "properties": {"card": {"type": "string"}, "holder": {"type": "string"}}, "required": ["card", "holder"]}, "description": "With revoke: release only these previewed claims ({card, holder} from the dry run), each only if still held by a revoked agent."}}),
            &[],
        ),
        tool(
            "settings_agent_update",
            "Change a token credential's role, project limit or provider (needs admin): `{agent: {name, role?, projects?, provider?}}`; `projects: null` lifts the limit; `provider` (anthropic, openai, local, human, ...) is what separation of duties compares, `null` unsets it. You can only give what you hold.",
            json!({"agent": {"type": "object"}}),
            &["agent"],
        ),
        tool(
            "settings_agent_remove",
            "Remove a token credential (needs admin): `{name}`. The last admin cannot be removed.",
            json!({"name": text}),
            &["name"],
        ),
        tool(
            "settings_projects_set",
            "Replace the projects registry (needs admin): either `repos` (repository -> project -> paths) or `registry` (the version 2 file: repositories with an optional `github` slug and projects spanning repositories). A project that cards still use cannot lose the repository they are in.",
            json!({"repos": {"type": "object"}, "registry": {"type": "object"}}),
            &[],
        ),
        tool(
            "settings_project_link",
            "Link a project to a repository (needs admin): `{project, repo, paths?}` makes the project span `repo` too, owning `paths` there (none: the whole repository, which makes it the repository's catch-all); linking again replaces the paths. `catch_all: true` makes the (already linked) project the owner of the paths in `repo` that no project claims (moving the mark from another project; `false` removes it). `unlink: true` removes the link; a project keeps at least one repository. `make_default: true` makes the (already linked) `repo` the project's default repository.",
            json!({"project": text, "repo": text, "paths": {"type": "array", "items": text}, "catch_all": {"type": "boolean"}, "unlink": {"type": "boolean"}, "make_default": {"type": "boolean"}}),
            &["project", "repo"],
        ),
        tool(
            "settings_project_adopt",
            "Move a repository into another (needs admin): `{project, repo, paths}` makes the project that links all of repository `project` (and named like it) own `paths` in `repo` instead, and removes the repository (which must have no GitHub slug and no other linked project). Its cards stay.",
            json!({"project": text, "repo": text, "paths": {"type": "array", "items": text}}),
            &["project", "repo", "paths"],
        ),
        tool(
            "settings_repo_set",
            "Edit or add a repository (needs admin): `{repo, github?}` sets its GitHub slug (`owner/name`); none or blank clears it. A `repo` the registry lacks is added with that slug; adding a repository creates no project.",
            json!({"repo": text, "github": text}),
            &["repo"],
        ),
        tool(
            "settings_repos_refresh",
            "Read the repository list from GitHub now (needs admin): the owners and read-only token set in Settings, answered with the list and how each registry repository stands (linked, unassigned, archived, missing, renamed). A failed read keeps the last list, marked stale.",
            json!({}),
            &[],
        ),
        tool(
            "settings_roles_set",
            "Replace the roles (needs admin): `{roles: {name: [capabilities]}}`. You can only add capabilities you hold; admin and enrol are never granted through a connector.",
            json!({"roles": {"type": "object"}}),
            &["roles"],
        ),
        tool(
            "settings_role_rename",
            "Rename a role, agents included (needs admin).",
            json!({"from": text, "to": text}),
            &["from", "to"],
        ),
        tool(
            "settings_rules_set",
            "Whether card moves follow the transition table (needs admin): `movement` is `enforced` or `open`.",
            json!({"movement": {"type": "string", "enum": ["enforced", "open"]}}),
            &["movement"],
        ),
        tool(
            "settings_project_status_set",
            "Set a project's status (needs admin), such as active or paused.",
            json!({"project": text, "status": text}),
            &["project", "status"],
        ),
        tool(
            "settings_workflow_set",
            "Replace the workflow, its columns and moves (needs admin): `{workflow}` as `board_columns` shows it.",
            json!({"workflow": {"type": "object"}}),
            &["workflow"],
        ),
        tool(
            "settings_app_revoke",
            "Sign an app out (needs admin): drop its registration and every token it holds.",
            json!({"client_id": text}),
            &["client_id"],
        ),
    ]
}

/// Who is changing settings: their authority, and whether they came through a shared connector.
struct Caller {
    actor: Actor,
    via_connector: bool,
}

#[derive(Deserialize)]
struct HistoryRead {
    /// How many of the newest entries (1-500, default 50).
    limit: Option<usize>,
    /// Only this section.
    section: Option<String>,
}

#[derive(Deserialize)]
struct AuditRead {
    /// How many of the newest records (1-500, default 50).
    limit: Option<usize>,
}

/// Refusal records stop being appended once the audit file is this long, in bytes.
pub const MAX_REFUSAL_FILE: u64 = 4 << 20;

/// The longest reason kept in a refusal record, in characters.
const MAX_WHY: usize = 200;

/// Append `line` and a newline to `path`, creating it owner-only.
fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    writeln!(options.open(path)?, "{line}")
}

fn refused(why: impl Into<String>) -> BoardError {
    BoardError::Refused(why.into())
}

/// The settings service.
pub struct Settings {
    board: Arc<Shared>,
    files: Files,
    creds: Option<Arc<RwLock<Credentials>>>,
    syncer: Syncer,
    /// The sync as configured now (file, or the flags it started from), token included.
    github: Mutex<Option<GithubFile>>,
    /// The repository list's source as configured now, token included.
    repos: Mutex<Option<ReposFile>>,
    feed: Feed,
    /// One change at a time.
    changing: Mutex<()>,
    /// OAuth's provider, once the web layer turns sign-in on.
    oauth: OnceLock<Arc<Provider>>,
    server: ServerInfo,
}

impl Settings {
    /// `creds` is the set the web layer authenticates against (present when the board runs with
    /// per-model credentials); `github` is the sync's starting configuration, already running.
    pub fn new(
        board: Arc<Shared>,
        files: Files,
        creds: Option<Arc<RwLock<Credentials>>>,
        syncer: Syncer,
        github: Option<GithubFile>,
    ) -> Self {
        let this = Self {
            board,
            files,
            creds,
            syncer,
            github: Mutex::new(github),
            repos: Mutex::new(None),
            feed: Feed::default(),
            changing: Mutex::new(()),
            oauth: OnceLock::new(),
            server: ServerInfo::default(),
        };
        this.start_repo_list();
        this
    }

    /// Load the saved repository list and start reading it, if configured. A bad file is
    /// logged and leaves the list off: it is not the board's to refuse to start over.
    fn start_repo_list(&self) {
        if let Some(path) = &self.files.repos_observed {
            match repo_feed::load(path) {
                Ok(list) => self.board.set_repo_list(list),
                Err(e) => rusty_log::warn!(error = %e, "saved repository list ignored"),
            }
        }
        let Some(path) = &self.files.repos else {
            return;
        };
        match load_repos(path) {
            Ok(Some(file)) => {
                if let Err(e) = self.run_repo_feed(&file) {
                    rusty_log::warn!(error = %e, "repository list not started");
                }
                *self.repos.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
            }
            Ok(None) => {}
            Err(e) => rusty_log::warn!(error = %e, "repository list settings ignored"),
        }
    }

    fn run_repo_feed(&self, file: &ReposFile) -> Result<(), String> {
        let source = Arc::new(file.source()?);
        self.feed.start(
            Arc::clone(&self.board),
            source,
            file.owners.clone(),
            Duration::from_secs(file.interval_secs),
            self.files.repos_observed.clone(),
        )
    }

    /// Show how the server was started.
    #[must_use]
    pub fn with_server(mut self, server: ServerInfo) -> Self {
        self.server = server;
        self
    }

    /// List and revoke the apps signed in through `provider`. Only the first one is kept.
    pub fn attach_oauth(&self, provider: Arc<Provider>) {
        let _ = self.oauth.set(provider);
    }

    /// Settings with nothing configured: every change is refused with the way to enable it.
    pub fn read_only(board: Arc<Shared>) -> Self {
        let syncer = Syncer::new(Arc::clone(&board));
        Self::new(board, Files::default(), None, syncer, None)
    }

    /// Run a settings operation, or `None` if `name` is not one.
    pub fn call(
        &self,
        name: &str,
        identity: Option<&Identity>,
        args: Value,
    ) -> Option<Result<Value, CallError>> {
        if matches!(name, "agent_enrol" | "agent_enrol_revoke") {
            return Some(self.enrolling(name, identity, args));
        }
        let run: fn(&Self, &Caller, Value) -> Res = match name {
            "settings_get" => |s, _, _| s.get(),
            "settings_audit" => |s, _, a| s.audit_read(&parse(a)?),
            "settings_history" => |s, _, a| s.history_read(&parse(a)?),
            "settings_agent_add" => {
                |s, by, a| s.agent_add(by, &parse::<WithAgent<AgentAdd>>(a)?.agent)
            }
            "settings_agent_update" => {
                |s, by, a| s.agent_update(by, &parse::<WithAgent<AgentUpdate>>(a)?.agent)
            }
            "settings_agent_remove" => |s, _, a| s.agent_remove(&parse(a)?),
            "settings_agent_rotate" => |s, by, a| s.agent_rotate(by, &parse(a)?),
            "settings_projects_set" => |s, _, a| s.projects_set(&parse(a)?),
            "settings_project_link" => |s, _, a| s.project_link(&parse(a)?),
            "settings_repo_set" => |s, _, a| s.repo_set(&parse(a)?),
            "settings_project_adopt" => |s, _, a| s.project_adopt(&parse(a)?),
            "settings_roles_set" => |s, by, a| s.roles_set(by, &parse(a)?),
            "settings_role_rename" => |s, _, a| s.role_rename(&parse(a)?),
            "settings_github_set" => |s, _, a| s.github_set(&parse(a)?),
            "settings_github_clear" => |s, _, _| s.github_clear(),
            "settings_repos_set" => |s, _, a| s.repos_set(&parse(a)?),
            "settings_repos_clear" => |s, _, _| s.repos_clear(),
            "settings_repos_refresh" => |s, _, _| s.repos_refresh(),
            "settings_rules_set" => |s, by, a| s.rules_set(&by.actor, &parse(a)?),
            "settings_project_status_set" => |s, by, a| s.project_status_set(&by.actor, &parse(a)?),
            "settings_workflow_set" => {
                |s, by, a| s.workflow_set(&by.actor, parse::<WorkflowSet>(a)?.workflow)
            }
            "settings_registered_agent_set" => |s, by, a| s.registered_agent_set(by, &parse(a)?),
            "settings_registered_agent_revoke" => {
                |s, by, a| s.registered_agent_revoke(by, &parse(a)?)
            }
            "settings_registered_agent_revoke_stale" => {
                |s, by, a| s.registered_agent_revoke_stale(by, &parse(a)?)
            }
            "settings_app_revoke" => |s, _, a| s.app_revoke(&parse(a)?),
            _ => return None,
        };
        Some(self.admin(name, identity, args, run))
    }

    /// `agent_enrol` and `agent_enrol_revoke`: not admin settings, but gated by `Enrol` and bound
    /// to the caller's own credential, which becomes the lead of whatever it mints.
    fn enrolling(
        &self,
        name: &str,
        identity: Option<&Identity>,
        args: Value,
    ) -> Result<Value, CallError> {
        let Some(lead) = identity else {
            return Err(refused("this needs an authenticated credential").into());
        };
        let who: Who =
            serde_json::from_value(args.clone()).map_err(|e| CallError::BadArgs(e.to_string()))?;
        let actor = acting(&self.board, identity, &who)?;
        if !actor.caps.contains(&Capability::Enrol) {
            return Err(BoardError::Forbidden(Capability::Enrol).into());
        }
        let _one_at_a_time = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let caller = Caller {
            actor: actor.clone(),
            via_connector: lead.connector,
        };
        let out = self.recorded(&caller, name, || {
            if name == "agent_enrol" {
                self.enrol(&actor, &lead.actor, &parse(args)?)
            } else {
                self.enrol_revoke(&lead.actor, &parse(args)?)
            }
        });
        out.map_err(CallError::Board)
    }

    /// Mint `lead.label` for the caller, no wider than the caller: a role whose capabilities are
    /// a subset of the caller's and never `Enrol` or `Admin`, and projects within the caller's.
    fn enrol(&self, caller: &Actor, lead: &str, a: &Enrol) -> Res {
        let roles = self.board.roles();
        let caps = roles
            .0
            .get(&a.agent_role)
            .ok_or_else(|| refused(format!("there is no role {:?}", a.agent_role)))?;
        if [Capability::Enrol, Capability::Admin, Capability::Approve]
            .iter()
            .any(|c| caps.contains(c))
        {
            return Err(refused(
                "a minted agent cannot hold enrol, admin or approve",
            ));
        }
        if let Some(extra) = caps.iter().find(|c| !caller.caps.contains(c)) {
            return Err(refused(format!(
                "you do not hold {extra:?}, so you cannot mint it"
            )));
        }
        let projects = match (&caller.projects, &a.agent_projects) {
            (Some(_), None) => {
                return Err(refused(
                    "you are limited to some projects: name agent_projects",
                ));
            }
            (Some(own), Some(asked)) => {
                if let Some(p) = asked.iter().find(|p| !own.contains(*p)) {
                    return Err(refused(format!("you do not work in project {p:?}")));
                }
                a.agent_projects.clone()
            }
            (None, _) => a.agent_projects.clone(),
        };
        self.check_grant(&a.agent_role, projects.as_deref())?;
        let token = self.change_creds(|c| {
            c.add_child(lead, &a.label, a.agent_role.clone(), projects.clone())
        })?;
        rusty_log::warn!(lead = %lead, label = %a.label, role = %a.agent_role, projects = ?projects, "agent minted");
        Ok(json!({ "token": token, "agent": format!("{lead}.{}", a.label) }))
    }

    /// Remove minted agents that no longer fit under their lead (after a lead or roles change).
    fn prune_minted(&self) -> Result<Vec<String>, BoardError> {
        let roles = self.board.roles();
        let due = self.creds.as_ref().is_some_and(|c| {
            !c.read()
                .unwrap_or_else(PoisonError::into_inner)
                .exceeding(&roles)
                .is_empty()
        });
        if !due {
            return Ok(Vec::new());
        }
        let gone = self.change_creds(|c| Ok(c.prune_children(&roles)))?;
        rusty_log::warn!(removed = ?gone, "minted agents removed: they exceeded their lead");
        Ok(gone)
    }

    /// Remove one agent the caller minted, and nothing else.
    fn enrol_revoke(&self, lead: &str, a: &EnrolLabel) -> Res {
        let child = format!("{lead}.{}", a.label);
        self.change_creds(|c| match c.parent_of(&child) {
            Some(p) if p == lead => c.remove(&child),
            _ => Err(format!("you did not mint {child:?}")),
        })?;
        rusty_log::warn!(lead = %lead, agent = %child, "minted agent revoked");
        Ok(json!({ "ok": true }))
    }

    fn admin(
        &self,
        op: &str,
        identity: Option<&Identity>,
        args: Value,
        run: fn(&Self, &Caller, Value) -> Res,
    ) -> Result<Value, CallError> {
        let who: Who =
            serde_json::from_value(args.clone()).map_err(|e| CallError::BadArgs(e.to_string()))?;
        let actor = acting(&self.board, identity, &who)?;
        let caller = Caller {
            actor,
            via_connector: identity.is_some_and(|i| i.connector),
        };
        let op = op.to_owned();
        if !caller.actor.caps.contains(&Capability::Admin) {
            let denied = BoardError::Forbidden(Capability::Admin);
            self.audit(&caller, &op, Err(&denied));
            return Err(denied.into());
        }
        // The connector's registration proof is not an argument of the operation.
        let mut args = args;
        if let Some(m) = args.as_object_mut() {
            m.remove("agent_id");
            m.remove("agent_key");
        }
        let _one_at_a_time = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let out = self.recorded(&caller, &op, || run(self, &caller, args));
        self.audit(&caller, &op, out.as_ref().map(|_| ()));
        out.map_err(CallError::Board)
    }

    /// Run `run`, and when it succeeded, record each settings section it changed. Every settings
    /// write passes here, so a new operation is covered without its own code. Callers hold the
    /// `changing` lock, so the two snapshots see nothing but this change.
    fn recorded(&self, by: &Caller, op: &str, run: impl FnOnce() -> Res) -> Res {
        let Some(path) = self.files.history.as_deref() else {
            return run();
        };
        let before = self.get().map(|v| history::snapshot(&v));
        let out = run();
        if out.is_ok() {
            self.record_changes(path, by, op, before);
        }
        out
    }

    fn record_changes(
        &self,
        path: &Path,
        by: &Caller,
        op: &str,
        before: Result<serde_json::Map<String, Value>, BoardError>,
    ) {
        let (Ok(before), Ok(after)) = (before, self.get().map(|v| history::snapshot(&v))) else {
            rusty_log::warn!(op = %op, "could not read the settings to record their history");
            return;
        };
        let at_ms = self.board.now_ms();
        let entries: Vec<history::Entry> = history::changes(&before, &after)
            .into_iter()
            .map(|(section, old, new)| history::Entry {
                at_ms,
                actor: by.actor.name.clone(),
                via_connector: by.via_connector,
                op: op.to_owned(),
                section,
                old,
                new,
            })
            .collect();
        if let Err(e) = history::append(path, &entries) {
            rusty_log::warn!(error = %e, "could not write the settings history");
        }
    }

    /// Record one settings call: who, which operation, how it ended. Never its arguments, which
    /// may hold secrets. A record that cannot be written is logged, not hidden.
    fn audit(&self, by: &Caller, op: &str, outcome: Result<(), &BoardError>) {
        let (result, why) = match outcome {
            Ok(()) => ("ok", None),
            Err(
                e @ (BoardError::Forbidden(_)
                | BoardError::ForbiddenAny(_)
                | BoardError::OutOfScope(_)),
            ) => ("denied", Some(e.to_string())),
            Err(e @ BoardError::Refused(_)) => ("refused", Some(e.to_string())),
            Err(e) => ("failed", Some(e.to_string())),
        };
        let line = json!({
            "at_ms": self.board.now_ms(),
            "actor": by.actor.name,
            "via_connector": by.via_connector,
            "op": op,
            "result": result,
            "why": why,
        });
        rusty_log::warn!(actor = %by.actor.name, op = %op, result = result, "settings call");
        let Some(path) = &self.files.audit else {
            return;
        };
        if let Err(e) = append_line(path, &line.to_string()) {
            rusty_log::warn!(error = %e, "could not write the settings audit record");
        }
    }

    /// Record a board operation that was refused or failed, in the same file `settings_audit`
    /// reads: who, which operation, the card it named and why.
    ///
    /// `actor` is the verified caller: the credential's identity, or its registered agent only
    /// when the agent's key checks out. What the call merely claimed, when that differs, is kept
    /// apart as `claimed_actor`. The reason is the board's own error text, capped; a malformed
    /// argument's detail (which can quote its value) is replaced by a fixed phrase, and the
    /// arguments themselves are never stored. Reads are skipped, and the file stops growing at
    /// [`MAX_REFUSAL_FILE`], so a looping client cannot fill the disk.
    pub fn audit_refusal(
        &self,
        identity: Option<&Identity>,
        op: &str,
        args: &Value,
        err: &CallError,
    ) {
        if op.starts_with("board_") || matches!(op, "card_get" | "card_trace" | "inbox_list") {
            return;
        }
        let text = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .map(|s| s.chars().take(64).collect::<String>())
        };
        let claimed = text("agent_id").or_else(|| text("actor"));
        let verified_agent = identity.filter(|i| i.connector).and_then(|i| {
            let (id, key) = (
                args.get("agent_id")?.as_str()?,
                args.get("agent_key")?.as_str()?,
            );
            self.board
                .verify_agent(&i.actor, id, key)
                .map(|_| id.chars().take(64).collect::<String>())
        });
        let actor = match identity {
            Some(i) => verified_agent.clone().unwrap_or_else(|| i.actor.clone()),
            None => claimed.clone().unwrap_or_default(),
        };
        let claimed_actor = claimed.filter(|c| *c != actor);
        let (result, why) = match err {
            CallError::BadArgs(_) => ("bad_args", "the arguments did not parse".to_owned()),
            CallError::Board(
                e @ (BoardError::Forbidden(_)
                | BoardError::ForbiddenAny(_)
                | BoardError::OutOfScope(_)),
            ) => ("denied", e.to_string()),
            CallError::Board(e) => ("refused", e.to_string()),
        };
        let line = json!({
            "at_ms": self.board.now_ms(),
            "actor": actor,
            "claimed_actor": claimed_actor,
            "via_connector": identity.is_some_and(|i| i.connector),
            "op": op,
            "card": text("id"),
            "result": result,
            "why": why.chars().take(MAX_WHY).collect::<String>(),
        });
        let Some(path) = &self.files.audit else {
            return;
        };
        if std::fs::metadata(path).is_ok_and(|m| m.len() >= MAX_REFUSAL_FILE) {
            rusty_log::warn!("the audit file is full: a refusal was not recorded");
            return;
        }
        if let Err(e) = append_line(path, &line.to_string()) {
            rusty_log::warn!(error = %e, "could not write the refusal record");
        }
    }

    /// The newest `limit` history entries (of one section, when given), oldest first.
    fn history_read(&self, a: &HistoryRead) -> Res {
        let path = self.file(&self.files.history)?;
        let limit = a.limit.unwrap_or(50).clamp(1, 500);
        let page = history::read(&path, limit, a.section.as_deref())
            .map_err(|e| refused(format!("{}: {e}", path.display())))?;
        Ok(json!({ "entries": page.entries, "truncated": page.truncated }))
    }

    /// The newest `limit` audit records, oldest first.
    fn audit_read(&self, a: &AuditRead) -> Res {
        let path = self.file(&self.files.audit)?;
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(refused(format!("{}: {e}", path.display()))),
        };
        let limit = a.limit.unwrap_or(50).clamp(1, 500);
        let mut records: Vec<Value> = text
            .lines()
            .rev()
            .take(limit)
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        records.reverse();
        Ok(json!({ "records": records }))
    }

    /// What `by` may hand out: only capabilities and projects it holds itself, so no actor can
    /// raise itself, directly or through another agent; and `admin` or `enrol` only from a
    /// person's own token in Settings, never through a shared connector.
    fn may_grant(
        &self,
        by: &Caller,
        role: Option<&str>,
        projects: Option<&[String]>,
    ) -> Result<(), BoardError> {
        if let Some(role) = role {
            let roles = self.board.roles();
            let caps = roles
                .0
                .get(role)
                .ok_or_else(|| refused(format!("there is no role {role:?}")))?;
            self.may_add(by, caps.iter().copied())?;
        }
        if let (Some(own), granted) = (&by.actor.projects, projects) {
            let ok = granted.is_some_and(|g| g.iter().all(|p| own.contains(p)));
            if !ok {
                return Err(refused(
                    "you are limited to some projects: grant only projects you work in",
                ));
            }
        }
        Ok(())
    }

    /// `caps` may be given by `by`: `admin` and `enrol` only by a person's own token (the caller
    /// is an admin already), never through a shared connector; any other capability only if
    /// `by` holds it.
    fn may_add(
        &self,
        by: &Caller,
        caps: impl Iterator<Item = Capability>,
    ) -> Result<(), BoardError> {
        let caps: Vec<Capability> = caps.collect();
        let privileged = |c: &&Capability| {
            matches!(
                c,
                Capability::Admin | Capability::Enrol | Capability::Approve
            )
        };
        if by.via_connector && caps.iter().any(|c| privileged(&c)) {
            return Err(refused(
                "admin, enrol and approve are granted by a person in Settings with their own token, not through a shared connector",
            ));
        }
        for cap in caps {
            if !matches!(
                cap,
                Capability::Admin | Capability::Enrol | Capability::Approve
            ) && !by.actor.caps.contains(&cap)
            {
                return Err(refused(format!(
                    "you do not hold {cap:?}, so you cannot grant it"
                )));
            }
        }
        Ok(())
    }

    fn get(&self) -> Res {
        let agents: Vec<Value> = self.creds.as_ref().map_or_else(Vec::new, |c| {
            let creds = c.read().unwrap_or_else(PoisonError::into_inner);
            creds
                .list()
                .map(|i| {
                    let mut agent =
                        json!({ "actor": i.actor, "role": i.role, "projects": i.projects });
                    if let Some(lead) = creds.parent_of(&i.actor) {
                        agent["parent"] = json!(lead);
                    }
                    agent
                })
                .collect()
        });
        let github = self.github.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|g| {
            json!({ "repo": g.repo, "api": g.api, "interval_secs": g.interval_secs, "auto_close": g.auto_close, "issue_sync": g.issue_sync, "has_token": !g.token.is_empty(),
                    "running": self.syncer.repo().is_some() })
        });
        let list = self.board.repo_list();
        let repo_list = json!({
            "configured": self.repos.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|r| json!({
                "owners": r.owners, "api": r.api, "interval_secs": r.interval_secs,
                "has_token": !r.token.is_empty(), "running": self.feed.running() })),
            "fetched_ms": list.fetched_ms,
            "stale": list.stale,
            "count": list.repos.len(),
            "states": self.board.repo_states(),
        });
        Ok(json!({
            "repo_list": repo_list,
            "files": {
                "agents": self.creds.is_some() && self.files.identities.is_some(),
                "projects": self.files.projects.is_some(),
                "roles": self.files.roles.is_some(),
                "github": self.files.github.is_some(),
                "rules": self.files.rules.is_some(),
                "workflow": self.files.workflow.is_some(),
                "project_status": self.files.project_status.is_some(),
                "repos": self.files.repos.is_some(),
            },
            "agents": agents,
            "repos": self.board.projects(),
            "registry": self.board.projects().registry_value().map_err(refused)?,
            "roles": self.board.roles(),
            "capabilities": Capability::ALL,
            "capability_about": Capability::ALL.map(|c| (c, c.about())).into_iter().collect::<BTreeMap<_, _>>(),
            "github": github,
            "rules": RulesFile { movement: self.board.move_rules() },
            "workflow": self.board.workflow(),
            "project_status": self.board.statuses(),
            "apps": self.oauth.get().map(|p| p.store().list_clients().iter().map(client_json).collect::<Vec<_>>()),
            "registered_agents": self.board.agent_list(),
            "registered_agent_slots": crate::agents::MAX_PER_CONNECTOR,
            "registered_agent_stale_hours": default_stale_hours(),
            "registered_agents_stale": self.board.stale_agents(default_stale_hours() * HOUR_MS),
            "server": self.server,
            "paths": {
                "agents": self.files.identities,
                "projects": self.files.projects,
                "roles": self.files.roles,
                "github": self.files.github,
                "rules": self.files.rules,
                "workflow": self.files.workflow,
                "project_status": self.files.project_status,
            },
        }))
    }

    /// Give a registered agent its own role and projects (an admin may widen as well as narrow);
    /// with neither, it acts as its connector again.
    fn registered_agent_set(&self, by: &Caller, a: &RegisteredAgentSet) -> Res {
        let grant = Grant {
            role: a.agent_role.clone(),
            projects: a.agent_projects.clone(),
        };
        self.board.check_agent_grant(&grant, None)?;
        if grant == Grant::default() {
            // A reset hands back the connector's whole role and every project it works in.
            let (role, projects) = self.connector_grant_of(&a.id)?;
            self.may_grant(by, Some(&role), projects.as_deref())?;
        } else {
            self.may_grant(by, a.agent_role.as_deref(), a.agent_projects.as_deref())?;
        }
        // The nickname first: a bad one then changes nothing.
        let known = self.board.set_agent_nickname(&a.id, a.nickname.clone())?;
        if known && self.board.set_agent_grant(&a.id, grant)? {
            rusty_log::warn!(agent = %a.id, role = ?a.agent_role, projects = ?a.agent_projects, "registered agent regranted");
            Ok(json!({"id": a.id, "agent_role": a.agent_role, "agent_projects": a.agent_projects}))
        } else {
            Err(refused(format!("no registered agent {:?}", a.id)))
        }
    }

    /// The role and project limit an agent falls back to: its connector's.
    fn connector_grant_of(&self, id: &str) -> Result<(String, Option<Vec<String>>), BoardError> {
        let agent = self
            .board
            .agent_list()
            .into_iter()
            .find(|a| a.id == id)
            .ok_or_else(|| refused(format!("no registered agent {id:?}")))?;
        let creds = self.creds.as_ref().ok_or_else(|| {
            refused(
                "the connector's role is not known here, so a reset cannot be checked".to_owned(),
            )
        })?;
        let creds = creds.read().unwrap_or_else(PoisonError::into_inner);
        let i = creds
            .by_actor(&agent.connector)
            .ok_or_else(|| refused(format!("no connector {:?}", agent.connector)))?;
        Ok((i.role.clone(), i.projects.clone()))
    }

    /// Forget a registered agent: its key stops working at once and its claims are released
    /// (#1644); it can register again, without them.
    fn registered_agent_revoke(&self, by: &Caller, a: &RegisteredAgentId) -> Res {
        let Some(r) = self.board.revoke_agent(&a.id, &by.actor)? else {
            return Err(refused(format!("no registered agent {:?}", a.id)));
        };
        Ok(json!({"revoked": a.id, "released": r.released, "not_released": r.failed}))
    }

    /// Forget registered agents unused for `older_than_hours`: a dry run unless `revoke`.
    /// A dry run lists the claims a real run would release (`claims`); a real run lists those it
    /// released (`claims`) and any it could not (`not_released`).
    fn registered_agent_revoke_stale(&self, by: &Caller, a: &StaleRevoke) -> Res {
        if !(2..=720).contains(&a.older_than_hours) {
            return Err(refused("older_than_hours is 2 to 720".to_owned()));
        }
        let age_ms = a.older_than_hours * HOUR_MS;
        let (ids, claims, failed) = if a.revoke {
            let (ids, r) = self.board.revoke_stale_agents(
                age_ms,
                a.ids.as_deref(),
                a.claims.as_deref(),
                &by.actor,
            )?;
            rusty_log::warn!(
                count = ids.len(),
                released = r.released.len(),
                hours = a.older_than_hours,
                "stale registered agents revoked"
            );
            (ids, r.released, r.failed)
        } else {
            let ids = self.board.stale_agents(age_ms);
            let claims = self.board.claims_released_by(&ids, &by.actor)?;
            (ids, claims, Vec::new())
        };
        Ok(json!({
            "dry_run": !a.revoke, "older_than_hours": a.older_than_hours, "count": ids.len(), "ids": ids,
            "claims": claims, "not_released": failed, "unsaved": self.board.agents_unsaved(),
        }))
    }

    /// Sign an app out: drop its registration and every token it holds. It can sign in again.
    fn app_revoke(&self, a: &AppId) -> Res {
        let provider = self
            .oauth
            .get()
            .ok_or_else(|| refused("OAuth sign-in is off: start the board with --issuer"))?;
        match provider.store().revoke_client(&a.client_id) {
            Ok(Some(gone)) => Ok(revoked_json(&gone)),
            Ok(None) => Err(refused(format!("no app {:?}", a.client_id))),
            Err(e) => Err(refused(format!("not revoked: {e}"))),
        }
    }

    /// The role must exist and every named project too.
    fn check_grant(&self, role: &str, projects: Option<&[String]>) -> Result<(), BoardError> {
        if !self.board.roles().0.contains_key(role) {
            return Err(refused(format!("there is no role {role:?}")));
        }
        if let Some(projects) = projects {
            if projects.is_empty() {
                return Err(refused(
                    "a project limit must name at least one project (omit it for all)",
                ));
            }
            let known = self.board.projects();
            if let Some(p) = projects.iter().find(|p| !known.contains(p)) {
                return Err(refused(format!("there is no project {p:?}")));
            }
        }
        Ok(())
    }

    /// Change the credentials: on a copy, which must keep someone able to change settings, is
    /// saved, and only then swapped in.
    fn change_creds<T>(
        &self,
        f: impl FnOnce(&mut Credentials) -> Result<T, String>,
    ) -> Result<T, BoardError> {
        let (Some(creds), Some(path)) = (&self.creds, &self.files.identities) else {
            return Err(refused(format!(
                "agents are kept in a credentials file; {HINT}"
            )));
        };
        let mut live = creds.write().unwrap_or_else(PoisonError::into_inner);
        let mut next = live.clone();
        let out = f(&mut next).map_err(refused)?;
        self.keeps_an_admin(&next, &self.board.roles())?;
        self.fits_saved_roles(&next)?;
        next.save(path).map_err(refused)?;
        *live = next;
        Ok(out)
    }

    fn keeps_an_admin(&self, creds: &Credentials, roles: &Roles) -> Result<(), BoardError> {
        let ok = creds.list().any(|i| {
            roles
                .0
                .get(&i.role)
                .is_some_and(|caps| caps.contains(&Capability::Admin))
        });
        ok.then_some(())
            .ok_or_else(|| refused("that would leave no agent able to change settings"))
    }

    fn agent_add(&self, by: &Caller, a: &AgentAdd) -> Res {
        self.check_grant(&a.role, a.projects.as_deref())?;
        self.may_grant(by, Some(&a.role), a.projects.as_deref())?;
        if let Some(p) = &a.provider {
            crate::identities::check_provider(p).map_err(refused)?;
        }
        let identity = Identity {
            actor: a.name.clone(),
            role: a.role.clone(),
            projects: a.projects.clone(),
            connector: false,
            provider: a.provider.clone(),
            view: crate::api::ViewProfile::default(),
        };
        let token = self.change_creds(|c| c.add(identity.clone()))?;
        Ok(json!({ "token": token, "agent": identity }))
    }

    fn agent_update(&self, by: &Caller, a: &AgentUpdate) -> Res {
        let current_role = self
            .creds
            .as_ref()
            .and_then(|c| {
                let creds = c.read().unwrap_or_else(PoisonError::into_inner);
                creds
                    .list()
                    .find(|i| i.actor == a.name)
                    .map(|i| i.role.clone())
            })
            .ok_or_else(|| refused(format!("no agent {:?}", a.name)))?;
        let role = a.role.clone().unwrap_or(current_role);
        self.check_grant(&role, a.projects.as_ref().and_then(Option::as_deref))?;
        self.may_grant(
            by,
            Some(&role),
            a.projects.as_ref().and_then(Option::as_deref),
        )?;
        if let Some(Some(p)) = &a.provider {
            crate::identities::check_provider(p).map_err(refused)?;
        }
        self.change_creds(|c| {
            c.update(&a.name, Some(role), a.projects.clone())?;
            match &a.provider {
                Some(p) => c.set_provider(&a.name, p.clone()),
                None => Ok(()),
            }
        })?;
        let pruned = self.prune_minted()?;
        Ok(json!({ "ok": true, "removed": pruned }))
    }

    fn agent_remove(&self, a: &AgentName) -> Res {
        self.change_creds(|c| c.remove(&a.name))?;
        Ok(json!({ "ok": true }))
    }

    fn agent_rotate(&self, by: &Caller, a: &AgentName) -> Res {
        // A new raw token is a person's act in Settings: through a connector it would hand out
        // (and lock out) any credential, an admin's included.
        if by.via_connector {
            return Err(refused(
                "tokens are rotated by a person in Settings with their own token, not through a shared connector".to_owned(),
            ));
        }
        let token = self.change_creds(|c| c.rotate(&a.name))?;
        Ok(json!({ "token": token }))
    }

    fn file(&self, path: &Option<PathBuf>) -> Result<PathBuf, BoardError> {
        path.clone()
            .ok_or_else(|| refused(format!("this is not kept in a file; {HINT}")))
    }

    fn projects_set(&self, a: &ProjectsSet) -> Res {
        let path = self.file(&self.files.projects)?;
        let new = match (&a.repos, &a.registry) {
            (Some(repos), None) => Projects::from_listing(repos.clone())
                .map_err(refused)?
                .keeping_facts_of(&self.board.projects()),
            (None, Some(registry)) => Projects::parse(&registry.to_string()).map_err(refused)?,
            _ => {
                return Err(refused(
                    "give either `repos` or `registry`, not both".to_owned(),
                ));
            }
        };
        self.apply_projects(path, new)
    }

    fn project_link(&self, a: &ProjectLink) -> Res {
        let path = self.file(&self.files.projects)?;
        let old = self.board.projects();
        let new = if let Some(on) = a.catch_all {
            old.with_catch_all(&a.project, &a.repo, on)
        } else if a.unlink {
            old.without_link(&a.project, &a.repo)
        } else if a.make_default {
            old.with_default_repo(&a.project, &a.repo)
        } else {
            old.with_link(&a.project, &a.repo, &a.paths)
        }
        .map_err(refused)?;
        self.apply_projects(path, new)
    }

    fn project_adopt(&self, a: &ProjectAdopt) -> Res {
        let path = self.file(&self.files.projects)?;
        let new = self
            .board
            .projects()
            .with_adopted(&a.project, &a.repo, &a.paths)
            .map_err(refused)?;
        self.apply_projects(path, new)
    }

    fn repo_set(&self, a: &RepoSet) -> Res {
        let path = self.file(&self.files.projects)?;
        let github = a.github.as_deref().map(str::trim).filter(|g| !g.is_empty());
        // The slug is checked against GitHub's list in `apply_projects`.
        let old = self.board.projects();
        let new = match (old.contains_repo(&a.repo), github) {
            (false, Some(slug)) => old.with_repo(&a.repo, slug),
            _ => old.with_github(&a.repo, github),
        }
        .map_err(refused)?;
        self.apply_projects(path, new)
    }

    /// Once GitHub's list is known, a slug is chosen from it, never typed in (#1716). Every
    /// registry change lands in `apply_projects`, so this holds for `settings_repo_set` and a
    /// whole `settings_projects_set` alike. Only a slug the registry did not hold already is
    /// checked, so a repository GitHub has since archived or lost blocks no other edit.
    fn check_new_slugs(&self, new: &Projects) -> Result<(), BoardError> {
        let list = self.board.repo_list();
        if list.repos.is_empty() {
            return Ok(());
        }
        let old = self.board.projects();
        let held = |g: &str| old.github_slugs().any(|o| o.eq_ignore_ascii_case(g));
        let listed = |g: &str| list.repos.iter().any(|r| r.slug.eq_ignore_ascii_case(g));
        match new.github_slugs().find(|g| !held(g) && !listed(g)) {
            Some(g) => Err(refused(format!(
                "{g} is not a repository GitHub lists for the configured owners; refresh the list or add the owner"
            ))),
            None => Ok(()),
        }
    }

    /// Check `new` against GitHub's list and the agents' project limits, then write and apply
    /// it together.
    fn apply_projects(&self, path: PathBuf, new: Projects) -> Res {
        self.check_new_slugs(&new)?;
        if let Some(creds) = &self.creds {
            let creds = creds.read().unwrap_or_else(PoisonError::into_inner);
            if let Some((who, p)) = creds.list().find_map(|i| {
                i.projects
                    .iter()
                    .flatten()
                    .find(|p| !new.contains(p))
                    .map(|p| (i.actor.clone(), p.clone()))
            }) {
                return Err(refused(format!(
                    "agent {who:?} is limited to project {p:?}, which would no longer exist; change the agent first"
                )));
            }
        }
        // Persisted inside the board's critical section: live and disk change together or not at all.
        self.board.set_projects(new.clone(), projects_sink(path))?;
        Ok(json!({ "repos": new }))
    }

    fn roles_set(&self, by: &Caller, a: &RolesSet) -> Res {
        let old = self.board.roles();
        for (name, caps) in &a.roles.0 {
            let before = old.0.get(name);
            let added = caps
                .iter()
                .copied()
                .filter(|c| !before.is_some_and(|b| b.contains(c)));
            self.may_add(by, added)?;
        }
        self.write_roles(&a.roles)?;
        let pruned = self.prune_minted()?;
        Ok(json!({ "roles": a.roles, "removed": pruned }))
    }

    /// Validate `roles` against the agents, write them to their file, then apply them.
    fn write_roles(&self, roles: &Roles) -> Result<(), BoardError> {
        let path = self.file(&self.files.roles)?;
        check_roles(roles).map_err(refused)?;
        if let Some(creds) = &self.creds {
            let creds = creds.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(i) = creds.list().find(|i| !roles.0.contains_key(&i.role)) {
                return Err(refused(format!(
                    "agent {:?} has role {:?}, which would no longer exist; change the agent first",
                    i.actor, i.role
                )));
            }
            self.keeps_an_admin(&creds, roles)?;
        }
        self.saved_creds_fit(roles)?;
        let json = serde_json::to_string_pretty(roles).map_err(|e| refused(e.to_string()))?;
        rusty_atomic_file::write(&path, json.as_bytes())
            .map_err(|e| refused(format!("{}: {e}", path.display())))?;
        self.board.set_roles(roles.clone());
        Ok(())
    }

    /// The credentials file as saved must still load with `roles`. A failed save does not
    /// prove the file is unchanged (an atomic write can fail after replacing it), so the saved
    /// file may hold roles the live set does not.
    fn saved_creds_fit(&self, roles: &Roles) -> Result<(), BoardError> {
        let Some(path) = self
            .files
            .identities
            .as_ref()
            .filter(|_| self.creds.is_some())
        else {
            return Ok(());
        };
        if !path.exists() {
            return Ok(());
        }
        let saved = Credentials::load(path, roles, &self.board.projects()).map_err(|e| {
            refused(format!(
                "the saved credentials would not load with these roles ({e}); save any agent on the Agents tab first"
            ))
        })?;
        self.keeps_an_admin(&saved, roles)
    }

    /// `creds` must load with the roles as saved, the other half of [`Self::saved_creds_fit`]:
    /// a failed roles write may still have replaced the file. No roles file: the defaults,
    /// which is what a restart reads.
    fn fits_saved_roles(&self, creds: &Credentials) -> Result<(), BoardError> {
        let saved = match &self.files.roles {
            Some(path) if path.exists() => load_roles(path).map_err(refused)?,
            Some(_) => Roles::default(),
            None => self.board.roles(),
        };
        if let Some(i) = creds.list().find(|i| !saved.0.contains_key(&i.role)) {
            return Err(refused(format!(
                "agent {:?} would have role {:?}, which the saved roles file lacks; save the roles on the Roles tab first",
                i.actor, i.role
            )));
        }
        self.keeps_an_admin(creds, &saved)
    }

    /// Rename a role and move every agent holding it: add the new name beside the old, move
    /// the agents, drop the old name. Each step leaves the files valid whatever a failed write
    /// left behind, so nothing is rolled back: a failure keeps both names live (on disk the
    /// old one may already be gone), and the error says how to finish from there. Every later
    /// change is checked against the saved files as well as the live state, so none can make
    /// them unloadable in the meantime.
    fn role_rename(&self, a: &RoleRename) -> Res {
        let mut roles = self.board.roles();
        if roles.0.contains_key(&a.to) {
            return Err(refused(format!("there is already a role {:?}", a.to)));
        }
        let caps = roles
            .0
            .get(&a.from)
            .cloned()
            .ok_or_else(|| refused(format!("there is no role {:?}", a.from)))?;
        roles.0.insert(a.to.clone(), caps);
        self.write_roles(&roles)?;
        if self.held(&a.from) {
            self.change_creds(|c| {
                c.rename_role(&a.from, &a.to);
                Ok(())
            })
            .map_err(|e| {
                refused(format!(
                    "partly renamed: roles {:?} and {:?} both exist with the same capabilities, but the agents \
                     may not have moved ({e}). To finish, give {:?}'s agents role {:?} on the Agents tab, then remove {:?}",
                    a.from, a.to, a.from, a.to, a.from
                ))
            })?;
        }
        roles.0.remove(&a.from);
        self.write_roles(&roles).map_err(|e| {
            refused(format!(
                "partly renamed: the agents hold {:?}, but dropping {:?} may not have been saved ({e}). \
                 To finish, remove {:?} on the Roles tab",
                a.to, a.from, a.from
            ))
        })?;
        Ok(json!({ "roles": roles }))
    }

    /// Whether some agent holds `role`.
    fn held(&self, role: &str) -> bool {
        self.creds.as_ref().is_some_and(|c| {
            c.read()
                .unwrap_or_else(PoisonError::into_inner)
                .list()
                .any(|i| i.role == role)
        })
    }

    /// Turn the movement rules on or off: written first, then applied, and logged.
    fn rules_set(&self, by: &Actor, a: &RulesSet) -> Res {
        let path = self.file(&self.files.rules)?;
        let file = RulesFile {
            movement: a.movement,
        };
        let json = serde_json::to_string_pretty(&file).map_err(|e| refused(e.to_string()))?;
        rusty_atomic_file::write(&path, json.as_bytes())
            .map_err(|e| refused(format!("{}: {e}", path.display())))?;
        self.board.set_move_rules(a.movement);
        rusty_log::warn!(actor = %by.name, movement = ?a.movement, "card movement rules changed");
        Ok(json!(file))
    }

    /// Set one project's status: written under the board's lock before it applies, and logged.
    fn project_status_set(&self, by: &Actor, a: &ProjectStatusSet) -> Res {
        let path = self.file(&self.files.project_status)?;
        let statuses = self
            .board
            .set_project_status(&a.project, a.status, |next| {
                let json = serde_json::to_string_pretty(next).map_err(|e| e.to_string())?;
                rusty_atomic_file::write(&path, json.as_bytes())
                    .map_err(|e| format!("{}: {e}", path.display()))
            })?;
        rusty_log::warn!(actor = %by.name, project = %a.project, status = a.status.as_str(), "project status changed");
        Ok(json!({ "project_status": statuses }))
    }

    /// Replace the columns and moves. Refused if a removed column still holds cards; the file
    /// is written under the board's lock, before the change applies, and the change is logged.
    fn workflow_set(&self, by: &Actor, next: Workflow) -> Res {
        let path = self.file(&self.files.workflow)?;
        let json = serde_json::to_string_pretty(&next).map_err(|e| refused(e.to_string()))?;
        self.board.set_workflow(next, |_| {
            rusty_atomic_file::write(&path, json.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))
        })?;
        let flow = self.board.workflow();
        let columns: Vec<&str> = flow.columns().iter().map(|c| c.id.as_str()).collect();
        rusty_log::warn!(actor = %by.name, columns = ?columns, "board workflow changed");
        Ok(json!({ "workflow": flow }))
    }

    fn github_set(&self, a: &GithubSet) -> Res {
        let path = self.file(&self.files.github)?;
        let current = self
            .github
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let api = a
            .api
            .clone()
            .filter(|u| !u.trim().is_empty())
            .or_else(|| current.as_ref().map(|c| c.api.clone()))
            .unwrap_or_else(default_api);
        let token = token_for(
            a.token.as_deref(),
            current.as_ref().map(|c| (c.api.as_str(), c.token.as_str())),
            &api,
            "a GitHub token is required",
        )?;
        let file = GithubFile {
            repo: a.repo.trim().to_owned(),
            api,
            interval_secs: a
                .interval_secs
                .or_else(|| current.as_ref().map(|c| c.interval_secs))
                .unwrap_or(DEFAULT_SECS),
            token,
            auto_close: a
                .auto_close
                .or_else(|| current.as_ref().map(|c| c.auto_close))
                .unwrap_or(false),
            issue_sync: a
                .issue_sync
                .or_else(|| current.as_ref().map(|c| c.issue_sync))
                .unwrap_or_else(default_issue_sync),
        };
        let config = file.config().map_err(refused)?;
        let json = serde_json::to_string_pretty(&file).map_err(|e| refused(e.to_string()))?;
        rusty_atomic_file::write_private(&path, json.as_bytes())
            .map_err(|e| refused(format!("{}: {e}", path.display())))?;
        self.syncer
            .start(
                config,
                &file.repo,
                Duration::from_secs(file.interval_secs),
                file.auto_close,
                file.issue_sync,
            )
            .map_err(|e| refused(format!("saved, but the sync did not start: {e}")))?;
        *self.github.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
        self.get().map(|v| v["github"].clone())
    }

    fn repos_set(&self, a: &ReposSet) -> Res {
        let path = self.file(&self.files.repos)?;
        let current = self
            .repos
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let api = a
            .api
            .clone()
            .filter(|u| !u.trim().is_empty())
            .or_else(|| current.as_ref().map(|c| c.api.clone()))
            .unwrap_or_else(default_api);
        let token = token_for(
            a.token.as_deref(),
            current.as_ref().map(|c| (c.api.as_str(), c.token.as_str())),
            &api,
            "a read-only GitHub token is required",
        )?;
        let file = ReposFile {
            api,
            owners: a.owners.clone(),
            interval_secs: a
                .interval_secs
                .or_else(|| current.as_ref().map(|c| c.interval_secs))
                .unwrap_or_else(default_repos_secs),
            token,
        };
        file.source().map_err(refused)?;
        let json = serde_json::to_string_pretty(&file).map_err(|e| refused(e.to_string()))?;
        rusty_atomic_file::write_private(&path, json.as_bytes())
            .map_err(|e| refused(format!("{}: {e}", path.display())))?;
        self.run_repo_feed(&file)
            .map_err(|e| refused(format!("saved, but the refresher did not start: {e}")))?;
        *self.repos.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
        self.get().map(|v| v["repo_list"].clone())
    }

    fn repos_clear(&self) -> Res {
        let path = self.file(&self.files.repos)?;
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(refused(format!("{}: {e}", path.display()))),
        }
        self.feed.stop();
        *self.repos.lock().unwrap_or_else(PoisonError::into_inner) = None;
        // Off means off: no list left behind to flag repositories or check slugs against,
        // and none to load at the next start.
        if let Some(saved) = &self.files.repos_observed {
            match std::fs::remove_file(saved) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(refused(format!("{}: {e}", saved.display()))),
            }
        }
        self.board.set_repo_list(Snapshot::default());
        Ok(json!({ "ok": true }))
    }

    fn repos_refresh(&self) -> Res {
        let file = self
            .repos
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| {
                refused("no repository list is configured: set owners and a token first")
            })?;
        let source = file.source().map_err(refused)?;
        repo_feed::refresh(
            &self.board,
            &source,
            &file.owners,
            self.files.repos_observed.as_deref(),
        )
        .map_err(|e| {
            refused(format!(
                "GitHub could not be read, the last list is kept: {}",
                e.0
            ))
        })?;
        self.get().map(|v| v["repo_list"].clone())
    }

    fn github_clear(&self) -> Res {
        let path = self.file(&self.files.github)?;
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(refused(format!("{}: {e}", path.display()))),
        }
        self.syncer.stop();
        *self.github.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(json!({ "ok": true }))
    }
}

/// The token to save: the one given, else the stored one, but only while the API base stays on
/// the stored host. A stored token is never sent to a host it was not given for: a new scheme,
/// host or port needs the token again, and is refused without it.
fn token_for(
    given: Option<&str>,
    stored: Option<(&str, &str)>,
    api: &str,
    missing: &str,
) -> Result<String, BoardError> {
    if let Some(t) = given.map(str::trim).filter(|t| !t.is_empty()) {
        return Ok(t.to_owned());
    }
    match stored {
        Some((was, _)) if origin(was) != origin(api) => Err(refused(
            "the API base moves to another host: give the token again (the stored one is only sent to the host it was saved for)",
        )),
        Some((_, token)) => Ok(token.to_owned()),
        None => Err(refused(missing)),
    }
}

/// A URL's origin, lowercased: scheme, host and port, the port filled in from the scheme when
/// absent. User info, path, query and fragment are dropped.
fn origin(url: &str) -> (String, String, String) {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    // A port follows the last `:` that is not inside an IPv6 `[...]`.
    let (host, port) = match authority.rfind(':') {
        Some(i) if !authority[i..].contains(']') => (&authority[..i], &authority[i + 1..]),
        _ => (authority, ""),
    };
    let port = match (port, scheme.as_str()) {
        ("", "https") => "443".to_owned(),
        ("", "http") => "80".to_owned(),
        (p, _) => p.trim_start_matches('0').to_owned(),
    };
    (scheme, host.to_ascii_lowercase(), port)
}

/// Arguments as the operation's type, or a bad-arguments error.
fn parse<A: DeserializeOwned>(args: Value) -> Result<A, BoardError> {
    serde_json::from_value(args).map_err(|e| BoardError::Refused(format!("invalid arguments: {e}")))
}

#[cfg(test)]
mod tests {
    use super::{origin, token_for};

    #[test]
    fn an_origin_is_scheme_host_and_port() {
        let same = [
            ("https://api.github.com", "https://API.github.com/"),
            ("https://api.github.com", "https://api.github.com:443/v3"),
            ("http://127.0.0.1:9", "http://127.0.0.1:9/api"),
            ("https://[::1]", "https://[::1]:443"),
        ];
        for (a, b) in same {
            assert_eq!(origin(a), origin(b), "{a} {b}");
        }
        let differ = [
            ("https://api.github.com", "http://api.github.com"),
            ("https://api.github.com", "https://evil.example"),
            ("https://api.github.com", "https://api.github.com:8443"),
            (
                "https://api.github.com",
                "https://api.github.com@evil.example",
            ),
            ("https://[::1]", "https://[::2]"),
        ];
        for (a, b) in differ {
            assert_ne!(origin(a), origin(b), "{a} {b}");
        }
    }

    #[test]
    fn a_stored_token_stays_on_its_host() {
        let stored = Some(("https://api.github.com", "stored"));
        let keep = token_for(None, stored, "https://api.github.com/", "need");
        assert_eq!(keep.ok().as_deref(), Some("stored"));
        let blank = token_for(Some("  "), stored, "https://api.github.com", "need");
        assert_eq!(blank.ok().as_deref(), Some("stored"));
        let moved = token_for(None, stored, "https://evil.example", "need");
        assert!(moved.is_err_and(|e| !format!("{e:?}").contains("stored\"")));
        let given = token_for(Some(" new "), stored, "https://evil.example", "need");
        assert_eq!(given.ok().as_deref(), Some("new"));
        assert!(token_for(None, None, "https://api.github.com", "need").is_err());
    }
}
