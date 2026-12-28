//! Pure board domain: cards, columns, capabilities and the transition table.
//!
//! No I/O and no clock: callers pass `now_ms`. Every operation takes a card
//! by reference and returns the next card, so an illegal move is an `Err`,
//! never a half-applied mutation.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::external::ExternalRef;
use crate::logref::{self, LogRef};
use crate::workflow::{Kind, Transition, Workflow};

/// A board column's id: 1-32 of `a-z 0-9 _`, starting with a letter. It is what cards
/// store (rusty_tick's `board:<id>` tag), so it never changes; people see a column's
/// label ([`ColumnDef`](crate::workflow::ColumnDef)), which an admin may rename.
///
/// Which columns exist, their order and the moves between them are the board's
/// [`Workflow`]. Three ids are fixed because storage relies
/// on them without knowing the workflow: [`Column::BACKLOG`] (where new cards land, and
/// what a card with no or an unknown column reads as), [`Column::DONE`] (a closed task)
/// and [`Column::BLOCKED`].
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct Column(Cow<'static, str>);

impl Column {
    /// Where new cards land.
    pub const BACKLOG: Self = Self(Cow::Borrowed("backlog"));
    /// Shipped or closed. Terminal.
    pub const DONE: Self = Self(Cow::Borrowed("done"));
    /// Stuck; needs a human. Any open card may be moved here.
    pub const BLOCKED: Self = Self(Cow::Borrowed("blocked"));
    /// Parked outside active work. Optional: a workflow may have none.
    pub const PARKED: Self = Self(Cow::Borrowed("parked"));
    /// The default workflow's queue: approved, waiting for a builder.
    pub const READY: Self = Self(Cow::Borrowed("ready"));
    /// The default workflow's building column.
    pub const BUILDING: Self = Self(Cow::Borrowed("building"));
    /// The default workflow's verification column.
    pub const QA: Self = Self(Cow::Borrowed("qa"));
    /// The default workflow's review column.
    pub const REVIEW: Self = Self(Cow::Borrowed("review"));

    /// Longest id, in bytes.
    pub const MAX_LEN: usize = 32;

    /// The column `id`.
    ///
    /// # Errors
    /// If `id` is not 1-32 of `a-z 0-9 _` starting with a letter.
    pub fn new(id: &str) -> Result<Self, BoardError> {
        let ok = id.len() <= Self::MAX_LEN
            && id.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !ok {
            return Err(BoardError::Invalid(
                "a column id is 1-32 of a-z 0-9 _, starting with a letter",
            ));
        }
        Ok(Self(Cow::Owned(id.to_owned())))
    }

    /// The id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Column {
    type Error = BoardError;
    fn try_from(id: String) -> Result<Self, BoardError> {
        Self::new(&id)
    }
}

impl From<Column> for String {
    fn from(c: Column) -> Self {
        c.0.into_owned()
    }
}

impl fmt::Display for Column {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an actor is allowed to do. A role is a set of these; the board
/// enforces them, role definitions live elsewhere (orch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Approve work and unblock it.
    Triage,
    /// Implement.
    Build,
    /// Write requirements: pick up approved cards and plan them.
    Plan,
    /// Design: turn a card's requirements into an architecture.
    Architect,
    /// Plan tests, write them first, and verify built work. Was `qa`, which stored roles
    /// still say, so it still reads as this.
    #[serde(alias = "qa")]
    Test,
    /// Review code.
    Review,
    /// Merge a reviewed card to Done.
    Merge,
    /// Record as Done a card from Building or QA whose work already merged
    /// outside the board's flow (the PR was reviewed and merged on the forge).
    /// Also archives and restores Done cards.
    Close,
    /// `Close`, narrowed: record as Done a card whose work already merged, but only when the
    /// card carries a GitHub pull request link as evidence. Never archives or restores.
    Record,
    /// Add a project (never change or remove one).
    Project,
    /// Change the board's settings: agents and their credentials, repositories, projects, roles.
    Admin,
    /// Mint credentials for itself (`agent_enrol`): at most [`crate::identities::MAX_CHILDREN`],
    /// never wider than the minter's own role and projects, and never `enrol` or `admin`.
    Enrol,
    /// Cross a gate on the owner's stated approval (`card_approve`): the approver proxy's one
    /// capability (#447). A merge or an unblock is filed pending until an `Admin` holder
    /// confirms it.
    Approve,
    /// Read the Let Em Loose inbox (`inbox_list`, `lel_claims`, `lel_spend`, `inbox_act` with
    /// `dry_run`) and nothing more. A person grants it in Settings (#1872).
    InboxRead,
}

impl Capability {
    /// Every capability, in display order.
    pub const ALL: [Capability; 14] = [
        Capability::Triage,
        Capability::Plan,
        Capability::Architect,
        Capability::Build,
        Capability::Test,
        Capability::Review,
        Capability::Merge,
        Capability::Close,
        Capability::Record,
        Capability::Project,
        Capability::Admin,
        Capability::Enrol,
        Capability::Approve,
        Capability::InboxRead,
    ];

    /// What holding this lets a role do, for the settings view.
    pub fn about(self) -> &'static str {
        match self {
            Capability::Triage => {
                "Approve cards into Ready, set priority and project, and take over others' claims."
            }
            Capability::Build => "Claim Ready cards and build them, then pass them to QA.",
            Capability::Plan => "Take approved cards and write their requirements.",
            Capability::Architect => "Design cards whose requirements have passed review.",
            Capability::Test => "Plan and write tests first, then verify built work.",
            Capability::Review => "Send reviewed work back to Building.",
            Capability::Merge => "Move reviewed cards to Done.",
            Capability::Close => {
                "Move Building or QA cards whose PR already merged straight to Done, and archive or restore Done cards."
            }
            Capability::Record => {
                "Like Close for recording merged work, but only on a card with a GitHub pull request link as evidence. Cannot archive or restore."
            }
            Capability::Project => "Add a project (never change or remove one).",
            Capability::Admin => "Change these settings: agents, projects, roles, GitHub, apps.",
            Capability::Enrol => {
                "Mint credentials for its own workers: no wider than its own role and projects."
            }
            Capability::Approve => {
                "Cross a gate on the owner's stated approval (card_approve); merges and unblocks wait for the owner's confirmation."
            }
            Capability::InboxRead => {
                "Read the Let Em Loose inbox and preview a decision (dry run). Acting needs the owner's own sign-in, or approve with the owner's recorded words."
            }
        }
    }
}

/// Who is acting, and what they may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    /// Stable name, recorded in claims and history.
    pub name: String,
    /// Capabilities held.
    pub caps: BTreeSet<Capability>,
    /// Projects this actor may work in; `None` means all of them.
    #[serde(default)]
    pub projects: Option<BTreeSet<String>>,
    /// The model provider behind this actor (`anthropic`, `openai`, `local`, `human`, ...), from
    /// its credential. Separation of duties compares it (see [`crate::duties`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

impl Actor {
    /// Whether this actor may read or change cards of `project`.
    pub fn may_work_in(&self, project: &str) -> bool {
        self.projects.as_ref().is_none_or(|p| p.contains(project))
    }
}

/// The project a card belongs to unless one is named. It always exists.
pub const DEFAULT_PROJECT: &str = "default";

fn default_project() -> String {
    DEFAULT_PROJECT.to_owned()
}

/// Whether moves follow the workflow's transitions (the default), or are open: an admin's
/// temporary switch for when the table is in the way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MoveRules {
    /// The workflow's transitions, their capabilities and the claim rule apply.
    #[default]
    Enforced,
    /// Any column to any other, by any actor holding a capability. Done stays terminal and
    /// a gate still needs its capability and `Admin`.
    Open,
}

/// How long a Done card stays on the board's default views before it is shelved without
/// being archived (see [`Card::shelved`]), in days.
pub const DONE_WINDOW_DAYS: u32 = 14;

/// A half-open range of Unix milliseconds, `[from, to)`; either end may be open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Span {
    /// At or after, if set.
    pub from: Option<i64>,
    /// Before, if set.
    pub to: Option<i64>,
}

impl Span {
    /// Whether `ms` falls in the range.
    pub fn contains(&self, ms: i64) -> bool {
        self.from.is_none_or(|f| ms >= f) && self.to.is_none_or(|t| ms < t)
    }

    /// Whether either end is set.
    pub fn is_bounded(&self) -> bool {
        self.from.is_some() || self.to.is_some()
    }
}

/// Which cards a listing keeps by date: created, last changed, or moved column in a span.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dates {
    /// When the card was created.
    pub created: Span,
    /// When the card last changed.
    pub updated: Span,
    /// When the card changed column (entering the board counts).
    pub moved: Span,
}

/// Which cards a listing shows, by whether they are shelved (see [`Card::shelved`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shelf {
    /// Only cards on the default views: open cards, and Done cards neither archived nor
    /// past the window.
    #[default]
    Exclude,
    /// Every card.
    Include,
    /// Only shelved cards: the archive.
    Only,
}

impl Shelf {
    /// Whether a card shelved (`shelved`) or not belongs in this view.
    pub fn keeps(self, shelved: bool) -> bool {
        match self {
            Shelf::Exclude => !shelved,
            Shelf::Include => true,
            Shelf::Only => shelved,
        }
    }
}

/// The id of the card imported from forge issue `issue`: derived from the number,
/// so an import interrupted between two writes (a store that cannot commit a card
/// and its link together) is finished, not repeated, by the next run.
///
/// The id depends on the number only, not on the repository. A board pointed at a
/// second repository treats that repository's issue `n` as already imported when
/// it has imported `n` from the first, and skips it; give such a repository its
/// own board.
pub fn import_id(issue: u64) -> Uuid {
    const NAMESPACE: Uuid = Uuid::from_u128(0x6d69_6c6c_2d62_6f61_7264_2d69_7373_7565);
    Uuid::new_v5(&NAMESPACE, &issue.to_be_bytes())
}

/// The priorities a card may have, on rusty_tick's scale: none, low, medium, high.
pub const PRIORITIES: [u8; 4] = [0, 1, 3, 5];

/// Most cards one card may wait on; also the most in each of its other link lists.
pub const MAX_DEPS: usize = 32;

/// What an edit changes; each field left as it is when `None`.
#[derive(Debug, Clone, Default)]
pub struct Edit<'a> {
    /// New title.
    pub title: Option<&'a str>,
    /// New description.
    pub body: Option<&'a str>,
    /// New labels (replaces all).
    pub tags: Option<Vec<String>>,
    /// New prompt; `""` clears it.
    pub prompt: Option<&'a str>,
    /// New acceptance criteria; `""` clears them. At most [`MAX_ACCEPTANCE_BYTES`].
    pub acceptance: Option<&'a str>,
    /// New scope (out of scope included); `""` clears it. At most [`MAX_SCOPE_BYTES`].
    pub scope: Option<&'a str>,
    /// New reason the card exists; `""` clears it. At most [`MAX_WHY_BYTES`].
    pub why: Option<&'a str>,
    /// New one-paragraph summary; `""` clears it. At most [`MAX_SUMMARY_BYTES`].
    pub summary: Option<&'a str>,
    /// New one-line state; `""` clears it. See [`check_state`].
    pub state: Option<&'a str>,
    /// New log refs (replaces all; `[]` clears them). See [`logref::parse_all`].
    pub log_refs: Option<Vec<String>>,
}

/// The longest `acceptance`, `scope`, `why` and `summary`, in bytes (#1568).
pub const MAX_ACCEPTANCE_BYTES: usize = 1200;
/// See [`MAX_ACCEPTANCE_BYTES`].
pub const MAX_SCOPE_BYTES: usize = 800;
/// See [`MAX_ACCEPTANCE_BYTES`].
pub const MAX_WHY_BYTES: usize = 600;
/// See [`MAX_ACCEPTANCE_BYTES`].
pub const MAX_SUMMARY_BYTES: usize = 320;

/// The longest prompt, in bytes (8 KiB; it was 32 KiB, lean cards #1435). A write that
/// leaves a longer existing prompt as it is is never refused ([`Card::with_prompt`]).
pub const MAX_PROMPT_BYTES: usize = 8 * 1024;
/// The longest title, in characters (#1435).
pub const MAX_TITLE_CHARS: usize = 200;
/// The longest body, in bytes (#1435).
pub const MAX_BODY_BYTES: usize = 8 * 1024;
/// The longest comment, in bytes (#1435).
pub const MAX_COMMENT_BYTES: usize = 2 * 1024;
/// The longest `state` line, in bytes (#1435).
pub const MAX_STATE_BYTES: usize = 200;

/// A write refused for being over a content budget: names the field, the limit and the size
/// sent, and says where the detail belongs.
fn over_budget(field: &str, limit: usize, sent: usize, unit: &str) -> BoardError {
    BoardError::Refused(format!(
        "{field} is {sent} {unit}, over the {limit} {unit} limit; move the detail to remind-me, \
         the repo or GitHub and link it"
    ))
}

/// Check a `state` line: at most [`MAX_STATE_BYTES`], one line.
///
/// # Errors
/// [`BoardError::Refused`] over the limit, [`BoardError::Invalid`] with a line break.
pub fn check_state(state: &str) -> Result<(), BoardError> {
    if state.contains(['\n', '\r']) {
        return Err(BoardError::Invalid("state is one line: no line break"));
    }
    if state.len() > MAX_STATE_BYTES {
        return Err(over_budget("state", MAX_STATE_BYTES, state.len(), "bytes"));
    }
    Ok(())
}

/// A planning change (`card_plan`): each `None` field is left as it is, and a list replaces
/// the card's current one (an empty list clears it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// One of [`PRIORITIES`].
    pub priority: Option<u8>,
    /// Cards that must be Done before this one is taken.
    pub deps: Option<Vec<Uuid>>,
    /// Newer cards that replace this one.
    pub superseded_by: Option<Vec<Uuid>>,
    /// Cards worth reading alongside this one.
    pub related: Option<Vec<Uuid>>,
    /// The card this one is a derived piece of: `Some(None)` clears it.
    pub parent: Option<Option<Uuid>>,
    /// The milestone this card counts towards: `Some(None)` clears it.
    pub milestone: Option<Option<Uuid>>,
    /// When the card should be done, Unix ms: `Some(None)` clears it.
    pub target_ms: Option<Option<i64>>,
}

impl Plan {
    /// Whether the plan changes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Every card the plan links to, its new parent included.
    pub fn linked(&self) -> impl Iterator<Item = &Uuid> {
        [&self.deps, &self.superseded_by, &self.related]
            .into_iter()
            .flatten()
            .flatten()
            .chain(self.parent.iter().flatten())
    }
}

/// Whether `tag` is one the board keeps for itself in rusty_tick (ADR-0012):
/// `agent` puts a task on the board, `board:<column>`, `claim:<actor>` and
/// `number:<n>` carry its state. Tags match case-insensitively there, so here too.
pub fn reserved_tag(tag: &str) -> bool {
    let tag = tag.trim().to_lowercase();
    tag == "agent"
        || tag.starts_with("board:")
        || tag.starts_with("claim:")
        || tag.starts_with("number:")
        || tag.starts_with("archived:")
        || tag.starts_with("restored:")
        || tag.starts_with("closed:")
}

/// The tags that say a card waits on Nano. A card that closes no longer waits, so it loses them
/// (design note `waiting-on-nano-design.md`, rule 6).
const WAIT_TAGS: [&str; 2] = ["needs-nano", "needs-hands-on"];

fn without_wait_tags(tags: &[String]) -> Vec<String> {
    tags.iter()
        .filter(|t| !WAIT_TAGS.contains(&t.as_str()))
        .cloned()
        .collect()
}

fn check_tags(tags: &[String]) -> Result<(), BoardError> {
    if tags.iter().any(|t| reserved_tag(t)) {
        return Err(BoardError::Invalid(
            "tags `agent`, `board:…`, `claim:…`, `number:…`, `archived:…`, `restored:…` and `closed:…` are the board's own",
        ));
    }
    Ok(())
}

/// A stable 64-bit hash (FNV-1a) of a title and body, for comparing text across
/// sync runs. Stable by construction: it is stored on cards. Insensitive to what
/// forges change in passing: surrounding whitespace and `\r\n` line endings.
pub fn text_hash(title: &str, body: &str) -> u64 {
    let body = body.replace("\r\n", "\n");
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in title
        .trim()
        .bytes()
        .chain([0xff])
        .chain(body.trim_end().bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// What a comment is for (#1436). Old comments, and any written without a kind, are notes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentKind {
    /// A plain status note.
    #[default]
    Note,
    /// Who holds the work.
    Claim,
    /// Done, next, and where the details are: three short lines.
    Handoff,
    /// Something stops the work; open until a comment `resolves` it.
    Blocker,
    /// A question for someone; open until a comment `resolves` it.
    Question,
    /// A choice made, and why.
    Decision,
}

impl CommentKind {
    /// Parse the `kind` argument of `card_comment`.
    ///
    /// # Errors
    /// An unknown kind, naming the valid ones.
    pub fn parse(s: &str) -> Result<Self, BoardError> {
        match s {
            "note" => Ok(Self::Note),
            "claim" => Ok(Self::Claim),
            "handoff" => Ok(Self::Handoff),
            "blocker" => Ok(Self::Blocker),
            "question" => Ok(Self::Question),
            "decision" => Ok(Self::Decision),
            _ => Err(BoardError::Invalid(
                "kind is one of note, claim, handoff, blocker, question, decision",
            )),
        }
    }

    /// A blocker or a question: the kinds that stay open until resolved.
    #[must_use]
    pub fn is_open_kind(self) -> bool {
        matches!(self, Self::Blocker | Self::Question)
    }

    fn is_note(&self) -> bool {
        *self == Self::Note
    }
}

/// A note on a card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// Author.
    pub by: String,
    /// Unix milliseconds.
    pub at_ms: i64,
    /// Text.
    pub text: String,
    /// What the comment is for; absent (a note) on every comment written before #1436.
    #[serde(default, skip_serializing_if = "CommentKind::is_note")]
    pub kind: CommentKind,
    /// Assigned on write, so a later comment can `resolves` it; absent on older comments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    /// The blocker or question this comment resolves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolves: Option<Uuid>,
}

/// A comment to add: [`Card::comment_with`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NewComment<'a> {
    /// Text, at most [`MAX_COMMENT_BYTES`].
    pub text: &'a str,
    /// New `state` line, as on [`Edit`].
    pub state: Option<&'a str>,
    /// What the comment is for.
    pub kind: CommentKind,
    /// An open blocker or question on this card that this comment resolves.
    pub resolves: Option<Uuid>,
}

/// Most lines, and bytes, of a handoff comment.
pub const MAX_HANDOFF_LINES: usize = 3;
/// See [`MAX_HANDOFF_LINES`].
pub const MAX_HANDOFF_BYTES: usize = 400;
/// Newest comments the recent read keeps (#1436).
pub const RECENT_COMMENTS: usize = 5;

/// A handoff is three short lines: done, next, where the details are.
fn check_handoff(text: &str) -> Result<(), BoardError> {
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
    if lines > MAX_HANDOFF_LINES || text.len() > MAX_HANDOFF_BYTES {
        return Err(BoardError::Refused(format!(
            "a handoff is at most {MAX_HANDOFF_LINES} non-empty lines and {MAX_HANDOFF_BYTES} bytes \
             (got {lines} lines, {} bytes): line 1 what is done, line 2 what is next, \
             line 3 where the details are",
            text.len()
        )));
    }
    Ok(())
}

/// Most evidence links a card keeps.
pub const MAX_EVIDENCE: usize = 8;
/// Longest evidence link, in bytes.
pub const MAX_EVIDENCE_BYTES: usize = 512;

/// Whether `link` is a plausible evidence link: `http://` or `https://` (any case) and a host,
/// printable ASCII only (no spaces, control or invisible format characters; a non-ASCII
/// address is given percent-encoded), at most [`MAX_EVIDENCE_BYTES`].
pub(crate) fn evidence_link_ok(link: &str) -> bool {
    if link.len() > MAX_EVIDENCE_BYTES || !link.bytes().all(|b| b.is_ascii_graphic()) {
        return false;
    }
    let Some((scheme, rest)) = link.split_once("://") else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default();
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && !host.is_empty()
        && !host.starts_with(':')
}

/// Whether `link` names a GitHub pull request: `https://github.com/<owner>/<repo>/pull/<n>`,
/// with `<n>` a positive number without leading zeros, optionally followed by one of `/files`,
/// `/commits` or `/checks`, then a query or fragment. Anything else after the number, or a `.`
/// or `..` segment, is refused, so the link cannot be walked to another page. A shape check
/// only; it does not ask GitHub whether the pull request merged.
pub fn is_pull_link(link: &str) -> bool {
    let Some(rest) = link.strip_prefix("https://github.com/") else {
        return false;
    };
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let plain = |s: &str| {
        s != "."
            && s != ".."
            && !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    let number =
        |n: &str| !n.starts_with('0') && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let mut seg = path.split('/');
    let head = (seg.next(), seg.next(), seg.next(), seg.next());
    let tail = seg.next();
    let more = seg.next().is_some();
    matches!(
        head,
        (Some(owner), Some(repo), Some("pull"), Some(n))
            if plain(owner) && plain(repo) && number(n)
    ) && !more
        && matches!(tail, None | Some("files" | "commits" | "checks"))
}

/// Where a project stands. Absent means [`ProjectStatus::Active`].
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    /// Committed work: on the default views, takes new cards, hands out work.
    #[default]
    Active,
    /// On hold: off the default views, refuses new cards, hands out no work.
    Paused,
    /// A labelled experiment: takes new cards and hands out work, but is off the default views.
    Experiment,
    /// Finished with: off the default views, refuses new cards, hands out no work.
    Archived,
}

impl ProjectStatus {
    /// Every status, in display order.
    pub const ALL: [ProjectStatus; 4] = [
        ProjectStatus::Active,
        ProjectStatus::Paused,
        ProjectStatus::Experiment,
        ProjectStatus::Archived,
    ];

    /// The stored name (`active`, `paused`, `experiment`, `archived`).
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectStatus::Active => "active",
            ProjectStatus::Paused => "paused",
            ProjectStatus::Experiment => "experiment",
            ProjectStatus::Archived => "archived",
        }
    }

    /// Whether `card_add` (and moving a card in) may put cards in such a project, and
    /// `card_take` may hand its cards out.
    pub fn accepts_cards(self) -> bool {
        matches!(self, ProjectStatus::Active | ProjectStatus::Experiment)
    }
}

/// Why unstarted work was closed without shipping it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CloseReason {
    /// Decided against.
    WontDo,
    /// Another card covers the same work.
    Duplicate,
    /// A newer card or a decision replaces it.
    Superseded,
}

impl CloseReason {
    /// Every reason, in display order.
    pub const ALL: [CloseReason; 3] = [
        CloseReason::WontDo,
        CloseReason::Duplicate,
        CloseReason::Superseded,
    ];

    /// The stored name (`wont_do`, `duplicate`, `superseded`).
    pub fn as_str(self) -> &'static str {
        match self {
            CloseReason::WontDo => "wont_do",
            CloseReason::Duplicate => "duplicate",
            CloseReason::Superseded => "superseded",
        }
    }

    /// The reason stored as `name`, if it is one.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == name)
    }
}

/// How a Done card was closed without shipping: dropped work. A shipped card has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Closure {
    /// Why.
    pub reason: CloseReason,
    /// When, Unix ms.
    pub at_ms: i64,
}

/// How the merge watch closed a Done card: the typed record `card_unclose` relies on. Only the
/// board writes it ([`Card::closed_by_merge`]); it is cleared when the close is undone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeClose {
    /// The column the card was in.
    pub was: Column,
    /// When, Unix ms.
    pub at_ms: i64,
    /// The pull request whose merge closed it.
    pub pr: String,
}

/// One card. `rev` increases on every change and is the store's CAS token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// Identity.
    pub id: Uuid,
    /// Short board-wide number people use, shown as `#n`. The board assigns it in creation
    /// order; `None` until then (a card made directly in rusty_tick, before the board numbers it).
    #[serde(default)]
    pub number: Option<u64>,
    /// Optimistic-concurrency revision; `0` for a new card.
    pub rev: u64,
    /// Short title.
    pub title: String,
    /// Longer description (markdown).
    pub body: String,
    /// Instructions for whoever takes the card, kept apart from the description so they can be
    /// read or copied whole. Empty when there are none.
    #[serde(default)]
    pub prompt: String,
    /// What makes the card done, kept apart from the description. Empty when unset.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub acceptance: String,
    /// What the card covers and leaves out. Empty when unset.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope: String,
    /// Why the card exists. Empty when unset.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// One short paragraph for a card face. Empty when unset.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// Where the work stands now, in the last writer's words: one line, at most
    /// [`MAX_STATE_BYTES`]. Changes as work moves; `summary` rarely does. Empty when unset.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    /// Current column.
    pub column: Column,
    /// Who holds the work, if anyone.
    pub claim: Option<String>,
    /// Free-form labels.
    pub tags: Vec<String>,
    /// The project (application) this card belongs to; see `projects`.
    #[serde(default = "default_project")]
    pub project: String,
    /// The repository its work is in, when its project spans several and the card is not in
    /// the project's `default_repo`; always one of the project's repositories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// Discussion, oldest first.
    pub comments: Vec<Comment>,
    /// Higher is taken first within a queue; one of [`PRIORITIES`].
    #[serde(default)]
    pub priority: u8,
    /// Cards that must be Done before this one is taken.
    #[serde(default)]
    pub deps: Vec<Uuid>,
    /// Newer cards that replace this one. While any is set, `take` never hands the card out:
    /// close it, or re-scope it and clear the link.
    #[serde(default)]
    pub superseded_by: Vec<Uuid>,
    /// Cards worth reading alongside this one. Informational: nothing waits on them.
    #[serde(default)]
    pub related: Vec<Uuid>,
    /// The card this one was split from (a decomposition link, not a dependency): at most one,
    /// and never a cycle. Its progress rolls up there; see [`crate::trace`].
    #[serde(default)]
    pub parent: Option<Uuid>,
    /// The milestone this card counts towards (see [`crate::milestones`]), in the card's project
    /// when linked. Separate from `parent`: a card may have both.
    #[serde(default)]
    pub milestone: Option<Uuid>,
    /// Manual order within a queue, lower first, after priority. Set by the store
    /// (rusty_tick's drag order); `0` elsewhere.
    #[serde(default)]
    pub sort_order: i64,
    /// Linked forge issue number, if synced.
    #[serde(default)]
    pub issue: Option<u64>,
    /// [`text_hash`] of the title and body as of the last sync with the linked
    /// issue: the common ancestor that says which side changed the text since.
    #[serde(default)]
    pub synced_text: Option<u64>,
    /// The single recoverable Orch execution this card owns, when factory hosting is enabled.
    /// It is data rather than a provider handle: providers, sessions and processes can change.
    #[serde(default)]
    pub execution: Option<ExecutionLink>,
    /// Execution outside Orch that worked on this card, and its last observed state
    /// (ADR-0006). Observation only: nothing on the board decides anything from it.
    #[serde(default)]
    pub external_refs: Vec<ExternalRef>,
    /// Decisions and questions in remind-me's global log this card points at (#1711). Only
    /// the pointer is stored; the text and status are looked up when the card is read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log_refs: Vec<LogRef>,
    /// Creation time, Unix ms.
    pub created_ms: i64,
    /// Last change, Unix ms.
    pub updated_ms: i64,
    /// When the card was completed (reached Done as shipped work), Unix ms. `None` while open,
    /// and for work closed without shipping (rusty_tick's won't-do).
    #[serde(default)]
    pub done_ms: Option<i64>,
    /// Set when the card was closed without shipping ([`Card::close`]): it is Done, has no
    /// `done_ms`, and counts as dropped, never shipped. `None` for open and shipped cards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closure>,
    /// Set when the merge watch closed the card ([`Card::closed_by_merge`]): which column it was
    /// in. Set only by the board; `card_unclose` needs it. Kept by the SQLite store (the card's JSON); rusty_tick keeps none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<MergeClose>,
    /// Pull requests whose merge close was undone ([`Card::unclosed`]), so the same marker does
    /// not close the card again. Set only by the board from the typed [`MergeClose`], never
    /// from comment text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unclosed_prs: Vec<String>,
    /// Links showing the work shipped: a merged PR, or any page that shows it ([`Card::add_evidence`]).
    /// A Done card counts as shipped only with one; without, it reports as a prototype.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    /// When the card was archived, Unix ms: a Done card set aside from the board's default
    /// views. It is still Done, so roadmap, metrics and dependencies count it as before.
    #[serde(default)]
    pub archived_ms: Option<i64>,
    /// When the card was last put back from the archive, Unix ms. The Done window counts from
    /// it rather than from `done_ms`, so a restored card stays on the board while its ship time,
    /// and with it the roadmap and metrics, is left as it was.
    #[serde(default)]
    pub restored_ms: Option<i64>,
    /// When the card should be done, Unix ms, if planned: what the roadmap draws ahead of today.
    #[serde(default)]
    pub target_ms: Option<i64>,
    /// Who authored, reviewed and approved it (#447, [`crate::duties`]). Set only by the board.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duties: Vec<crate::duties::Duty>,
    /// Fixture-only P1A declaration and immutable history; absent on legacy cards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_source: Option<crate::pr_source::Source>,
}

/// How much of each card a listing returns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum View {
    /// The whole card: body, prompt, links and comments.
    Full,
    /// [`CardSummary`]: what a board or queue view needs, without body, prompt, links or
    /// comments. The default (S7): a full listing is asked for, never the accident of
    /// leaving `view` out.
    #[default]
    Summary,
}

/// A card without its body, prompt, links or comments: `board_list` with `view: summary`.
/// Every field comes from the card's rusty_tick task, so a listing of summaries never reads
/// board documents or comments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardSummary {
    /// The card's id.
    pub id: Uuid,
    /// Its board-wide number, once given one.
    pub number: Option<u64>,
    /// Its revision.
    pub rev: u64,
    /// Short title.
    pub title: String,
    /// Its project.
    pub project: String,
    /// Its column.
    pub column: Column,
    /// Priority: 0 none, 1 low, 3 medium, 5 high.
    pub priority: u8,
    /// Who holds it, if anyone.
    pub claim: Option<String>,
    /// Labels.
    pub tags: Vec<String>,
    /// Where the work stands; left out when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state: String,
    /// Creation time, Unix ms.
    pub created_ms: i64,
    /// Last change, Unix ms.
    pub updated_ms: i64,
    /// When it shipped, Unix ms.
    pub done_ms: Option<i64>,
    /// Why it was closed without shipping; left out unless it was, so summaries stay small.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<CloseReason>,
    /// When it was archived, Unix ms.
    pub archived_ms: Option<i64>,
    /// The decisions and questions it points at (#1711); left out when none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log_refs: Vec<LogRef>,
    /// An open, blocking question it points at, as last seen: read from the lookup cache,
    /// never from the log, so a listing never waits on remind-me. Left out unless true.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub log_blocked: bool,
}

impl From<&Card> for CardSummary {
    fn from(c: &Card) -> Self {
        Self {
            id: c.id,
            number: c.number,
            rev: c.rev,
            title: c.title.clone(),
            project: c.project.clone(),
            column: c.column.clone(),
            priority: c.priority,
            claim: c.claim.clone(),
            tags: c.tags.clone(),
            state: c.state.clone(),
            created_ms: c.created_ms,
            updated_ms: c.updated_ms,
            done_ms: c.done_ms,
            closed: c.closed.map(|x| x.reason),
            archived_ms: c.archived_ms,
            log_refs: c.log_refs.clone(),
            log_blocked: false,
        }
    }
}

/// Stable cross-component ids for the one logical execution a card may own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionLink {
    /// Logical execution id, stable through task-host recovery.
    pub execution: String,
    /// Orch goal id.
    pub goal: String,
    /// BBP task id.
    pub bbp_task: String,
    /// Task-host attempt id.
    pub attempt: String,
    /// Provider-neutral configured assignment id.
    pub assignment: String,
    /// Assignment generation that must accompany host commands.
    pub generation: u64,
}

impl ExecutionLink {
    /// Every id is required and generations start at 1.
    fn validate(&self) -> Result<(), BoardError> {
        let ids = [
            &self.execution,
            &self.goal,
            &self.bbp_task,
            &self.attempt,
            &self.assignment,
        ];
        if ids.iter().any(|value| value.is_empty()) || self.generation == 0 {
            return Err(BoardError::Invalid("execution link is incomplete"));
        }
        Ok(())
    }

    /// Whether `other` names the same logical execution, whatever its generation.
    fn same_execution(&self, other: &Self) -> bool {
        self.execution == other.execution
            && self.goal == other.goal
            && self.bbp_task == other.bbp_task
            && self.attempt == other.attempt
            && self.assignment == other.assignment
    }
}

/// Why an operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardError {
    /// No card with this id.
    NotFound(Uuid),
    /// Done cards do not move.
    Terminal,
    /// The table has no such transition.
    NoSuchMove {
        /// Source.
        from: Column,
        /// Destination.
        to: Column,
    },
    /// The actor lacks the capability for this move.
    Forbidden(Capability),
    /// The actor holds none of these capabilities, any one of which would do.
    ForbiddenAny(&'static [Capability]),
    /// Someone else holds the claim.
    Claimed(String),
    /// Claim needed to move out of a working column.
    NotClaimant,
    /// Another writer changed the card first; reload and retry.
    Conflict,
    /// A move carried `if_rev`, but the card is no longer at that revision: it changed after
    /// the mover saw it. Nothing was written.
    StaleRev {
        /// The revision the mover saw.
        expected: u64,
        /// The card's revision now.
        actual: u64,
    },
    /// A change stored in two steps kept only its first: the task's fields (title, body,
    /// tags, priority) are saved at revision `rev`, the card's prompt and links are not.
    /// Read the card and apply the rest on `rev`.
    PartlySaved {
        /// The card's revision after the step that was saved.
        rev: u64,
        /// Why the second step failed.
        why: String,
    },
    /// Input rejected at the boundary.
    Invalid(&'static str),
    /// Input rejected at the boundary, with a reason that names the offending value.
    InvalidOwned(String),
    /// The card belongs to a project this actor may not work in.
    OutOfScope(String),
    /// A settings change was refused, with the reason (it would lock everyone out, drop a
    /// project that still has cards, and so on).
    Refused(String),
    /// The backing store failed.
    Storage(String),
}

impl fmt::Display for BoardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "no card {id}"),
            Self::Terminal => write!(f, "done cards cannot move"),
            Self::NoSuchMove { from, to } => write!(f, "no move {from} -> {to}"),
            Self::Forbidden(c) => write!(f, "requires capability {c:?}"),
            Self::ForbiddenAny(cs) => write!(f, "requires one of the capabilities {cs:?}"),
            Self::Claimed(by) => write!(f, "claimed by {by}"),
            Self::NotClaimant => write!(f, "only the claim holder may move this card"),
            Self::Conflict => write!(f, "card changed concurrently; retry"),
            Self::StaleRev { expected, actual } => write!(
                f,
                "card is at rev {actual}, not the rev {expected} you saw (if_rev); \
                 read the card again and confirm"
            ),
            Self::PartlySaved { rev, why } => write!(
                f,
                "only part of this change was saved: title, body, tags and priority are at rev \
                 {rev}, but the prompt and links are not ({why}); read the card and save again"
            ),
            Self::Invalid(why) => write!(f, "invalid input: {why}"),
            Self::InvalidOwned(why) => write!(f, "invalid input: {why}"),
            Self::OutOfScope(p) => write!(f, "project {p:?} is outside your scope"),
            Self::Refused(why) => f.write_str(why),
            Self::Storage(why) => write!(f, "storage error: {why}"),
        }
    }
}

impl std::error::Error for BoardError {}

/// The board's own writer for a close on a merged pull request (the merge watch): no caller
/// may act under this name.
pub const MERGE_WATCH: &str = "merge-watch";

/// How the comment of a close on merge begins.
const MERGED_PREFIX: &str = "Closed by merge:";

/// How the comment that undoes such a close begins.
const UNCLOSED_PREFIX: &str = "Unclosed:";

/// What happened to a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Card created.
    Created,
    /// Card moved column.
    Moved,
    /// Taken exclusively and conditionally (`card_take` with `if_rev`): the receipt
    /// `card_untake` needs. Only that take writes it.
    Acquired,
    /// Claim taken.
    Claimed,
    /// Claim dropped.
    Released,
    /// Title, body, tags, prompt or evidence edited.
    Edited,
    /// Comment added.
    Commented,
    /// Linked to a forge issue.
    Linked,
    /// A Done card set aside from the default views.
    Archived,
    /// An archived card put back.
    Restored,
    /// Title/body brought in line with the linked issue.
    Synced,
    /// A factory execution was initiated or adopted.
    ExecutionLinked,
    /// A factory execution moved to a replacement assignment generation.
    ExecutionRecovered,
    /// Execution outside Orch was observed (ADR-0006).
    ExecutionObserved,
    /// Moved to another project.
    Assigned,
    /// Given its board-wide number.
    Numbered,
    /// Closed without shipping ([`Card::close`]).
    Closed,
    /// Reviewed with `card_review` (#447).
    Reviewed,
    /// A gate approval filed or confirmed with `card_approve`, without a move (#447).
    Approved,
    /// An owner's `card_approve` found the gate's filings made on text edited since: they
    /// expired, nothing was approved and the card stayed (#447).
    ApprovalExpired,
}

/// One entry in the append-only log. `id` is a UUIDv7 assigned by the store
/// *inside* the commit, so ids sort in commit order and double as a polling
/// cursor: a reader that has seen id N has seen every event committed before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Commit-ordered identity and cursor; nil until the store commits it.
    pub id: Uuid,
    /// Card concerned.
    pub card: Uuid,
    /// Who did it.
    pub actor: String,
    /// What happened.
    pub kind: EventKind,
    /// Card revision after the change.
    pub rev: u64,
    /// Column after the change.
    pub column: Column,
    /// Unix milliseconds.
    pub at_ms: i64,
    /// For [`EventKind::Acquired`]: the column the card was taken from. Absent on every
    /// other event and on logs written before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Column>,
}

/// The id for the next event: a fresh UUIDv7, forced above `last` so ids are
/// strictly increasing even if the clock stalls or steps back.
pub fn next_event_id(last: Option<Uuid>) -> Uuid {
    let now = Uuid::now_v7();
    match last {
        Some(prev) if now <= prev => Uuid::from_u128(prev.as_u128().wrapping_add(1)),
        _ => now,
    }
}

impl Event {
    /// The event describing `card` just after `kind` happened. Its id is
    /// assigned by the store at commit.
    pub fn of(card: &Card, kind: EventKind, actor: &str) -> Self {
        Self {
            id: Uuid::nil(),
            card: card.id,
            actor: actor.to_owned(),
            kind,
            rev: card.rev,
            column: card.column.clone(),
            at_ms: card.updated_ms,
            from: None,
        }
    }
}

/// Whether `by` may make one of the transitions `ts` (alternatives for the same move).
/// If none, the first one's reason.
fn check_any(ts: &[&Transition], by: &Actor) -> Result<(), BoardError> {
    let mut first = None;
    for t in ts {
        match check_transition(t, by) {
            Ok(()) => return Ok(()),
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    first.map_or(Ok(()), Err)
}

/// Whether `by` may make transition `t`: its capability, and `Admin` too for a gate.
fn check_transition(t: &Transition, by: &Actor) -> Result<(), BoardError> {
    if !by.caps.contains(&t.cap) {
        return Err(BoardError::Forbidden(t.cap));
    }
    if t.gate && !by.caps.contains(&Capability::Admin) {
        return Err(BoardError::Forbidden(Capability::Admin));
    }
    Ok(())
}

fn check_title(title: &str) -> Result<(), BoardError> {
    let chars = title.chars().count();
    if chars > MAX_TITLE_CHARS {
        return Err(over_budget("title", MAX_TITLE_CHARS, chars, "characters"));
    }
    Ok(())
}

fn check_body(body: &str) -> Result<(), BoardError> {
    if body.len() > MAX_BODY_BYTES {
        return Err(over_budget("body", MAX_BODY_BYTES, body.len(), "bytes"));
    }
    Ok(())
}

impl Card {
    /// A new Backlog card.
    ///
    /// # Errors
    /// If `title` is blank or a tag is reserved ([`reserved_tag`]).
    pub fn new(
        title: &str,
        body: &str,
        tags: Vec<String>,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(BoardError::Invalid("title is empty"));
        }
        check_tags(&tags)?;
        check_title(title)?;
        check_body(body)?;
        Ok(Self {
            id: Uuid::new_v4(),
            number: None,
            rev: 0,
            title: title.to_owned(),
            body: body.to_owned(),
            prompt: String::new(),
            acceptance: String::new(),
            scope: String::new(),
            why: String::new(),
            summary: String::new(),
            state: String::new(),
            column: Column::BACKLOG,
            claim: None,
            tags,
            project: default_project(),
            repo: None,
            comments: Vec::new(),
            priority: 0,
            deps: Vec::new(),
            superseded_by: Vec::new(),
            related: Vec::new(),
            parent: None,
            milestone: None,
            sort_order: 0,
            issue: None,
            synced_text: None,
            execution: None,
            external_refs: Vec::new(),
            log_refs: Vec::new(),
            created_ms: now_ms,
            updated_ms: now_ms,
            done_ms: None,
            closed: None,
            merged: None,
            unclosed_prs: Vec::new(),
            evidence: Vec::new(),
            archived_ms: None,
            restored_ms: None,
            target_ms: None,
            duties: Vec::new(),
            pr_source: None,
        })
    }

    /// The card given its board-wide `number`, or unchanged if it has one already: a number
    /// never changes. Not a change people make, so `updated_ms` stays.
    #[must_use]
    pub fn numbered(&self, number: u64) -> Self {
        if self.number.is_some() {
            return self.clone();
        }
        Self {
            number: Some(number),
            rev: self.rev + 1,
            ..self.clone()
        }
    }

    pub(crate) fn next(&self, now_ms: i64) -> Self {
        Self {
            rev: self.rev + 1,
            updated_ms: now_ms,
            ..self.clone()
        }
    }

    /// Re-file the card under column `to` when the workflow's columns change (a retag, not a
    /// move): no transition, rule or claim check, and the claim is kept, since the work is the
    /// same work in a renamed stage. Callers keep Done and Blocked out of it, as
    /// [`crate::retag::parse_map`] does.
    pub fn retag(&self, to: &Column, now_ms: i64) -> Self {
        Self {
            column: to.clone(),
            ..self.next(now_ms)
        }
    }

    /// Move the card to `project` (and `repo` of it, if it spans several), dropping any claim
    /// (the claimant may not be in scope there). Only the project and repository change: the
    /// column stays, so a Done card is re-filed, never reopened.
    pub fn assign(&self, project: &str, repo: Option<&str>, now_ms: i64) -> Self {
        Self {
            project: project.to_owned(),
            repo: repo.map(str::to_owned),
            claim: None,
            ..self.next(now_ms)
        }
    }

    /// Take the claim.
    ///
    /// # Errors
    /// If another actor already holds it.
    pub fn claim(&self, by: &Actor, now_ms: i64) -> Result<Self, BoardError> {
        match &self.claim {
            Some(holder) if *holder != by.name => Err(BoardError::Claimed(holder.clone())),
            _ => Ok(Self {
                claim: Some(by.name.clone()),
                ..self.next(now_ms)
            }),
        }
    }

    /// Drop the claim; only its holder may, or anyone holding `Triage`
    /// (a person taking a card back from a stuck or runaway agent).
    ///
    /// # Errors
    /// If someone else holds it.
    pub fn release(&self, by: &Actor, now_ms: i64) -> Result<Self, BoardError> {
        match &self.claim {
            Some(holder) if *holder != by.name && !by.caps.contains(&Capability::Triage) => {
                Err(BoardError::Claimed(holder.clone()))
            }
            _ => Ok(Self {
                claim: None,
                ..self.next(now_ms)
            }),
        }
    }

    /// Drop the claim of `holder`, a registered agent `by` revoked, with a handoff comment
    /// saying why; the card unchanged if `holder` no longer holds it. The revoking admin
    /// stands in for the holder, so no `Triage` is needed.
    ///
    /// # Errors
    /// Never in practice: the comment is fixed and within the handoff limits.
    pub fn release_revoked(
        &self,
        holder: &str,
        by: &Actor,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        if self.claim.as_deref() != Some(holder) {
            return Ok(self.clone());
        }
        let text = format!(
            "Claim released: its holder {holder} was revoked by {}.\n\
             Next: anyone may claim this card; registering again does not restore the claim.\n\
             Details: Settings > Agents > Registered agents.",
            by.name
        );
        let released = Self {
            claim: None,
            ..self.clone()
        };
        let new = NewComment {
            text: &text,
            kind: CommentKind::Handoff,
            ..NewComment::default()
        };
        released.comment_with(by, &new, now_ms)
    }

    /// Whether the card carries a GitHub pull request link as evidence.
    pub fn has_pull_evidence(&self) -> bool {
        self.evidence.iter().any(|l| is_pull_link(l))
    }

    /// `by`, counted as holding `Close` for a move to Done when it holds `Record` (and not
    /// `Close`), this card carries a pull request link, and the card is in a work column:
    /// recording merged work, narrowed. The flag says that this happened.
    pub(crate) fn recorder<'a>(
        &self,
        flow: &Workflow,
        by: &'a Actor,
        to: &Column,
    ) -> (Cow<'a, Actor>, bool) {
        let applies = *to == Column::DONE
            && by.caps.contains(&Capability::Record)
            && !by.caps.contains(&Capability::Close)
            && flow.kind(&self.column) == Some(Kind::Work)
            && self.has_pull_evidence();
        if !applies {
            return (Cow::Borrowed(by), false);
        }
        let mut closer = by.clone();
        closer.caps.insert(Capability::Close);
        (Cow::Owned(closer), true)
    }

    /// Move to `to` along `flow`. The claim is cleared on arrival, so the next stage's
    /// worker claims it afresh. Leaving a worked column ([`Kind::Work`]) requires holding
    /// the claim, unless the actor holds `Triage` (the human override).
    ///
    /// # Errors
    /// If the move does not exist, the actor lacks its capability (or `Admin`, for a gate),
    /// or the actor is not the claim holder.
    pub fn move_to(
        &self,
        flow: &Workflow,
        to: &Column,
        by: &Actor,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        let (by, _) = self.recorder(flow, by, to);
        let by = &*by;
        if let Some(ts) = flow.transition(&self.column, to)? {
            check_any(&ts, by)?;
        }
        if flow.kind(&self.column) == Some(Kind::Work)
            && self.claim.as_deref() != Some(&by.name)
            && !by.caps.contains(&Capability::Triage)
        {
            return Err(BoardError::NotClaimant);
        }
        Ok(self.arrive(to, now_ms))
    }

    /// Move to `to` with the movement rules off: no transition table, capability or claim
    /// check, only an actor holding some capability, except that gates hold: a listed move
    /// with a gated alternative needs one of its alternatives, and a move that jumps over a
    /// gate ([`Workflow::gates_crossed`]) needs `Admin`, or, when the workflow lists it, the
    /// capability of one of its ways (Building -> Done by `close`). The claim is cleared on
    /// arrival.
    ///
    /// # Errors
    /// If the card is Done, already in `to`, `to` is not a column, the actor holds no
    /// capability, or the move is a gate the actor may not pass.
    pub fn move_freely(
        &self,
        flow: &Workflow,
        to: &Column,
        by: &Actor,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        if self.column == Column::DONE {
            return Err(BoardError::Terminal);
        }
        if self.column == *to {
            return Err(BoardError::NoSuchMove {
                from: to.clone(),
                to: to.clone(),
            });
        }
        if flow.column(to).is_none() {
            return Err(BoardError::Invalid("no such column"));
        }
        if by.caps.is_empty() {
            return Err(BoardError::Invalid("moving a card needs some capability"));
        }
        let (by, recording) = self.recorder(flow, by, to);
        let by = &*by;
        // Recording merged work is the claim holder's move, even with the rules off.
        if recording && self.claim.as_deref() != Some(&by.name) {
            return Err(BoardError::NotClaimant);
        }
        // Gates hold with the rules off. A listed move with a gated way of making it needs one
        // of its ways (a gated merge, or the `close` beside it); a move that jumps over a gate
        // needs `Admin`, or one of its listed ways.
        let listed = flow.transition(&self.column, to).ok().flatten();
        match listed {
            Some(ts) if ts.iter().any(|t| t.gate) => check_any(&ts, by)?,
            _ if by.caps.contains(&Capability::Admin)
                || flow.gates_crossed(&self.column, to).is_empty() => {}
            // A listed shortcut past a gate (Building -> Done by `close`) keeps its capability.
            Some(ts) => check_any(&ts, by)?,
            None => return Err(BoardError::Forbidden(Capability::Admin)),
        }
        Ok(self.arrive(to, now_ms))
    }

    pub(crate) fn arrive(&self, to: &Column, now_ms: i64) -> Self {
        let next = self.next(now_ms);
        Self {
            column: to.clone(),
            claim: None,
            done_ms: (*to == Column::DONE).then_some(now_ms),
            tags: if *to == Column::DONE {
                without_wait_tags(&next.tags)
            } else {
                next.tags.clone()
            },
            ..next
        }
    }

    /// Close the card as shipped because pull request `pr` merged and said so (the merge
    /// watch, #1620): the PR becomes evidence, the card goes to Done as shipped work, its claim
    /// is released, and a comment records which PR closed it and from which column. Needs
    /// `Record` only. Never for a card in Blocked or Parked, or with a gate between it and Done
    /// (those wait for a human).
    ///
    /// # Errors
    /// [`BoardError::Forbidden`] without `Record`, [`BoardError::Terminal`] for a Done card,
    /// [`BoardError::Invalid`] if `pr` is not a GitHub pull request link, and
    /// [`BoardError::Refused`] for a parked, blocked or gated card.
    pub fn closed_by_merge(
        &self,
        flow: &Workflow,
        pr: &str,
        by: &Actor,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        if !by.caps.contains(&Capability::Record) {
            return Err(BoardError::Forbidden(Capability::Record));
        }
        if self.column == Column::DONE {
            return Err(BoardError::Terminal);
        }
        if !is_pull_link(pr) {
            return Err(BoardError::Invalid(
                "a merged pull request link is required",
            ));
        }
        if matches!(flow.kind(&self.column), Some(Kind::Blocked | Kind::Parked)) {
            return Err(BoardError::Refused(
                "a blocked or parked card waits for a person, not a merge".into(),
            ));
        }
        if !flow.gates_crossed(&self.column, &Column::DONE).is_empty() {
            return Err(BoardError::Refused(
                "a human approval lies between this card and Done".into(),
            ));
        }
        let with = self.add_evidence(&[pr.to_owned()], now_ms)?;
        // One revision for the whole change: the store accepts exactly rev + 1.
        let mut base = if with.rev == self.rev {
            self.next(now_ms)
        } else {
            with
        };
        base.comments.push(Comment {
            by: by.name.clone(),
            at_ms: now_ms,
            text: format!(
                "{MERGED_PREFIX} {pr} merged (was in {}).",
                self.column.as_str()
            ),
            ..Comment::default()
        });
        Ok(Self {
            tags: without_wait_tags(&base.tags),
            column: Column::DONE,
            claim: None,
            done_ms: Some(now_ms),
            merged: Some(MergeClose {
                was: self.column.clone(),
                at_ms: now_ms,
                pr: pr.to_owned(),
            }),
            ..base
        })
    }

    /// Whether the merge watch's close on pull request `pr` was undone ([`Card::unclosed`]).
    /// Read from the board's own record, never from comment text, so no note can withhold a
    /// close and `#7` is not `#70`.
    pub fn unclosed_from(&self, pr: &str) -> bool {
        self.unclosed_prs.iter().any(|p| p == pr)
    }

    /// Undo the merge watch's close: back to the column it was in, ship time cleared, evidence
    /// and comments kept, and a comment saying who undid it. Only for a Done card carrying the
    /// typed [`MergeClose`] that [`Card::closed_by_merge`] wrote (nothing else sets it, and
    /// callers cannot send the record). Needs `Triage`.
    ///
    /// # Errors
    /// [`BoardError::Forbidden`] without `Triage`, and [`BoardError::Refused`] for a card that
    /// is not Done, was not closed by the merge watch (including one closed before the record
    /// existed), or whose earlier column is gone from the workflow.
    pub fn unclosed(&self, flow: &Workflow, by: &Actor, now_ms: i64) -> Result<Self, BoardError> {
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        let refuse = |why: &str| Err(BoardError::Refused(why.to_owned()));
        if self.column != Column::DONE {
            return refuse("only a Done card can be unclosed");
        }
        let Some(close) = self.merged.as_ref() else {
            return refuse("this card was not closed by the merge watch");
        };
        let was = close.was.clone();
        if was == Column::DONE || flow.kind(&was).is_none() {
            return refuse("the column the card was in is gone");
        }
        let mut next = self.next(now_ms);
        let pr = if close.pr.is_empty() {
            String::new()
        } else {
            format!(" of {}", close.pr)
        };
        let mut unclosed_prs = self.unclosed_prs.clone();
        if !close.pr.is_empty() && !unclosed_prs.contains(&close.pr) {
            unclosed_prs.push(close.pr.clone());
        }
        next.comments.push(Comment {
            by: by.name.clone(),
            at_ms: now_ms,
            text: format!(
                "{UNCLOSED_PREFIX} the merge watch's close{pr} is undone, back to {}.",
                was.as_str()
            ),
            ..Comment::default()
        });
        Ok(Self {
            column: was,
            done_ms: None,
            merged: None,
            unclosed_prs,
            archived_ms: None,
            claim: None,
            ..next
        })
    }

    /// Close unstarted work without shipping it: the card goes to Done with `reason`, no
    /// `done_ms` and no claim, so it counts as dropped. Needs `Triage`. Only a card in Backlog
    /// or a queue may be closed: started work ships, or is blocked for a human.
    ///
    /// # Errors
    /// [`BoardError::Forbidden`] without `Triage`, [`BoardError::Terminal`] for a Done card,
    /// and [`BoardError::Refused`] for a card in a work column or Blocked.
    pub fn close(
        &self,
        flow: &Workflow,
        reason: CloseReason,
        by: &Actor,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        if !by.caps.contains(&Capability::Triage) {
            return Err(BoardError::Forbidden(Capability::Triage));
        }
        if self.column == Column::DONE {
            return Err(BoardError::Terminal);
        }
        if !matches!(flow.kind(&self.column), Some(Kind::Backlog | Kind::Queue)) {
            return Err(BoardError::Refused(
                "only an unstarted card (in backlog or a queue) can be closed with a reason; \
                 started work ships or is blocked"
                    .into(),
            ));
        }
        let next = self.next(now_ms);
        Ok(Self {
            tags: without_wait_tags(&next.tags),
            column: Column::DONE,
            claim: None,
            done_ms: None,
            closed: Some(Closure {
                reason,
                at_ms: now_ms,
            }),
            ..next
        })
    }

    /// Whether the card shipped: Done as shipped work ([`Card::done_ms`]) with evidence.
    pub fn shipped(&self) -> bool {
        self.done_ms.is_some() && !self.evidence.is_empty()
    }

    /// Whether the card is Done as shipped work but has no evidence: a prototype.
    pub fn prototype(&self) -> bool {
        self.done_ms.is_some() && self.evidence.is_empty()
    }

    /// Add evidence links (`http(s)://`, at most [`MAX_EVIDENCE_BYTES`] each, no whitespace),
    /// keeping those already there. Unchanged if every link is already recorded.
    ///
    /// # Errors
    /// [`BoardError::Invalid`] for no links, a malformed link, or more than [`MAX_EVIDENCE`] in all.
    pub fn add_evidence(&self, links: &[String], now_ms: i64) -> Result<Self, BoardError> {
        if links.is_empty() {
            return Err(BoardError::Invalid("give at least one evidence link"));
        }
        if self.closed.is_some() {
            return Err(BoardError::Invalid(
                "a dropped card shipped nothing, so it takes no evidence",
            ));
        }
        let mut all = self.evidence.clone();
        for raw in links {
            let link = raw.trim();
            if !evidence_link_ok(link) {
                return Err(BoardError::Invalid(
                    "an evidence link is an http(s) URL with a host, of at most 512 printable \
                     ASCII bytes",
                ));
            }
            if !all.iter().any(|l| l == link) {
                all.push(link.to_owned());
            }
        }
        if all.len() > MAX_EVIDENCE {
            return Err(BoardError::Invalid("a card keeps at most 8 evidence links"));
        }
        if all == self.evidence {
            return Ok(self.clone());
        }
        Ok(Self {
            evidence: all,
            ..self.next(now_ms)
        })
    }

    /// Archive the card: set it aside from the default views. Unchanged if already archived.
    ///
    /// # Errors
    /// [`BoardError::Invalid`] if the card is not Done: archiving tidies finished work and
    /// never closes open work.
    pub fn archive(&self, now_ms: i64) -> Result<Self, BoardError> {
        if self.column != Column::DONE {
            return Err(BoardError::Invalid("only done cards can be archived"));
        }
        if self.archived_ms.is_some() {
            return Ok(self.clone());
        }
        Ok(Self {
            archived_ms: Some(now_ms),
            restored_ms: None,
            ..self.next(now_ms)
        })
    }

    /// Put a shelved card (see [`Card::shelved`]) back on the default views: no longer archived,
    /// and its Done window starts again at `now_ms`. Unchanged if it is not shelved.
    #[must_use]
    pub fn restore(&self, now_ms: i64, window_ms: Option<i64>) -> Self {
        if !self.shelved(now_ms, window_ms) {
            return self.clone();
        }
        Self {
            archived_ms: None,
            restored_ms: Some(now_ms),
            ..self.next(now_ms)
        }
    }

    /// Where a Done card's window starts: its ship time (or, closed without shipping, its last
    /// change), or its last restore if later.
    pub fn shelf_since_ms(&self) -> i64 {
        let closed_ms = self
            .done_ms
            .or(self.closed.map(|c| c.at_ms))
            .unwrap_or(self.updated_ms);
        self.restored_ms.map_or(closed_ms, |r| r.max(closed_ms))
    }

    /// Whether the card is off the board's default views at `now_ms`: a Done card that is
    /// archived, or whose window ([`Card::shelf_since_ms`]) is older than `window_ms`, when
    /// there is a window.
    pub fn shelved(&self, now_ms: i64, window_ms: Option<i64>) -> bool {
        if self.column != Column::DONE {
            return false;
        }
        if self.archived_ms.is_some() {
            return true;
        }
        window_ms.is_some_and(|w| now_ms.saturating_sub(self.shelf_since_ms()) > w)
    }

    /// Replace title/body/tags (each optional).
    ///
    /// # Errors
    /// If the new title is blank or a tag is reserved.
    pub fn edit(
        &self,
        title: Option<&str>,
        body: Option<&str>,
        tags: Option<Vec<String>>,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        let mut next = self.next(now_ms);
        if let Some(t) = title {
            if t.trim().is_empty() {
                return Err(BoardError::Invalid("title is empty"));
            }
            // A limit applies only to a write that changes the field: an oversized card from
            // before the limits can still be edited elsewhere (#1435).
            if t.trim() != self.title {
                check_title(t.trim())?;
            }
            next.title = t.trim().to_owned();
        }
        if let Some(b) = body {
            if b != self.body {
                check_body(b)?;
            }
            next.body = b.to_owned();
        }
        if let Some(t) = tags {
            check_tags(&t)?;
            // A closed card waits on no one: a stale write cannot put the wait back.
            next.tags = if self.column == Column::DONE {
                without_wait_tags(&t)
            } else {
                t
            };
        }
        Ok(next)
    }

    /// Replace the prompt; an empty one clears it.
    ///
    /// # Errors
    /// A prompt over [`MAX_PROMPT_BYTES`].
    pub fn with_prompt(mut self, prompt: &str) -> Result<Self, BoardError> {
        if prompt != self.prompt && prompt.len() > MAX_PROMPT_BYTES {
            return Err(over_budget(
                "prompt",
                MAX_PROMPT_BYTES,
                prompt.len(),
                "bytes",
            ));
        }
        self.prompt = prompt.to_owned();
        Ok(self)
    }

    /// Replace the typed text fields `edit` names; an empty one clears its field.
    ///
    /// # Errors
    /// A field over its cap ([`MAX_ACCEPTANCE_BYTES`] and the others).
    pub fn with_fields(mut self, edit: &Edit<'_>) -> Result<Self, BoardError> {
        let slots: [(&Option<&str>, &mut String, usize, &'static str); 4] = [
            (
                &edit.acceptance,
                &mut self.acceptance,
                MAX_ACCEPTANCE_BYTES,
                "acceptance is longer than 1200 bytes",
            ),
            (
                &edit.scope,
                &mut self.scope,
                MAX_SCOPE_BYTES,
                "scope is longer than 800 bytes",
            ),
            (
                &edit.why,
                &mut self.why,
                MAX_WHY_BYTES,
                "why is longer than 600 bytes",
            ),
            (
                &edit.summary,
                &mut self.summary,
                MAX_SUMMARY_BYTES,
                "summary is longer than 320 bytes",
            ),
        ];
        for (new, slot, cap, refusal) in slots {
            let Some(text) = new else { continue };
            if text.len() > cap {
                return Err(BoardError::Invalid(refusal));
            }
            *slot = (*text).to_owned();
        }
        if let Some(state) = edit.state {
            check_state(state)?;
            self.state = state.to_owned();
        }
        if let Some(refs) = &edit.log_refs {
            self.log_refs = logref::parse_all(refs).map_err(BoardError::InvalidOwned)?;
        }
        Ok(self)
    }

    /// Apply a [`Plan`]: priority, links and target date, each left as it is when `None`. Repeated ids
    /// in a list are dropped.
    ///
    /// # Errors
    /// A priority outside [`PRIORITIES`], a card linking to itself, more than
    /// [`MAX_DEPS`] ids in one list, or a target that is not a positive time.
    pub fn plan(&self, plan: &Plan, now_ms: i64) -> Result<Self, BoardError> {
        let mut next = self.next(now_ms);
        if let Some(p) = plan.priority {
            if !PRIORITIES.contains(&p) {
                return Err(BoardError::Invalid("priority must be 0, 1, 3 or 5"));
            }
            next.priority = p;
        }
        if let Some(d) = &plan.deps {
            next.deps = self.links(d)?;
        }
        if let Some(s) = &plan.superseded_by {
            next.superseded_by = self.links(s)?;
        }
        if let Some(r) = &plan.related {
            next.related = self.links(r)?;
        }
        if let Some(p) = plan.parent {
            if p == Some(self.id) {
                return Err(BoardError::Invalid("a card cannot be its own parent"));
            }
            next.parent = p;
        }
        if let Some(m) = plan.milestone {
            next.milestone = m;
        }
        if let Some(t) = plan.target_ms {
            if t.is_some_and(|ms| ms <= 0) {
                return Err(BoardError::Invalid(
                    "target_ms must be a positive Unix time in ms",
                ));
            }
            next.target_ms = t;
        }
        Ok(next)
    }

    /// `ids` sorted and deduplicated, as one of this card's link lists.
    fn links(&self, ids: &[Uuid]) -> Result<Vec<Uuid>, BoardError> {
        if ids.contains(&self.id) {
            return Err(BoardError::Invalid("a card cannot link to itself"));
        }
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() > MAX_DEPS {
            return Err(BoardError::Invalid("too many linked cards"));
        }
        Ok(ids)
    }

    /// Record the forge issue this card is synced with, and the text both
    /// sides agreed on at that moment.
    pub fn link(&self, issue: u64, synced_text: Option<u64>, now_ms: i64) -> Self {
        Self {
            issue: Some(issue),
            synced_text,
            ..self.next(now_ms)
        }
    }

    /// Record that title and body match the linked issue (hash `synced_text`).
    pub fn mark_synced(&self, synced_text: u64, now_ms: i64) -> Self {
        Self {
            synced_text: Some(synced_text),
            ..self.next(now_ms)
        }
    }

    /// Bind the card to one logical execution. Replaying the same durable link
    /// adopts it; a different link is refused so duplicate submitters cannot fork work.
    pub fn bind_execution(&self, link: ExecutionLink, now_ms: i64) -> Result<Self, BoardError> {
        link.validate()?;
        match &self.execution {
            Some(existing) if existing == &link => Ok(self.clone()),
            Some(_) => Err(BoardError::Refused(
                "card already has a logical execution".into(),
            )),
            None => Ok(Self {
                execution: Some(link),
                ..self.next(now_ms)
            }),
        }
    }

    /// Hand the card's execution to a replacement assignment generation.
    ///
    /// A compare-and-set on the generation: the stored link must still carry
    /// `expected_generation`, `link` must name the same logical execution
    /// (execution, goal, BBP task, attempt, assignment), and its generation
    /// must advance. Replaying a recovery that already landed returns the card
    /// unchanged; a stale actor presenting an older generation is refused and
    /// can never overwrite the newer link.
    pub fn recover_execution(
        &self,
        expected_generation: u64,
        link: ExecutionLink,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        link.validate()?;
        let Some(existing) = &self.execution else {
            return Err(BoardError::Refused(
                "card has no execution to recover".into(),
            ));
        };
        if existing == &link {
            return Ok(self.clone());
        }
        if !existing.same_execution(&link) {
            return Err(BoardError::Refused(
                "card already has a logical execution".into(),
            ));
        }
        if existing.generation != expected_generation {
            return Err(BoardError::Refused(format!(
                "execution generation is {}, not {expected_generation}",
                existing.generation
            )));
        }
        if link.generation <= expected_generation {
            return Err(BoardError::Invalid(
                "recovery must advance the execution generation",
            ));
        }
        Ok(Self {
            execution: Some(link),
            ..self.next(now_ms)
        })
    }

    /// Append a comment.
    ///
    /// # Errors
    /// If `text` is blank.
    pub fn comment(&self, by: &Actor, text: &str, now_ms: i64) -> Result<Self, BoardError> {
        self.comment_with_state(by, text, None, now_ms)
    }

    /// [`Card::comment`], also setting the card's `state` line when one is given.
    ///
    /// # Errors
    /// If `text` is blank or over [`MAX_COMMENT_BYTES`], or the state fails [`check_state`].
    pub fn comment_with_state(
        &self,
        by: &Actor,
        text: &str,
        state: Option<&str>,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        let new = NewComment {
            text,
            state,
            ..NewComment::default()
        };
        self.comment_with(by, &new, now_ms)
    }

    /// The card with only its recent comments: the last [`RECENT_COMMENTS`], the latest
    /// handoff and every open blocker or question, so a newer chatty comment never hides
    /// them; and how many comments were left out. Nothing is rewritten.
    #[must_use]
    pub fn recent(&self) -> (Self, usize) {
        let total = self.comments.len();
        let latest_handoff = self
            .comments
            .iter()
            .rposition(|c| c.kind == CommentKind::Handoff);
        let kept: Vec<Comment> = self
            .comments
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                *i + RECENT_COMMENTS >= total
                    || Some(*i) == latest_handoff
                    || c.id.is_some_and(|id| self.is_open(id))
            })
            .map(|(_, c)| c.clone())
            .collect();
        let omitted = total - kept.len();
        (
            Self {
                comments: kept,
                ..self.clone()
            },
            omitted,
        )
    }

    /// Whether `id` is a blocker or question on this card that no comment resolves.
    #[must_use]
    pub fn is_open(&self, id: Uuid) -> bool {
        self.comments
            .iter()
            .any(|c| c.id == Some(id) && c.kind.is_open_kind())
            && !self.comments.iter().any(|c| c.resolves == Some(id))
    }

    /// Append a comment of a `kind`, optionally resolving a blocker or question and setting
    /// the `state` line. A comment gets an id, so a later one can resolve it.
    ///
    /// # Errors
    /// Text blank or over [`MAX_COMMENT_BYTES`], a handoff that is not three short lines, a
    /// `resolves` that is not an open blocker or question on this card, or a bad state.
    pub fn comment_with(
        &self,
        by: &Actor,
        new: &NewComment<'_>,
        now_ms: i64,
    ) -> Result<Self, BoardError> {
        let NewComment {
            text,
            state,
            kind,
            resolves,
        } = *new;
        if text.trim().is_empty() {
            return Err(BoardError::Invalid("comment is empty"));
        }
        if text.len() > MAX_COMMENT_BYTES {
            return Err(over_budget(
                "comment",
                MAX_COMMENT_BYTES,
                text.len(),
                "bytes",
            ));
        }
        if kind == CommentKind::Handoff {
            check_handoff(text)?;
        }
        if let Some(target) = resolves
            && !self.is_open(target)
        {
            return Err(BoardError::Refused(
                "resolves must name an open blocker or question on this card (a resolved one is never reopened)"
                    .into(),
            ));
        }
        let mut next = self.next(now_ms);
        if let Some(state) = state {
            check_state(state)?;
            next.state = state.to_owned();
        }
        next.comments.push(Comment {
            by: by.name.clone(),
            at_ms: now_ms,
            text: text.to_owned(),
            kind,
            id: Some(Uuid::now_v7()),
            resolves,
        });
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(name: &str, caps: &[Capability]) -> Actor {
        Actor {
            name: name.into(),
            caps: caps.iter().copied().collect(),
            projects: None,
            provider: None,
        }
    }

    fn flow() -> Workflow {
        Workflow::default()
    }

    fn card() -> Card {
        Card::new("t", "", vec![], 0).expect("valid")
    }

    #[test]
    fn every_way_to_done_drops_the_wait_tags_and_keeps_the_rest() {
        let watch = actor(MERGE_WATCH, &[Capability::Record]);
        let human = actor(
            "nano",
            &[Capability::Triage, Capability::Merge, Capability::Close],
        );
        let tags = |c: &Card| c.tags.clone();
        let waiting = Card::new(
            "t",
            "",
            vec!["needs-nano".into(), "ops".into(), "needs-hands-on".into()],
            0,
        )
        .expect("valid")
        .move_to(&flow(), &Column::READY, &human, 1)
        .expect("ready");
        let pr = "https://github.com/o/r/pull/7";
        let by_merge = waiting
            .closed_by_merge(&flow(), pr, &watch, 2)
            .expect("merge");
        let by_reason = waiting
            .close(&flow(), CloseReason::WontDo, &human, 2)
            .expect("close");
        let by_move = waiting
            .move_freely(&flow(), &Column::DONE, &human, 2)
            .expect("move");
        for done in [&by_merge, &by_reason, &by_move] {
            assert_eq!(tags(done), ["ops"]);
        }
        assert_eq!(tags(&waiting).len(), 3, "a card that stays open keeps them");
    }

    #[test]
    fn editing_a_done_card_cannot_bring_the_wait_tags_back() {
        let human = actor("nano", &[Capability::Triage, Capability::Close]);
        let done = card()
            .move_to(&flow(), &Column::READY, &human, 1)
            .and_then(|c| c.move_freely(&flow(), &Column::DONE, &human, 2))
            .expect("done");
        let stale = vec!["needs-nano".into(), "ops".into(), "needs-hands-on".into()];
        let edited = done.edit(None, None, Some(stale.clone()), 3).expect("edit");
        assert_eq!(edited.tags, ["ops"]);
        let open = card()
            .edit(None, None, Some(stale.clone()), 3)
            .expect("edit");
        assert_eq!(open.tags, stale, "an open card keeps its wait tags");
    }

    #[test]
    fn an_undo_names_exactly_one_pull_request() {
        let watch = actor(MERGE_WATCH, &[Capability::Record]);
        let human = actor("nano", &[Capability::Triage, Capability::Close]);
        let seven = "https://github.com/o/r/pull/7";
        let seventy = "https://github.com/o/r/pull/70";
        let ready = card()
            .move_to(&flow(), &Column::READY, &human, 1)
            .expect("ready");
        let undone = ready
            .closed_by_merge(&flow(), seventy, &watch, 2)
            .and_then(|c| c.unclosed(&flow(), &human, 3))
            .expect("undone");
        assert!(undone.unclosed_from(seventy));
        assert!(!undone.unclosed_from(seven), "#7 is not #70");
        assert!(!undone.unclosed_from("https://github.com/o/r/pull/700"));
        // A person's note that copies the undo comment word for word withholds nothing.
        let mut noted = ready;
        noted.comments.push(Comment {
            by: "nano".into(),
            at_ms: 4,
            text: format!("Unclosed: the merge watch's close of {seven} is undone, back to ready."),
            ..Comment::default()
        });
        assert!(!noted.unclosed_from(seven));
    }

    #[test]
    fn unclose_binds_to_the_current_merge_close_not_to_an_equal_timestamp() {
        let watch = actor(MERGE_WATCH, &[Capability::Record]);
        let human = actor(
            "nano",
            &[Capability::Triage, Capability::Merge, Capability::Close],
        );
        let pr = "https://github.com/o/r/pull/7";
        let ready = card()
            .move_to(&flow(), &Column::READY, &human, 1)
            .expect("ready");
        // A fixed clock: the close, the undo and the later ordinary Done all read 5 ms.
        let closed = ready
            .closed_by_merge(&flow(), pr, &watch, 5)
            .expect("closed");
        let reopened = closed.unclosed(&flow(), &human, 5).expect("unclosed");
        assert_eq!(
            (reopened.column.clone(), reopened.done_ms),
            (Column::READY, None)
        );
        let again = reopened
            .move_freely(&flow(), &Column::DONE, &human, 5)
            .expect("ordinary Done");
        assert_eq!(
            again.done_ms,
            Some(5),
            "the same millisecond as the old close"
        );
        assert!(matches!(
            again.unclosed(&flow(), &human, 6),
            Err(BoardError::Refused(_))
        ));
        // And the real, current close is still undone.
        assert!(closed.unclosed(&flow(), &human, 6).is_ok());
    }

    #[test]
    fn reaching_done_stamps_the_ship_time() {
        let human = actor("nano", &[Capability::Triage, Capability::Merge]);
        let c = card()
            .move_to(&flow(), &Column::READY, &human, 1)
            .expect("triage");
        assert_eq!(c.done_ms, None);
        let c = c
            .move_freely(&flow(), &Column::DONE, &human, 7)
            .expect("done");
        assert_eq!(c.done_ms, Some(7));
    }

    #[test]
    fn only_active_and_experiment_projects_take_cards() {
        let takes: Vec<bool> = ProjectStatus::ALL
            .map(ProjectStatus::accepts_cards)
            .to_vec();
        assert_eq!(takes, [true, false, true, false]);
        assert_eq!(ProjectStatus::default(), ProjectStatus::Active);
    }

    #[test]
    fn triage_closes_a_backlog_card_as_dropped_not_shipped() {
        let human = actor("nano", &[Capability::Triage]);
        let c = card()
            .close(&flow(), CloseReason::Duplicate, &human, 9)
            .expect("close");
        assert_eq!(c.column, Column::DONE);
        assert_eq!(c.done_ms, None);
        assert_eq!(c.claim, None);
        assert_eq!(
            c.closed,
            Some(Closure {
                reason: CloseReason::Duplicate,
                at_ms: 9
            })
        );
        assert_eq!(CardSummary::from(&c).closed, Some(CloseReason::Duplicate));
    }

    #[test]
    fn a_queued_card_may_be_closed_and_its_claim_is_dropped() {
        let human = actor("nano", &[Capability::Triage]);
        let c = card()
            .move_to(&flow(), &Column::READY, &human, 1)
            .expect("ready")
            .claim(&actor("dev", &[Capability::Build]), 2)
            .expect("claim");
        let c = c
            .close(&flow(), CloseReason::WontDo, &human, 3)
            .expect("close");
        assert_eq!((c.column, c.claim), (Column::DONE, None));
    }

    #[test]
    fn closing_needs_triage() {
        let dev = actor("dev", &[Capability::Build, Capability::Close]);
        assert_eq!(
            card().close(&flow(), CloseReason::WontDo, &dev, 1),
            Err(BoardError::Forbidden(Capability::Triage))
        );
    }

    #[test]
    fn started_blocked_and_done_cards_are_not_closed() {
        let human = actor("nano", &[Capability::Triage, Capability::Build]);
        let ready = card()
            .move_to(&flow(), &Column::READY, &human, 1)
            .expect("ready");
        let building = ready
            .move_to(&flow(), &Column::BUILDING, &human, 2)
            .expect("start");
        let blocked = card()
            .move_to(&flow(), &Column::BLOCKED, &human, 2)
            .expect("block");
        for c in [building, blocked] {
            assert!(matches!(
                c.close(&flow(), CloseReason::WontDo, &human, 3),
                Err(BoardError::Refused(_))
            ));
        }
        let closed = card()
            .close(&flow(), CloseReason::WontDo, &human, 3)
            .expect("close");
        assert_eq!(
            closed.close(&flow(), CloseReason::Duplicate, &human, 4),
            Err(BoardError::Terminal)
        );
    }

    #[test]
    fn a_dropped_card_shelves_from_its_close_and_a_comment_does_not_bring_it_back() {
        let human = actor("nano", &[Capability::Triage]);
        let day = 24 * 60 * 60 * 1000;
        let c = card()
            .close(&flow(), CloseReason::WontDo, &human, 5)
            .expect("close")
            .comment(&human, "later", 20 * day)
            .expect("comment");
        assert_eq!(c.shelf_since_ms(), 5);
        assert!(c.shelved(20 * day, Some(14 * day)));
    }

    #[test]
    fn evidence_makes_a_done_card_shipped_and_without_it_a_prototype() {
        let human = actor("nano", &[Capability::Triage, Capability::Merge]);
        let done = card()
            .move_freely(&flow(), &Column::DONE, &human, 7)
            .expect("done");
        assert!(done.prototype() && !done.shipped());
        let pr = "https://github.com/o/r/pull/1".to_owned();
        let shipped = done
            .add_evidence(&[pr.clone(), format!(" {pr} ")], 8)
            .expect("add");
        assert_eq!(shipped.evidence, std::slice::from_ref(&pr));
        assert!(shipped.shipped() && !shipped.prototype());
        assert_eq!(
            shipped.add_evidence(&[pr], 9).expect("same"),
            shipped,
            "idempotent"
        );
        let open = card()
            .add_evidence(&["https://x.test/a".into()], 1)
            .expect("open");
        assert!(
            !open.shipped() && !open.prototype(),
            "evidence alone ships nothing"
        );
        let dropped = card()
            .close(&flow(), CloseReason::WontDo, &human, 2)
            .expect("close");
        assert!(!dropped.prototype(), "dropped is neither");
    }

    #[test]
    fn bad_or_too_many_evidence_links_are_refused() {
        for bad in [
            "",
            "ftp://x",
            "https://a b",
            "https://",
            "https:///path",
            "https://user@/x",
            "https://:443/x",
            "https://x.test/\u{0}",
            "https://x.test/a\u{200B}b",
            "javascript://x.test/%0Aalert(1)x",
            &format!("https://{}", "x".repeat(MAX_EVIDENCE_BYTES - 7)),
        ] {
            assert!(
                matches!(
                    card().add_evidence(&[bad.to_owned()], 1),
                    Err(BoardError::Invalid(_))
                ),
                "{bad:?}"
            );
        }
        for good in [
            "HTTPS://X.test/pull/1",
            "http://x.test",
            "https://x.test?q=1",
            "https://user@x.test:8443/p#f",
            &format!("https://{}", "x".repeat(MAX_EVIDENCE_BYTES - 8)),
        ] {
            assert!(
                card().add_evidence(&[good.to_owned()], 1).is_ok(),
                "{good:?}"
            );
        }
        let dropped = Card {
            closed: Some(Closure {
                reason: CloseReason::WontDo,
                at_ms: 1,
            }),
            ..card()
        };
        assert!(
            dropped.add_evidence(&["https://x.test".into()], 2).is_err(),
            "a dropped card takes no evidence"
        );
        assert!(card().add_evidence(&[], 1).is_err());
        let nine: Vec<String> = (0..9).map(|i| format!("https://x.test/{i}")).collect();
        assert!(card().add_evidence(&nine, 1).is_err());
        assert!(card().add_evidence(&nine[..8], 1).is_ok());
    }

    #[test]
    fn close_reasons_round_trip_their_names_and_closed_tags_are_reserved() {
        for r in CloseReason::ALL {
            assert_eq!(CloseReason::parse(r.as_str()), Some(r));
        }
        assert_eq!(CloseReason::parse("shipped"), None);
        assert!(reserved_tag("Closed:wont_do:1"));
    }

    #[test]
    fn blank_title_rejected() {
        assert_eq!(
            Card::new("  ", "", vec![], 0),
            Err(BoardError::Invalid("title is empty"))
        );
    }

    #[test]
    fn happy_path_backlog_to_done() {
        let human = actor("nano", &[Capability::Triage, Capability::Merge]);
        let dev = actor("dev", &[Capability::Build]);
        let qa = actor("qa", &[Capability::Test]);
        let rev = actor("rev", &[Capability::Review, Capability::Merge]);

        let c = card()
            .move_to(&flow(), &Column::READY, &human, 1)
            .expect("triage");
        let c = c
            .move_to(&flow(), &Column::BUILDING, &dev, 2)
            .expect("start");
        let c = c.claim(&dev, 3).expect("claim");
        let c = c.move_to(&flow(), &Column::QA, &dev, 4).expect("to qa");
        let c = c.claim(&qa, 5).expect("claim");
        let c = c
            .move_to(&flow(), &Column::REVIEW, &qa, 6)
            .expect("to review");
        let c = c.claim(&rev, 7).expect("claim");
        let c = c.move_to(&flow(), &Column::DONE, &rev, 8).expect("merge");
        assert_eq!(c.column, Column::DONE);
        assert_eq!(c.claim, None);
        assert_eq!(c.rev, 8);
    }

    #[test]
    fn capability_is_enforced() {
        let dev = actor("dev", &[Capability::Build]);
        assert_eq!(
            card().move_to(&flow(), &Column::READY, &dev, 1),
            Err(BoardError::Forbidden(Capability::Triage))
        );
    }

    #[test]
    fn unknown_and_terminal_moves_rejected() {
        let all = actor(
            "a",
            &[Capability::Triage, Capability::Build, Capability::Merge],
        );
        assert_eq!(
            card().move_to(&flow(), &Column::DONE, &all, 1),
            Err(BoardError::NoSuchMove {
                from: Column::BACKLOG,
                to: Column::DONE
            })
        );
        let mut done = card();
        done.column = Column::DONE;
        assert_eq!(
            done.move_to(&flow(), &Column::READY, &all, 1),
            Err(BoardError::Terminal)
        );
    }

    #[test]
    fn open_rules_allow_any_move_but_keep_done_terminal() {
        let builder = actor("claude-cloud", &[Capability::Build]);
        let mut c = card();
        c.column = Column::REVIEW;
        c.claim = Some("someone-else".into());
        let c = c
            .move_freely(&flow(), &Column::READY, &builder, 1)
            .expect("out of review");
        assert_eq!((&c.column, c.claim.as_deref()), (&Column::READY, None));
        let c = c
            .move_freely(&flow(), &Column::DONE, &builder, 2)
            .expect("ready to done");
        assert_eq!(
            c.move_freely(&flow(), &Column::BACKLOG, &builder, 3),
            Err(BoardError::Terminal)
        );
    }

    #[test]
    fn open_rules_refuse_a_same_column_move_and_an_actor_without_capabilities() {
        let builder = actor("b", &[Capability::Build]);
        assert_eq!(
            card().move_freely(&flow(), &Column::BACKLOG, &builder, 1),
            Err(BoardError::NoSuchMove {
                from: Column::BACKLOG,
                to: Column::BACKLOG
            })
        );
        assert_eq!(
            card().move_freely(&flow(), &Column::READY, &actor("none", &[]), 1),
            Err(BoardError::Invalid("moving a card needs some capability"))
        );
    }

    #[test]
    fn working_column_requires_claim() {
        let dev = actor("dev", &[Capability::Build]);
        let other = actor("other", &[Capability::Build]);
        let mut c = card();
        c.column = Column::BUILDING;
        assert_eq!(
            c.move_to(&flow(), &Column::QA, &dev, 1),
            Err(BoardError::NotClaimant)
        );
        let c = c.claim(&dev, 1).expect("claim");
        assert_eq!(c.claim(&other, 2), Err(BoardError::Claimed("dev".into())));
        assert_eq!(
            c.move_to(&flow(), &Column::QA, &other, 2),
            Err(BoardError::NotClaimant)
        );
        assert_eq!(c.release(&other, 2), Err(BoardError::Claimed("dev".into())));
        assert!(c.release(&dev, 2).expect("release").claim.is_none());
    }

    #[test]
    fn only_a_github_pull_request_link_counts_as_pull_evidence() {
        for ok in [
            "https://github.com/Rusty-Mill/rusty_mill/pull/1648",
            "https://github.com/a/b/pull/1/files",
            "https://github.com/a/b/pull/1/commits?x=1",
            "https://github.com/a/b/pull/1/checks",
            "https://github.com/a.b/c_d/pull/7#issuecomment-1",
            "https://github.com/a/b/pull/7?diff=split",
        ] {
            assert!(is_pull_link(ok), "{ok}");
        }
        for bad in [
            "https://github.com/a/b/issues/1",
            "https://github.com/a/b/pull/",
            "https://github.com/a/b/pull/x1",
            "https://github.com/a/b/pull/0",
            "https://github.com/a/b/pull/007",
            "https://github.com/a/b/pull/1/../../issues/5",
            "https://github.com/a/b/pull/1/issues/5",
            "https://github.com/a/b/pull/1/files/extra",
            "https://github.com/./b/pull/1",
            "https://github.com/a/../pull/1",
            "https://github.com.evil.example/a/b/pull/1",
            "https://evil.example/https://github.com/a/b/pull/1",
            "http://github.com/a/b/pull/1",
            "https://github.com/a/b",
            "",
        ] {
            assert!(!is_pull_link(bad), "{bad}");
        }
    }

    #[test]
    fn record_moves_to_done_only_with_a_pull_request_link() {
        let rec = actor("rec", &[Capability::Build, Capability::Record]);
        let pr = vec!["https://github.com/a/b/pull/9".to_owned()];
        for from in [Column::BUILDING, Column::QA] {
            let mut c = card();
            c.column = from;
            let c = c.claim(&rec, 1).expect("claim");
            assert_eq!(
                c.move_to(&flow(), &Column::DONE, &rec, 2),
                Err(BoardError::Forbidden(Capability::Close)),
                "no evidence"
            );
            let issue = c
                .add_evidence(&["https://github.com/a/b/issues/9".to_owned()], 2)
                .expect("evidence");
            assert_eq!(
                issue.move_to(&flow(), &Column::DONE, &rec, 3),
                Err(BoardError::Forbidden(Capability::Close)),
                "an issue link is not a pull request"
            );
            let with_pr = c.add_evidence(&pr, 2).expect("evidence");
            assert_eq!(
                with_pr
                    .move_to(&flow(), &Column::DONE, &rec, 3)
                    .expect("record")
                    .column,
                Column::DONE
            );
            assert_eq!(
                with_pr
                    .move_freely(&flow(), &Column::DONE, &rec, 3)
                    .expect("record with the rules off")
                    .column,
                Column::DONE
            );
            let bystander = actor("x", &[Capability::Build]);
            assert_eq!(
                with_pr.move_to(&flow(), &Column::DONE, &bystander, 3),
                Err(BoardError::Forbidden(Capability::Close)),
                "the link alone grants nothing"
            );
        }
    }

    #[test]
    fn record_needs_a_work_column_and_the_claim() {
        let rec = actor("rec", &[Capability::Build, Capability::Record]);
        let other = actor("other", &[Capability::Build]);
        let pr = vec!["https://github.com/a/b/pull/9".to_owned()];
        // An admin-edited workflow that lists `close` on moves out of queue and blocked columns.
        let mut raw = serde_json::to_value(flow()).expect("serialize");
        for from in ["backlog", "ready", "blocked"] {
            raw["transitions"]
                .as_array_mut()
                .expect("transitions")
                .push(serde_json::json!({"from": from, "to": "done", "cap": "close"}));
        }
        let wide: Workflow = serde_json::from_value(raw).expect("workflow");
        for from in [Column::BACKLOG, Column::READY, Column::BLOCKED] {
            let mut c = card();
            c.column = from;
            let c = c.add_evidence(&pr, 1).expect("evidence");
            assert_eq!(
                c.move_to(&wide, &Column::DONE, &rec, 2),
                Err(BoardError::Forbidden(Capability::Close)),
                "record never closes a card outside a work column"
            );
        }
        let mut c = card();
        c.column = Column::BUILDING;
        let held = c
            .claim(&other, 1)
            .expect("claim")
            .add_evidence(&pr, 1)
            .expect("evidence");
        for rules_on in [true, false] {
            let moved = if rules_on {
                held.move_to(&flow(), &Column::DONE, &rec, 2)
            } else {
                held.move_freely(&flow(), &Column::DONE, &rec, 2)
            };
            assert_eq!(
                moved,
                Err(BoardError::NotClaimant),
                "rules on: {rules_on}; another agent's claimed card"
            );
        }
    }

    #[test]
    fn close_records_merged_work_as_done() {
        let dev = actor("dev", &[Capability::Build]);
        let closer = actor("closer", &[Capability::Build, Capability::Close]);
        for from in [Column::BUILDING, Column::QA] {
            let mut c = card();
            c.column = from;
            let held = c.claim(&dev, 1).expect("claim");
            assert_eq!(
                held.move_to(&flow(), &Column::DONE, &dev, 2),
                Err(BoardError::Forbidden(Capability::Close))
            );
            assert_eq!(
                held.move_to(&flow(), &Column::DONE, &closer, 2),
                Err(BoardError::NotClaimant),
                "close still needs the claim"
            );
            let c = c.claim(&closer, 1).expect("claim");
            assert_eq!(
                c.move_to(&flow(), &Column::DONE, &closer, 2)
                    .expect("close")
                    .column,
                Column::DONE
            );
        }
        for from in [Column::BACKLOG, Column::READY, Column::BLOCKED] {
            let mut c = card();
            c.column = from.clone();
            assert_eq!(
                c.move_to(&flow(), &Column::DONE, &closer, 1),
                Err(BoardError::NoSuchMove {
                    from,
                    to: Column::DONE
                }),
                "only started work can be closed"
            );
        }
    }

    #[test]
    fn triage_holder_overrides_a_claim() {
        let dev = actor("dev", &[Capability::Build]);
        let human = actor("nano", &[Capability::Triage]);
        let mut c = card();
        c.column = Column::BUILDING;
        let c = c.claim(&dev, 1).expect("claim");
        assert!(
            c.release(&human, 2)
                .expect("override release")
                .claim
                .is_none()
        );
        assert_eq!(
            c.move_to(&flow(), &Column::BLOCKED, &human, 2)
                .expect("override move")
                .column,
            Column::BLOCKED
        );
        let other = actor("other", &[Capability::Build]);
        assert_eq!(
            c.move_to(&flow(), &Column::BLOCKED, &other, 2),
            Err(BoardError::NotClaimant)
        );
    }

    #[test]
    fn anyone_may_block() {
        let nobody = actor("n", &[]);
        let c = card()
            .move_to(&flow(), &Column::BLOCKED, &nobody, 1)
            .expect("block");
        assert_eq!(c.column, Column::BLOCKED);
    }

    #[test]
    fn text_hash_is_stable_and_separates_title_from_body() {
        assert_eq!(text_hash("a", "b"), text_hash("a", "b"));
        assert_ne!(
            text_hash("ab", ""),
            text_hash("a", "b"),
            "the boundary matters"
        );
        assert_ne!(text_hash("a", "b"), text_hash("a", "c"));
        // Forges add trailing newlines and CRLFs; neither is a change.
        assert_eq!(text_hash(" a ", "x\r\ny\n\n"), text_hash("a", "x\ny"));
        // Pinned (values from an independent Python FNV-1a): the hash is persisted on
        // cards, so it must never change.
        assert_eq!(text_hash("", ""), 0xaf64_724c_8602_eb6e);
        assert_eq!(text_hash("ab", "cd"), 0x20ba_0030_25a7_acc0);
    }

    #[test]
    fn event_ids_are_strictly_increasing_even_when_the_clock_is_not() {
        let far_future = Uuid::from_u128(u128::MAX >> 8);
        let next = next_event_id(Some(far_future));
        assert!(next > far_future, "forced above the previous id");
        let mut last = None;
        for _ in 0..1000 {
            let id = next_event_id(last);
            assert!(last.is_none_or(|l| id > l));
            last = Some(id);
        }
    }

    #[test]
    fn link_sets_issue_and_bumps_rev() {
        let c = card().link(7, Some(99), 3);
        assert_eq!(
            (c.issue, c.synced_text, c.rev, c.updated_ms),
            (Some(7), Some(99), 1, 3)
        );
        assert_eq!(c.mark_synced(5, 4).synced_text, Some(5));
    }

    #[test]
    fn execution_link_is_idempotent_but_never_replaced() {
        let link = ExecutionLink {
            execution: "execution".into(),
            goal: "goal".into(),
            bbp_task: "bbp".into(),
            attempt: "attempt".into(),
            assignment: "project-orch".into(),
            generation: 1,
        };
        let c = card().bind_execution(link.clone(), 1).expect("bind");
        assert_eq!(c.bind_execution(link.clone(), 2).expect("adopt"), c);
        let mut replacement = link;
        replacement.attempt = "another".into();
        assert!(matches!(
            c.bind_execution(replacement, 2),
            Err(BoardError::Refused(_))
        ));
    }

    #[test]
    fn execution_recovery_is_a_generation_compare_and_set() {
        let link = ExecutionLink {
            execution: "execution".into(),
            goal: "goal".into(),
            bbp_task: "bbp".into(),
            attempt: "attempt".into(),
            assignment: "project-orch".into(),
            generation: 1,
        };
        let at = |generation| ExecutionLink {
            generation,
            ..link.clone()
        };
        assert!(matches!(
            card().recover_execution(1, at(2), 1),
            Err(BoardError::Refused(_))
        ));
        let c = card().bind_execution(link.clone(), 1).expect("bind");
        let mut other = at(2);
        other.attempt = "another".into();
        assert!(matches!(
            c.recover_execution(1, other, 2),
            Err(BoardError::Refused(_))
        ));
        let recovered = c.recover_execution(1, at(2), 2).expect("recover");
        assert_eq!(recovered.execution, Some(at(2)));
        assert_eq!(recovered.rev, c.rev + 1);
        assert_eq!(
            recovered.recover_execution(2, at(1), 3),
            Err(BoardError::Invalid(
                "recovery must advance the execution generation"
            ))
        );
        // Replay is a no-op; the stale generation can neither recover nor bind.
        assert_eq!(
            recovered.recover_execution(1, at(2), 3),
            Ok(recovered.clone())
        );
        assert!(matches!(
            recovered.recover_execution(1, at(3), 3),
            Err(BoardError::Refused(_))
        ));
        assert!(matches!(
            recovered.bind_execution(link, 3),
            Err(BoardError::Refused(_))
        ));
    }

    #[test]
    fn cards_stored_before_issue_links_still_load() {
        let mut v = serde_json::to_value(card()).expect("json");
        v.as_object_mut().expect("object").remove("issue");
        let c: Card = serde_json::from_value(v).expect("decode");
        assert_eq!(c.issue, None);
    }

    #[test]
    fn edit_and_comment_bump_rev() {
        let a = actor("a", &[]);
        let c = card()
            .edit(Some("new"), None, Some(vec!["x".into()]), 5)
            .expect("edit");
        assert_eq!((c.title.as_str(), c.rev, c.updated_ms), ("new", 1, 5));
        let c = c.comment(&a, "hi", 6).expect("comment");
        assert_eq!((c.comments.len(), c.rev), (1, 2));
        assert!(c.comment(&a, " ", 7).is_err());
        assert!(c.edit(Some(" "), None, None, 7).is_err());
    }
}
