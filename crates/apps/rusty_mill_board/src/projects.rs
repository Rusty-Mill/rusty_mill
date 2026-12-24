//! Repositories and their projects: the applications one board serves. In a monorepo a
//! project is the directories its work may touch; the board and the runner enforce them.
//!
//! One repository (a flat file):
//! ```json
//! {"rocket_league": ["crates/apps/rocket_league"],
//!  "rusty_orch":    ["crates/apps/rusty_orch", "docs/orch"]}
//! ```
//! Several repositories:
//! ```json
//! {"repos": {"rusty_mill": {"rocket_league": ["crates/apps/rocket_league"]},
//!            "super_board": {"skills": ["skills"]}}}
//! ```
//! Version 2, for a project that spans repositories or a repository with facts of its own
//! (see `docs/repos-and-agent-permissions-design.md`):
//! ```json
//! {"version": 2,
//!  "repos": {"rusty_mill": {"github": "rusty-mill/rusty_mill"}, "pythrust": {}},
//!  "projects": {"tooling": {"repos": {"rusty_mill": [".github"], "pythrust": ["ci"]},
//!                           "default_repo": "rusty_mill"}}}
//! ```
//! A file only becomes version 2 when it must (see [`Projects::file_json`]), so an older
//! binary can still read every file that does not use the new features.
//! Version 3 (card #1873) is what the board writes. A repository is only a repository: it
//! has no project of its own. A project links to a repository as a whole (no paths) or by
//! named folders; a whole-repository link makes it that repository's catch-all, and a project
//! with folders may be marked `catch_all` there. The catch-all owns the paths no project
//! claims; a repository with one linked project needs no mark. Older files (flat, `repos`,
//! version 2) still load: each repository's implicit project becomes an ordinary project of
//! the same name linked to the whole repository, so nothing changes until the file is moved
//! offline ([`crate::projects_v3`]): [`Projects::legacy_twins`] names the repository projects
//! that duplicate a project of the same repository, to be folded then.
//! Project names are unique across repositories, so a card needs only its project to be
//! placed; a project that spans repositories has a `default_repo` for what needs a single one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::domain::{DEFAULT_PROJECT, ProjectStatus};

/// Longest repository or project name.
const MAX_NAME: usize = 40;
/// The longest alias, in bytes.
const MAX_ALIAS: usize = 60;
/// The key that introduces the several-repositories form.
const REPOS_KEY: &str = "repos";

/// project name -> the repository paths its cards may change (empty for the repository's default).
type Paths = BTreeMap<String, Vec<String>>;

/// Each project's status, kept apart from the registry (its own settings file), so the
/// projects file keeps its format. Only projects that are not active are listed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Statuses(BTreeMap<String, ProjectStatus>);

impl Statuses {
    /// Parse a status file's JSON: `{"project": "paused" | "experiment" | "archived", ...}`.
    ///
    /// # Errors
    /// On malformed JSON or an unknown status.
    pub fn parse(json: &str) -> Result<Self, String> {
        let raw: BTreeMap<String, ProjectStatus> =
            serde_json::from_str(json).map_err(|e| format!("project status: {e}"))?;
        Ok(Self(
            raw.into_iter()
                .filter(|(_, s)| *s != ProjectStatus::Active)
                .collect(),
        ))
    }

    /// Every project that is not active.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// `project`'s status: [`ProjectStatus::Active`] unless listed.
    pub fn of(&self, project: &str) -> ProjectStatus {
        self.0.get(project).copied().unwrap_or_default()
    }

    /// These statuses with `project` set to `status`.
    #[must_use]
    pub fn with(&self, project: &str, status: ProjectStatus) -> Self {
        let mut next = self.0.clone();
        match status {
            ProjectStatus::Active => next.remove(project),
            other => next.insert(project.to_owned(), other),
        };
        Self(next)
    }
}

/// What a repository carries besides its projects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoInfo {
    /// `owner/name` on GitHub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<String>,
}

/// How far a project has got: an idea, a design, or built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Only an idea so far.
    Idea,
    /// Designed, not built.
    Designed,
    /// Built.
    Built,
}

/// One project: the paths it owns in each repository it touches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Project {
    /// Other names the project goes by (any spelling), unique across names and aliases.
    aliases: Vec<String>,
    /// How far it has got, if known.
    stage: Option<Stage>,
    /// repository -> paths (empty: the whole repository).
    edges: Paths,
    /// The repository to use when only one can be named; always one of `edges`.
    default_repo: String,
    /// Repositories where this project owns the paths no project claims, though it names
    /// folders there (a whole-repository link is a catch-all without being listed).
    catch_all: BTreeSet<String>,
}

/// What `board_projects` reports of one project: its paths in every repository it touches.
#[derive(Debug, Serialize)]
pub struct ProjectInfo<'a> {
    /// repository -> the paths the project owns there (none: the whole repository).
    pub repos: &'a BTreeMap<String, Vec<String>>,
    /// The repository to use when only one can be named.
    pub default_repo: &'a str,
    /// Other names the project goes by.
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub aliases: &'a [String],
    /// How far the project has got, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<Stage>,
}

/// A project as written in a version 2 file.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProjectFile {
    repos: Paths,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stage: Option<Stage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    catch_all: Vec<String>,
}

/// A version 2 or 3 file.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileV2 {
    version: u32,
    #[serde(default)]
    repos: BTreeMap<String, RepoInfo>,
    #[serde(default)]
    projects: BTreeMap<String, ProjectFile>,
}

/// The registry: repositories, and projects with the paths they own in each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projects {
    repos: BTreeMap<String, RepoInfo>,
    projects: BTreeMap<String, Project>,
}

impl Serialize for Projects {
    /// The `board_projects` listing: repository -> its projects -> their paths there.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.listing().serialize(s)
    }
}

impl Default for Projects {
    /// Only the `default` project (the Inbox), linked to a pseudo-repository of that name.
    fn default() -> Self {
        Self::build(BTreeMap::new(), BTreeMap::new(), false)
            .unwrap_or_else(|_| unreachable!("the empty registry is valid"))
    }
}

/// A project linked to the whole of `repo`.
fn whole(repo: &str) -> Project {
    Project {
        edges: Paths::from([(repo.to_owned(), Vec::new())]),
        default_repo: repo.to_owned(),
        ..Project::default()
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// `owner/name`, no spaces.
fn valid_github(slug: &str) -> bool {
    let mut parts = slug.split('/');
    let part = |p: Option<&str>| {
        p.is_some_and(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    };
    slug.len() <= 100 && part(parts.next()) && part(parts.next()) && parts.next().is_none()
}

/// A path relative to the repository root, without a trailing slash.
fn clean_path(raw: &str) -> Result<String, String> {
    let path = raw.trim_end_matches('/');
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.split('/').any(|part| matches!(part, "" | "." | ".."));
    if bad {
        return Err(format!(
            "path {raw:?} must be relative, inside the repository"
        ));
    }
    Ok(path.to_owned())
}

impl Projects {
    /// Parse and validate a projects file's JSON (any form above).
    ///
    /// # Errors
    /// On malformed JSON, a bad or duplicated name, a bad or duplicated path, two catch-alls
    /// for one repository, or (in an older file) a project named like a repository.
    pub fn parse(json: &str) -> Result<Self, String> {
        Self::parse_versioned(json).map(|(projects, _)| projects)
    }

    /// [`Projects::parse`], and whether the file is older than version 3 (so it needs
    /// migrating: see [`Projects::legacy_twins`]).
    ///
    /// # Errors
    /// See [`Projects::parse`].
    pub fn parse_versioned(json: &str) -> Result<(Self, bool), String> {
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("projects: {e}"))?;
        let has = |key: &str| value.as_object().is_some_and(|o| o.contains_key(key));
        let bad = |e: serde_json::Error| format!("projects: {e}");
        // A flat file may name a project `version`; its value is a list, never a number.
        if value
            .get("version")
            .is_some_and(serde_json::Value::is_number)
        {
            let file: FileV2 = serde_json::from_value(value).map_err(bad)?;
            let legacy = file.version == 2;
            return Self::from_file(file).map(|p| (p, legacy));
        }
        if has(REPOS_KEY) {
            let mut object = value;
            let repos = object[REPOS_KEY].take();
            if object.as_object().is_some_and(|o| o.len() > 1) {
                return Err(format!(
                    "projects: with \"{REPOS_KEY}\" there is nothing else at the top level"
                ));
            }
            return Self::from_repos(serde_json::from_value(repos).map_err(bad)?)
                .map(|p| (p, true));
        }
        let flat: Paths = serde_json::from_value(value).map_err(bad)?;
        Self::from_repos(BTreeMap::from([(DEFAULT_PROJECT.to_owned(), flat)])).map(|p| (p, true))
    }

    fn from_file(file: FileV2) -> Result<Self, String> {
        let legacy = match file.version {
            2 => true,
            3 => false,
            v => return Err(format!("projects: unknown version {v}")),
        };
        let mut projects = BTreeMap::new();
        for (name, p) in file.projects {
            let edges = p.repos;
            let default_repo = match (p.default_repo, edges.len()) {
                (_, 0) => return Err(format!("projects: {name:?} needs at least one repository")),
                (Some(r), _) if edges.contains_key(&r) => r,
                (Some(r), _) => {
                    return Err(format!(
                        "projects: {name:?}: default_repo {r:?} is not one of its repositories"
                    ));
                }
                (None, 1) => edges.keys().next().cloned().unwrap_or_default(),
                (None, _) => {
                    return Err(format!(
                        "projects: {name:?} spans several repositories and needs a default_repo"
                    ));
                }
            };
            projects.insert(
                name,
                Project {
                    edges,
                    default_repo,
                    aliases: p.aliases,
                    stage: p.stage,
                    catch_all: p.catch_all.into_iter().collect(),
                },
            );
        }
        Self::build(file.repos, projects, legacy)
    }

    /// Build from repository -> projects (the older forms), with the validation of
    /// [`Projects::parse`].
    ///
    /// # Errors
    /// See [`Projects::parse`].
    pub fn from_repos(raw: BTreeMap<String, Paths>) -> Result<Self, String> {
        let mut repos = BTreeMap::new();
        let mut projects: BTreeMap<String, Project> = BTreeMap::new();
        for (repo, listed) in raw {
            for (name, paths) in listed {
                if let Some(other) = projects.get(&name) {
                    return Err(format!(
                        "projects: name {name:?} is used in repositories {:?} and {repo:?}; project names are unique across repositories",
                        other.default_repo
                    ));
                }
                projects.insert(
                    name,
                    Project {
                        edges: Paths::from([(repo.clone(), paths)]),
                        default_repo: repo.clone(),
                        ..Project::default()
                    },
                );
            }
            repos.insert(repo, RepoInfo::default());
        }
        Self::build(repos, projects, true)
    }

    /// Validate `repos` and `projects`. `legacy` (a file older than version 3) adds the
    /// project each repository used to have implicitly, and refuses a project named like a
    /// repository. The `default` project (the Inbox) always exists.
    fn build(
        mut repos: BTreeMap<String, RepoInfo>,
        mut projects: BTreeMap<String, Project>,
        legacy: bool,
    ) -> Result<Self, String> {
        repos.entry(DEFAULT_PROJECT.to_owned()).or_default();
        for (repo, info) in &repos {
            if !valid_name(repo) || repo == REPOS_KEY {
                return Err(format!(
                    "projects: repository name {repo:?} must be 1-{MAX_NAME} of a-z 0-9 _ - (and not {REPOS_KEY:?})"
                ));
            }
            if info.github.as_deref().is_some_and(|g| !valid_github(g)) {
                return Err(format!(
                    "projects: repository {repo:?}: github must be owner/name"
                ));
            }
        }
        if legacy && let Some(name) = projects.keys().find(|n| repos.contains_key(*n)) {
            return Err(format!(
                "projects: {name:?} is repository {name:?}'s own project: it owns every path no other project does"
            ));
        }
        if legacy
            && let Some((name, _)) = projects
                .iter()
                .find(|(_, p)| p.edges.values().any(Vec::is_empty))
        {
            return Err(format!("projects: {name:?} needs at least one path"));
        }
        for repo in repos.keys() {
            if (legacy || repo == DEFAULT_PROJECT) && !projects.contains_key(repo) {
                projects.insert(repo.clone(), whole(repo));
            }
        }
        let mut owner: BTreeMap<(String, String), String> = BTreeMap::new(); // (repo, path) -> project
        let mut catch: BTreeMap<String, String> = BTreeMap::new(); // repo -> its catch-all
        for (name, project) in &mut projects {
            if !valid_name(name) || name == REPOS_KEY {
                return Err(format!(
                    "projects: name {name:?} must be 1-{MAX_NAME} of a-z 0-9 _ - (and not {REPOS_KEY:?})"
                ));
            }
            for (repo, paths) in &mut project.edges {
                if !repos.contains_key(repo) {
                    return Err(format!("projects: {name:?}: unknown repository {repo:?}"));
                }
                for p in paths.iter_mut() {
                    *p = clean_path(p).map_err(|e| format!("projects: {name:?}: {e}"))?;
                    if let Some(other) = owner.insert((repo.clone(), p.clone()), name.clone()) {
                        return Err(format!(
                            "projects: {p:?} is claimed by {other:?} and {name:?}"
                        ));
                    }
                }
                let marked = paths.is_empty() || project.catch_all.contains(repo);
                if marked && let Some(other) = catch.insert(repo.clone(), name.clone()) {
                    return Err(format!(
                        "projects: {repo:?} has two catch-all projects, {other:?} and {name:?}"
                    ));
                }
            }
            if let Some(stray) = project
                .catch_all
                .iter()
                .find(|r| !project.edges.contains_key(*r))
            {
                return Err(format!(
                    "projects: {name:?} is catch-all in {stray:?}, which it is not linked to"
                ));
            }
        }
        let mut taken: BTreeMap<String, &str> = projects
            .keys()
            .map(|n| (n.to_ascii_lowercase(), n.as_str()))
            .collect();
        for (name, project) in &projects {
            for alias in &project.aliases {
                if alias.trim() != alias || alias.is_empty() || alias.len() > MAX_ALIAS {
                    return Err(format!(
                        "projects: {name:?}: alias {alias:?} must be 1-{MAX_ALIAS} characters with no surrounding space"
                    ));
                }
                if let Some(other) = taken.insert(alias.to_ascii_lowercase(), name) {
                    return Err(format!(
                        "projects: alias {alias:?} of {name:?} is already the name or alias of {other:?}"
                    ));
                }
            }
        }
        Ok(Self { repos, projects })
    }

    /// This registry plus project `name` owning `paths` in repository `repo` (a new repository
    /// if `repo` is not one yet; no `paths` links the whole repository). Purely additive: it
    /// takes no path any project already names, so it never changes what an existing project
    /// owns beyond what the repository's catch-all had.
    ///
    /// # Errors
    /// If `name` exists, a path overlaps (equals, contains or sits inside) another project's
    /// path in `repo`, or the result fails [`Projects::parse`]'s validation.
    pub fn with_project(&self, repo: &str, name: &str, paths: &[String]) -> Result<Self, String> {
        if self.contains(name) {
            return Err(format!("projects: {name:?} already exists"));
        }
        for raw in paths {
            let p = clean_path(raw).map_err(|e| format!("projects: {name:?}: {e}"))?;
            self.refuse_overlap(&p, repo, name)?;
        }
        let mut repos = self.repos.clone();
        repos.entry(repo.to_owned()).or_default();
        let mut projects = self.projects.clone();
        projects.insert(
            name.to_owned(),
            Project {
                edges: Paths::from([(repo.to_owned(), paths.to_vec())]),
                default_repo: repo.to_owned(),
                ..Project::default()
            },
        );
        Self::build(repos, projects, false)
    }

    /// Refuse path `p` in `repo` if a project other than `me` owns it, or a path containing
    /// or inside it.
    fn refuse_overlap(&self, p: &str, repo: &str, me: &str) -> Result<(), String> {
        let nested = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|r| r.starts_with('/'));
        let taken = self.projects.iter().find(|(other, theirs)| {
            other.as_str() != me
                && theirs
                    .edges
                    .get(repo)
                    .is_some_and(|ps| ps.iter().any(|q| p == q || nested(p, q) || nested(q, p)))
        });
        match taken {
            Some((other, _)) => Err(format!("projects: {p:?} overlaps project {other:?}")),
            None => Ok(()),
        }
    }

    /// This registry with `project` owning `paths` in `repo` too (a spanning project; none:
    /// the whole repository), or with its paths there replaced if it already touches `repo`.
    /// Its default repository is kept.
    ///
    /// # Errors
    /// If `project` is not an explicit project, `repo` is not a repository, a path is bad, or
    /// the paths overlap another project's in `repo`.
    pub fn with_link(&self, project: &str, repo: &str, paths: &[String]) -> Result<Self, String> {
        if !self.repos.contains_key(repo) {
            return Err(format!("projects: no repository {repo:?}"));
        }
        let mut projects = self.projects.clone();
        let Some(p) = projects.get_mut(project) else {
            return Err(format!("projects: no project {project:?} to link"));
        };
        let clean = paths
            .iter()
            .map(|raw| clean_path(raw).map_err(|e| format!("projects: {project:?}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        for path in &clean {
            self.refuse_overlap(path, repo, project)?;
        }
        p.edges.insert(repo.to_owned(), clean);
        Self::build(self.repos.clone(), projects, false)
    }

    /// This registry with `project` no longer touching `repo`; if that was its default
    /// repository, the first remaining one takes over.
    ///
    /// # Errors
    /// If `project` does not touch `repo`, or `repo` is its only repository (remove the project
    /// instead).
    pub fn without_link(&self, project: &str, repo: &str) -> Result<Self, String> {
        let mut projects = self.projects.clone();
        let Some(p) = projects.get_mut(project) else {
            return Err(format!("projects: no project {project:?} to unlink"));
        };
        if !p.edges.contains_key(repo) {
            return Err(format!("projects: {project:?} is not linked to {repo:?}"));
        }
        if p.edges.len() == 1 {
            return Err(format!(
                "projects: {repo:?} is {project:?}'s only repository; remove the project instead"
            ));
        }
        p.edges.remove(repo);
        p.catch_all.remove(repo);
        if p.default_repo == repo {
            p.default_repo = p.edges.keys().next().cloned().unwrap_or_default();
        }
        Self::build(self.repos.clone(), projects, false)
    }

    /// This registry with `repo` the default repository of `project`.
    ///
    /// # Errors
    /// If `project` is unknown or does not touch `repo`.
    pub fn with_default_repo(&self, project: &str, repo: &str) -> Result<Self, String> {
        let mut projects = self.projects.clone();
        let Some(p) = projects.get_mut(project) else {
            return Err(format!("projects: no project {project:?} to edit"));
        };
        if !p.edges.contains_key(repo) {
            return Err(format!("projects: {project:?} is not linked to {repo:?}"));
        }
        p.default_repo = repo.to_owned();
        Self::build(self.repos.clone(), projects, false)
    }

    /// This registry with repository `repo`'s GitHub slug set to `github`, or cleared if `None`.
    ///
    /// # Errors
    /// If `repo` is not a repository or the slug is not `owner/name`.
    pub fn with_github(&self, repo: &str, github: Option<&str>) -> Result<Self, String> {
        let mut repos = self.repos.clone();
        let Some(info) = repos.get_mut(repo) else {
            return Err(format!("projects: no repository {repo:?}"));
        };
        info.github = github.map(str::to_owned);
        Self::build(repos, self.projects.clone(), false)
    }

    /// This registry plus repository `repo` with GitHub slug `github`. It creates no project:
    /// a repository is only a repository until a project links to it.
    ///
    /// # Errors
    /// If `repo` exists, or the name or slug is bad.
    pub fn with_repo(&self, repo: &str, github: &str) -> Result<Self, String> {
        if self.repos.contains_key(repo) {
            return Err(format!("projects: repository {repo:?} already exists"));
        }
        let mut repos = self.repos.clone();
        repos.insert(
            repo.to_owned(),
            RepoInfo {
                github: Some(github.to_owned()),
            },
        );
        Self::build(repos, self.projects.clone(), false)
    }

    /// This registry with `project` the catch-all of `repo` (or no longer, if `on` is false):
    /// it owns the paths there that no project claims. Marking moves the mark from another
    /// project that carries one; a whole-repository link is a catch-all already.
    ///
    /// # Errors
    /// If `project` is not linked to `repo`, another project links all of `repo`, or turning
    /// the mark off would leave a whole-repository link unmarked.
    pub fn with_catch_all(&self, project: &str, repo: &str, on: bool) -> Result<Self, String> {
        let mut projects = self.projects.clone();
        let linked = projects.get(project).and_then(|p| p.edges.get(repo));
        let Some(paths) = linked else {
            return Err(format!("projects: {project:?} is not linked to {repo:?}"));
        };
        if !on && paths.is_empty() {
            return Err(format!(
                "projects: {project:?} links all of {repo:?}, so it is its catch-all; link folders instead"
            ));
        }
        if on {
            for (name, other) in &mut projects {
                if name != project {
                    other.catch_all.remove(repo);
                }
            }
        }
        if let Some(p) = projects.get_mut(project) {
            if on {
                p.catch_all.insert(repo.to_owned());
            } else {
                p.catch_all.remove(repo);
            }
        }
        Self::build(self.repos.clone(), projects, false)
    }

    /// Project `twin` was a repository's implicit project; `keep` is the project of that
    /// repository that duplicates it. This registry without `twin`: `keep` takes its name as an
    /// alias and becomes the catch-all wherever `twin` was. (Re-point `twin`'s cards first.)
    ///
    /// # Errors
    /// If either is unknown, or `keep` is not linked to every repository `twin` is.
    pub fn with_folded(&self, twin: &str, keep: &str) -> Result<Self, String> {
        let mut projects = self.projects.clone();
        let (Some(gone), true) = (projects.remove(twin), projects.contains_key(keep)) else {
            return Err(format!("projects: cannot fold {twin:?} into {keep:?}"));
        };
        let Some(p) = projects.get_mut(keep) else {
            return Err(format!("projects: no project {keep:?}"));
        };
        for (repo, paths) in &gone.edges {
            let Some(mine) = p.edges.get(repo) else {
                return Err(format!(
                    "projects: {keep:?} is not linked to {repo:?}, so {twin:?} cannot fold into it"
                ));
            };
            if paths.is_empty() && !mine.is_empty() {
                p.catch_all.insert(repo.clone());
            }
        }
        p.aliases.push(twin.to_owned());
        p.aliases.extend(gone.aliases);
        Self::build(self.repos.clone(), projects, false)
    }

    /// The repository projects of a registry just read from an older file that duplicate
    /// another project of their repository: `(twin, keep)` where `twin` is linked to the whole
    /// of its repository and `keep` is the only other project that is linked only there.
    pub fn legacy_twins(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for repo in self.repos.keys().filter(|r| *r != DEFAULT_PROJECT) {
            let whole_twin = self.projects.get(repo).is_some_and(|p| {
                p.edges.len() == 1 && p.edges.get(repo).is_some_and(Vec::is_empty)
            });
            let mut only_here = self
                .projects
                .iter()
                .filter(|(n, p)| *n != repo && p.edges.len() == 1 && p.edges.contains_key(repo));
            let others = self
                .projects
                .iter()
                .filter(|(n, p)| *n != repo && p.edges.contains_key(repo))
                .count();
            if let (true, Some((keep, _)), 1, None) =
                (whole_twin, only_here.next(), others, only_here.next())
            {
                out.push((repo.clone(), keep.clone()));
            }
        }
        out
    }

    /// This registry with repository `project` (whose only link is the project of the same
    /// name, linked to all of it) removed, and that project owning `paths` in `repo` instead.
    /// For a repository whose code now lives inside another one. Cards keep their project.
    ///
    /// # Errors
    /// If `project` is not such a repository, still has a GitHub slug (clear it first) or
    /// another project linked to it, `repo` is not another repository, or the paths are bad,
    /// empty or overlap another project's in `repo`.
    pub fn with_adopted(
        &self,
        project: &str,
        repo: &str,
        paths: &[String],
    ) -> Result<Self, String> {
        let Some(info) = self
            .repos
            .get(project)
            .filter(|_| project != DEFAULT_PROJECT)
        else {
            return Err(format!("projects: {project:?} is not a repository"));
        };
        let own = self.projects.get(project).filter(|p| p.edges.len() == 1);
        if own.is_none_or(|p| p.edges.get(project).is_none_or(|ps| !ps.is_empty())) {
            return Err(format!(
                "projects: {project:?} is not a repository's own project"
            ));
        }
        if info.github.is_some() {
            return Err(format!(
                "projects: clear repository {project:?}'s GitHub slug first"
            ));
        }
        if self
            .projects
            .iter()
            .any(|(n, p)| n != project && p.edges.contains_key(project))
        {
            return Err(format!(
                "projects: other projects are linked to repository {project:?}"
            ));
        }
        if repo == project || !self.repos.contains_key(repo) {
            return Err(format!("projects: no other repository {repo:?}"));
        }
        if paths.is_empty() {
            return Err(format!("projects: {project:?} needs at least one path"));
        }
        for raw in paths {
            let p = clean_path(raw).map_err(|e| format!("projects: {project:?}: {e}"))?;
            self.refuse_overlap(&p, repo, project)?;
        }
        let mut repos = self.repos.clone();
        repos.remove(project);
        let mut projects = self.projects.clone();
        let moved = projects.entry(project.to_owned()).or_default();
        moved.edges = Paths::from([(repo.to_owned(), paths.to_vec())]);
        moved.default_repo = repo.to_owned();
        moved.catch_all.clear();
        Self::build(repos, projects, false)
    }

    /// Read a projects file.
    ///
    /// # Errors
    /// If it cannot be read or does not validate.
    pub fn load(path: &Path) -> Result<Self, String> {
        let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&json)
    }

    /// Read a projects file and migrate it: `Some(folds)` if it was older than version 3, with
    /// each `(twin, keep)` of [`Projects::legacy_twins`] already folded into the registry (the
    /// caller re-points the twin's cards and saves the registry); `None` if it is current.
    ///
    /// # Errors
    /// If it cannot be read or does not validate.
    #[allow(clippy::type_complexity)]
    pub fn load_migrating(path: &Path) -> Result<(Self, Option<Vec<(String, String)>>), String> {
        let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (mut projects, legacy) = Self::parse_versioned(&json)?;
        if !legacy {
            return Ok((projects, None));
        }
        let folds = projects.legacy_twins();
        for (twin, keep) in &folds {
            projects = projects.with_folded(twin, keep)?;
        }
        Ok((projects, Some(folds)))
    }

    /// Rebuild from what `board_projects` reports. A project listed under two repositories is
    /// refused. A listing has no catch-all marks (`keeping_facts_of` restores them).
    ///
    /// # Errors
    /// See [`Projects::parse`].
    pub fn from_listing(listed: BTreeMap<String, Paths>) -> Result<Self, String> {
        let mut repos = BTreeMap::new();
        let mut projects: BTreeMap<String, Project> = BTreeMap::new();
        for (repo, listed) in listed {
            for (name, paths) in listed {
                if let Some(other) = projects.get(&name) {
                    return Err(format!(
                        "projects: name {name:?} is used in repositories {:?} and {repo:?}; project names are unique across repositories",
                        other.default_repo
                    ));
                }
                let mut p = whole(&repo);
                p.edges = Paths::from([(repo.clone(), paths)]);
                projects.insert(name, p);
            }
            repos.insert(repo, RepoInfo::default());
        }
        Self::build(repos, projects, false)
    }

    /// This registry with the facts (GitHub slugs) of `old`'s repositories that it still has,
    /// and the aliases and stage of `old`'s projects that it still has (an alias that now
    /// collides with a name is dropped). A listing carries only names and paths, so a rebuild
    /// from one would otherwise drop them.
    #[must_use]
    pub fn keeping_facts_of(mut self, old: &Self) -> Self {
        for (repo, info) in &mut self.repos {
            if let Some(kept) = old.repos.get(repo) {
                *info = kept.clone();
            }
        }
        let mut taken: std::collections::BTreeSet<String> = self
            .projects
            .keys()
            .map(|n| n.to_ascii_lowercase())
            .collect();
        for (name, project) in &mut self.projects {
            let Some(kept) = old.projects.get(name) else {
                continue;
            };
            project.stage = kept.stage;
            project.catch_all = kept
                .catch_all
                .iter()
                .filter(|r| project.edges.contains_key(*r))
                .cloned()
                .collect();
            project.aliases = kept
                .aliases
                .iter()
                .filter(|a| taken.insert(a.to_ascii_lowercase()))
                .cloned()
                .collect();
        }
        self
    }

    /// Repository -> project -> the paths it owns there (none: the whole repository).
    fn listing(&self) -> BTreeMap<&str, Paths> {
        let mut out: BTreeMap<&str, Paths> = self
            .repos
            .keys()
            .map(|r| (r.as_str(), Paths::new()))
            .collect();
        for (name, project) in &self.projects {
            for (repo, paths) in &project.edges {
                if let Some(listed) = out.get_mut(repo.as_str()) {
                    listed.insert(name.clone(), paths.clone());
                }
            }
        }
        out
    }

    /// The JSON a projects file holds for this registry: the version 3 form.
    ///
    /// # Errors
    /// If serialisation fails.
    pub fn file_json(&self) -> Result<String, String> {
        let value = self.registry_value()?;
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
    }

    /// The registry in the version 3 form: what a settings editor reads and writes back (see
    /// [`Projects::parse`]).
    ///
    /// # Errors
    /// If serialisation fails.
    pub fn registry_value(&self) -> Result<serde_json::Value, String> {
        let projects = self.projects.iter().map(|(name, p)| {
            let multi = p.edges.len() > 1;
            let file = ProjectFile {
                repos: p.edges.clone(),
                default_repo: multi.then(|| p.default_repo.clone()),
                aliases: p.aliases.clone(),
                stage: p.stage,
                catch_all: p.catch_all.iter().cloned().collect(),
            };
            (name.clone(), file)
        });
        serde_json::to_value(FileV2 {
            version: 3,
            repos: self.repos.clone(),
            projects: projects.collect(),
        })
        .map_err(|e| e.to_string())
    }

    /// Whether `name` is a repository.
    pub fn contains_repo(&self, name: &str) -> bool {
        self.repos.contains_key(name)
    }

    /// Whether `name` is a project.
    pub fn contains(&self, name: &str) -> bool {
        self.projects.contains_key(name)
    }

    /// Every project name, across repositories.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.projects.keys().map(String::as_str)
    }

    /// The repositories and the projects that own paths in each (in name order).
    pub fn repos(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = &str>)> {
        self.repos.keys().map(|repo| {
            let mine = self
                .projects
                .iter()
                .filter(move |(_, p)| p.edges.contains_key(repo))
                .map(|(name, _)| name.as_str());
            (repo.as_str(), mine)
        })
    }

    /// The GitHub `owner/name` of repository `repo`, if it has one.
    pub fn github_of(&self, repo: &str) -> Option<&str> {
        self.repos.get(repo)?.github.as_deref()
    }

    /// The GitHub `owner/name` of every repository that has one.
    pub fn github_slugs(&self) -> impl Iterator<Item = &str> {
        self.repos.values().filter_map(|r| r.github.as_deref())
    }

    /// The repository `project` belongs to (its `default_repo` if it spans several).
    pub fn repo_of(&self, project: &str) -> Option<&str> {
        self.projects.get(project).map(|p| p.default_repo.as_str())
    }

    /// Every repository `project` owns paths in.
    pub fn repos_of(&self, project: &str) -> impl Iterator<Item = &str> {
        self.projects
            .get(project)
            .into_iter()
            .flat_map(|p| p.edges.keys().map(String::as_str))
    }

    /// The project's repositories and paths, for reporting.
    pub fn info(&self, project: &str) -> Option<ProjectInfo<'_>> {
        let p = self.projects.get(project)?;
        Some(ProjectInfo {
            repos: &p.edges,
            default_repo: &p.default_repo,
            aliases: &p.aliases,
            stage: p.stage,
        })
    }

    /// The project `name` stands for: a project name, or an alias of one (ignoring case).
    /// Names and aliases are unique ignoring case, so at most one project matches.
    pub fn resolve(&self, name: &str) -> Option<&str> {
        self.projects
            .iter()
            .find(|(n, p)| {
                n.eq_ignore_ascii_case(name)
                    || p.aliases.iter().any(|a| a.eq_ignore_ascii_case(name))
            })
            .map(|(canonical, _)| canonical.as_str())
    }

    /// The project's own paths in its default repository (empty for a whole-repository link,
    /// or an unknown name).
    pub fn paths(&self, project: &str) -> &[String] {
        self.projects
            .get(project)
            .and_then(|p| p.edges.get(&p.default_repo))
            .map_or(&[], Vec::as_slice)
    }

    /// The project's own paths in `repo` (empty if it has none there).
    pub fn paths_in(&self, project: &str, repo: &str) -> &[String] {
        self.projects
            .get(project)
            .and_then(|p| p.edges.get(repo))
            .map_or(&[], Vec::as_slice)
    }

    /// The `files` (repository paths) that `project` does not own: those of another project
    /// of its repository (a file no project owns is nobody's). Empty for an unknown project.
    pub fn not_owned_by(&self, project: &str, files: &[String]) -> Vec<String> {
        let Some(repo) = self.repo_of(project) else {
            return Vec::new();
        };
        self.not_owned_by_in(project, repo, files)
    }

    /// [`Projects::not_owned_by`] for the files of repository `repo`. Empty if `project` is
    /// unknown or has no paths there to speak of (it is not one of its repositories).
    pub fn not_owned_by_in(&self, project: &str, repo: &str, files: &[String]) -> Vec<String> {
        if !self.repos_of(project).any(|r| r == repo) {
            return Vec::new();
        }
        let foreign = |f: &&String| self.owner_of(repo, f).is_some_and(|o| o != project);
        files.iter().filter(foreign).cloned().collect()
    }

    /// The project of `repo` that owns the repository file `file` (a `/`-separated path from
    /// the root): the one whose path contains it, else the repository's catch-all. `None` when
    /// no project claims it and the repository has no catch-all (several projects, none marked).
    pub fn owner_of<'a>(&'a self, repo: &'a str, file: &str) -> Option<&'a str> {
        let inside = |p: &String| {
            file == p
                || file
                    .strip_prefix(p.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        };
        self.projects
            .iter()
            .find(|(_, project)| {
                project
                    .edges
                    .get(repo)
                    .is_some_and(|ps| ps.iter().any(inside))
            })
            .map(|(name, _)| name.as_str())
            .or_else(|| self.catch_all_of(repo))
    }

    /// The project that owns the paths of `repo` no project claims: the one linking all of it
    /// or marked catch-all, else the only project linked to `repo`.
    pub fn catch_all_of(&self, repo: &str) -> Option<&str> {
        let marked = self.projects.iter().find(|(_, p)| {
            p.edges
                .get(repo)
                .is_some_and(|ps| ps.is_empty() || p.catch_all.contains(repo))
        });
        let mut linked = self
            .projects
            .iter()
            .filter(|(_, p)| p.edges.contains_key(repo));
        let sole = linked.next().filter(|_| linked.next().is_none());
        marked.or(sole).map(|(name, _)| name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_default_to_active_and_list_only_the_rest() {
        let s = Statuses::parse(r#"{"a": "paused", "b": "active"}"#).expect("parse");
        assert_eq!(s.of("a"), ProjectStatus::Paused);
        assert_eq!(s.of("b"), ProjectStatus::Active);
        assert_eq!(s.of("unlisted"), ProjectStatus::Active);
        let s = s
            .with("a", ProjectStatus::Active)
            .with("c", ProjectStatus::Experiment);
        assert_eq!(
            serde_json::to_string(&s).expect("json"),
            r#"{"c":"experiment"}"#
        );
        assert!(Statuses::parse(r#"{"a": "gone"}"#).is_err());
    }

    fn names(p: &Projects) -> Vec<&str> {
        let mut n: Vec<_> = p.names().collect();
        n.sort_unstable();
        n
    }

    #[test]
    fn default_alone_when_there_is_no_file() {
        let p = Projects::default();
        assert_eq!(names(&p), [DEFAULT_PROJECT]);
        assert_eq!(
            p.owner_of(DEFAULT_PROJECT, "anything/at/all.rs"),
            Some(DEFAULT_PROJECT)
        );
        assert_eq!(p.repo_of(DEFAULT_PROJECT), Some(DEFAULT_PROJECT));
    }

    #[test]
    fn a_flat_file_is_one_repository_called_default() {
        let p = Projects::parse(r#"{"rl": ["crates/apps/rocket_league/"], "orch": ["crates/apps/rusty_orch", "docs/orch"]}"#)
            .expect("parse");
        assert_eq!(names(&p), ["default", "orch", "rl"]);
        assert_eq!(p.repo_of("rl"), Some("default"));
        assert_eq!(
            p.owner_of("default", "crates/apps/rocket_league/src/lib.rs"),
            Some("rl")
        );
        assert_eq!(p.owner_of("default", "docs/orch/adr.md"), Some("orch"));
        assert_eq!(
            p.owner_of("default", "crates/apps/rusty_orch"),
            Some("orch")
        );
        // A sibling that merely shares a prefix is not inside.
        assert_eq!(
            p.owner_of("default", "crates/apps/rocket_league_old/x.rs"),
            Some(DEFAULT_PROJECT)
        );
        assert_eq!(p.owner_of("default", "Cargo.toml"), Some(DEFAULT_PROJECT));
        assert_eq!(p.paths("rl"), ["crates/apps/rocket_league"]);
    }

    #[test]
    fn several_repositories_each_own_the_rest_of_their_paths() {
        let p = Projects::parse(
            r#"{"repos": {"rusty_mill": {"rl": ["crates/apps/rocket_league"]},
                          "super_board": {"skills": ["skills"], "hooks": ["hooks"]}}}"#,
        )
        .expect("parse");
        assert_eq!(
            names(&p),
            [
                "default",
                "hooks",
                "rl",
                "rusty_mill",
                "skills",
                "super_board"
            ]
        );
        assert_eq!(p.repo_of("rl"), Some("rusty_mill"));
        assert_eq!(p.repo_of("skills"), Some("super_board"));
        assert_eq!(
            p.repo_of("super_board"),
            Some("super_board"),
            "a repository's own project"
        );
        // Paths are per repository.
        assert_eq!(p.owner_of("super_board", "skills/x.md"), Some("skills"));
        assert_eq!(p.owner_of("rusty_mill", "skills/x.md"), Some("rusty_mill"));
        assert_eq!(
            p.owner_of("rusty_mill", "crates/apps/rocket_league/a.rs"),
            Some("rl")
        );
        let listing: Vec<_> = p.repos().map(|(r, ps)| (r, ps.count())).collect();
        assert_eq!(
            listing,
            [("default", 1), ("rusty_mill", 2), ("super_board", 3)]
        );
    }

    #[test]
    fn the_same_path_may_appear_in_different_repositories() {
        assert!(
            Projects::parse(r#"{"repos": {"a": {"x": ["src"]}, "b": {"y": ["src"]}}}"#).is_ok()
        );
    }

    #[test]
    fn bad_files_are_refused() {
        for (json, why) in [
            ("[]", "projects:"),
            (r#"{"Bad Name": ["a"]}"#, "name"),
            (r#"{"": ["a"]}"#, "name"),
            (r#"{"default": ["a"]}"#, "own project"),
            (r#"{"x": []}"#, "at least one path"),
            (r#"{"x": ["/etc"]}"#, "relative"),
            (r#"{"x": ["a/../b"]}"#, "relative"),
            (r#"{"x": ["a//b"]}"#, "relative"),
            (r#"{"x": ["."]}"#, "relative"),
            (r#"{"x": ["a"], "y": ["a/"]}"#, "claimed by"),
            (
                r#"{"repos": {"a": {"x": ["p"]}}, "extra": 1}"#,
                "nothing else",
            ),
            (r#"{"repos": {"Bad": {}}}"#, "repository name"),
            (r#"{"repos": {"a": {"a": ["p"]}}}"#, "own project"),
            (
                r#"{"repos": {"a": {"x": ["p"]}, "b": {"x": ["q"]}}}"#,
                "unique across",
            ),
            (
                r#"{"repos": {"a": {"b": ["p"]}, "b": {"x": ["q"]}}}"#,
                "own project",
            ),
            (r#"{"repos": {"repos": {}}}"#, "repository name"),
            (r#"{"repos": {"a": {"repos": ["p"]}}}"#, "name"),
        ] {
            let e = Projects::parse(json).expect_err(json);
            assert!(e.contains(why), "{json}: {e}");
        }
    }

    #[test]
    fn the_file_form_round_trips() {
        let p = Projects::parse(r#"{"repos": {"a": {"x": ["src"], "y": ["docs"]}, "b": {}}}"#)
            .expect("parse");
        let json = p.file_json().expect("json");
        assert!(json.contains("\"version\": 3"), "{json}");
        assert_eq!(Projects::parse(&json).expect("again"), p);
    }

    #[test]
    fn aliases_and_stage_round_trip_and_resolve() {
        let json = r#"{"version": 2, "repos": {"mill": {}},
            "projects": {"remind_me": {"repos": {"mill": ["rm"]},
                "aliases": ["remind-me", "Remind Me"], "stage": "built"}}}"#;
        let p = Projects::parse(json).expect("parse");
        let info = p.info("remind_me").expect("info");
        assert_eq!(info.aliases, ["remind-me", "Remind Me"]);
        assert_eq!(info.stage, Some(Stage::Built));
        assert_eq!(p.resolve("remind_me"), Some("remind_me"));
        assert_eq!(p.resolve("REMIND ME"), Some("remind_me"));
        assert_eq!(p.resolve("REMIND_ME"), Some("remind_me"));
        assert_eq!(p.resolve("Mill"), Some("mill"));
        assert_eq!(p.resolve("nope"), None);
        // Aliases and stage survive an edit and a save, and force the version 2 file.
        let edited = p
            .with_project("mill", "other", &["o".to_owned()])
            .expect("add");
        assert_eq!(edited.resolve("remind-me"), Some("remind_me"));
        let saved = Projects::parse(&edited.file_json().expect("json")).expect("reload");
        assert_eq!(saved, edited);
        assert_eq!(
            saved.info("remind_me").expect("info").stage,
            Some(Stage::Built)
        );
    }

    #[test]
    fn a_listing_rebuild_keeps_aliases_and_stage() {
        let old = Projects::parse(
            r#"{"version": 2, "repos": {"mill": {}},
            "projects": {"a": {"repos": {"mill": ["x"]}, "aliases": ["Alpha", "b2"], "stage": "idea"}}}"#,
        )
        .expect("parse");
        let listed: BTreeMap<String, Paths> =
            serde_json::from_value(serde_json::to_value(&old).expect("json")).expect("map");
        let mut listed = listed;
        listed
            .get_mut("mill")
            .expect("repo")
            .insert("b2".to_owned(), vec!["y".to_owned()]);
        let rebuilt = Projects::from_listing(listed)
            .expect("rebuild")
            .keeping_facts_of(&old);
        let info = rebuilt.info("a").expect("info");
        assert_eq!(info.stage, Some(Stage::Idea));
        assert_eq!(
            info.aliases,
            ["Alpha"],
            "b2 is a project now, so it is no longer an alias"
        );
    }

    #[test]
    fn an_alias_may_not_collide_or_be_blank() {
        let with = |alias: &str| {
            Projects::parse(&format!(
                r#"{{"version": 2, "repos": {{"mill": {{}}}},
                "projects": {{"a": {{"repos": {{"mill": ["x"]}}, "aliases": ["{alias}"]}},
                              "b": {{"repos": {{"mill": ["y"]}}, "aliases": ["Bee"]}}}}}}"#
            ))
        };
        assert!(with("fine").is_ok());
        assert!(with("b").is_err(), "a project name");
        assert!(with("BEE").is_err(), "another alias, ignoring case");
        assert!(with("mill").is_err(), "a repository name");
        assert!(with("").is_err());
        assert!(with(" pad").is_err());
    }

    #[test]
    fn a_listing_round_trips() {
        let p =
            Projects::parse(r#"{"repos": {"rusty_mill": {"rl": ["crates/apps/rocket_league"]}}}"#)
                .expect("parse");
        let wire = serde_json::to_value(&p).expect("json");
        let listed: BTreeMap<String, Paths> = serde_json::from_value(wire).expect("map");
        assert_eq!(Projects::from_listing(listed).expect("rebuild"), p);
    }

    #[test]
    fn not_owned_by_names_the_files_of_sibling_projects_only() {
        let p = Projects::parse(
            r#"{"repos": {"a": {"x": ["src"]}, "b": {"y": ["src"], "z": ["docs"]}}}"#,
        )
        .expect("projects");
        let files = |v: &[&str]| v.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>();
        let all = files(&["src/lib.rs", "docs/a.md", "README.md", "srcx/a.rs"]);
        // The same path belongs to a different project in each repository.
        assert_eq!(
            p.not_owned_by("x", &all),
            files(&["docs/a.md", "README.md", "srcx/a.rs"])
        );
        assert_eq!(
            p.not_owned_by("y", &all),
            files(&["docs/a.md", "README.md", "srcx/a.rs"])
        );
        // A repository's own project owns what its projects do not, and only there.
        assert_eq!(p.not_owned_by("a", &all), files(&["src/lib.rs"]));
        assert_eq!(
            p.not_owned_by("b", &all),
            files(&["src/lib.rs", "docs/a.md"])
        );
        assert!(p.not_owned_by("nope", &all).is_empty());
    }

    const SPAN: &str = r#"{"version": 2,
        "repos": {"mill": {"github": "rusty-mill/rusty_mill"}, "py": {}},
        "projects": {"tooling": {"repos": {"mill": [".github"], "py": ["ci"]}, "default_repo": "mill"},
                     "term": {"repos": {"mill": ["crates/term"]}}}}"#;

    #[test]
    fn a_project_may_span_repositories() {
        let p = Projects::parse(SPAN).expect("parse");
        assert_eq!(p.repo_of("tooling"), Some("mill"));
        assert_eq!(p.repo_of("term"), Some("mill"));
        assert_eq!(p.repos_of("tooling").collect::<Vec<_>>(), ["mill", "py"]);
        assert_eq!(p.paths("tooling"), [".github"]);
        assert_eq!(p.paths_in("tooling", "py"), ["ci"]);
        assert_eq!(p.owner_of("py", "ci/x.yml"), Some("tooling"));
        assert_eq!(p.owner_of("py", "other"), Some("py"));
        assert_eq!(p.owner_of("mill", ".github/w.yml"), Some("tooling"));
        let listing: Vec<_> = p.repos().map(|(r, ps)| (r, ps.count())).collect();
        assert_eq!(listing, [("default", 1), ("mill", 3), ("py", 2)]);
    }

    #[test]
    fn linking_makes_a_project_span_and_unlinking_undoes_it() {
        let p = Projects::parse(SPAN).expect("parse");
        let paths = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        // term (only in mill) gains a second repository; its default stays.
        let linked = p.with_link("term", "py", &paths(&["term"])).expect("link");
        assert_eq!(linked.repos_of("term").collect::<Vec<_>>(), ["mill", "py"]);
        assert_eq!(linked.repo_of("term"), Some("mill"));
        assert_eq!(linked.paths_in("term", "py"), ["term"]);
        // Linking again replaces the paths there.
        let again = linked
            .with_link("term", "py", &paths(&["t2"]))
            .expect("relink");
        assert_eq!(again.paths_in("term", "py"), ["t2"]);
        // Unlinking returns to the start; unlinking the default hands it on.
        assert_eq!(linked.without_link("term", "py").expect("unlink"), p);
        let moved = p.without_link("tooling", "mill").expect("unlink default");
        assert_eq!(moved.repo_of("tooling"), Some("py"));
    }

    #[test]
    fn the_default_repository_and_github_slug_can_be_edited() {
        let p = Projects::parse(SPAN).expect("parse");
        let linked = p
            .with_link("term", "py", &["term".to_owned()])
            .expect("link");
        let moved = linked.with_default_repo("term", "py").expect("default");
        assert_eq!(moved.repo_of("term"), Some("py"));
        assert!(
            p.with_default_repo("term", "py")
                .expect_err("unlinked")
                .contains("not linked")
        );
        assert!(
            p.with_default_repo("nope", "py")
                .expect_err("unknown")
                .contains("no project")
        );
        let slugged = p.with_github("py", Some("o/py")).expect("slug");
        assert_eq!(slugged.github_of("py"), Some("o/py"));
        assert_eq!(slugged.with_github("py", None).expect("clear"), p);
        assert!(p.with_github("py", Some("bad")).is_err());
        assert!(
            p.with_github("nope", None)
                .expect_err("repo")
                .contains("no repository")
        );
    }

    #[test]
    fn a_repository_project_can_move_into_another_repository() {
        let spanned = Projects::parse(SPAN).expect("parse");
        let p = Projects::parse(
            r#"{"version": 2, "repos": {"mill": {}, "py": {}}, "projects": {"ci": {"repos": {"mill": ["ci"]}}}}"#,
        )
        .expect("parse");
        let paths = vec!["apps/py".to_owned()];
        let moved = p.with_adopted("py", "mill", &paths).expect("adopt");
        assert_eq!(moved.repo_of("py"), Some("mill"));
        assert_eq!(moved.paths_in("py", "mill"), ["apps/py"]);
        assert!(moved.repos().all(|(r, _)| r != "py"));
        let err = |r: Result<Projects, String>| r.expect_err("refused");
        assert!(err(p.with_adopted("ci", "mill", &paths)).contains("not a repository"));
        assert!(err(spanned.with_adopted("py", "mill", &paths)).contains("linked"));
        assert!(err(p.with_adopted("py", "py", &paths)).contains("no other"));
        assert!(err(p.with_adopted("py", "mill", &[])).contains("at least one path"));
        assert!(err(p.with_adopted("py", "mill", &["ci/x".to_owned()])).contains("overlaps"));
        let slugged = p.with_github("py", Some("o/py")).expect("slug");
        assert!(err(slugged.with_adopted("py", "mill", &paths)).contains("GitHub slug"));
    }

    #[test]
    fn a_bad_link_is_refused() {
        let p = Projects::parse(SPAN).expect("parse");
        let one = |v: &str| vec![v.to_owned()];
        let err = |r: Result<Projects, String>| r.expect_err("refused");
        assert!(err(p.with_link("term", "nope", &[])).contains("no repository"));
        assert!(err(p.with_link("nope", "py", &[])).contains("no project"));
        // A repository is not a project: nothing to link.
        assert!(err(p.with_link("nope", "py", &[])).contains("no project"));
        // Paths another project owns in that repository, and unsafe paths.
        assert!(err(p.with_link("term", "py", &one("ci/sub"))).contains("overlaps"));
        assert!(err(p.with_link("term", "py", &one("../x"))).contains("relative"));
        // Only repository, or not linked at all.
        assert!(err(p.without_link("term", "mill")).contains("only repository"));
        assert!(err(p.without_link("term", "py")).contains("not linked"));
    }

    #[test]
    fn what_the_board_writes_is_version_three_and_reads_back_the_same() {
        let p = Projects::parse(SPAN).expect("parse");
        let json = p.file_json().expect("json");
        assert!(json.contains("\"version\": 3"), "{json}");
        let (again, legacy) = Projects::parse_versioned(&json).expect("again");
        assert!(!legacy, "a version 3 file is not migrated again");
        assert_eq!(again, p);
        let plain = Projects::parse(r#"{"repos": {"a": {"x": ["src"]}}}"#).expect("parse");
        assert_eq!(
            Projects::parse(&plain.file_json().expect("json")).expect("again"),
            plain
        );
    }

    #[test]
    fn version_two_files_are_validated() {
        let wrap = |p: &str| {
            format!(r#"{{"version": 2, "repos": {{"a": {{}}, "b": {{}}}}, "projects": {{{p}}}}}"#)
        };
        for (project, why) in [
            (
                r#""x": {"repos": {"a": ["p"], "b": ["q"]}}"#,
                "default_repo",
            ),
            (
                r#""x": {"repos": {"a": ["p"], "b": ["q"]}, "default_repo": "c"}"#,
                "not one of",
            ),
            (r#""x": {"repos": {"zz": ["p"]}}"#, "unknown repository"),
            (r#""x": {"repos": {}}"#, "at least one repository"),
            (r#""x": {"repos": {"a": []}}"#, "at least one path"),
            (r#""a": {"repos": {"a": ["p"]}}"#, "own project"),
            (
                r#""x": {"repos": {"a": ["p"]}}, "y": {"repos": {"a": ["p/"]}}"#,
                "claimed by",
            ),
        ] {
            let e = Projects::parse(&wrap(project)).expect_err(project);
            assert!(e.contains(why), "{project}: {e}");
        }
        assert!(
            Projects::parse(r#"{"version": 4}"#)
                .expect_err("v4")
                .contains("version")
        );
        let bad = r#"{"version": 2, "repos": {"a": {"github": "not a slug"}}}"#;
        assert!(Projects::parse(bad).expect_err("slug").contains("github"));
    }

    #[test]
    fn a_flat_file_may_name_projects_projects_and_version() {
        let p = Projects::parse(r#"{"projects": ["src"], "version": ["docs"]}"#).expect("flat");
        assert_eq!(p.paths("projects"), ["src"]);
        assert_eq!(p.paths("version"), ["docs"]);
    }

    #[test]
    fn a_rebuild_from_a_listing_keeps_the_repository_facts() {
        let old = Projects::parse(SPAN).expect("parse");
        let listed = BTreeMap::from([(
            "mill".to_owned(),
            Paths::from([("term".to_owned(), vec!["crates/term".to_owned()])]),
        )]);
        let bare = Projects::from_listing(listed).expect("listing");
        assert!(!bare.file_json().expect("json").contains("github"));
        let kept = bare.keeping_facts_of(&old);
        assert!(
            kept.file_json()
                .expect("json")
                .contains("rusty-mill/rusty_mill")
        );
        assert!(!kept.contains("py"), "only repositories it still has");
    }

    #[test]
    fn with_project_keeps_spanning_projects_and_repo_facts() {
        let p = Projects::parse(SPAN).expect("parse");
        let more = p
            .with_project("py", "docs", &["docs".to_owned()])
            .expect("add");
        assert_eq!(more.paths_in("tooling", "py"), ["ci"]);
        assert_eq!(more.repo_of("docs"), Some("py"));
        assert!(
            p.with_project("py", "clash", &["ci/sub".to_owned()])
                .is_err()
        );
        assert_eq!(
            more.file_json()
                .map(|j| j.contains("rusty-mill/rusty_mill")),
            Ok(true)
        );
    }

    /// A version 3 registry: `rusty_mill` is shared, `nexus` has its own repository.
    const V3: &str = r#"{"version": 3,
        "repos": {"rusty_mill": {"github": "o/rusty_mill"}, "rusty_nexus": {"github": "o/rusty_nexus"}, "idle": {}},
        "projects": {"board": {"repos": {"rusty_mill": ["crates/board"]}},
                     "term": {"repos": {"rusty_mill": ["crates/term"]}},
                     "nexus": {"repos": {"rusty_nexus": []}}}}"#;

    fn paths(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_repository_has_no_project_until_one_links_it() {
        let p = Projects::parse(V3).expect("parse");
        assert!(!p.contains("rusty_mill") && !p.contains("idle"));
        assert!(p.contains_repo("idle"));
        let added = p.with_repo("rusty_x", "o/rusty_x").expect("add repo");
        assert_eq!(added.github_of("rusty_x"), Some("o/rusty_x"));
        assert!(
            !added.contains("rusty_x"),
            "adding a repository adds no project"
        );
        assert!(p.with_repo("idle", "o/idle").is_err(), "it exists");
        assert!(p.with_repo("bad name", "o/x").is_err());
        assert!(p.with_repo("x", "not a slug").is_err());
    }

    #[test]
    fn a_project_can_link_a_whole_repository_without_folders() {
        let p = Projects::parse(V3).expect("parse");
        assert_eq!(p.paths_in("nexus", "rusty_nexus"), [] as [&str; 0]);
        assert_eq!(p.owner_of("rusty_nexus", "any/file.rs"), Some("nexus"));
        let linked = p.with_link("board", "idle", &[]).expect("whole repo");
        assert_eq!(linked.owner_of("idle", "x"), Some("board"));
        let added = p.with_project("idle", "fresh", &[]).expect("add whole");
        assert_eq!(added.owner_of("idle", "x"), Some("fresh"));
        assert_eq!(added.repo_of("fresh"), Some("idle"));
        // The repository's file form keeps it.
        let again = Projects::parse(&added.file_json().expect("json")).expect("again");
        assert_eq!(again, added);
    }

    #[test]
    fn overlapping_claims_stay_refused() {
        let p = Projects::parse(V3).expect("parse");
        let e = p
            .with_link("term", "rusty_mill", &paths(&["crates/board/ui"]))
            .expect_err("nested in board's folder");
        assert!(e.contains("overlaps"), "{e}");
        assert!(
            p.with_project("rusty_mill", "dup", &paths(&["crates/term"]))
                .is_err()
        );
        let e = p
            .with_link("board", "rusty_nexus", &[])
            .expect_err("two whole-repo links");
        assert!(e.contains("two catch-all"), "{e}");
    }

    #[test]
    fn a_shared_repositorys_unclaimed_folders_go_to_its_catch_all() {
        let p = Projects::parse(V3).expect("parse");
        // Two projects, none marked: unclaimed paths are nobody's, and nobody is blocked.
        assert_eq!(p.owner_of("rusty_mill", "crates/board/a.rs"), Some("board"));
        assert_eq!(p.owner_of("rusty_mill", "Cargo.toml"), None);
        assert_eq!(p.catch_all_of("rusty_mill"), None);
        let files = paths(&["Cargo.toml", "crates/term/x.rs"]);
        assert_eq!(
            p.not_owned_by("board", &files),
            paths(&["crates/term/x.rs"])
        );
        // Marked: the rest is the catch-all's, and foreign to the others.
        let marked = p.with_catch_all("board", "rusty_mill", true).expect("mark");
        assert_eq!(marked.owner_of("rusty_mill", "Cargo.toml"), Some("board"));
        assert_eq!(
            marked.not_owned_by("board", &files),
            paths(&["crates/term/x.rs"])
        );
        assert_eq!(marked.not_owned_by("term", &files), paths(&["Cargo.toml"]));
        // Marking another moves the mark; unmarking removes it.
        let moved = marked
            .with_catch_all("term", "rusty_mill", true)
            .expect("move");
        assert_eq!(moved.catch_all_of("rusty_mill"), Some("term"));
        let off = moved
            .with_catch_all("term", "rusty_mill", false)
            .expect("off");
        assert_eq!(off.catch_all_of("rusty_mill"), None);
        // The mark survives a save, a rebuild from a listing and an unlink of another repo.
        let saved = Projects::parse(&moved.file_json().expect("json")).expect("reload");
        assert_eq!(saved, moved);
        let listed: BTreeMap<String, Paths> =
            serde_json::from_value(serde_json::to_value(&moved).expect("json")).expect("map");
        let rebuilt = Projects::from_listing(listed)
            .expect("rebuild")
            .keeping_facts_of(&moved);
        assert_eq!(rebuilt.catch_all_of("rusty_mill"), Some("term"));
        // A repository with one linked project needs no mark.
        assert_eq!(p.catch_all_of("rusty_nexus"), Some("nexus"));
        let sole = Projects::parse(
            r#"{"version": 3, "repos": {"r": {}}, "projects": {"only": {"repos": {"r": ["src"]}}}}"#,
        )
        .expect("parse");
        assert_eq!(sole.owner_of("r", "README.md"), Some("only"));
    }

    #[test]
    fn catch_all_marks_are_checked() {
        let p = Projects::parse(V3).expect("parse");
        let err = |r: Result<Projects, String>| r.expect_err("refused");
        assert!(err(p.with_catch_all("term", "idle", true)).contains("not linked"));
        assert!(err(p.with_catch_all("nexus", "rusty_nexus", false)).contains("catch-all"));
        let two = V3.replace(
            r#""board": {"repos": {"rusty_mill": ["crates/board"]}}"#,
            r#""board": {"repos": {"rusty_mill": ["crates/board"]}, "catch_all": ["rusty_mill"]}"#,
        );
        let two = two.replace(
            r#""term": {"repos": {"rusty_mill": ["crates/term"]}"#,
            r#""term": {"repos": {"rusty_mill": ["crates/term"]}, "catch_all": ["rusty_mill"]"#,
        );
        assert!(err(Projects::parse(&two)).contains("two catch-all"));
        let stray = V3.replace(
            r#""nexus": {"repos": {"rusty_nexus": []}}"#,
            r#""nexus": {"repos": {"rusty_nexus": []}, "catch_all": ["idle"]}"#,
        );
        assert!(err(Projects::parse(&stray)).contains("not linked"));
    }

    /// What the board kept in a version 2 file in December: `nexus` (folders of `rusty_nexus`)
    /// beside the implicit `rusty_nexus`, a shared `rusty_mill`, and a lone repository.
    const OLD: &str = r#"{"version": 2,
        "repos": {"rusty_mill": {"github": "o/rusty_mill"}, "rusty_nexus": {"github": "o/rusty_nexus"}, "rusty_rag": {}},
        "projects": {"mill_board": {"repos": {"rusty_mill": ["crates/board"]}},
                     "ci": {"repos": {"rusty_mill": [".github"]}},
                     "nexus": {"repos": {"rusty_nexus": ["crates", "docs"]}}}}"#;

    #[test]
    fn an_older_file_loads_with_every_repository_project_kept() {
        let (p, legacy) = Projects::parse_versioned(OLD).expect("old");
        assert!(legacy);
        for name in [
            "rusty_mill",
            "rusty_nexus",
            "rusty_rag",
            "default",
            "nexus",
            "mill_board",
        ] {
            assert!(p.contains(name), "{name}");
        }
        // The repository's old catch-all behaviour is unchanged.
        assert_eq!(p.owner_of("rusty_mill", "Cargo.toml"), Some("rusty_mill"));
        assert_eq!(
            p.owner_of("rusty_mill", "crates/board/a"),
            Some("mill_board")
        );
        // The flat form and the `repos` form too, and the old refusals still apply.
        assert!(
            Projects::parse_versioned(r#"{"a": ["x"]}"#)
                .expect("flat")
                .1
        );
        assert!(Projects::parse(r#"{"repos": {"a": {"b": ["p"]}, "b": {}}}"#).is_err());
        assert!(
            Projects::parse(r#"{"x": []}"#).is_err(),
            "old files need paths"
        );
    }

    #[test]
    fn migration_folds_the_doubled_project_under_the_project_name() {
        let (p, _) = Projects::parse_versioned(OLD).expect("old");
        let twins = p.legacy_twins();
        assert_eq!(twins, [("rusty_nexus".to_owned(), "nexus".to_owned())]);
        let folded = p.with_folded("rusty_nexus", "nexus").expect("fold");
        assert!(!folded.contains("rusty_nexus"));
        assert_eq!(
            folded.resolve("rusty_nexus"),
            Some("nexus"),
            "the repo name is an alias"
        );
        assert_eq!(folded.repo_of("nexus"), Some("rusty_nexus"));
        assert_eq!(folded.catch_all_of("rusty_nexus"), Some("nexus"));
        assert_eq!(folded.owner_of("rusty_nexus", "README.md"), Some("nexus"));
        assert!(folded.contains_repo("rusty_nexus"), "the repository stays");
        // Repositories shared by several projects, or with none, are not twins.
        assert!(
            p.legacy_twins()
                .iter()
                .all(|(r, _)| r != "rusty_mill" && r != "rusty_rag")
        );
        // The result is a version 3 file that reads back as it is.
        let (back, legacy) =
            Projects::parse_versioned(&folded.file_json().expect("json")).expect("v3");
        assert!(!legacy);
        assert_eq!(back, folded);
        // A twin cannot fold into a project that is elsewhere.
        assert!(p.with_folded("rusty_nexus", "mill_board").is_err());
        assert!(p.with_folded("rusty_nexus", "nope").is_err());
    }

    #[test]
    fn loading_an_older_file_migrates_it_once() {
        let dir = std::env::temp_dir().join(format!("projects-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("projects.json");
        std::fs::write(&file, OLD).expect("write");
        let (p, folds) = Projects::load_migrating(&file).expect("load");
        assert_eq!(
            folds,
            Some(vec![("rusty_nexus".to_owned(), "nexus".to_owned())])
        );
        assert!(!p.contains("rusty_nexus"));
        std::fs::write(&file, p.file_json().expect("json")).expect("save");
        let (again, folds) = Projects::load_migrating(&file).expect("reload");
        assert_eq!(folds, None, "a saved version 3 file needs no migration");
        assert_eq!(again, p);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}
