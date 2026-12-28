//! The service: resolves actors from roles, applies domain operations and
//! commits them through a [`Store`], retrying on revision conflicts.

use crate::agents::{AgentInfo, Grant};
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::{
    Actor, BoardError, Capability, Card, CloseReason, Column, DEFAULT_PROJECT, DONE_WINDOW_DAYS,
    Dates, Edit, Event, EventKind, ExecutionLink, MoveRules, Plan, ProjectStatus, Shelf, View,
    import_id, is_pull_link, text_hash,
};
use crate::external::Observation;
use crate::homes::{Home, HomeStore, MemHomes, Where};
use crate::inbox::{
    Acted, Action, Diffstat, DryRun, Escalation, Escalations, InboxError, Outcome, plan,
};
use crate::logref::DecisionLog;
use crate::metrics::{Metrics, metrics};
use crate::milestones::{MemMilestones, Milestone, MilestoneEdit, MilestoneStore};
use crate::projects::{Projects, Statuses};
use crate::repos::{RepoState, Snapshot, reconcile};
use crate::roadmap::{Roadmap, roadmap};
use crate::spellings::{Spelling, SpellingGroup, spelling_groups};
use crate::store::Store;
use crate::trace::{self, MilestoneView, Trace};
use crate::workflow::{Kind, Workflow};

/// Attempts per operation when another writer wins the revision race.
const RETRIES: usize = 3;

/// The actor named on the events that number cards.
const NUMBERER: &str = "board";

/// What [`Board::take_exact`] checks on the card inside its one write.
#[derive(Debug, Clone, Copy)]
pub struct TakeFence<'a> {
    /// The revision the taker last read.
    pub rev: u64,
    /// The project the taker read the card in.
    pub project: &'a str,
    /// Tags the card must carry.
    pub require: &'a [String],
    /// Tags the card must not carry.
    pub forbid: &'a [String],
}

/// Role name -> capabilities. The board enforces roles; defining them is
/// the caller's job (orch), so [`Roles::default`] is only a starting set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Roles(pub BTreeMap<String, BTreeSet<Capability>>);

/// The repository to store for a card of `project`: `repo` if it names one of the project's
/// repositories other than its default, else none (the default has one spelling).
fn stored_repo(
    registry: &Projects,
    project: &str,
    repo: Option<&str>,
) -> Result<Option<String>, BoardError> {
    let Some(r) = repo else { return Ok(None) };
    if !registry.repos_of(project).any(|own| own == r) {
        return Err(BoardError::Invalid("the project has no such repository"));
    }
    Ok((registry.repo_of(project) != Some(r)).then(|| r.to_owned()))
}

/// The capability, besides `Triage`, that re-files a card in `column`: closing work is what
/// files a Done card, so `Close` re-files one.
fn assign_capability(column: &Column) -> Capability {
    if *column == Column::DONE {
        Capability::Close
    } else {
        Capability::Project
    }
}

impl Default for Roles {
    fn default() -> Self {
        use Capability::*;
        let role = |caps: &[Capability]| caps.iter().copied().collect();
        Self(BTreeMap::from([
            (
                "human".into(),
                role(&[
                    Triage, Plan, Architect, Build, Test, Review, Merge, Close, Project, Admin,
                ]),
            ),
            ("builder".into(), role(&[Build, Close, Project])),
            ("planner".into(), role(&[Plan])),
            ("architect".into(), role(&[Architect])),
            ("tester".into(), role(&[Test])),
            ("qa".into(), role(&[Test])),
            // Merging is the human's gate, so the reviewer passes work on but never merges.
            ("reviewer".into(), role(&[Review])),
        ]))
    }
}

impl Roles {
    /// The actor `name` acting as `role`.
    ///
    /// # Errors
    /// If the role is unknown or the name blank.
    pub fn actor(&self, name: &str, role: &str) -> Result<Actor, BoardError> {
        let caps = self
            .0
            .get(role)
            .ok_or(BoardError::Invalid("unknown role"))?;
        if name.trim().is_empty() {
            return Err(BoardError::Invalid("actor name is empty"));
        }
        Ok(Actor {
            name: name.to_owned(),
            caps: caps.clone(),
            projects: None,
            provider: None,
        })
    }
}

/// Makes a changed project registry durable (the projects file); see [`Board::set_projects`].
pub type ProjectsSink = Box<dyn Fn(&Projects) -> Result<(), String> + Send + Sync>;

/// Where this board's numbering stands.
#[derive(Debug, Default)]
struct Numbering {
    /// Whether the board has been read once for strays and its highest number.
    primed: bool,
    /// The highest number this board knows is taken; the next reservation starts above it.
    floor: u64,
}

/// The board over a store.
pub struct Board<S> {
    store: S,
    roles: RwLock<Roles>,
    rules: RwLock<MoveRules>,
    workflow: RwLock<Workflow>,
    projects: RwLock<Projects>,
    projects_sink: Option<ProjectsSink>,
    /// Each project's status; unlisted projects are active.
    statuses: RwLock<Statuses>,
    /// The repositories GitHub lists, as last read (card #1716). Empty until a refresh succeeds.
    repo_list: RwLock<Snapshot>,
    /// Held while numbers are handed out, so this process does not race itself for them.
    /// Uniqueness does not rest on it: the store reserves each number (`Store::reserve_number`).
    numbering: Mutex<Numbering>,
    clock: fn() -> i64,
    /// The decision inbox's source (#595); `None` when no BBP host is configured.
    escalations: Option<Arc<dyn Escalations>>,
    /// remind-me's decision and question log, read when a card is read (#1711); `None`
    /// when not configured.
    log: Option<Arc<dyn DecisionLog>>,
    /// The projects' milestones, drawn on the roadmap.
    milestones: Box<dyn MilestoneStore>,
    /// Each document's home (#1782).
    homes: Box<dyn HomeStore>,
    /// Current versions of documents; `None` when no source is configured.
    versions: Mutex<Option<Arc<dyn crate::refs::Versions>>>,
    /// Agents registered on shared connectors.
    agents: Mutex<crate::agents::Registry>,
    /// Held by every writer of a parent link or of dependencies (`add_card`, `plan`), by the
    /// merge close and `unclose`, and by `take`, `claim` and `move_card`. So a card cannot gain
    /// a child between the close's childlessness check and its commit, and a dependency edit,
    /// a claim or a move that starts a card cannot go stale under an unclose (#1620). Every
    /// claim and every move serializes on it, including moves into columns that are not work
    /// columns: cheap in process, and simpler than reading the workflow first. **Lock order:
    /// this gate first, then the workflow guard**; never the other way, or a waiting workflow
    /// writer can deadlock the board.
    links: Mutex<()>,
    /// What the merge watch last found (#1620).
    merged_open: Mutex<(
        Vec<crate::mergewatch::MergedOpen>,
        crate::mergewatch::WatchStatus,
    )>,
    /// Signs approval receipts for BBP human gates (#447), and the file each issued receipt is
    /// recorded in; `None` refuses `approval_issue`.
    approval_key: Option<Arc<(rusty_pk::ed25519::SigningKey, std::path::PathBuf)>>,
}

/// The parent-link gate, even if a holder panicked: it guards no data.
impl<S> Board<S> {
    fn links(&self) -> std::sync::MutexGuard<'_, ()> {
        self.links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Refuse new cards for `project` unless its status in `statuses` takes them.
fn refuse_unless_accepting(statuses: &Statuses, project: &str) -> Result<(), BoardError> {
    let status = statuses.of(project);
    if status.accepts_cards() {
        return Ok(());
    }
    Err(BoardError::Refused(format!(
        "project {project:?} is {}: it takes no new cards until it is active again",
        status.as_str()
    )))
}

/// Whether `card` has started: it is claimed, or sits in a work column.
fn started(flow: &Workflow, card: &Card) -> bool {
    card.claim.is_some() || flow.kind(&card.column) == Some(crate::workflow::Kind::Work)
}

/// A read guard even if a writer panicked: the data is plain values, always consistent.
fn read<T: Clone>(lock: &RwLock<T>) -> T {
    lock.read()
        .map_or_else(|e| e.into_inner().clone(), |g| g.clone())
}

/// A card to create (see [`Board::add_card`]).
#[derive(Debug, Clone, Default)]
pub struct NewCard<'a> {
    /// Short title.
    pub title: &'a str,
    /// Description (markdown).
    pub body: &'a str,
    /// Labels.
    pub tags: Vec<String>,
    /// Create it straight in Done, recording work that already merged.
    pub done: bool,
    /// The card it is split from.
    pub parent: Option<Uuid>,
    /// Evidence links (see [`Card::add_evidence`]); none by default.
    pub evidence: Vec<String>,
    /// The repository of a project that spans several; none means its default.
    pub repo: Option<&'a str>,
    /// What makes the card done (see [`Edit::acceptance`]); empty by default.
    pub acceptance: &'a str,
    /// What the card covers and leaves out; empty by default.
    pub scope: &'a str,
    /// Why the card exists; empty by default.
    pub why: &'a str,
    /// One short paragraph for the card face; empty by default.
    pub summary: &'a str,
}

impl<'a> NewCard<'a> {
    /// A Backlog card with no parent.
    #[must_use]
    pub fn new(title: &'a str, body: &'a str, tags: Vec<String>) -> Self {
        Self {
            title,
            body,
            tags,
            ..Self::default()
        }
    }
}

/// Wall-clock Unix milliseconds.
pub fn system_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl<S: Store> Board<S> {
    /// A board using the system clock.
    pub fn new(store: S, roles: Roles) -> Self {
        Self::with_clock(store, roles, system_ms)
    }

    /// A board with an injected clock (tests).
    pub fn with_clock(store: S, roles: Roles, clock: fn() -> i64) -> Self {
        Self {
            store,
            roles: RwLock::new(roles),
            rules: RwLock::new(MoveRules::default()),
            workflow: RwLock::new(Workflow::default()),
            projects: RwLock::new(Projects::default()),
            projects_sink: None,
            statuses: RwLock::new(Statuses::default()),
            repo_list: RwLock::new(Snapshot::default()),
            numbering: Mutex::new(Numbering::default()),
            clock,
            escalations: None,
            log: None,
            milestones: Box::new(MemMilestones::default()),
            homes: Box::new(MemHomes::default()),
            versions: Mutex::new(None),
            agents: Mutex::default(),
            links: Mutex::new(()),
            merged_open: Mutex::default(),
            approval_key: None,
        }
    }

    /// Sign BBP approval receipts with `key` (#447), recording each one issued in `issued` (one
    /// receipt JSON per line, owner-only).
    #[must_use]
    pub fn with_approval_key(
        mut self,
        key: rusty_pk::ed25519::SigningKey,
        issued: std::path::PathBuf,
    ) -> Self {
        self.approval_key = Some(Arc::new((key, issued)));
        self
    }

    /// Sign a receipt that `by` approved one BBP gate in the words of `r.verbatim` (#447). The
    /// approver is `by`, whatever `r` names, and the time is the board's. A plan needs `approve`
    /// or `admin`; a merge needs `admin` (the owner), as a merge `card_approve` waits for the
    /// owner's confirmation (D1). Every receipt issued is recorded before it is returned.
    ///
    /// # Errors
    /// `Forbidden` without the capability; `Refused` when no key is configured, `bbp` would
    /// refuse the receipt, or it cannot be recorded.
    pub fn issue_approval(
        &self,
        by: &Actor,
        r: crate::receipts::Receipt,
    ) -> Result<String, BoardError> {
        let admin = by.caps.contains(&Capability::Admin);
        if r.gate == "merge" && !admin {
            return Err(BoardError::Forbidden(Capability::Admin));
        }
        if !admin && !by.caps.contains(&Capability::Approve) {
            return Err(BoardError::Forbidden(Capability::Approve));
        }
        let (key, issued) = self.approval_key.as_deref().ok_or_else(|| {
            BoardError::Refused("this board has no approval key (--approval-key)".into())
        })?;
        let r = crate::receipts::Receipt {
            approver: by.name.clone(),
            issued_ms: (self.clock)(),
            ..r
        };
        let file = crate::receipts::issue(key, &r).map_err(BoardError::Refused)?;
        crate::receipts::record(issued, &file).map_err(BoardError::Refused)?;
        rusty_log::info!(approver = %r.approver, task = %r.task, gate = %r.gate, fence = r.fence, source = %r.source, "approval receipt issued");
        Ok(file)
    }

    /// Serve these projects instead of only `default`.
    #[must_use]
    pub fn with_projects(self, projects: Projects) -> Self {
        *self
            .projects
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = projects;
        self
    }

    /// Start with these project statuses instead of every project active.
    #[must_use]
    pub fn with_statuses(self, statuses: Statuses) -> Self {
        *self
            .statuses
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = statuses;
        self
    }

    /// The repository list as last read from GitHub.
    pub fn repo_list(&self) -> Snapshot {
        read(&self.repo_list)
    }

    /// Replace the repository list (the refresher, or a saved one at start).
    pub fn set_repo_list(&self, list: Snapshot) {
        *self
            .repo_list
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = list;
    }

    /// How each registry repository with a GitHub slug stands against the list, then the
    /// repositories on GitHub that none carries. Empty until a list has been read.
    pub fn repo_states(&self) -> Vec<RepoState> {
        let list = self.repo_list();
        if list.repos.is_empty() {
            return Vec::new();
        }
        let projects = self.projects();
        let registry: Vec<(String, String)> = projects
            .repos()
            .filter_map(|(r, _)| Some((r.to_owned(), projects.github_of(r)?.to_owned())))
            .collect();
        reconcile(&registry, &list.repos)
    }

    /// Project names that differ only in spelling (`-`, `.`, space, case), each with what it
    /// holds: a dry run, nothing changes (card #1716).
    ///
    /// # Errors
    /// On storage failure.
    pub fn project_spellings(&self) -> Result<Vec<SpellingGroup>, BoardError> {
        let (projects, statuses) = (self.projects(), self.statuses());
        let mut seen: std::collections::BTreeMap<String, Spelling> = projects
            .names()
            .chain(statuses.names())
            .map(|n| {
                let repos = projects.repos_of(n).map(str::to_owned).collect();
                (
                    n.to_owned(),
                    Spelling::new(n, statuses.of(n).as_str(), repos),
                )
            })
            .collect();
        for c in self.list(None)? {
            let s = seen.entry(c.project.clone()).or_insert_with(|| {
                Spelling::new(&c.project, statuses.of(&c.project).as_str(), vec![])
            });
            match (c.archived_ms.is_some(), c.done_ms.is_some()) {
                (true, _) => s.archived += 1,
                (false, true) => s.done += 1,
                (false, false) => s.open += 1,
            }
        }
        Ok(spelling_groups(seen.into_values().collect()))
    }

    /// A snapshot of the project statuses.
    pub fn statuses(&self) -> Statuses {
        read(&self.statuses)
    }

    /// Set `project`'s status. `persist` makes the new statuses durable and runs under the write
    /// lock before they apply; if it fails nothing has changed. The caller checks the actor may.
    ///
    /// # Errors
    /// An unknown project, or [`BoardError::Refused`] with what `persist` reported.
    pub fn set_project_status(
        &self,
        project: &str,
        status: ProjectStatus,
        persist: impl FnOnce(&Statuses) -> Result<(), String>,
    ) -> Result<Statuses, BoardError> {
        // Held across the write so the project cannot be removed meanwhile (lock order:
        // projects, then statuses, as in `update_projects`).
        let registry = self.registry();
        if !registry.contains(project) {
            return Err(BoardError::Invalid("unknown project"));
        }
        let mut guard = self
            .statuses
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = guard.with(project, status);
        persist(&next).map_err(BoardError::Refused)?;
        *guard = next.clone();
        drop(guard);
        drop(registry);
        Ok(next)
    }

    /// Refuse new cards for `project` unless its status takes them.
    fn check_accepts(&self, project: &str) -> Result<(), BoardError> {
        refuse_unless_accepting(&self.statuses(), project)
    }

    /// Refuse to start work (move a card into a work column from outside one) in a project
    /// that takes none. Work already under way may move on and finish.
    fn check_starts(&self, flow: &Workflow, card: &Card, to: &Column) -> Result<(), BoardError> {
        let starts =
            flow.kind(to) == Some(Kind::Work) && flow.kind(&card.column) != Some(Kind::Work);
        if starts {
            self.check_accepts(&card.project)?;
        }
        Ok(())
    }

    /// Start with these movement rules instead of [`MoveRules::Enforced`].
    #[must_use]
    pub fn with_move_rules(self, rules: MoveRules) -> Self {
        self.set_move_rules(rules);
        self
    }

    /// Whether the store keeps the record `card_unclose` needs: when it does not, the merge
    /// watch closes nothing.
    pub fn keeps_merge_record(&self) -> bool {
        self.store.keeps_merge_record()
    }

    /// Use `workflow` instead of [`Workflow::default`].
    #[must_use]
    pub fn with_workflow(self, workflow: Workflow) -> Self {
        *self
            .workflow
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = workflow;
        self
    }

    /// Keep milestones in `store` instead of in memory.
    #[must_use]
    pub fn with_milestones(mut self, store: Box<dyn MilestoneStore>) -> Self {
        self.milestones = store;
        self
    }

    /// Keep document homes in `store` instead of in memory.
    #[must_use]
    pub fn with_homes(mut self, store: Box<dyn HomeStore>) -> Self {
        self.homes = store;
        self
    }

    /// Look document versions up in `versions`.
    #[must_use]
    pub fn with_versions(self, versions: Arc<dyn crate::refs::Versions>) -> Self {
        self.set_versions(Some(versions));
        self
    }

    /// Replace the version source, or remove it with `None`. The GitHub sync does this when its
    /// settings start, change or clear, so a rotated or removed token is never used again.
    pub fn set_versions(&self, versions: Option<Arc<dyn crate::refs::Versions>>) {
        *self.versions.lock().unwrap_or_else(PoisonError::into_inner) = versions;
    }

    fn versions(&self) -> Option<Arc<dyn crate::refs::Versions>> {
        self.versions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Name a document's home, or replace what the same project and title had. Needs `Project`.
    ///
    /// # Errors
    /// A missing capability, an unknown project, or see [`Home::new`].
    pub fn set_home(
        &self,
        by: &Actor,
        project: &str,
        title: &str,
        home: Option<crate::refs::Ref>,
        copies: Vec<String>,
    ) -> Result<Home, BoardError> {
        if !by.caps.contains(&Capability::Project) {
            return Err(BoardError::Forbidden(Capability::Project));
        }
        // The acting agent's own grant, which may be narrower than its connector's.
        if !by.may_work_in(project) {
            return Err(BoardError::OutOfScope(project.to_owned()));
        }
        if !self.projects().contains(project) {
            return Err(BoardError::Invalid("unknown project"));
        }
        let entry = Home::new(project, title, home, copies)?;
        self.homes.put(&entry)?;
        Ok(entry)
    }

    /// Where the documents `query` names live now; `visible` says which projects the caller
    /// may read, and the rest are left out as if they did not exist.
    ///
    /// # Errors
    /// If the store fails.
    pub fn where_is(
        &self,
        query: &str,
        visible: impl Fn(&str) -> bool,
    ) -> Result<Vec<Where>, BoardError> {
        Ok(crate::homes::answer(
            self.homes.homes()?,
            query,
            visible,
            self.versions().as_deref(),
        ))
    }

    /// Keep registered agents in `registry`.
    #[must_use]
    pub fn with_agents(self, registry: crate::agents::Registry) -> Self {
        *self.agents.lock().unwrap_or_else(PoisonError::into_inner) = registry;
        self
    }

    /// Register a new agent on `connector` with `grant`: its id and key.
    ///
    /// # Errors
    /// See [`crate::agents::Registry::register`].
    pub fn register_agent(
        &self,
        connector: &str,
        grant: Grant,
    ) -> Result<(String, String), BoardError> {
        let now = (self.clock)();
        self.agents()
            .register(connector, grant, now)
            .map_err(BoardError::Storage)
    }

    /// The grant of `id` if it is a live agent of `connector` holding `key`.
    pub fn verify_agent(&self, connector: &str, id: &str, key: &str) -> Option<Grant> {
        let now = (self.clock)();
        self.agents().verify(connector, id, key, now)
    }

    /// Replace registered agent `id`'s own role and projects; whether it exists.
    ///
    /// # Errors
    /// If the registry file cannot be written.
    pub fn set_agent_grant(&self, id: &str, grant: Grant) -> Result<bool, BoardError> {
        self.agents()
            .set_grant(id, grant)
            .map_err(BoardError::Storage)
    }

    /// Set or clear registered agent `id`'s nickname; whether it exists.
    ///
    /// # Errors
    /// [`BoardError::Refused`] for a bad nickname; [`BoardError::Storage`] if it cannot be saved.
    pub fn set_agent_nickname(
        &self,
        id: &str,
        nickname: Option<String>,
    ) -> Result<bool, BoardError> {
        self.agents().set_nickname(id, nickname).map_err(|e| {
            if e.starts_with("a nickname") {
                BoardError::Refused(e)
            } else {
                BoardError::Storage(e)
            }
        })
    }

    /// Registered agents' nicknames: id to nickname.
    pub fn agent_nicknames(&self) -> BTreeMap<String, String> {
        self.agents().nicknames()
    }

    /// Remove registered agent `id` and release the claims it held (#1644); `None`, with nothing
    /// changed, if it did not exist. `by` is the revoking admin, recorded on each released card.
    /// Only this agent's claims are touched; one that fails stays orphaned and is offered by
    /// the next revoke-stale preview.
    ///
    /// # Errors
    /// If the registry file cannot be written (nothing is released then) or the cards cannot be
    /// listed; either way the agent is revoked and its claims are left for the preview.
    pub fn revoke_agent(&self, id: &str, by: &Actor) -> Result<Option<Released>, BoardError> {
        if !self.agents().revoke(id).map_err(BoardError::Storage)? {
            return Ok(None);
        }
        let held = self.claims_held(by, |h| h == id)?;
        Ok(Some(self.release_revoked(held, by)))
    }

    /// What a revoke-stale run that revokes `revoking` would release, in `by`'s projects only
    /// (a card outside them is neither shown nor touched): the claims of `revoking`, and every
    /// orphaned claim, one held by a registered agent id no longer in the registry. Orphans are
    /// worked out from the cards, so a release that failed earlier is offered again.
    ///
    /// # Errors
    /// On storage failure.
    pub fn claims_released_by(
        &self,
        revoking: &[String],
        by: &Actor,
    ) -> Result<Vec<HeldClaim>, BoardError> {
        let live: BTreeSet<String> = self.agent_list().into_iter().map(|a| a.id).collect();
        self.claims_held(by, |h| {
            crate::agents::is_registered_id(h)
                && (!live.contains(h) || revoking.iter().any(|r| r == h))
        })
    }

    /// The claims on cards in `by`'s projects whose holder passes `pick`.
    fn claims_held(
        &self,
        by: &Actor,
        pick: impl Fn(&str) -> bool,
    ) -> Result<Vec<HeldClaim>, BoardError> {
        Ok(self
            .cards()?
            .into_iter()
            .filter(|c| by.may_work_in(&c.project))
            .filter_map(|c| {
                let holder = c.claim.clone().filter(|h| pick(h))?;
                Some(HeldClaim {
                    holder,
                    card: c.id,
                    number: c.number,
                    title: c.title,
                })
            })
            .collect())
    }

    /// Release each of `targets` whose holder is a registered agent id no longer in the
    /// registry and still holds the card, checked on the card being committed: a live agent's
    /// claim, a bearer holder's (no `#`) and a claim since taken by someone else are never
    /// touched. One write each, with a handoff comment by `by`; failures are reported.
    fn release_revoked(&self, targets: Vec<HeldClaim>, by: &Actor) -> Released {
        let mut out = Released::default();
        let keeps_ids = self.store.keeps_comment_ids();
        for held in targets {
            let freed = std::cell::Cell::new(false);
            let result = self.apply(held.card, by, EventKind::Released, |c, now| {
                freed.set(false);
                if !crate::agents::is_registered_id(&held.holder)
                    || self.agents().contains(&held.holder)
                {
                    return Ok(c.clone());
                }
                let mut next = c.release_revoked(&held.holder, by, now)?;
                freed.set(next != *c);
                if !keeps_ids
                    && freed.get()
                    && let Some(added) = next.comments.last_mut()
                {
                    added.id = None;
                }
                Ok(next)
            });
            match result {
                Ok(_) if freed.get() => out.released.push(held),
                Ok(_) => {}
                Err(e) => out.failed.push(FailedRelease {
                    claim: held,
                    reason: e.to_string(),
                }),
            }
        }
        if !out.failed.is_empty() {
            rusty_log::warn!(failed = ?out.failed, "claims of revoked agents not released; the revoke-stale preview offers them again");
        }
        out
    }

    /// Ids of registered agents unused (or, never used, uncreated) for more than `age_ms`.
    pub fn stale_agents(&self, age_ms: i64) -> Vec<String> {
        self.agents().stale(self.now_ms(), age_ms)
    }

    /// Whether a stale revocation is waiting to be written to the registry file.
    pub fn agents_unsaved(&self) -> bool {
        self.agents().has_unsaved_revoke()
    }

    /// Remove registered agents unused for more than `age_ms` (only those in `only`, if given),
    /// then release claims, recorded as `by`'s: with `confirmed` (a previewed list), exactly
    /// those still held by a revoked agent, so a claim orphaned after the preview waits for the
    /// next one; without it, only the claims of the agents this call revoked. The ids removed and
    /// the claims released.
    ///
    /// # Errors
    /// If the registry file cannot be written (nothing is released then: the preview offers the
    /// claims again) or the cards cannot be listed.
    pub fn revoke_stale_agents(
        &self,
        age_ms: i64,
        only: Option<&[String]>,
        confirmed: Option<&[ClaimRef]>,
        by: &Actor,
    ) -> Result<(Vec<String>, Released), BoardError> {
        let ids = self
            .agents()
            .revoke_stale(self.now_ms(), age_ms, only)
            .map_err(BoardError::Storage)?;
        let targets = match confirmed {
            Some(list) => self
                .claims_released_by(&[], by)?
                .into_iter()
                .filter(|h| {
                    list.iter()
                        .any(|r| r.card == h.card && r.holder == h.holder)
                })
                .collect(),
            None => self.claims_held(by, |h| ids.iter().any(|i| i == h))?,
        };
        Ok((ids, self.release_revoked(targets, by)))
    }

    /// Registered agents without keys.
    pub fn agent_list(&self) -> Vec<AgentInfo> {
        self.agents().list()
    }

    /// Check a registered agent's `grant`: its role must exist and its projects be known. With
    /// `within` (the connector's role and projects) it may only narrow them: no capability the
    /// connector lacks, no project outside the connector's.
    ///
    /// # Errors
    /// [`BoardError::Refused`] naming what is wrong.
    pub fn check_agent_grant(
        &self,
        grant: &Grant,
        within: Option<(&str, Option<&[String]>)>,
    ) -> Result<(), BoardError> {
        let refused = |why: String| BoardError::Refused(why);
        if let Some(role) = &grant.role {
            let roles = read(&self.roles);
            let caps = roles
                .0
                .get(role)
                .ok_or_else(|| refused(format!("there is no role {role:?}")))?;
            let ceiling = within.and_then(|(r, _)| roles.0.get(r));
            if let Some(extra) = within.and_then(|_| {
                caps.iter()
                    .find(|c| !ceiling.is_some_and(|k| k.contains(c)))
            }) {
                return Err(refused(format!(
                    "your connector does not hold {extra:?}, so you cannot take it: ask an admin to set your role"
                )));
            }
        }
        let Some(asked) = &grant.projects else {
            return Ok(());
        };
        if asked.is_empty() {
            return Err(refused(
                "a project limit must name at least one project (omit it for all)".into(),
            ));
        }
        let known = read(&self.projects);
        if let Some(p) = asked.iter().find(|p| !known.contains(p)) {
            return Err(refused(format!("there is no project {p:?}")));
        }
        if let Some((_, Some(own))) = within
            && let Some(p) = asked.iter().find(|p| !own.contains(*p))
        {
            return Err(refused(format!(
                "your connector does not work in project {p:?}"
            )));
        }
        Ok(())
    }

    fn agents(&self) -> std::sync::MutexGuard<'_, crate::agents::Registry> {
        self.agents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Serve the decision inbox from `source`.
    #[must_use]
    pub fn with_escalations(mut self, source: Arc<dyn Escalations>) -> Self {
        self.escalations = Some(source);
        self
    }

    /// Look card log refs up in `log` (#1711).
    #[must_use]
    pub fn with_log(mut self, log: Arc<dyn DecisionLog>) -> Self {
        self.log = Some(log);
        self
    }

    /// A card's log refs as they stand now, one entry each: never dropped, never fails.
    /// With no log configured every ref is `unreachable`.
    #[must_use]
    pub fn resolve_logs(&self, card: &Card) -> Vec<serde_json::Value> {
        card.log_refs.iter().map(|r| self.resolve_log(r)).collect()
    }

    fn resolve_log(&self, r: &crate::logref::LogRef) -> serde_json::Value {
        let found = match &self.log {
            Some(log) => log.lookup(r),
            None => Err("remind-me is not configured".to_owned()),
        };
        crate::logref::resolved(r, &found)
    }

    /// Whether `card` points at an open, blocking question, from the lookup cache only.
    #[must_use]
    pub fn log_blocked(&self, card: &Card) -> bool {
        let Some(log) = &self.log else { return false };
        card.log_refs.iter().any(|r| {
            log.peek(r)
                .is_some_and(|found| crate::logref::is_open_blocker(r, &found))
        })
    }

    /// Let [`Board::add_project`] change the registry, persisting it through `sink`.
    #[must_use]
    pub fn with_projects_sink(mut self, sink: ProjectsSink) -> Self {
        self.projects_sink = Some(sink);
        self
    }

    /// Add project `name`, owning `paths`, to repository `repo` (created if new). Additive
    /// only (see [`Projects::with_project`]), so it widens no credential's reach: a credential
    /// limited to some projects does not gain the new one.
    ///
    /// # Errors
    /// If `by` lacks `Project`, the board has no projects file, or the project is refused.
    pub fn add_project(
        &self,
        by: &Actor,
        repo: &str,
        name: &str,
        paths: &[String],
    ) -> Result<Projects, BoardError> {
        if !by.caps.contains(&Capability::Project) {
            return Err(BoardError::Forbidden(Capability::Project));
        }
        let Some(sink) = &self.projects_sink else {
            return Err(BoardError::Refused(
                "this board has no projects file to add a project to".to_owned(),
            ));
        };
        let mut added = None;
        self.update_projects(
            |current| {
                let next = current
                    .with_project(repo, name, paths)
                    .map_err(BoardError::Refused)?;
                added = Some(next.clone());
                Ok(next)
            },
            |p| sink(p),
        )?;
        added.ok_or_else(|| BoardError::Storage("project registry not derived".to_owned()))
    }

    /// Finish migrating an older projects file (card #1873): re-point the cards of each folded
    /// twin project to the project it folded into, then save the registry in its current
    /// form. Used by the offline move ([`crate::projects_v3`]), never at startup. Returns how
    /// many cards moved.
    ///
    /// # Errors
    /// On storage failure, or if the registry cannot be saved.
    pub fn finish_projects_migration(
        &self,
        folds: &[(String, String)],
    ) -> Result<usize, BoardError> {
        let mover = Actor {
            name: "migration".into(),
            caps: BTreeSet::new(),
            projects: None,
            provider: None,
        };
        let registry = self.projects();
        let mut moved = 0;
        for card in self.store.list()? {
            let Some((_, keep)) = folds.iter().find(|(twin, _)| *twin == card.project) else {
                continue;
            };
            let repo = card
                .repo
                .clone()
                .filter(|r| registry.repo_of(keep) != Some(r.as_str()));
            self.apply(card.id, &mover, EventKind::Assigned, |c, now| {
                Ok(c.assign(keep, repo.as_deref(), now))
            })?;
            moved += 1;
        }
        if let Some(sink) = &self.projects_sink {
            sink(&registry).map_err(BoardError::Refused)?;
        }
        Ok(moved)
    }

    /// A snapshot of the project registry.
    pub fn projects(&self) -> Projects {
        read(&self.projects)
    }

    /// A snapshot of the role registry.
    pub fn roles(&self) -> Roles {
        read(&self.roles)
    }

    /// The registry, held shared: while a guard lives, no project can be removed.
    fn registry(&self) -> RwLockReadGuard<'_, Projects> {
        self.projects
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Replace the project registry. Refused if a card still belongs to a project the new
    /// registry lacks (move or finish those cards first). `persist` makes the new registry
    /// durable and runs under the write lock, after validation and before publication: no
    /// card can be added to or assigned into a project while it is being removed, nor into one
    /// that is not yet durable, and if `persist` fails nothing has changed.
    ///
    /// # Errors
    /// [`BoardError::Refused`] naming the project or what `persist` reported, or a storage failure.
    pub fn set_projects(
        &self,
        projects: Projects,
        persist: impl FnOnce(&Projects) -> Result<(), String>,
    ) -> Result<(), BoardError> {
        self.update_projects(|_| Ok(projects), persist)
    }

    /// [`Board::set_projects`] with the new registry derived from the current one under the
    /// same write lock, so a concurrent change is never lost.
    fn update_projects(
        &self,
        derive: impl FnOnce(&Projects) -> Result<Projects, BoardError>,
        persist: impl FnOnce(&Projects) -> Result<(), String>,
    ) -> Result<(), BoardError> {
        let mut guard = self
            .projects
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let projects = derive(&guard)?;
        // A status outliving its project would come back on a new project of the same name.
        let statuses = self.statuses();
        if let Some(gone) = guard
            .names()
            .find(|p| !projects.contains(p) && statuses.of(p) != ProjectStatus::Active)
        {
            return Err(BoardError::Refused(format!(
                "project {gone:?} is {}; make it active before removing or renaming it",
                statuses.of(gone).as_str()
            )));
        }
        if let Some(card) = self
            .store
            .list()?
            .iter()
            .find(|c| guard.contains(&c.project) && !projects.contains(&c.project))
        {
            return Err(BoardError::Refused(format!(
                "project {:?} still has cards (for example {:?}); move them to another project first",
                card.project, card.title
            )));
        }
        // A card's repository must stay one of its project's.
        if let Some(card) = self.store.list()?.iter().find(|c| {
            c.repo.as_deref().is_some_and(|r| {
                projects.contains(&c.project) && !projects.repos_of(&c.project).any(|own| own == r)
            })
        }) {
            return Err(BoardError::Refused(format!(
                "card {:?} is in repository {:?} of project {:?}, which would no longer have it; move the card first",
                card.title,
                card.repo.as_deref().unwrap_or_default(),
                card.project
            )));
        }
        persist(&projects).map_err(BoardError::Refused)?;
        *guard = projects;
        Ok(())
    }

    /// Replace the role registry. The caller checks that nobody is locked out.
    pub fn set_roles(&self, roles: Roles) {
        *self
            .roles
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = roles;
    }

    /// The movement rules in force.
    pub fn move_rules(&self) -> MoveRules {
        read(&self.rules)
    }

    /// Turn the movement rules on or off. The caller checks the actor may.
    pub fn set_move_rules(&self, rules: MoveRules) {
        *self
            .rules
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = rules;
    }

    /// The workflow in force: columns and the moves between them.
    pub fn workflow(&self) -> Workflow {
        self.flow().clone()
    }

    /// The workflow, held shared: while a guard lives, [`Board::set_workflow`] waits. Every
    /// write that depends on it (a move, a take) holds it through its commit, so a change to
    /// the workflow never lands between a check and the write it allowed. Never take it twice
    /// in one call: a waiting writer would block the second.
    fn flow(&self) -> RwLockReadGuard<'_, Workflow> {
        self.workflow
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Replace the workflow. Refused if a card is still in a column the new workflow lacks
    /// (move those cards first). `persist` makes it durable and runs under the write lock,
    /// after validation and before publication; if it fails nothing has changed. The write
    /// lock waits for moves and takes in flight and holds new ones until it is published, so
    /// none commits under the workflow it replaces.
    ///
    /// # Errors
    /// [`BoardError::Refused`] naming the column or what `persist` reported, or a storage failure.
    pub fn set_workflow(
        &self,
        next: Workflow,
        persist: impl FnOnce(&Workflow) -> Result<(), String>,
    ) -> Result<(), BoardError> {
        let mut guard = self
            .workflow
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let held = self
            .store
            .list()?
            .into_iter()
            .find(|c| guard.column(&c.column).is_some() && next.column(&c.column).is_none());
        if let Some(card) = held {
            return Err(BoardError::Refused(format!(
                "column {} still has cards (for example {:?}); move them to another column first",
                card.column, card.title
            )));
        }
        persist(&next).map_err(BoardError::Refused)?;
        *guard = next;
        Ok(())
    }

    /// Every card, each [`placed`] in the workflow.
    fn cards(&self) -> Result<Vec<Card>, BoardError> {
        self.cards_in(&self.flow())
    }

    fn cards_in(&self, flow: &Workflow) -> Result<Vec<Card>, BoardError> {
        Ok(self
            .store
            .list()?
            .into_iter()
            .map(|c| placed(flow, c))
            .collect())
    }

    /// The open escalations of the BBP tasks linked from cards `by` may see,
    /// each with its card (design #595 §6). Needs admin: the inbox is the owner's.
    ///
    /// # Errors
    /// [`BoardError::Forbidden`] without admin, [`BoardError::Refused`] when
    /// no BBP host is configured, and storage or host failures.
    pub fn inbox(&self, by: &Actor) -> Result<Vec<InboxItem>, BoardError> {
        Ok(self.inbox_scan(by)?.0)
    }

    /// The linked BBP tasks the host does not know (a task that ran elsewhere), each
    /// with its card, so one of them never hides the others' decisions in [`Board::inbox`].
    ///
    /// # Errors
    /// As [`Board::inbox`].
    pub fn inbox_gaps(&self, by: &Actor) -> Result<Vec<UnknownTask>, BoardError> {
        Ok(self.inbox_scan(by)?.1)
    }

    /// One read of the host: the open escalations and the linked tasks it lacks. The
    /// batch call is tried first; only if it names an unknown task are the tasks asked
    /// one at a time, so the common case stays one host call.
    fn inbox_scan(&self, by: &Actor) -> Result<(Vec<InboxItem>, Vec<UnknownTask>), BoardError> {
        let source = self.inbox_source(by)?;
        let cards: BTreeMap<String, Card> = self
            .cards()?
            .into_iter()
            .filter(|c| by.may_work_in(&c.project))
            .filter_map(|c| Some((c.execution.as_ref()?.bbp_task.clone(), c)))
            .collect();
        let tasks: Vec<String> = cards.keys().cloned().collect();
        let mut unknown = Vec::new();
        let open = match source.open(&tasks) {
            Err(InboxError::UnknownTask) => {
                let mut rows = Vec::new();
                for t in &tasks {
                    match source.open(std::slice::from_ref(t)) {
                        Ok(mut r) => rows.append(&mut r),
                        Err(InboxError::UnknownTask) => unknown.push(UnknownTask {
                            task: t.clone(),
                            card: cards.get(t).map(InboxCard::of),
                        }),
                        Err(e) => return Err(inbox_error(e)),
                    }
                }
                rows
            }
            other => other.map_err(inbox_error)?,
        };
        let items = open
            .into_iter()
            .map(|e| InboxItem {
                card: cards.get(&e.task).map(InboxCard::of),
                label: e.reason.label(),
                escalation: e,
            })
            .collect();
        Ok((items, unknown))
    }

    /// The claims of BBP task `task` (a JSON array of claim views), for the LEL
    /// tab's map. Read-only and admin-only like [`Board::inbox`], and only a task
    /// linked from a card `by` may work in.
    ///
    /// # Errors
    /// As [`Board::inbox`], plus [`BoardError::Refused`] for a task no card links.
    pub fn lel_claims(&self, by: &Actor, task: &str) -> Result<serde_json::Value, BoardError> {
        let source = self.inbox_source(by)?;
        let linked = self.cards()?.into_iter().any(|c| {
            by.may_work_in(&c.project) && c.execution.as_ref().is_some_and(|x| x.bbp_task == task)
        });
        if !linked {
            return Err(BoardError::Refused(format!(
                "no card you can work in links BBP task {task}"
            )));
        }
        source.claims(task).map_err(inbox_error)
    }

    /// Preview (`dry_run`) or take `action` on escalation `id`, read at `rev`.
    /// The escalation is re-read first: one that has closed, or moved past
    /// `rev`, is refused before anything is sent, and BBP fences the rest.
    ///
    /// # Errors
    /// As [`Board::inbox`], plus [`BoardError::Refused`] for a closed or stale
    /// escalation or an action that does not fit it.
    pub fn inbox_act(
        &self,
        by: &Actor,
        id: &str,
        rev: u64,
        action: &Action,
        dry_run: bool,
        said: Option<&Said<'_>>,
    ) -> Result<InboxAnswer, BoardError> {
        let source = self.inbox_source(by)?;
        // `admin` is the owner's own sign-in (the API drops it from a connector's agent). An
        // agent acts only on the owner's recorded words, and never without `approve`.
        let owner_acts = by.caps.contains(&Capability::Admin);
        if !dry_run && !owner_acts {
            check_said(by, said)?;
        }
        let Some(InboxItem {
            escalation: e,
            card: owner,
            ..
        }) = self.inbox(by)?.into_iter().find(|i| i.escalation.id == id)
        else {
            return self.closed_escalation(by, id, rev, action, dry_run);
        };
        if e.rev != rev {
            // An earlier send at `rev` may have lost its answer: the log may now show it applied.
            if !dry_run {
                let project = owner.as_ref().map_or(DEFAULT_PROJECT, |c| &c.project);
                let decision = Decision {
                    escalation: id,
                    rev,
                    action,
                };
                if let Some((card, tracked)) = self.remediation_card(by, project, &decision)? {
                    let settled = self.settle(by, source, &e.task, &card, tracked)?;
                    return Ok(InboxAnswer::Recorded {
                        card: InboxCard::of(&card),
                        settled,
                    });
                }
            }
            return Err(BoardError::Refused(format!(
                "stale_rev: {id} is at rev {}, not {rev}; re-read the inbox",
                e.rev
            )));
        }
        if dry_run {
            return source
                .preview(&e, action)
                .map(InboxAnswer::DryRun)
                .map_err(inbox_error);
        }
        let dropped = e.dropped_acted(action).map_err(inbox_error)?;
        if let Some(said) = said.filter(|_| !owner_acts) {
            // Relayed words are an audit note, not proof the owner said them (review of
            // #2515): an agent's decision is only ever filed, and the owner decides it
            // himself. Sending on a verified owner receipt is a later change.
            let card = owner.as_ref().ok_or_else(|| {
                BoardError::Refused(
                    "this escalation has no card to record the owner's words on".into(),
                )
            })?;
            let text = filing(by, id, rev, action, said);
            if !self.get(card.id)?.comments.iter().any(|c| c.text == text) {
                self.comment(card.id, by, &text)?;
            }
            return Ok(InboxAnswer::Pending { card: card.clone() });
        }
        if dropped.is_empty() {
            let outcome = source
                .act(&e, action, &answerer(&by.name), None)
                .map_err(inbox_error)?;
            return Ok(InboxAnswer::Outcome(outcome));
        }
        if !self.store.durable() {
            return Err(BoardError::Refused(
                "this decision drops acted-on work, and its Remediate card must be written to a durable store first: start the board with --tick-url".into(),
            ));
        }
        // A decision id rides one command (a replay writes no events, so a later command
        // would be fenced on the wrong rev): refuse before any card is written.
        if plan(&e, action).map_err(inbox_error)?.len() != 1 {
            return Err(BoardError::Refused(
                "a decision that drops acted-on work must be one command".into(),
            ));
        }
        // Write ahead: the Remediate card is committed before BBP is asked to drop the
        // work, so no drop sent from here can lose its card. A retry finds the card by
        // its derived id, whether BBP's answer was lost or the escalation is already gone.
        let dry = source.preview(&e, action).map_err(inbox_error)?;
        let project = owner.map_or_else(|| DEFAULT_PROJECT.to_owned(), |c| c.project);
        let decision = Decision {
            escalation: id,
            rev,
            action,
        };
        // A host that predates `bbp decision` would ignore the id and apply the send
        // untracked, so its card is filed at the legacy id, which is never settled.
        let probe = source.applied(&e.task, &decision.tracked_id(&project)?.to_string());
        if let Err(err) = &probe {
            rusty_log::warn!(task = %e.task, error = %err, "bbp cannot track decision ids: filing an untracked card");
        }
        let capable = probe.is_ok();
        let (card, tracked) =
            self.remediate(by, &project, &e, &decision, &dropped, &dry, capable)?;
        // Only a send this board can track later carries an id: a card from before ids
        // (`tracked` false) may have been applied without one, so it is sent as it was.
        let id = tracked.then(|| card.id.to_string());
        let outcome = source
            .act(&e, action, &answerer(&by.name), id.as_deref())
            .map_err(|err| match inbox_error(err) {
                BoardError::Storage(why) => BoardError::Storage(format!(
                    "{why}; its Remediate card {} was written first, so retry to reconcile",
                    card.label()
                )),
                other => other,
            })?;
        if let Outcome::Refused { step: 0, code, .. } = &outcome {
            // Only this send is known to have written nothing: another send of the same
            // decision shares the card and may commit before or after a re-read, so the log
            // is asked whether it applied.
            // Read the card again: a concurrent send may have filed an untracked one since.
            let tracked = self
                .remediation_card(by, &project, &decision)?
                .is_some_and(|(_, tracked)| tracked);
            let settled = self.settle(by, source, &e.task, &self.get(card.id)?, tracked)?;
            if settled == Settled::Unknown {
                let said = format!(
                    "BBP refused this send ({code}). Another send of the same decision may still apply it, so check BBP's log before closing this card."
                );
                if !self.get(card.id)?.comments.iter().any(|c| c.text == said) {
                    self.comment(card.id, by, &said)?;
                }
            }
        }
        Ok(InboxAnswer::Remediated { outcome, card })
    }

    /// An escalation that is no longer open: if this exact decision was sent from here
    /// and dropped acted-on work, its Remediate card is the answer to a retry.
    fn closed_escalation(
        &self,
        by: &Actor,
        id: &str,
        rev: u64,
        action: &Action,
        dry_run: bool,
    ) -> Result<InboxAnswer, BoardError> {
        let closed = || BoardError::Refused(format!("no open escalation {id}"));
        if dry_run {
            return Err(closed());
        }
        let task = id.split('/').next().unwrap_or_default();
        let project = self.owning_project(by, task)?;
        let decision = Decision {
            escalation: id,
            rev,
            action,
        };
        let (card, tracked) = self
            .remediation_card(by, &project, &decision)?
            .ok_or_else(closed)?;
        let source = self.inbox_source(by)?;
        let settled = self.settle(by, source, task, &card, tracked)?;
        Ok(InboxAnswer::Recorded {
            card: InboxCard::of(&card),
            settled,
        })
    }

    /// Note on a Remediate `card` what BBP's log says of its decision. Only the log's word
    /// that the id was applied is acted on (a note, once); the log's silence proves nothing
    /// (a send may still land, or a host may have dropped the id), so the card is never
    /// closed from it, and a card whose send carried no id (`tracked` false) says nothing.
    fn settle(
        &self,
        by: &Actor,
        source: &Arc<dyn Escalations>,
        task: &str,
        card: &Card,
        tracked: bool,
    ) -> Result<Settled, BoardError> {
        // Absence from the log means "not applied" only for a send that carried an id. A
        // card filed before ids existed may well have been applied: it stays for a person.
        if !tracked {
            return Ok(Settled::Unknown);
        }
        let applied = match source.applied(task, &card.id.to_string()) {
            Ok(applied) => applied,
            Err(err) => {
                rusty_log::warn!(card = %card.id, error = %err, "cannot settle a Remediate card");
                return Ok(Settled::Unknown);
            }
        };
        if let Some(rev) = applied {
            let said = format!(
                "BBP's log shows this decision was applied (rev {rev}). Undo or reconcile the dropped work."
            );
            if !card.comments.iter().any(|c| c.text == said) {
                self.comment(card.id, by, &said)?;
            }
            return Ok(Settled::Applied { rev });
        }
        Ok(Settled::Unknown)
    }

    /// One anchor pass (#1551): for each task a card links or already anchors, run
    /// `bbp verify --expect <last anchor>` and comment what [`crate::anchor::next`] says, as
    /// [`crate::anchor::ACTOR`] scoped to the card's project. A host that cannot be asked
    /// for one task is logged and skipped; the pass goes on. Without a BBP host this does
    /// nothing.
    ///
    /// # Errors
    /// Storage failures listing the cards.
    pub fn anchor_tick(&self) -> Result<usize, BoardError> {
        let Some(source) = &self.escalations else {
            return Ok(0);
        };
        let mut written = 0;
        for card in self.cards()? {
            for task in crate::anchor::tasks(&card) {
                let history = crate::anchor::history(&card.comments, &task);
                let result = match source.verify(&task, crate::anchor::last_head(&history)) {
                    Ok(r) => r,
                    Err(e) => {
                        rusty_log::warn!(task = %task, error = %e, "anchor: bbp verify could not run");
                        continue;
                    }
                };
                let result = result.as_ref().map_err(String::as_str);
                let Some(text) = crate::anchor::next(&task, &history, result) else {
                    continue;
                };
                let by = Actor {
                    name: crate::anchor::ACTOR.to_owned(),
                    caps: BTreeSet::new(),
                    projects: Some(BTreeSet::from([card.project.clone()])),
                    provider: None,
                };
                match self.comment(card.id, &by, &text) {
                    Ok(_) => written += 1,
                    Err(e) => rusty_log::warn!(task = %task, error = %e, "anchor: comment refused"),
                }
            }
        }
        Ok(written)
    }

    /// The project of the card linked to BBP task `task`, as `inbox` attaches it.
    fn owning_project(&self, by: &Actor, task: &str) -> Result<String, BoardError> {
        Ok(self
            .cards()?
            .into_iter()
            .filter(|c| by.may_work_in(&c.project))
            .find(|c| c.execution.as_ref().is_some_and(|x| x.bbp_task == task))
            .map_or_else(|| DEFAULT_PROJECT.to_owned(), |c| c.project))
    }

    /// The Remediate card written for `decision` in `project`, and whether its send is
    /// tracked in BBP's log. It is found by its derived id, never by its tag: a tag anyone
    /// can add to any card is no record. The id says whether its send is tracked: a card at
    /// the legacy id was sent without a decision id, so BBP's log can say nothing of it.
    fn remediation_card(
        &self,
        by: &Actor,
        project: &str,
        decision: &Decision<'_>,
    ) -> Result<Option<(Card, bool)>, BoardError> {
        if !by.may_work_in(project) {
            return Ok(None);
        }
        // The legacy card wins: an untracked send is always preceded by its card, so while
        // one exists a decision may have applied without an id, whatever else is filed.
        for (id, tracked) in [
            (decision.card_id(project)?, false),
            (decision.tracked_id(project)?, true),
        ] {
            if let Some(card) = self.store.get(id)?.filter(|c| c.project == project) {
                return Ok(Some((card, tracked)));
            }
        }
        Ok(None)
    }

    /// The one Backlog "Remediate" card for `decision`'s dropped acted-on work (#595 §4),
    /// at the id derived from `project` and the exact decision, so a retry of it finds
    /// the card rather than adding a second, and a different decision never reuses it.
    /// Its `remediate:` tag is for people only. A new card is `tracked` when the host can
    /// record the send's decision id; the second value says whether the card returned is.
    /// Two retries that probe differently may each file a card: settlement reads the legacy
    /// one first, so the decision is then never settled and neither card is closed.
    #[allow(clippy::too_many_arguments)]
    fn remediate(
        &self,
        by: &Actor,
        project: &str,
        e: &Escalation,
        decision: &Decision<'_>,
        dropped: &[&Acted],
        dry: &DryRun,
        tracked: bool,
    ) -> Result<(InboxCard, bool), BoardError> {
        if let Some((card, was_tracked)) = self.remediation_card(by, project, decision)? {
            // A tracked card is reused only while the host can still record ids: after a
            // rollback the send would go untracked, so the legacy card is filed first.
            if !was_tracked || tracked {
                return Ok((InboxCard::of(&card), was_tracked));
            }
        }
        let tag = format!("remediate:{}", e.id);
        let text = |id: u64| {
            e.candidates
                .iter()
                .chain(e.claim.as_ref())
                .find(|c| c.id == id)
                .map_or_else(|| format!("msg:{id}"), |c| c.text.clone())
        };
        let mut body = format!(
            "The decision on BBP escalation `{}` dropped work that was already acted on. Undo or reconcile it.\n\n",
            e.id
        );
        for x in dropped {
            body.push_str(&format!(
                "- msg:{} \"{}\": {}\n  {}\n",
                x.claim,
                text(x.claim),
                x.marks.join(", "),
                x.diffstat.as_ref().map_or_else(
                    || "No diffstat: the claim has no readable candidate, or the host predates #1400.".to_owned(),
                    Diffstat::line,
                )
            ));
        }
        let events: Vec<&str> = dry
            .events
            .iter()
            .filter_map(|v| v.as_object()?.keys().next().map(String::as_str))
            .collect();
        body.push_str(&format!(
            "\nBBP dry run of `{} {}`: {}\n",
            dry.step.verb,
            dry.step.args.join(" "),
            events.join(", ")
        ));
        body.push_str("\nFiled before the decision was sent to BBP. If BBP's log does not show it was applied, check before closing this card.\n");
        let title = format!(
            "Remediate: {}",
            text(dropped.first().map_or(0, |x| x.claim))
        );
        let card = Card {
            id: if tracked {
                decision.tracked_id(project)?
            } else {
                decision.card_id(project)?
            },
            ..Card::new(&title, &body, vec![tag], (self.clock)())?
        };
        match self.create(by, project, card) {
            Ok(card) => Ok((InboxCard::of(&card), tracked)),
            // A concurrent retry of the same decision wrote it first.
            Err(BoardError::Conflict) => self
                .remediation_card(by, project, decision)?
                .map(|(c, tracked)| (InboxCard::of(&c), tracked))
                .ok_or(BoardError::Conflict),
            Err(other) => Err(other),
        }
    }

    fn inbox_source(&self, by: &Actor) -> Result<&Arc<dyn Escalations>, BoardError> {
        if !by.caps.contains(&Capability::Admin) && !by.caps.contains(&Capability::InboxRead) {
            return Err(BoardError::ForbiddenAny(&[
                Capability::Admin,
                Capability::InboxRead,
            ]));
        }
        self.escalations.as_ref().ok_or_else(|| {
            BoardError::Refused(
                "the inbox has no BBP host: start with --bbp-bin and --bbp-root".into(),
            )
        })
    }

    /// All cards, optionally one column only.
    ///
    /// # Errors
    /// On storage failure.
    pub fn list(&self, column: Option<&Column>) -> Result<Vec<Card>, BoardError> {
        let mut cards = self.cards()?;
        cards.retain(|c| column.is_none_or(|col| c.column == *col));
        Ok(cards)
    }

    /// As [`Board::list`], keeping only the cards `shelf` shows when Done cards leave the
    /// default views after `window_days` (`0`: only when archived).
    ///
    /// # Errors
    /// On storage failure.
    pub fn list_shelf(
        &self,
        column: Option<&Column>,
        shelf: Shelf,
        window_days: u32,
    ) -> Result<Vec<Card>, BoardError> {
        self.list_view(column, shelf, window_days, View::Full)
    }

    /// As [`Board::list_shelf`], reading each card only as far as `view` needs. With
    /// [`View::Summary`] the cards come from [`Store::summaries`]: their prompts, links and
    /// comments may be empty, so they are only for building
    /// [`CardSummary`](crate::domain::CardSummary) values.
    ///
    /// # Errors
    /// On storage failure.
    pub fn list_view(
        &self,
        column: Option<&Column>,
        shelf: Shelf,
        window_days: u32,
        view: View,
    ) -> Result<Vec<Card>, BoardError> {
        let now = (self.clock)();
        let window = window_ms(window_days);
        let mut cards = match view {
            View::Full => self.cards()?,
            View::Summary => {
                let flow = self.flow();
                self.store
                    .summaries()?
                    .into_iter()
                    .map(|c| placed(&flow, c))
                    .collect()
            }
        };
        cards.retain(|c| column.is_none_or(|col| c.column == *col));
        cards.retain(|c| shelf.keeps(c.shelved(now, window)));
        Ok(cards)
    }

    /// The board's clock, Unix ms.
    pub fn now_ms(&self) -> i64 {
        (self.clock)()
    }

    /// Keep the `cards` that `dates` selects. Moves come from the store's history.
    ///
    /// # Errors
    /// If the store fails.
    pub fn retain_dates(&self, cards: &mut Vec<Card>, dates: &Dates) -> Result<(), BoardError> {
        cards.retain(|c| {
            dates.created.contains(c.created_ms) && dates.updated.contains(c.updated_ms)
        });
        if dates.moved.is_bounded() {
            let moved = self.store.moved_in(dates.moved)?;
            cards.retain(|c| moved.contains(&c.id));
        }
        Ok(())
    }

    /// The roadmap of `project` as of now (see [`roadmap`](crate::roadmap::roadmap)).
    ///
    /// # Errors
    /// If the store fails.
    pub fn roadmap(&self, project: &str) -> Result<Roadmap, BoardError> {
        Ok(roadmap(
            &self.workflow(),
            &self.cards()?,
            project,
            (self.clock)(),
        ))
    }

    /// The milestones `keep` selects, by target date.
    ///
    /// # Errors
    /// If the store fails.
    pub fn milestones(
        &self,
        keep: impl Fn(&Milestone) -> bool,
    ) -> Result<Vec<Milestone>, BoardError> {
        let mut all = self.milestones.milestones()?;
        all.retain(|m| keep(m));
        all.sort_by(|a, z| (a.target_ms, &a.title).cmp(&(z.target_ms, &z.title)));
        Ok(all)
    }

    /// Each of `milestones` with the progress of the cards linked to it.
    ///
    /// # Errors
    /// If the store fails.
    pub fn milestone_progress(
        &self,
        milestones: Vec<Milestone>,
    ) -> Result<Vec<MilestoneView>, BoardError> {
        Ok(trace::with_progress(&self.cards()?, milestones))
    }

    /// Add a milestone to `project`. Needs `Triage`: dates are planning decisions.
    ///
    /// # Errors
    /// A missing capability, an unknown project, or see [`Milestone::new`].
    pub fn add_milestone(
        &self,
        by: &Actor,
        project: &str,
        title: &str,
        target_ms: i64,
    ) -> Result<Milestone, BoardError> {
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        if !self.projects().contains(project) {
            return Err(BoardError::Invalid("unknown project"));
        }
        let mut milestone = Milestone::new(project, title, target_ms)?;
        milestone.rev = self.milestones.add_milestone(&milestone)?;
        Ok(milestone)
    }

    /// Change a milestone: its title, target, or whether it is done. Needs `Triage`; `in_scope`
    /// says whether the caller may touch its project.
    ///
    /// The save is fenced on the version the scope check read, so a milestone moved to another
    /// project meanwhile is refused with [`BoardError::Conflict`] rather than written.
    ///
    /// # Errors
    /// A missing capability, a missing or out-of-scope milestone, a conflict, or see
    /// [`Milestone::edited`].
    pub fn edit_milestone(
        &self,
        by: &Actor,
        id: Uuid,
        edit: &MilestoneEdit,
        in_scope: impl Fn(&str) -> bool,
    ) -> Result<Milestone, BoardError> {
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        let current = self
            .milestones
            .milestone(id)?
            .ok_or(BoardError::NotFound(id))?;
        if !in_scope(&current.project) {
            return Err(BoardError::OutOfScope(current.project));
        }
        let mut next = current.edited(edit, (self.clock)())?;
        next.rev = self.milestones.save_milestone(&current, &next)?;
        Ok(next)
    }

    /// The metrics, as of now, of the cards `keep` selects (see
    /// [`metrics`](crate::metrics::metrics)).
    ///
    /// # Errors
    /// If the store fails.
    pub fn metrics(&self, keep: impl Fn(&Card) -> bool) -> Result<Metrics, BoardError> {
        let mut cards = self.cards()?;
        cards.retain(|c| keep(c));
        let mut m = metrics(&self.workflow(), &cards, (self.clock)());
        (m.merged_open, m.merged_watch) = self.merged_for(&cards);
        Ok(m)
    }

    /// Replace what the merge watch found (see [`crate::mergewatch::scan`]); `truncated` when it
    /// read only the newest closed pull requests of some repository, `partial` when some
    /// repository could not be read.
    pub fn set_merged_open(
        &self,
        found: Vec<crate::mergewatch::MergedOpen>,
        truncated: bool,
        partial: bool,
    ) {
        *self
            .merged_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = (
            found,
            crate::mergewatch::WatchStatus {
                checked_ms: Some((self.clock)()),
                truncated,
                error: partial,
            },
        );
    }

    /// Record that the merge watch's latest run failed; the last list stays, marked as stale.
    pub fn note_merge_watch_failed(&self) {
        self.merged_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .error = true;
    }

    /// The merge watch's cached matches, re-checked against exactly `cards` (one snapshot) and
    /// the project registry as they are now: the card is open, unarchived and in that snapshot,
    /// and each link's repository is one of its project's. Also the watch's own status.
    fn merged_for(
        &self,
        cards: &[Card],
    ) -> (
        Vec<crate::mergewatch::MergedOpen>,
        crate::mergewatch::WatchStatus,
    ) {
        let live: HashMap<Uuid, &Card> = cards.iter().map(|c| (c.id, c)).collect();
        let projects = self.projects();
        let seen = self
            .merged_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let found = seen
            .0
            .iter()
            .filter_map(|o| {
                let c = live.get(&o.id)?;
                if c.column == Column::DONE || c.archived_ms.is_some() {
                    return None;
                }
                let mut prs: Vec<_> = o
                    .prs
                    .iter()
                    .filter(|l| {
                        projects
                            .repos_of(&c.project)
                            .any(|r| projects.github_of(r) == Some(l.repo.as_str()))
                    })
                    .cloned()
                    .collect();
                prs.sort_by_key(|l| l.why);
                Some(crate::mergewatch::MergedOpen {
                    number: c.number,
                    project: c.project.clone(),
                    title: c.title.clone(),
                    column: c.column.clone(),
                    why: prs.first()?.why,
                    prs,
                    ..o.clone()
                })
            })
            .collect();
        (found, seen.1.clone())
    }

    /// The disagreements on the open cards `keep` selects (see [`crate::reconcile`]), and what
    /// was and was not checked. A read: each finding rests on a fact resolved outside the card,
    /// so none is written back. It works from one snapshot of the cards (the merge matches, the
    /// linked-card lookups and the findings all see the same project of each card), looks each
    /// decision up once, skips closed cards, and stops at [`crate::reconcile::Limits`], saying so.
    ///
    /// # Errors
    /// On a store failure.
    pub fn reconcile(
        &self,
        keep: impl Fn(&Card) -> bool,
        limits: crate::reconcile::Limits,
    ) -> Result<crate::reconcile::Reconciled, BoardError> {
        use crate::reconcile::{Coverage, Reconciled, findings};
        let mut snap = self.cards()?;
        snap.retain(|c| keep(c));
        let (merged, watch) = self.merged_for(&snap);
        let by_id: HashMap<Uuid, &Card> = snap.iter().map(|c| (c.id, c)).collect();
        let seen = |id| by_id.get(&id).map(|c| (*c).clone());
        let started = (self.clock)();
        let mut cov = Coverage::new(&watch, self.log.is_some(), self.versions().is_some());
        let versions = self.versions();
        let mut logs: HashMap<String, serde_json::Value> = HashMap::new();
        let mut all = Vec::new();
        let mut skipped = 0_usize;
        for card in snap
            .iter()
            .filter(|c| c.column != Column::DONE && c.archived_ms.is_none())
        {
            if all.len() >= limits.findings || (self.clock)() - started > limits.budget_ms {
                skipped += 1;
                continue;
            }
            // Checked before every uncached lookup, not once per card: a slow log must not
            // carry a card past the deadline. A card cut short is left unexamined and counted.
            let mut card_logs = Vec::with_capacity(card.log_refs.len());
            for r in &card.log_refs {
                let key = r.to_string();
                if !logs.contains_key(&key) {
                    if (self.clock)() - started > limits.budget_ms {
                        break;
                    }
                    logs.insert(key.clone(), self.resolve_log(r));
                }
                card_logs.push(logs[&key].clone());
            }
            if card_logs.len() < card.log_refs.len() {
                skipped += 1;
                continue;
            }
            let look = crate::refs::Lookup {
                card: Some(&seen),
                logs: &card_logs,
                versions: versions.as_deref(),
            };
            let refs = crate::refs::view(card, &look);
            cov.note(&refs);
            all.extend(findings(
                card,
                &refs,
                merged.iter().find(|m| m.id == card.id),
            ));
        }
        if all.len() > limits.findings {
            // One card's findings can pass the limit; the report never hides the cut.
            skipped += 1;
            all.truncate(limits.findings);
        }
        cov.skipped(skipped);
        Ok(Reconciled {
            findings: all,
            coverage: cov,
        })
    }

    /// Posts one stale note (see [`crate::stale`]) on each open card `keep` selects that is
    /// idle in work or blocked and not already carrying an unanswered one; returns how many.
    /// The note is built from the card's own fields only, and the check is repeated inside the
    /// commit, so two overlapping runs post once. Needs `Triage`, and only on cards `by` may
    /// work in. It holds the workflow through classification and commit, so a column's kind
    /// cannot change between the two. It writes nothing else and never moves or closes a card.
    ///
    /// # Errors
    /// A missing `Triage`, or a store failure.
    pub fn comment_stale(
        &self,
        by: &Actor,
        keep: impl Fn(&Card) -> bool,
    ) -> Result<usize, BoardError> {
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        let flow = self.flow();
        let mut posted = 0;
        for card in self
            .cards_in(&flow)?
            .into_iter()
            .filter(|c| keep(c) && by.may_work_in(&c.project))
        {
            let said = std::cell::Cell::new(false);
            self.apply_in(&flow, card.id, by, EventKind::Commented, |c, now| {
                said.set(false);
                let Some(text) = crate::stale::note(c, flow.kind(&c.column), now) else {
                    return Ok(c.clone());
                };
                said.set(true);
                c.comment_with_state(by, &text, None, now)
            })?;
            posted += usize::from(said.get());
        }
        Ok(posted)
    }

    /// One card.
    ///
    /// # Errors
    /// If missing, or on storage failure.
    pub fn get(&self, id: Uuid) -> Result<Card, BoardError> {
        self.get_in(&self.flow(), id)
    }

    fn get_in(&self, flow: &Workflow, id: Uuid) -> Result<Card, BoardError> {
        self.store
            .get(id)?
            .map(|c| placed(flow, c))
            .ok_or(BoardError::NotFound(id))
    }

    /// The card numbered `number`.
    ///
    /// # Errors
    /// If no card has that number, if more than one has (a number tag edited by hand in
    /// rusty_tick): never a guess at which was meant. Or on storage failure.
    pub fn get_number(&self, number: u64) -> Result<Card, BoardError> {
        let mut found = self.store.numbered(number)?.into_iter();
        match (found.next(), found.next()) {
            (Some(card), None) => Ok(card),
            (None, _) => Err(BoardError::Invalid("no card has that number")),
            (Some(_), Some(_)) => Err(BoardError::Invalid(
                "more than one card has that number; name it by id",
            )),
        }
    }

    /// Number every card that has none yet (made before numbering, or directly in rusty_tick),
    /// oldest first. Returns how many were numbered.
    ///
    /// # Errors
    /// On storage failure; cards numbered before it keep their numbers.
    pub fn number_cards(&self) -> Result<usize, BoardError> {
        let mut numbering = self
            .numbering
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.number_strays(&mut numbering)
    }

    /// [`Board::number_cards`] on demand, for an admin: numbers cards made in rusty_tick
    /// since the board started without waiting for a restart. Reads the whole board.
    ///
    /// # Errors
    /// [`BoardError::Forbidden`] without admin; else as [`Board::number_cards`].
    pub fn number_cards_as(&self, by: &Actor) -> Result<usize, BoardError> {
        // It writes cards of every project, so a credential limited to some may not.
        if !by.caps.contains(&Capability::Admin) || by.projects.is_some() {
            return Err(BoardError::Forbidden(Capability::Admin));
        }
        self.number_cards()
    }

    /// Number the cards that have none, each with a number the store reserves, and start
    /// `numbering` from the highest number on the board or reserved. Reads the whole board:
    /// it runs at startup, and on the first new card if that failed, never on every add.
    /// Returns how many cards it numbered.
    fn number_strays(&self, numbering: &mut Numbering) -> Result<usize, BoardError> {
        let numberer = Actor {
            name: NUMBERER.into(),
            caps: BTreeSet::new(),
            projects: None,
            provider: None,
        };
        let cards = self.store.list()?;
        let on_board = cards.iter().filter_map(|c| c.number).max().unwrap_or(0);
        let mut highest = on_board
            .max(self.store.highest_reserved()?)
            .max(numbering.floor);
        let strays: Vec<Uuid> = cards
            .iter()
            .filter(|c| c.number.is_none())
            .map(|c| c.id)
            .collect();
        for id in &strays {
            highest = self.store.reserve_number(*id, highest)?;
            numbering.floor = highest;
            // Another board may number the card first; then this reservation goes unused.
            self.apply(*id, &numberer, EventKind::Numbered, |c, _| {
                Ok(c.numbered(highest))
            })?;
        }
        *numbering = Numbering {
            primed: true,
            floor: highest,
        };
        Ok(strays.len())
    }

    /// Commit a new card under a newly reserved number. Reads no other card once numbering
    /// has started (see [`Board::number_cards`]).
    fn insert_numbered(&self, by: &Actor, mut card: Card) -> Result<Card, BoardError> {
        let mut numbering = self
            .numbering
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !numbering.primed {
            self.number_strays(&mut numbering)?;
        }
        let number = self.store.reserve_number(card.id, numbering.floor)?;
        numbering.floor = number;
        card.number = Some(number);
        card.rev = self
            .store
            .insert(&card, Event::of(&card, EventKind::Created, &by.name))?;
        Ok(card)
    }

    /// Events after the cursor.
    ///
    /// # Errors
    /// On storage failure.
    pub fn events(&self, after: Option<Uuid>, limit: usize) -> Result<Vec<Event>, BoardError> {
        self.store.events_since(after, limit)
    }

    /// Events after `after` whose time is in `[since_ms, until_ms)` (either bound open), in
    /// commit order, at most `limit`. Commit order is not time order (the clock can step back,
    /// and stores stamp events as they are written), so every event after `after` is tested;
    /// the scan ends only when `limit` events match or the log does.
    ///
    /// # Errors
    /// On storage failure.
    pub fn events_between(
        &self,
        after: Option<Uuid>,
        since_ms: Option<i64>,
        until_ms: Option<i64>,
        limit: usize,
    ) -> Result<Vec<Event>, BoardError> {
        const PAGE: usize = 1000;
        let (mut at, mut out) = (after, Vec::new());
        while out.len() < limit {
            let page = self.store.events_since(at, PAGE)?;
            let Some(last) = page.last().map(|e| e.id) else {
                break;
            };
            let full = page.len() == PAGE;
            let room = limit - out.len();
            out.extend(
                page.into_iter()
                    .filter(|e| since_ms.is_none_or(|s| e.at_ms >= s))
                    .filter(|e| until_ms.is_none_or(|u| e.at_ms < u))
                    .take(room),
            );
            if !full {
                break;
            }
            at = Some(last);
        }
        Ok(out)
    }

    /// Whether `after` is a cursor into this board's event log. When it is not (the board
    /// restarted since, or it came from elsewhere), the events after it cannot be listed
    /// and the reader must re-read the board.
    ///
    /// # Errors
    /// On storage failure.
    pub fn knows_cursor(&self, after: Uuid) -> Result<bool, BoardError> {
        self.store.holds_event(after)
    }

    /// The newest event id: a cursor that has seen everything committed so far.
    ///
    /// # Errors
    /// On storage failure.
    pub fn cursor(&self) -> Result<Option<Uuid>, BoardError> {
        self.store.last_event_id()
    }

    /// `Err` once the store can no longer commit and must be reopened.
    ///
    /// # Errors
    /// On storage failure.
    pub fn health(&self) -> Result<(), BoardError> {
        self.store.health()
    }

    /// Create a Backlog card in the `default` project.
    ///
    /// # Errors
    /// On a blank title or storage failure.
    pub fn add(
        &self,
        by: &Actor,
        title: &str,
        body: &str,
        tags: Vec<String>,
    ) -> Result<Card, BoardError> {
        self.add_in(by, DEFAULT_PROJECT, title, body, tags)
    }

    /// Create a Backlog card in `project`.
    ///
    /// # Errors
    /// On a blank title, an unknown project, a project outside `by`'s scope, or
    /// storage failure.
    pub fn add_in(
        &self,
        by: &Actor,
        project: &str,
        title: &str,
        body: &str,
        tags: Vec<String>,
    ) -> Result<Card, BoardError> {
        self.add_card(by, project, NewCard::new(title, body, tags))
    }

    /// Create a card straight in Done in `project`, recording work that
    /// already merged outside the board's flow. Needs `Close`.
    ///
    /// # Errors
    /// As [`Board::add_in`], or if `by` lacks `Close`.
    pub fn add_done_in(
        &self,
        by: &Actor,
        project: &str,
        title: &str,
        body: &str,
        tags: Vec<String>,
    ) -> Result<Card, BoardError> {
        let new = NewCard {
            done: true,
            ..NewCard::new(title, body, tags)
        };
        self.add_card(by, project, new)
    }

    /// Create a card in `project` as `new` describes: in Backlog, or in Done (needs `Close`),
    /// optionally split from a `parent` card. Naming the parent needs no `Triage`: whoever splits
    /// work records where each piece came from.
    ///
    /// # Errors
    /// As [`Board::add_in`], a missing `Close` for a Done card, or a parent that is not a card.
    pub fn add_card(
        &self,
        by: &Actor,
        project: &str,
        new: NewCard<'_>,
    ) -> Result<Card, BoardError> {
        let records_merged_work = by.caps.contains(&Capability::Record)
            && new.evidence.iter().any(|l| is_pull_link(l.trim()));
        if new.done && !by.caps.contains(&Capability::Close) && !records_merged_work {
            return Err(BoardError::Forbidden(Capability::Close));
        }
        if !new.evidence.is_empty() {
            check_records_shipped(by, &new.evidence)?;
        }
        let mut card = Card::new(new.title, new.body, new.tags, (self.clock)())?;
        card = card.with_fields(&Edit {
            acceptance: Some(new.acceptance),
            scope: Some(new.scope),
            why: Some(new.why),
            summary: Some(new.summary),
            ..Edit::default()
        })?;
        if new.done {
            card.column = Column::DONE;
            card.done_ms = Some(card.created_ms);
        }
        if !new.evidence.is_empty() {
            card.evidence = card.add_evidence(&new.evidence, card.created_ms)?.evidence;
        }
        let _links = new.parent.map(|_| self.links());
        if let Some(p) = new.parent {
            // A new card has no children, so no parent can close a loop through it.
            self.store.get(p)?.ok_or(BoardError::NotFound(p))?;
            card.parent = Some(p);
        }
        card.repo = new.repo.map(str::to_owned);
        self.create(by, project, card)
    }

    fn create(&self, by: &Actor, project: &str, mut card: Card) -> Result<Card, BoardError> {
        let registry = self.registry();
        if !registry.contains(project) {
            return Err(BoardError::Invalid("unknown project"));
        }
        if !by.may_work_in(project) {
            return Err(BoardError::OutOfScope(project.to_owned()));
        }
        self.check_accepts(project)?;
        card.repo = stored_repo(&registry, project, card.repo.as_deref())?;
        project.clone_into(&mut card.project);
        let card = self.insert_numbered(by, card)?;
        drop(registry);
        Ok(card)
    }

    /// Create a Backlog card for an existing forge issue.
    ///
    /// # Errors
    /// On a blank title or storage failure.
    pub fn import(
        &self,
        by: &Actor,
        title: &str,
        body: &str,
        tags: Vec<String>,
        issue: u64,
    ) -> Result<Card, BoardError> {
        let mut card = Card::new(title, body, tags, (self.clock)())?;
        card.id = import_id(issue);
        card.issue = Some(issue);
        card.synced_text = Some(text_hash(&card.title, &card.body));
        self.check_accepts(&card.project)?;
        self.insert_numbered(by, card)
    }

    /// Record the forge issue a card is synced with, and the text hash both
    /// sides agreed on at that moment (`None` when unknown).
    ///
    /// # Errors
    /// If the card is missing or on storage failure.
    pub fn link_issue(
        &self,
        id: Uuid,
        issue: u64,
        synced_text: Option<u64>,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        self.apply(id, by, EventKind::Linked, |c, now| {
            Ok(c.link(issue, synced_text, now))
        })
    }

    /// Record that the card's title and body match its issue (hash `synced_text`).
    ///
    /// # Errors
    /// If the card is missing or on storage failure.
    pub fn mark_synced(&self, id: Uuid, synced_text: u64, by: &Actor) -> Result<Card, BoardError> {
        self.apply(id, by, EventKind::Synced, |c, now| {
            Ok(c.mark_synced(synced_text, now))
        })
    }

    /// Persist or adopt the one factory execution linked to this card. Builders
    /// may start work, but cannot replace an existing logical execution.
    pub fn bind_execution(
        &self,
        id: Uuid,
        link: ExecutionLink,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        if !by.caps.contains(&Capability::Build) {
            return Err(BoardError::Forbidden(Capability::Build));
        }
        self.apply(id, by, EventKind::ExecutionLinked, |c, now| {
            c.bind_execution(link.clone(), now)
        })
    }

    /// Move this card's execution to a replacement assignment generation, if
    /// the stored link still carries `expected_generation` (see
    /// [`Card::recover_execution`]). Needs Build, like binding.
    pub fn recover_execution(
        &self,
        id: Uuid,
        expected_generation: u64,
        link: ExecutionLink,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        if !by.caps.contains(&Capability::Build) {
            return Err(BoardError::Forbidden(Capability::Build));
        }
        self.apply(id, by, EventKind::ExecutionRecovered, |c, now| {
            c.recover_execution(expected_generation, link.clone(), now)
        })
    }

    /// Record an observation of execution outside Orch on this card (ADR-0006; see
    /// [`Card::observe`]). Needs Build and the card's project, like binding an Orch
    /// execution; the acting identity is recorded as the ref's `by`.
    ///
    /// # Errors
    /// A missing capability or scope, input refused by [`Card::observe`], or storage failure.
    pub fn observe_execution(
        &self,
        id: Uuid,
        obs: Observation,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        if !by.caps.contains(&Capability::Build) {
            return Err(BoardError::Forbidden(Capability::Build));
        }
        self.apply(id, by, EventKind::ExecutionObserved, |c, now| {
            c.observe(obs.clone(), &by.name, now)
        })
    }

    /// Pull work: the next card this actor can act on, entered (Ready ->
    /// Building) and claimed. With `id`, that card or an error. Cards nearest
    /// Done come first, then oldest. Cards claimed by someone else are
    /// skipped; the actor's own claims are resumed. `Ok(None)` when nothing
    /// is waiting for them.
    ///
    /// # Errors
    /// On storage failure, or (with `id`) whatever refused that card.
    pub fn take(&self, by: &Actor, id: Option<Uuid>) -> Result<Option<Card>, BoardError> {
        self.take_in(by, id, None)
    }

    /// As [`Board::take`], restricted to cards of `project` when given. A card of a project
    /// outside `by`'s scope is refused by the write itself (see `apply`), so it is skipped
    /// when scanning and an error when named by `id`.
    ///
    /// # Errors
    /// As [`Board::take`], plus an unknown or out-of-scope `project`.
    pub fn take_in(
        &self,
        by: &Actor,
        id: Option<Uuid>,
        project: Option<&str>,
    ) -> Result<Option<Card>, BoardError> {
        if let Some(p) = project {
            if !self.registry().contains(p) {
                return Err(BoardError::Invalid("unknown project"));
            }
            if !by.may_work_in(p) {
                return Err(BoardError::OutOfScope(p.to_owned()));
            }
        }
        // The link gate is taken before the workflow guard, as everywhere (see `Board::links`),
        // and held across every dependency check and commit below: `unclose` reopens a
        // prerequisite under the same gate, so a take's check cannot go stale before its write.
        let _links = self.links();
        let flow = self.flow();
        let queues = flow.work_queues();
        let rank = |c: &Card| queues.iter().position(|q| *q == c.column);
        // Named, the card itself; else the work queues' cards as far as a summary reads them.
        // Links are read per candidate when it is claimed (`check_takeable`), so a card that
        // waits on dependencies or is superseded is refused there and the scan moves on.
        let listed = match id {
            Some(i) => {
                let named = self.get_in(&flow, i)?;
                self.check_accepts(&named.project)?;
                self.check_deps_done(&named)?;
                check_not_superseded(&named)?;
                vec![named]
            }
            None => self
                .store
                .in_columns(&queues)?
                .into_iter()
                .map(|c| placed(&flow, c))
                .collect(),
        };
        let statuses = self.statuses();
        let mut candidates: Vec<Card> = listed
            .into_iter()
            .filter(|c| project.is_none_or(|p| c.project == p))
            .filter(|c| statuses.of(&c.project).accepts_cards())
            .filter(|c| rank(c).is_some() && flow.actionable(&c.column, &by.caps))
            .filter(|c| id.is_some() || c.claim.as_deref().is_none_or(|h| h == by.name))
            .collect();
        // Nearest Done first; within a queue the highest priority, then the manual order,
        // then the oldest.
        candidates.sort_by_key(|c| (rank(c), Reverse(c.priority), c.sort_order, c.created_ms));
        for card in candidates {
            match self.enter_and_claim(&flow, card, by) {
                Ok(card) => return Ok(Some(card)),
                // Another worker got there first and the card has moved on or been claimed:
                // try the next one. (With an explicit `id`, say why instead.)
                Err(
                    BoardError::Conflict
                    | BoardError::Claimed(_)
                    | BoardError::NoSuchMove { .. }
                    | BoardError::Forbidden(_)
                    | BoardError::ForbiddenAny(_)
                    | BoardError::NotClaimant
                    | BoardError::Terminal
                    | BoardError::OutOfScope(_)
                    | BoardError::NotFound(_)
                    | BoardError::Refused(_),
                ) if id.is_none() => {}
                Err(e) => return Err(e),
            }
        }
        match id {
            Some(i) => Err(BoardError::NotFound(i)),
            None => Ok(None),
        }
    }

    /// Enter (if the card waits in a queue) and claim it, in one commit, so a take that is
    /// refused leaves the card where it was. The commit re-checks the card *inside* its
    /// compare-and-swap, so a card another worker moved on or claimed since it was listed is
    /// refused instead of half-taken; and a card is entered only into a column whose work
    /// this actor does, so it is never moved and then left unclaimed.
    fn enter_and_claim(
        &self,
        flow: &Workflow,
        listed: Card,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        let id = listed.id;
        let queues = flow.work_queues();
        let works = |col: &Column| queues.contains(col) && flow.actionable(col, &by.caps);
        let current = self.get_in(flow, id)?;
        if !works(&current.column) {
            return Err(BoardError::Conflict);
        }
        self.check_takeable(&current)?;
        // Refuse before writing anything: a claimed card must not be half-taken.
        if let Some(holder) = current.claim.as_ref().filter(|h| **h != by.name) {
            return Err(BoardError::Claimed(holder.clone()));
        }
        let Some(enter) = flow.entry_column(&current.column) else {
            return self.apply_in(flow, id, by, EventKind::Claimed, |c, now| {
                if !works(&c.column) {
                    return Err(BoardError::Conflict);
                }
                self.check_takeable(c)?;
                crate::duties::on_claim(&c.claim(by, now)?, flow, by, now)
            });
        };
        if !works(enter) {
            return Err(BoardError::Refused(format!(
                "taking this card moves it to {enter}, whose work your role does not do"
            )));
        }
        self.apply_in(flow, id, by, EventKind::Moved, |c, now| {
            // Still in the queue it was taken from: a card moved meanwhile to another queue
            // (even one entering the same column) may not be this actor's to take.
            if c.column != current.column {
                return Err(BoardError::Conflict);
            }
            self.check_takeable(c)?;
            // Checked on the card being committed, not the earlier read.
            if let Some(holder) = c.claim.as_ref().filter(|h| **h != by.name) {
                return Err(BoardError::Claimed(holder.clone()));
            }
            let entered = c.move_to(flow, enter, by, now)?;
            let claimed = Card {
                claim: Some(by.name.clone()),
                ..entered
            };
            crate::duties::on_claim(&claimed, flow, by, now)
        })
    }

    /// Take exactly one card, exclusively: a card in a queue, at revision `fence.rev`, of
    /// `fence.project`, unclaimed (a claim of `by` counts as held: a resume is `take`'s),
    /// carrying every `require` tag and no `forbid` tag, with its dependencies Done and its
    /// project open. All of it is checked on the card being committed, so no writer slips in
    /// between; any miss refuses the whole take and writes nothing. The returned card's `rev`
    /// is the acquisition identity [`Board::untake_exact`] needs.
    ///
    /// # Errors
    /// [`BoardError::StaleRev`] on a changed card, [`BoardError::Claimed`] on a held one,
    /// [`BoardError::Invalid`] on another project or a tag miss, and whatever [`Board::take`]
    /// would refuse (dependencies, project, role, scope).
    pub fn take_exact(
        &self,
        by: &Actor,
        id: Uuid,
        fence: &TakeFence<'_>,
    ) -> Result<Card, BoardError> {
        let _links = self.links();
        let flow = self.flow();
        // Held through the commit, so a project paused meanwhile waits for this take (lock
        // order as `set_project_status`: the status lock is taken last).
        let statuses = self
            .statuses
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.apply_in(&flow, id, by, EventKind::Acquired, |c, now| {
            if c.rev != fence.rev {
                return Err(BoardError::StaleRev {
                    expected: fence.rev,
                    actual: c.rev,
                });
            }
            if c.project != fence.project {
                return Err(BoardError::Invalid("card is in another project"));
            }
            if let Some(holder) = &c.claim {
                return Err(BoardError::Claimed(holder.clone()));
            }
            if !fence.require.iter().all(|t| c.tags.contains(t))
                || fence.forbid.iter().any(|t| c.tags.contains(t))
            {
                return Err(BoardError::Invalid("card tags do not allow a start"));
            }
            let Some(enter) = flow.entry_column(&c.column) else {
                return Err(BoardError::Conflict);
            };
            if !flow.actionable(&c.column, &by.caps) || !flow.actionable(enter, &by.caps) {
                return Err(BoardError::Forbidden(Capability::Build));
            }
            refuse_unless_accepting(&statuses, &c.project)?;
            self.check_takeable(c)?;
            let entered = c.move_to(&flow, enter, by, now)?;
            let claimed = Card {
                claim: Some(by.name.clone()),
                ..entered
            };
            crate::duties::on_claim(&claimed, &flow, by, now)
        })
    }

    /// Undo [`Board::take_exact`] for a start that never began. The board's own event log is
    /// the receipt: the card's newest event must be that take's [`EventKind::Acquired`], by
    /// `by`, at revision `if_rev` (so a legacy take, a comment, an edit or any later write
    /// refuses), and the card goes back to the queue the event before it left it in: the
    /// caller names none. The claim holder only, and the revision is fenced again inside the
    /// write. It is not a release of anyone's claim and not a movement-policy bypass.
    ///
    /// # Errors
    /// [`BoardError::StaleRev`] when the card changed since, [`BoardError::NotClaimant`] when
    /// `by` does not hold it, [`BoardError::Refused`] when no conditional take by `by` is the
    /// card's newest event.
    pub fn untake_exact(&self, id: Uuid, by: &Actor, if_rev: u64) -> Result<Card, BoardError> {
        let _links = self.links();
        let flow = self.flow();
        let source = self.acquired_from(&flow, id, &by.name, if_rev)?;
        self.apply_in(&flow, id, by, EventKind::Released, |c, now| {
            if c.rev != if_rev {
                return Err(BoardError::StaleRev {
                    expected: if_rev,
                    actual: c.rev,
                });
            }
            if c.claim.as_deref() != Some(&by.name) {
                return Err(BoardError::NotClaimant);
            }
            if flow.entry_column(&source) != Some(&c.column) {
                return Err(BoardError::Refused(
                    "the card's source queue no longer enters its column".into(),
                ));
            }
            Ok(c.arrive(&source, now))
        })
    }

    /// The column a conditional take by `actor` at `rev` left card `id` in, when that take
    /// is the card's newest event; else a refusal.
    fn acquired_from(
        &self,
        flow: &Workflow,
        id: Uuid,
        actor: &str,
        rev: u64,
    ) -> Result<Column, BoardError> {
        let mut mine: Vec<Event> = self
            .store
            .events_since(None, usize::MAX)?
            .into_iter()
            .filter(|e| e.card == id)
            .collect();
        let Some(taken) = mine.pop() else {
            return Err(BoardError::Refused(
                "no conditional take is on record".into(),
            ));
        };
        if taken.kind != EventKind::Acquired || taken.actor != actor || taken.rev != rev {
            return Err(BoardError::Refused(
                "the card's newest event is not that conditional take".into(),
            ));
        }
        // The queue the card sat in is where the event before it left it. A card imported
        // into SQLite has no such event (its log starts empty), so then the one queue that
        // enters the card's column is the source; with several, the source is unknown and
        // the undo is refused.
        if let Some(before) = mine.pop() {
            return Ok(before.column);
        }
        let mut sources = flow
            .work_queues()
            .into_iter()
            .filter(|q| flow.entry_column(q) == Some(&taken.column));
        match (sources.next(), sources.next()) {
            (Some(only), None) => Ok(only),
            _ => Err(BoardError::Refused(
                "the card's source queue is not on record".into(),
            )),
        }
    }

    /// Refuse `card` while it is superseded or waits on a dependency. Checked on the card
    /// being committed, so links planned after `take` listed it still count.
    fn check_takeable(&self, card: &Card) -> Result<(), BoardError> {
        check_not_superseded(card)?;
        self.check_deps_done(card)
    }

    /// Refuse `card` while any of its dependencies is not Done. Checked on the card being
    /// committed, so dependencies planned after `take` listed it still count; a Done
    /// dependency stays Done (it is terminal), so the check cannot go stale.
    fn check_deps_done(&self, card: &Card) -> Result<(), BoardError> {
        if self.store.open_among(&card.deps)?.is_empty() {
            Ok(())
        } else {
            Err(waits_on_deps())
        }
    }

    /// Apply `op` to the card and commit, re-reading on conflict.
    fn apply(
        &self,
        id: Uuid,
        by: &Actor,
        kind: EventKind,
        op: impl Fn(&Card, i64) -> Result<Card, BoardError>,
    ) -> Result<Card, BoardError> {
        self.apply_in(&self.flow(), id, by, kind, op)
    }

    /// [`Board::apply`] under `flow`, a guard the caller holds (see [`Board::flow`]).
    fn apply_in(
        &self,
        flow: &Workflow,
        id: Uuid,
        by: &Actor,
        kind: EventKind,
        op: impl Fn(&Card, i64) -> Result<Card, BoardError>,
    ) -> Result<Card, BoardError> {
        for _ in 0..RETRIES {
            let current = self.get_in(flow, id)?;
            // Checked on the card being committed, so a card re-assigned mid-call is refused too.
            if !by.may_work_in(&current.project) {
                return Err(BoardError::OutOfScope(current.project));
            }
            // A card that leaves a gate expires what was filed for it (#447).
            let next = crate::duties::on_leave(&current, op(&current, (self.clock)())?);
            // Domain operations may deliberately return the unchanged aggregate
            // for an idempotent replay.  Such a replay is already durable and
            // must not be sent through the store's rev + 1 CAS.
            if next == current {
                return Ok(current);
            }
            match self.store.replace(&next, Event::of(&next, kind, &by.name)) {
                Err(BoardError::Conflict) => continue,
                // The store's revision, not ours: an adapter that commits in two
                // steps moves it twice, and the caller's next edit names it.
                result => return result.map(|rev| Card { rev, ..next }),
            }
        }
        Err(BoardError::Conflict)
    }

    /// Move a card, under the movement rules in force. A move made with the rules off is
    /// logged, so what bypassed the table can be traced.
    ///
    /// # Errors
    /// See [`Card::move_to`], or [`Card::move_freely`] when the rules are off.
    pub fn move_card(&self, id: Uuid, to: &Column, by: &Actor) -> Result<Card, BoardError> {
        self.move_card_with_state(id, to, by, None)
    }

    /// [`Board::move_card`], also setting the card's `state` line in the same write, so no
    /// other writer's newer state can be overwritten between the move and the line.
    ///
    /// # Errors
    /// As [`Board::move_card`], or a `state` that fails [`crate::domain::check_state`].
    pub fn move_card_with_state(
        &self,
        id: Uuid,
        to: &Column,
        by: &Actor,
        state: Option<&str>,
    ) -> Result<Card, BoardError> {
        self.move_card_fenced(id, to, by, state, None)
    }

    /// [`Board::move_card_with_state`], but only if the card is still at revision `if_rev`
    /// (what the mover last saw). The check runs inside the same write as the move, so no
    /// writer can slip in between; a stale revision is [`BoardError::StaleRev`] and nothing
    /// is written. `None` means no fence.
    ///
    /// # Errors
    /// As [`Board::move_card_with_state`], and [`BoardError::StaleRev`] on a stale revision.
    pub fn move_card_fenced(
        &self,
        id: Uuid,
        to: &Column,
        by: &Actor,
        state: Option<&str>,
        if_rev: Option<u64>,
    ) -> Result<Card, BoardError> {
        let fence = |c: &Card| match if_rev {
            Some(expected) if c.rev != expected => Err(BoardError::StaleRev {
                expected,
                actual: c.rev,
            }),
            _ => Ok(()),
        };
        let with_state = |moved: Card| -> Result<Card, BoardError> {
            let Some(state) = state else { return Ok(moved) };
            crate::domain::check_state(state)?;
            Ok(Card {
                state: state.to_owned(),
                ..moved
            })
        };
        // A move into a work column starts the card: serialize it with `unclose`'s scan.
        let _links = self.links();
        let flow = self.flow();
        match self.move_rules() {
            MoveRules::Enforced => self.apply_in(&flow, id, by, EventKind::Moved, |c, now| {
                fence(c)?;
                self.check_starts(&flow, c, to)?;
                crate::duties::check_move(c, &flow, to, by)?;
                let moved = c.move_to(&flow, to, by, now)?;
                // The ledger records the move as made: a recorder's close holds `close`.
                let (made_as, _) = c.recorder(&flow, by, to);
                with_state(crate::duties::on_move(
                    &moved, &flow, &c.column, &made_as, now,
                )?)
            }),
            MoveRules::Open => {
                let card = self.apply_in(&flow, id, by, EventKind::Moved, |c, now| {
                    fence(c)?;
                    self.check_starts(&flow, c, to)?;
                    crate::duties::check_move(c, &flow, to, by)?;
                    let moved = c.move_freely(&flow, to, by, now)?;
                    // The ledger records the move as made: a recorder's close holds `close`.
                    let (made_as, _) = c.recorder(&flow, by, to);
                    with_state(crate::duties::on_move(
                        &moved, &flow, &c.column, &made_as, now,
                    )?)
                })?;
                rusty_log::info!(card = %id, actor = %by.name, to = %to, "card moved with movement rules off");
                Ok(card)
            }
        }
    }

    /// Move a card to another project. Needs `Triage`, or else `Project` (`Close` for a Done
    /// card, which stays Done), and both projects in scope; without `Triage`, not a card
    /// someone else has claimed.
    ///
    /// # Errors
    /// An unknown project, a missing capability, an out-of-scope project, or a card claimed
    /// by someone else (without `Triage`).
    pub fn assign(&self, id: Uuid, project: &str, by: &Actor) -> Result<Card, BoardError> {
        self.assign_in(id, project, None, by)
    }

    /// [`Board::assign`] into `repo` of a project that spans several repositories.
    ///
    /// # Errors
    /// As [`Board::assign`], and if `repo` is not one of the project's repositories.
    pub fn assign_in(
        &self,
        id: Uuid,
        project: &str,
        repo: Option<&str>,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        let registry = self.registry();
        if !registry.contains(project) {
            return Err(BoardError::Invalid("unknown project"));
        }
        let repo = stored_repo(&registry, project, repo)?;
        if !by.may_work_in(project) {
            return Err(BoardError::OutOfScope(project.to_owned()));
        }
        let triage = by.caps.contains(&Capability::Triage);
        let card = self.apply(id, by, EventKind::Assigned, |c, now| {
            // A Done card may be re-filed anywhere; open work only into a project that takes it.
            if c.column != Column::DONE {
                self.check_accepts(project)?;
            }
            let needed = assign_capability(&c.column);
            if !triage && !by.caps.contains(&needed) {
                return Err(BoardError::Forbidden(needed));
            }
            match &c.claim {
                Some(holder) if !triage && *holder != by.name => {
                    Err(BoardError::Claimed(holder.clone()))
                }
                _ => Ok(c.assign(project, repo.as_deref(), now)),
            }
        });
        drop(registry);
        card
    }

    /// Close an unstarted card without shipping it, for `reason` (see [`Card::close`]). Needs
    /// `Triage`. A non-blank `note` is added as `by`'s comment first, once the close is known to
    /// be allowed, so a failure never leaves the card closed without its note: retrying after a
    /// failed close at worst repeats the note.
    ///
    /// # Errors
    /// See [`Card::close`], or a storage failure (nothing is closed then).
    pub fn close(
        &self,
        id: Uuid,
        reason: CloseReason,
        note: Option<&str>,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        if let Some(text) = note.map(str::trim).filter(|n| !n.is_empty()) {
            let current = self.get(id)?;
            if !by.may_work_in(&current.project) {
                return Err(BoardError::OutOfScope(current.project));
            }
            current.close(&self.flow(), reason, by, (self.clock)())?;
            self.comment(id, by, text)?;
        }
        let flow = self.flow();
        self.apply_in(&flow, id, by, EventKind::Closed, |c, now| {
            c.close(&flow, reason, by, now)
        })
    }

    /// Add evidence links to a card (see [`Card::add_evidence`]). Needs `Close`, `Merge` or
    /// `Triage`, or `Record` for GitHub pull request links only: whoever may record work as
    /// shipped.
    ///
    /// # Errors
    /// A missing capability, or see [`Card::add_evidence`].
    pub fn add_evidence(&self, id: Uuid, links: &[String], by: &Actor) -> Result<Card, BoardError> {
        check_records_shipped(by, links)?;
        self.apply(id, by, EventKind::Edited, |c, now| {
            c.add_evidence(links, now)
        })
    }

    /// Archive a Done card. Needs `Close`, as closing work does.
    ///
    /// # Errors
    /// A missing capability, or see [`Card::archive`].
    pub fn archive(&self, id: Uuid, by: &Actor) -> Result<Card, BoardError> {
        if !by.caps.contains(&Capability::Close) {
            return Err(BoardError::Forbidden(Capability::Close));
        }
        self.apply(id, by, EventKind::Archived, |c, now| c.archive(now))
    }

    /// Close a card because pull request `pr`, read from GitHub repository `repo`, merged and
    /// said so: see [`Card::closed_by_merge`]. Logged as a move by `by` (the merge watch).
    /// Needs `Record`.
    ///
    /// The match was made on a snapshot, so it is checked again on the card as it is now, and
    /// committed once, never retried: the card must still be at revision `rev`, in a project `by`
    /// may work in whose repositories include `repo`, and have no children.
    ///
    /// # Errors
    /// [`BoardError::Conflict`] if the card changed since `rev` or the commit lost a race,
    /// [`BoardError::Refused`] if the repository no longer matches or the card is a parent,
    /// a missing capability or card, or see [`Card::closed_by_merge`].
    pub fn close_merged(
        &self,
        id: Uuid,
        rev: u64,
        pr: &str,
        repo: &str,
        by: &Actor,
    ) -> Result<Card, BoardError> {
        if !self.store.keeps_merge_record() {
            return Err(BoardError::Refused(
                "this store cannot keep the record that undoes a merge close".into(),
            ));
        }
        let _links = self.links();
        let flow = self.flow();
        let current = self.get_in(&flow, id)?;
        if !by.may_work_in(&current.project) {
            return Err(BoardError::OutOfScope(current.project));
        }
        if current.rev != rev {
            return Err(BoardError::Conflict);
        }
        let projects = self.projects();
        if !projects
            .repos_of(&current.project)
            .any(|r| projects.github_of(r) == Some(repo))
        {
            return Err(BoardError::Refused(
                "the pull request's repository is not the card's".into(),
            ));
        }
        // `cards_in`, not `cards`: a second read of the workflow lock could queue behind a
        // waiting writer while this holds the link gate.
        if self.cards_in(&flow)?.iter().any(|c| c.parent == Some(id)) {
            return Err(BoardError::Refused(
                "a parent closes with its children".into(),
            ));
        }
        let next = crate::duties::on_leave(
            &current,
            current.closed_by_merge(&flow, pr, by, (self.clock)())?,
        );
        let event = Event::of(&next, EventKind::Moved, &by.name);
        let rev = self.store.replace(&next, event)?;
        Ok(Card { rev, ..next })
    }

    /// Put a shelved card (archived, or past the default Done window) back on the default
    /// views: see [`Card::restore`]. Needs `Close`.
    ///
    /// # Errors
    /// A missing capability, or a missing card.
    pub fn restore(&self, id: Uuid, by: &Actor) -> Result<Card, BoardError> {
        if !by.caps.contains(&Capability::Close) {
            return Err(BoardError::Forbidden(Capability::Close));
        }
        let window = window_ms(DONE_WINDOW_DAYS);
        self.apply(id, by, EventKind::Restored, |c, now| {
            Ok(c.restore(now, window))
        })
    }

    /// Undo the merge watch's close of a card: see [`Card::unclosed`]. Logged as a move by
    /// `by`. Needs `Triage`. Refused while an open card that depends on this one has started
    /// (claimed, or in a work column): reopening the prerequisite would pull the ground from
    /// under it, so a person decides; one still waiting simply waits again.
    ///
    /// # Errors
    /// A missing capability or card, a started dependent, or see [`Card::unclosed`].
    pub fn unclose(&self, id: Uuid, by: &Actor) -> Result<Card, BoardError> {
        // Under the gate every start of a card holds (take, claim, move), so none can start a
        // dependent between the look at the dependents and the reopening.
        let _links = self.links();
        let flow = self.flow();
        // Authorize and validate the card itself first: only then look at other cards, and
        // never say more about them than that one has started.
        let current = self.get_in(&flow, id)?;
        if !by.may_work_in(&current.project) {
            return Err(BoardError::OutOfScope(current.project));
        }
        current.unclosed(&flow, by, (self.clock)())?;
        // Back into a work column: a paused project takes no new work.
        if let Some(m) = &current.merged {
            self.check_starts(&flow, &current, &m.was)?;
        }
        if self
            .cards_in(&flow)?
            .iter()
            .any(|c| c.deps.contains(&id) && c.column != Column::DONE && started(&flow, c))
        {
            return Err(BoardError::Refused(
                "an open card that depends on this one has started; move or finish it first".into(),
            ));
        }
        self.apply_in(&flow, id, by, EventKind::Moved, |c, now| {
            c.unclosed(&flow, by, now)
        })
    }

    /// Archive every Done card not yet archived whose window ([`Card::shelf_since_ms`])
    /// started at least `older_than_days` ago, in `project` or in every project `by` may work
    /// in. Needs `Triage`: it is a board-wide tidy-up. Returns the cards archived.
    ///
    /// The selection is checked again on the card each commit is made from, so a card moved to
    /// another project, archived, restored or removed meanwhile is skipped, never archived.
    ///
    /// # Errors
    /// A missing capability, or a storage failure; the cards archived before it stay archived.
    pub fn archive_done(
        &self,
        by: &Actor,
        project: Option<&str>,
        older_than_days: u32,
    ) -> Result<Vec<Card>, BoardError> {
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        let window = window_ms(older_than_days).unwrap_or(0);
        let wanted = |c: &Card, now: i64| {
            c.column == Column::DONE
                && c.archived_ms.is_none()
                && by.may_work_in(&c.project)
                && project.is_none_or(|p| c.project == p)
                && now.saturating_sub(c.shelf_since_ms()) >= window
        };
        let listed_at = (self.clock)();
        let mut archived = Vec::new();
        for card in self.list(Some(&Column::DONE))? {
            if !wanted(&card, listed_at) {
                continue;
            }
            let took = Cell::new(false);
            let result = self.apply(card.id, by, EventKind::Archived, |c, now| {
                // Each attempt decides afresh on the card it read.
                took.set(wanted(c, now));
                if took.get() {
                    c.archive(now)
                } else {
                    Ok(c.clone())
                }
            });
            match result {
                Ok(c) if took.get() => archived.push(c),
                Ok(_) | Err(BoardError::NotFound(_) | BoardError::OutOfScope(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(archived)
    }

    /// Claim a card.
    ///
    /// # Errors
    /// See [`Card::claim`].
    pub fn claim(&self, id: Uuid, by: &Actor) -> Result<Card, BoardError> {
        // A claim starts the card: serialize it with `unclose`'s scan (gate before workflow).
        let _links = self.links();
        let flow = self.flow();
        self.apply_in(&flow, id, by, EventKind::Claimed, |c, now| {
            self.check_accepts(&c.project)?;
            crate::duties::on_claim(&c.claim(by, now)?, &flow, by, now)
        })
    }

    /// Review the work of a card's current column (#447): passed, or changes asked for.
    ///
    /// # Errors
    /// See [`crate::duties::review`].
    pub fn review(&self, id: Uuid, by: &Actor, pass: bool, note: &str) -> Result<Card, BoardError> {
        let flow = self.flow();
        self.apply_in(&flow, id, by, EventKind::Reviewed, |c, now| {
            crate::duties::review(c, &flow, by, pass, note, now)
        })
    }

    /// Approve a gate on the owner's stated approval (#447): move the card through it, or file
    /// the approval (pending for the proxy's merges and unblocks, recorded for a merge the
    /// owner confirms).
    ///
    /// # Errors
    /// See [`crate::duties::approve`]; a move into a work column also needs the card's
    /// dependencies done, as any start does.
    pub fn approve(
        &self,
        id: Uuid,
        by: &Actor,
        approval: &crate::duties::Approval<'_>,
    ) -> Result<(Card, crate::duties::Outcome), BoardError> {
        self.approve_fenced(id, by, approval, None)
    }

    /// [`Board::approve`], but only if the card is still at revision `if_rev` (what the
    /// approver's readback showed). The text digest does not cover the column, so a card moved
    /// away and back, or to another column with a gate to the same destination, would otherwise
    /// approve a different transition than the one read back. The check runs again inside the
    /// same write as the approval, so no writer can slip in between; a stale revision is
    /// [`BoardError::StaleRev`] and nothing is written. `None` means no fence.
    ///
    /// # Errors
    /// As [`Board::approve`], and [`BoardError::StaleRev`] on a stale revision.
    pub fn approve_fenced(
        &self,
        id: Uuid,
        by: &Actor,
        approval: &crate::duties::Approval<'_>,
        if_rev: Option<u64>,
    ) -> Result<(Card, crate::duties::Outcome), BoardError> {
        use crate::duties::Outcome;
        let fence = |c: &Card| match if_rev {
            Some(expected) if c.rev != expected => Err(BoardError::StaleRev {
                expected,
                actual: c.rev,
            }),
            _ => Ok(()),
        };
        // A move into a work column starts the card: serialize it with `unclose`'s scan.
        let _links = self.links();
        let flow = self.flow();
        let to = approval.to;
        // The outcome decides the event, so ask first, and refuse a commit that would decide
        // otherwise (the card changed in between).
        let current = self.get_in(&flow, id)?;
        // Scope first, so an out-of-scope caller learns nothing of the card from a refusal.
        if !by.may_work_in(&current.project) {
            return Err(BoardError::OutOfScope(current.project));
        }
        fence(&current)?;
        let (_, outcome) = crate::duties::approve(&current, &flow, by, approval, (self.clock)())?;
        let kind = match outcome {
            Outcome::Moves => EventKind::Moved,
            Outcome::Stays => EventKind::Approved,
            Outcome::Expired => EventKind::ApprovalExpired,
        };
        let card = self.apply_in(&flow, id, by, kind, |c, now| {
            fence(c)?;
            let (approved, now_outcome) = crate::duties::approve(c, &flow, by, approval, now)?;
            if now_outcome != outcome {
                return Err(BoardError::Conflict);
            }
            if outcome != Outcome::Moves {
                return Ok(approved);
            }
            self.check_starts(&flow, c, to)?;
            Ok(approved.arrive(to, now))
        })?;
        Ok((card, outcome))
    }

    /// Release a claim.
    ///
    /// # Errors
    /// See [`Card::release`].
    pub fn release(&self, id: Uuid, by: &Actor) -> Result<Card, BoardError> {
        self.apply(id, by, EventKind::Released, |c, now| c.release(by, now))
    }

    /// Fixture-only P1A model write, with mandatory revision CAS and existing actor scope.
    /// No MCP/HTTP operation registers this method.
    ///
    /// # Errors
    /// Unsupported store, missing Triage/scope, stale revision or invalid declaration.
    pub fn update_pr_source(
        &self,
        id: Uuid,
        by: &Actor,
        update: &crate::pr_source::Update,
    ) -> Result<Card, BoardError> {
        if !self.store.keeps_pr_source() {
            return Err(BoardError::Invalid("atomic PR source store required"));
        }
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        let _links = self.links();
        self.apply(id, by, EventKind::Edited, |card, now| {
            if let crate::pr_source::Change::Declare {
                candidate,
                dependencies,
                ..
            } = &update.change
            {
                let registry = self.projects();
                let repo = card
                    .repo
                    .as_deref()
                    .or_else(|| registry.repo_of(&card.project))
                    .and_then(|r| registry.github_of(r));
                if repo != Some(candidate.pull.repository.as_str()) {
                    return Err(BoardError::Invalid("PR repository outside card project"));
                }
                for dependency in dependencies {
                    let target = self.get(dependency.card)?;
                    if !by.may_work_in(&target.project) {
                        return Err(BoardError::OutOfScope(target.project));
                    }
                    if target
                        .repo
                        .as_deref()
                        .or_else(|| registry.repo_of(&target.project))
                        .and_then(|r| registry.github_of(r))
                        != Some(dependency.pull.repository.as_str())
                    {
                        return Err(BoardError::Invalid(
                            "dependency repository outside card project",
                        ));
                    }
                }
            }
            crate::pr_source::Source::updated(card, update, &by.name, now)
        })
    }

    /// Bounded P1A projection at exactly the caller's revision and candidate.
    ///
    /// # Errors
    /// Missing scope, stale revision, undeclared, partial or mismatched evidence.
    pub fn read_pr_source(
        &self,
        id: Uuid,
        by: &Actor,
        revision: u64,
        candidate: &crate::pr_source::Candidate,
    ) -> Result<crate::pr_source::Projection, BoardError> {
        if !self.store.keeps_pr_source() {
            return Err(BoardError::Invalid("atomic PR source store required"));
        }
        let card = self.get(id)?;
        if !by.may_work_in(&card.project) {
            return Err(BoardError::OutOfScope(card.project));
        }
        if card.rev != revision {
            return Err(BoardError::Conflict);
        }
        let registry = self.projects();
        if card
            .repo
            .as_deref()
            .or_else(|| registry.repo_of(&card.project))
            .and_then(|r| registry.github_of(r))
            != Some(candidate.pull.repository.as_str())
        {
            return Err(BoardError::Invalid("PR repository outside card project"));
        }
        let source = card
            .pr_source
            .as_ref()
            .ok_or(BoardError::Invalid("PR source undeclared"))?;
        let projection = source.project(&card)?;
        if projection.candidate != *candidate {
            return Err(BoardError::Invalid("PR source candidate mismatch"));
        }
        Ok(projection)
    }

    /// Edit title/body/tags.
    ///
    /// # Errors
    /// See [`Card::edit`].
    pub fn edit(
        &self,
        id: Uuid,
        by: &Actor,
        title: Option<&str>,
        body: Option<&str>,
        tags: Option<Vec<String>>,
    ) -> Result<Card, BoardError> {
        let edit = Edit {
            title,
            body,
            tags,
            ..Edit::default()
        };
        self.edit_at(id, by, None, &edit)
    }

    /// As [`Board::edit`], but only if the card is still at revision `expect_rev`
    /// (what the editor last saw); otherwise [`BoardError::Conflict`], so an
    /// editor never silently overwrites changes it has not seen.
    ///
    /// # Errors
    /// See [`Card::edit`], and [`BoardError::Conflict`] on a stale revision.
    pub fn edit_at(
        &self,
        id: Uuid,
        by: &Actor,
        expect_rev: Option<u64>,
        edit: &Edit<'_>,
    ) -> Result<Card, BoardError> {
        self.apply(id, by, EventKind::Edited, |c, now| {
            if expect_rev.is_some_and(|rev| c.rev != rev) {
                return Err(BoardError::Conflict);
            }
            let next = c.edit(edit.title, edit.body, edit.tags.clone(), now)?;
            let next = match edit.prompt {
                Some(p) => next.with_prompt(p)?,
                None => next,
            };
            next.with_fields(edit)
        })
    }

    /// Set a card's priority and links (see [`Plan`]). Needs `Triage`: what is taken
    /// first, what waits, and what a newer card replaces are planning decisions.
    ///
    /// # Errors
    /// A missing capability, an empty plan, a linked id that is not a card, or see
    /// [`Card::plan`].
    pub fn plan(&self, id: Uuid, by: &Actor, plan: &Plan) -> Result<Card, BoardError> {
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        if plan.is_empty() {
            return Err(BoardError::Invalid(
                "give a priority, deps, superseded_by, related, parent, milestone or target_ms",
            ));
        }
        for linked in plan.linked() {
            if *linked != id && self.store.get(*linked)?.is_none() {
                return Err(BoardError::NotFound(*linked));
            }
        }
        // Parent and dependency edits are what the unclose scan reads: serialize them with it.
        let _links = (plan.parent.is_some() || plan.deps.is_some()).then(|| self.links());
        if let Some(Some(parent)) = plan.parent {
            self.check_parent(id, parent)?;
        }
        if let Some(Some(m)) = plan.milestone {
            let card = self.get(id)?;
            self.check_milestone(m, &card.project)?;
        }
        // One commit: `Card::plan` validates the whole request before anything changes.
        self.apply(id, by, EventKind::Edited, |c, now| c.plan(plan, now))
    }

    /// Refuse `parent` for card `id` when it would close a loop or the chain is too deep.
    fn check_parent(&self, id: Uuid, parent: Uuid) -> Result<(), BoardError> {
        trace::check_parent(id, parent, |c| {
            Ok(self.store.get(c)?.and_then(|c| c.parent))
        })
    }

    /// Refuse a milestone that does not exist or is in another project than the card's.
    fn check_milestone(&self, id: Uuid, project: &str) -> Result<(), BoardError> {
        let m = self
            .milestones
            .milestone(id)?
            .ok_or(BoardError::NotFound(id))?;
        if m.project != project {
            return Err(BoardError::Invalid(
                "a card links only to a milestone of its own project",
            ));
        }
        Ok(())
    }

    /// Where card `id` sits in its decomposition: its chain of parents and the tree below it,
    /// leaving out cards `keep` refuses (see [`trace::trace`]).
    ///
    /// # Errors
    /// A missing card, or if the store fails.
    pub fn trace(&self, id: Uuid, keep: impl Fn(&Card) -> bool) -> Result<Trace, BoardError> {
        let cards = self.cards()?;
        let card = cards
            .iter()
            .find(|c| c.id == id)
            .ok_or(BoardError::NotFound(id))?;
        Ok(trace::trace(&cards, card, keep))
    }

    /// Comment on a card.
    ///
    /// # Errors
    /// See [`Card::comment`].
    pub fn comment(&self, id: Uuid, by: &Actor, text: &str) -> Result<Card, BoardError> {
        self.comment_with_state(id, by, text, None)
    }

    /// [`Board::comment`], also setting the card's `state` line when one is given.
    ///
    /// # Errors
    /// See [`Card::comment_with_state`].
    pub fn comment_with(
        &self,
        id: Uuid,
        by: &Actor,
        new: &crate::domain::NewComment<'_>,
    ) -> Result<Card, BoardError> {
        let keeps_ids = self.store.keeps_comment_ids();
        self.apply(id, by, EventKind::Commented, |c, now| {
            let mut next = c.comment_with(by, new, now)?;
            if !keeps_ids && let Some(added) = next.comments.last_mut() {
                added.id = None;
            }
            Ok(next)
        })
    }

    /// [`Board::comment`], also setting the card's `state` line.
    ///
    /// # Errors
    /// See [`Card::comment_with_state`].
    pub fn comment_with_state(
        &self,
        id: Uuid,
        by: &Actor,
        text: &str,
        state: Option<&str>,
    ) -> Result<Card, BoardError> {
        let new = crate::domain::NewComment {
            text,
            state,
            ..crate::domain::NewComment::default()
        };
        self.comment_with(id, by, &new)
    }
}

/// `days` as milliseconds, or `None` for `0`: no window.
fn window_ms(days: u32) -> Option<i64> {
    (days > 0).then(|| i64::from(days) * 24 * 60 * 60 * 1000)
}

/// `card` as `flow` sees it: in Backlog if its column is not one of the workflow's (removed
/// while the card was moving in, or a tag edited by hand in rusty_tick).
fn placed(flow: &Workflow, card: Card) -> Card {
    if flow.column(&card.column).is_some() {
        return card;
    }
    Card {
        column: Column::BACKLOG,
        ..card
    }
}

fn waits_on_deps() -> BoardError {
    BoardError::Refused("card waits on cards that are not done".into())
}

/// Refuse a card a newer one replaces: its work would redo or undo the newer card's.
fn check_not_superseded(card: &Card) -> Result<(), BoardError> {
    if card.superseded_by.is_empty() {
        return Ok(());
    }
    Err(BoardError::Refused(
        "card is superseded by a newer card: close it, or re-scope it and clear superseded_by"
            .into(),
    ))
}

/// One inbox entry: the escalation, its reason in plain words, and its card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InboxItem {
    /// As BBP reports it.
    #[serde(flatten)]
    pub escalation: Escalation,
    /// The reason in plain words.
    pub label: &'static str,
    /// The card whose execution owns the BBP task.
    pub card: Option<InboxCard>,
}

/// A linked BBP task the host does not know, with the card that links it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnknownTask {
    /// The BBP task id.
    pub task: String,
    /// The card whose execution links it.
    pub card: Option<InboxCard>,
}

/// The board card an escalation belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InboxCard {
    /// Card id.
    pub id: Uuid,
    /// Card number.
    pub number: Option<u64>,
    /// Card title.
    pub title: String,
    /// Its project.
    pub project: String,
}

impl InboxCard {
    fn of(c: &Card) -> Self {
        Self {
            id: c.id,
            number: c.number,
            title: c.title.clone(),
            project: c.project.clone(),
        }
    }

    /// `#N "title"`, or the quoted title alone while the card has no number.
    fn label(&self) -> String {
        match self.number {
            Some(n) => format!("#{n} {:?}", self.title),
            None => format!("{:?}", self.title),
        }
    }
}

/// What an inbox action returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxAnswer {
    /// What it would write; nothing was.
    DryRun(DryRun),
    /// What happened.
    Outcome(Outcome),
    /// It could drop acted-on work: the Remediate card, written before BBP was asked.
    /// On a refusal at the first step this send wrote nothing, but another send of the
    /// same decision may have, so the card says to check BBP's log before closing it.
    Remediated {
        /// What happened.
        outcome: Outcome,
        /// The Backlog card to undo or reconcile the work.
        card: InboxCard,
    },
    /// An agent's decision on a relayed yes that the owner must confirm: it is recorded on the
    /// card and nothing was sent to BBP. The owner confirms by making the same call himself.
    Pending {
        /// The card the owner's words were recorded on.
        card: InboxCard,
    },
    /// The escalation is closed and a decision sent from here had filed this Remediate
    /// card for it: the answer to a retry, without sending anything to BBP again.
    Recorded {
        /// The Backlog card to undo or reconcile the work.
        card: InboxCard,
        /// What BBP's log says of the send: applied (noted), or unknown. The card is never closed from it.
        settled: Settled,
    },
}

/// What BBP's log says of a decision that dropped acted-on work, and so of its Remediate card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Settled {
    /// Applied at this rev: the card stays for the dropped work.
    Applied {
        /// The task revision just after BBP recorded the send.
        rev: u64,
    },
    /// Not known: the send may still land, or the host cannot say. The card stays.
    Unknown,
}

/// Namespace of the Remediate card ids (UUIDv5).
const REMEDIATION_NS: Uuid = Uuid::from_u128(0x6d69_6c6c_2d72_656d_6564_6961_7465_0595);

/// One exact inbox decision: the escalation, the rev it was read at, and the action.
/// Two decisions on one escalation (Choose A, Choose B) are two records.
struct Decision<'a> {
    escalation: &'a str,
    rev: u64,
    action: &'a Action,
}

impl Decision<'_> {
    fn key(&self, project: &str) -> Result<String, BoardError> {
        let action =
            serde_json::to_string(self.action).map_err(|e| BoardError::Storage(e.to_string()))?;
        Ok(format!(
            "{project}\n{}\n{}\n{action}",
            self.escalation, self.rev
        ))
    }

    /// The id of a Remediate card filed before BBP recorded decision ids: its send carried
    /// none, so BBP's log can say nothing of it. Every other card id is random, so a card
    /// at this id was written by [`Board::inbox_act`] for this decision.
    fn card_id(&self, project: &str) -> Result<Uuid, BoardError> {
        Ok(Uuid::new_v5(&REMEDIATION_NS, self.key(project)?.as_bytes()))
    }

    /// The id of this decision's Remediate card in `project`, and the decision id its send
    /// carries to BBP. A card at this id was written by a board that sends under it, so
    /// a log with no such id is positive proof the send was not applied.
    fn tracked_id(&self, project: &str) -> Result<Uuid, BoardError> {
        let key = format!("{}\ndecision-id", self.key(project)?);
        Ok(Uuid::new_v5(&REMEDIATION_NS, key.as_bytes()))
    }
}

fn inbox_error(e: InboxError) -> BoardError {
    match e {
        InboxError::Host(why) => BoardError::Storage(format!("bbp host: {why}")),
        other => BoardError::Refused(other.to_string()),
    }
}

/// The answerer label BBP records in the op id: 1 to 32 of `[A-Za-z0-9._-]`.
/// The owner's words an agent relays for a real inbox decision (#1872).
#[derive(Debug, Clone, Copy)]
pub struct Said<'a> {
    /// The readback and the owner's answer, verbatim.
    pub verbatim: &'a str,
    /// Where he said it: a message link or id.
    pub source: &'a str,
}

/// Longest `verbatim` of an inbox decision: the comment that records it must fit
/// [`crate::domain::MAX_COMMENT_BYTES`] with its frame.
const SAID_MAX: usize = 1_200;

/// `by` may take a real inbox decision only with `approve` and the owner's words.
fn check_said(by: &Actor, said: Option<&Said<'_>>) -> Result<(), BoardError> {
    if !by.caps.contains(&Capability::Approve) {
        return Err(BoardError::Refused(
            "acting on the inbox needs the owner's own signed-in credential, or `approve` with the owner's recorded words (verbatim and source); `inbox_read` only lists and dry-runs".into(),
        ));
    }
    let Some(said) = said else {
        return Err(BoardError::Invalid(
            "a decision on a relayed yes needs verbatim and source",
        ));
    };
    if said.verbatim.trim().is_empty() || said.source.trim().is_empty() {
        return Err(BoardError::Invalid("verbatim and source must not be blank"));
    }
    if said.verbatim.len() > SAID_MAX || said.source.len() > 400 {
        return Err(BoardError::Invalid(
            "verbatim is at most 1200 bytes and source at most 400",
        ));
    }
    Ok(())
}

/// The card comment that records a relayed decision, with the words it rests on.
fn filing(by: &Actor, id: &str, rev: u64, action: &Action, said: &Said<'_>) -> String {
    let what = serde_json::to_string(action).unwrap_or_default();
    let what: String = what.chars().take(300).collect();
    format!(
        "Inbox decision {what} on {id} at rev {rev} by {}: filed PENDING, nothing sent to BBP; the owner decides it himself. Words relayed as the owner's, not verified (source {}): {}",
        by.name, said.source, said.verbatim
    )
}

fn answerer(actor: &str) -> String {
    let label: String = actor
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    if label.is_empty() {
        "board".to_owned()
    } else {
        label
    }
}

/// Who may record work as shipped (add evidence): a holder of `Close`, `Merge` or `Triage`, or
/// of `Record` for GitHub pull request links only.
fn check_records_shipped(by: &Actor, links: &[String]) -> Result<(), BoardError> {
    const MAY: &[Capability] = &[
        Capability::Close,
        Capability::Record,
        Capability::Merge,
        Capability::Triage,
    ];
    if [Capability::Close, Capability::Merge, Capability::Triage]
        .iter()
        .any(|c| by.caps.contains(c))
    {
        return Ok(());
    }
    if !by.caps.contains(&Capability::Record) {
        return Err(BoardError::ForbiddenAny(MAY));
    }
    if links.iter().all(|l| is_pull_link(l.trim())) {
        return Ok(());
    }
    Err(BoardError::Invalid(
        "record adds only GitHub pull request links (https://github.com/<owner>/<repo>/pull/<n>)",
    ))
}

/// A card claim held by a registered agent (#1644).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeldClaim {
    /// The agent holding it.
    pub holder: String,
    /// The card.
    pub card: Uuid,
    /// Its board-wide number, once given one.
    pub number: Option<u64>,
    /// Its title.
    pub title: String,
}

/// A previewed claim an admin confirmed releasing: the card and who held it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimRef {
    /// The card.
    pub card: Uuid,
    /// The revoked agent that held it.
    pub holder: String,
}

/// What releasing a revoked agent's claims did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Released {
    /// The claims released, each with a handoff comment.
    pub released: Vec<HeldClaim>,
    /// The claims that could not be released.
    pub failed: Vec<FailedRelease>,
}

/// A claim of a revoked agent that could not be released, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedRelease {
    /// The claim, still held.
    #[serde(flatten)]
    pub claim: HeldClaim,
    /// Why it was not released.
    pub reason: String,
}
