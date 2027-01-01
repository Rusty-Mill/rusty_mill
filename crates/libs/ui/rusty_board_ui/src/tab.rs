//! The Mill Board tab's controller (card #1744, slice S2): reads in order
//! (projects, columns, card pages), keeps what it read, and turns keys into
//! the next read. Pure: no pixels, no I/O. The host runs each [`Read`] and
//! feeds back the reply; one read is out at a time.
//!
//! A failed read keeps the last good data and says why; the next Refresh
//! tries again. The one key that changes the board is Move (card #1811, W3):
//! in an open card, Up and Down pick a column, Right asks for a confirm, and
//! the move goes out with the card `rev` Nano saw as `if_rev`. The board
//! decides; its answer is shown as it came, and a move is never sent twice.
//!
//! The other is Comment (card #1810, W2): Enter in an open card starts a
//! compose box that takes typed text (the window routes it, D1130). Up and
//! Down pick the kind, Left and Right the open question or blocker it
//! resolves, Enter sends, Esc discards. The draft stays until the board
//! accepts it, so a refusal never loses what was typed.
//!
//! The third is Approve (card #1812, W4): `A` in an open card reads the card
//! again and asks for a confirm that shows that readback; only the confirm's
//! Approve button sends the one `card_approve`, with that read's digest. A
//! stale or unknown answer leads to one re-read, never a second write.

use super::Read;
use super::view::{self, Card, Column, Detail, Milestone};
use super::write::{Access, CommentKind, Kind, Settled, Write};
use crate::reply::Reply;

/// The line the board's `verbatim` ends with. It says what happened, a press
/// in the confirm, and not who: the board only knows the credential.
const PRESSED: &str = "Approve pressed in the Wheelhouse confirm";

/// The most card pages one read follows (100 cards each): a board that never
/// stops paging fails the read instead of growing without end.
const MAX_PAGES: usize = 50;

/// What the tab says about its reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// A read is out.
    Loading,
    /// The last read finished.
    Ready,
    /// The last read failed, with the board's reason.
    Failed(String),
    /// A write's answer that came while the card was not open (the tab was
    /// hidden, or Nano had left the card): said until the next key.
    Wrote(String),
}

/// The board's own tags for work that waits on Nano. The tab computes no
/// rule of its own: it shows the cards that carry them.
const NEEDS_TAGS: [&str; 2] = ["needs-nano", "gate:owner"];

/// The most rows each extra panel (Needs Nano, progress) shows.
pub const PANEL_ROWS: usize = 3;

/// What the read in flight is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Projects,
    Columns,
    Cards,
    /// Cards with `NEEDS_TAGS[n]`.
    Needs(usize),
    Milestones,
    /// The change check.
    Events,
    /// One card's detail.
    Detail,
    /// A write is out; its answer comes through [`Tab::wrote`].
    Write,
    /// `board_whoami`, once after the first full read.
    Whoami,
    /// The card read an Approve confirm is drawn from.
    Readback,
}

/// A card read back to Nano for Approve: what the confirm shows, and what the
/// write sends. Built from one `card_get`, so the digest is that read's.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Readback {
    id: String,
    number: Option<u64>,
    to: String,
    digest: String,
    /// The card `rev` of the read: what binds the approval to the transition
    /// shown (the digest does not cover the column).
    rev: u64,
    pr_head: Option<String>,
    /// The readback as drawn; `verbatim` starts with exactly this.
    text: String,
}

impl Readback {
    fn name(&self) -> String {
        self.number
            .map_or_else(|| self.id.clone(), |n| format!("#{n}"))
    }

    fn write(&self) -> Write {
        Write::Approve {
            id: self.id.clone(),
            to: self.to.clone(),
            digest: self.digest.clone(),
            verbatim: format!("{}\n{PRESSED}", self.text),
            source: format!(
                "wheelhouse:board:card-{}:{}",
                self.number
                    .map_or_else(|| self.id.clone(), |n| n.to_string()),
                self.digest
            ),
            pr_head: self.pr_head.clone(),
            if_rev: self.rev,
        }
    }
}

/// `owner/repo#N`, the one form the board's `pr:` ref takes.
fn canonical_pr(pr: &str) -> bool {
    let plain = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    let Some((repo, n)) = pr.split_once('#') else {
        return false;
    };
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    plain(owner)
        && plain(name)
        && !n.starts_with('0')
        && n.bytes().all(|b| b.is_ascii_digit())
        && n.parse::<u64>().is_ok()
}

/// A full commit id: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits. A short
/// or arbitrary pin is never shown as the head approved.
fn full_head(h: &str) -> bool {
    matches!(h.len(), 40 | 64) && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Where Approve would take a card, from one card read.
struct Gate {
    to: String,
    /// For a merge: the pull request the card's refs name, `owner/repo#N`.
    pr: Option<String>,
    pr_head: Option<String>,
}

/// A comment being written in the open card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Compose {
    text: String,
    /// Index into [`CommentKind::WRITTEN`].
    kind: usize,
    /// The id of the open question or blocker it resolves. Held by id, not
    /// by place: the card can change under the draft, and a different ask
    /// must never be resolved without a new choice.
    answers: Option<String>,
}

/// One line of the card list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The board's stable card id; empty if the reply had none. What a row is
    /// when its title or number changes (the web page's mirror keys on it).
    pub id: String,
    pub title: String,
    pub detail: String,
    pub picked: bool,
}

/// One entry of the column strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub label: String,
    pub count: usize,
    pub picked: bool,
}

/// One open milestone's progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stone {
    pub title: String,
    pub done: u64,
    pub total: u64,
    pub blocked: u64,
}

/// What the painter draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub project: String,
    /// Cards waiting on Nano, as the board tags them, and how many in all.
    pub needs: Vec<Line>,
    pub needs_total: usize,
    pub stones: Vec<Stone>,
    pub heads: Vec<Head>,
    pub lines: Vec<Line>,
    pub status: Status,
    /// The open card as text lines; replaces the panels and cards.
    pub detail: Option<Vec<String>>,
    /// What draws this board, `GPU` or `CPU`, as the host says; shown in the
    /// header so it is never a guess. `None`: not said.
    pub backend: Option<&'static str>,
    /// What floats over the tab: the move choice, the comment draft, the
    /// board's last word.
    pub over: Over,
}

/// What floats over the open card (card #1885): glass in the glass look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Over {
    /// The board's last word on a write, or that one is out.
    pub toast: Option<String>,
    /// The columns the open card can move to.
    pub popover: Option<Popover>,
    /// The comment being written.
    pub sheet: Option<Sheet>,
}

/// The move choice: every column but the card's own, the target marked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popover {
    pub rows: Vec<(String, bool)>,
    pub hint: &'static str,
}

/// The comment draft: its heading, the keys, and the text typed so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub title: String,
    pub hint: String,
    pub text: String,
}

/// What is known of the board's event log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Log {
    /// Not looked at yet.
    #[default]
    Unchecked,
    /// Looked at and holding no events.
    Empty,
    /// Seen up to this cursor.
    At(String),
}

#[derive(Debug, Default)]
pub struct Tab {
    projects: Vec<String>,
    project: usize,
    columns: Vec<Column>,
    cards: Vec<Card>,
    needs: Vec<Card>,
    stones: Vec<Milestone>,
    /// What a read in progress has so far. It replaces the above only when
    /// the whole read ends, so a failure keeps one consistent snapshot.
    fresh: Vec<Card>,
    fresh_needs: Vec<Card>,
    /// Columns of a read in progress; swapped in with `fresh`, never alone.
    fresh_cols: Option<Vec<Column>>,
    col: usize,
    row: usize,
    /// The project's first full read has been shown: until then the column
    /// strip opens on the first column that holds a card.
    landed: bool,
    step: Option<Step>,
    /// The cursors the read in progress has followed.
    seen: Vec<String>,
    failed: Option<String>,
    /// Where the board's event log was last seen.
    log: Log,
    /// The board moved on since the snapshot: read it again until that works.
    stale: bool,
    /// The card open in the detail view, if any.
    open: Option<(String, Detail)>,
    /// The id of the card whose detail is being read.
    asking: Option<String>,
    /// The column id the open card would move to; the next one if unset.
    target: Option<String>,
    /// A move waiting for Nano's confirm.
    moving: Option<Write>,
    /// The move out, until the board answers.
    writing: Option<Write>,
    /// The board's last word on a write, shown in the open card.
    notice: Option<String>,
    /// A reopen's read was held back while a write was out: one read is owed
    /// when the write settles, whatever its answer (even a confirmed refusal).
    owed: bool,
    /// The board's word on a write that settled with no card open (the tab
    /// was hidden meanwhile); kept through the re-read, cleared by the next key.
    late: Option<String>,
    /// The comment being written, if any; while set the tab takes typed text.
    compose: Option<Compose>,
    /// A write the last key asked for; the host takes and sends it once.
    outbox: Option<Write>,
    /// What the credential may do; unknown until `board_whoami` answers.
    access: Option<Access>,
    /// An Approve readback waiting for Nano's confirm.
    approving: Option<Readback>,
}

impl Tab {
    /// Whether a read is out.
    pub fn busy(&self) -> bool {
        self.step.is_some()
    }

    /// Whether a write is out, waiting for the board's answer.
    pub fn writing(&self) -> bool {
        self.writing.is_some()
    }

    /// Whether the snapshot is known to be behind the board.
    pub fn stale(&self) -> bool {
        self.stale
    }

    /// Whether anything was read yet.
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    /// Drop the read out (the tab was hidden); what was read stays. A write
    /// already sent stays too, and so does the wait for its answer: it is
    /// settled by [`Tab::wrote`] whenever it lands, and never sent again.
    pub fn cancel(&mut self) {
        self.step = self.writing.as_ref().map(|_| Step::Write);
        self.open = None;
        self.outbox = None;
        self.forget_move();
        self.drop_fresh();
    }

    /// Drop the choice, a confirm, the draft and the notice. A write already out stays:
    /// its answer must still be settled ([`Tab::wrote`]) after Nano left the card.
    fn forget_move(&mut self) {
        self.target = None;
        self.moving = None;
        self.approving = None;
        self.notice = None;
        self.compose = None;
    }

    fn drop_fresh(&mut self) {
        self.fresh.clear();
        self.fresh_needs.clear();
        self.fresh_cols = None;
    }

    /// Start reading everything again, keeping what is shown until it ends.
    /// `None` while a read is out.
    pub fn start(&mut self) -> Option<Read> {
        if self.busy() {
            self.owed |= self.writing.is_some();
            return None;
        }
        self.failed = None;
        self.seen.clear();
        self.step = Some(Step::Projects);
        Some(Read::Projects)
    }

    /// A key: `Some(read)` when it asks the board for something.
    pub fn key(&mut self, key: Key) -> Option<Read> {
        // A failed read shown beside it keeps it: the outcome must not be lost to the error.
        if self.failed.is_none() {
            self.late = None;
        }
        if self.compose.is_some() {
            self.key_composing(key);
            return None;
        }
        if self.open.is_some() {
            return self.key_in_detail(key);
        }
        match key {
            Key::Enter => return self.open_picked(),
            Key::Up => self.row = self.row.saturating_sub(1),
            Key::Down => self.row = (self.row + 1).min(self.in_column().saturating_sub(1)),
            Key::Left => self.go(self.col.saturating_sub(1)),
            Key::Right => self.go((self.col + 1).min(self.columns.len().saturating_sub(1))),
            Key::Refresh => return self.start(),
            Key::Cycle => return self.cycle(),
            Key::Backspace | Key::Escape | Key::Approve => {}
        }
        None
    }

    /// Whether the cards are listed: no card is open or loading and no comment is being
    /// written. The pointer picks only then; an open card keeps the keys.
    fn listing(&self) -> bool {
        self.compose.is_none() && self.open.is_none() && !self.busy()
    }

    /// A click on column `col` of the strip: pick it. Only picks; nothing
    /// is read, opened or written.
    pub fn pick_column(&mut self, col: usize) {
        if self.listing() && col < self.columns.len() {
            self.go(col);
        }
    }

    /// A click on card row `row` of the picked column: pick it. Only picks;
    /// opening it stays Enter's.
    pub fn pick_row(&mut self, row: usize) {
        if self.listing() && row < self.in_column() {
            self.row = row;
        }
    }

    /// The wheel: move the pick `rows` down (negative: up), within the column.
    pub fn wheel(&mut self, rows: isize) {
        if self.listing() {
            let last = self.in_column().saturating_sub(1);
            self.row = self.row.saturating_add_signed(rows).min(last);
        }
    }

    /// Keys while a card is open: Left goes back, Enter writes a comment, Refresh reads all
    /// again, a new project closes it; the rest do nothing.
    fn key_in_detail(&mut self, key: Key) -> Option<Read> {
        self.notice = None;
        match key {
            Key::Left => self.close_detail(),
            Key::Enter => self.start_compose(),
            Key::Approve => return self.begin_approve(),
            Key::Backspace | Key::Escape => {}
            Key::Refresh => return self.start(),
            Key::Cycle => {
                self.close_detail();
                return self.cycle();
            }
            Key::Up => self.step_target(false),
            Key::Down => self.step_target(true),
            Key::Right => self.ask_move(),
        }
        None
    }

    /// Whether the tab is taking typed text (a comment is being written).
    pub fn captures_text(&self) -> bool {
        self.compose.is_some()
    }

    /// Open the compose box on the open card, if the credential may comment.
    fn start_compose(&mut self) {
        if self.busy() || self.open.is_none() {
            return;
        }
        match &self.access {
            Some(a) if a.allows(super::write::Kind::Comment) => {
                self.compose = Some(Compose::default());
            }
            Some(_) => self.notice = Some("Read-only: this credential cannot comment.".into()),
            None => self.notice = Some("Not ready: what this credential may do is unknown.".into()),
        }
    }

    /// Typed or composed text for the draft. One line: line breaks and other
    /// control characters are dropped. Nothing while a comment is out.
    pub fn text(&mut self, text: &str) {
        if matches!(self.step, Some(Step::Write)) {
            return;
        }
        if let Some(c) = &mut self.compose {
            c.text.extend(text.chars().filter(|ch| !ch.is_control()));
            self.notice = None;
        }
    }

    /// Keys while a comment is being written. Nothing changes while it is out.
    fn key_composing(&mut self, key: Key) {
        if matches!(self.step, Some(Step::Write)) {
            return;
        }
        let ids: Vec<String> = self.open.as_ref().map_or_else(Vec::new, |(_, d)| {
            d.open_asks().iter().filter_map(|n| n.id.clone()).collect()
        });
        let Some(c) = &mut self.compose else {
            return;
        };
        let cycle = |at: usize, n: usize, forward: bool| {
            if forward {
                (at + 1) % n
            } else {
                (at + n - 1) % n
            }
        };
        match key {
            Key::Escape => {
                self.compose = None;
                self.notice = None;
            }
            Key::Approve => {}
            Key::Backspace => {
                c.text.pop();
            }
            Key::Up | Key::Down => {
                c.kind = cycle(c.kind, CommentKind::WRITTEN.len(), key == Key::Down);
            }
            // None, then each open ask, then None again. A choice that is no
            // longer open counts as none.
            Key::Left | Key::Right => {
                let at = c
                    .answers
                    .as_ref()
                    .and_then(|a| ids.iter().position(|i| i == a));
                let slot = cycle(at.map_or(0, |i| i + 1), ids.len() + 1, key == Key::Right);
                c.answers = slot.checked_sub(1).and_then(|i| ids.get(i).cloned());
            }
            Key::Enter => self.send_comment(),
            Key::Refresh | Key::Cycle => {}
        }
    }

    /// Queue the draft as one `card_comment`. Nothing is sent for an empty
    /// draft or while another call is out; the draft stays until the board
    /// has answered.
    fn send_comment(&mut self) {
        if self.busy() {
            if self.compose.is_some() {
                self.notice = Some("Not sent: a read is out. Press Enter again.".into());
            }
            return;
        }
        let (Some(c), Some((id, d))) = (&self.compose, &self.open) else {
            return;
        };
        let text = c.text.trim();
        if text.is_empty() {
            self.notice = Some("Nothing to send: type a comment first.".into());
            return;
        }
        if let Some(a) = &c.answers
            && !d.open_asks().iter().any(|n| n.id.as_deref() == Some(a))
        {
            self.notice = Some(
                "Not sent: the question or blocker you chose is no longer open. Choose again."
                    .into(),
            );
            if let Some(c) = &mut self.compose {
                c.answers = None;
            }
            return;
        }
        let resolves = c.answers.clone();
        let w = Write::Comment {
            id: id.clone(),
            text: text.to_owned(),
            kind: CommentKind::WRITTEN[c.kind],
            resolves,
        };
        self.notice = None;
        self.step = Some(Step::Write);
        self.writing = Some(w.clone());
        self.outbox = Some(w);
    }

    /// The write the last key asked for, taken once by the host.
    pub fn outgoing(&mut self) -> Option<Write> {
        self.outbox.take()
    }

    /// The column the open card would move to: the one picked, else the one
    /// after its own (the one before, from the last).
    fn target(&self) -> Option<&Column> {
        let (_, d) = self.open.as_ref()?;
        let at = self.columns.iter().position(|c| c.id == d.column)?;
        let picked = self.target.as_deref().filter(|t| *t != d.column);
        picked
            .and_then(|t| self.columns.iter().find(|c| c.id == t))
            .or_else(|| self.columns.get(at + 1))
            .or_else(|| at.checked_sub(1).and_then(|i| self.columns.get(i)))
    }

    /// Pick the next (or previous) column other than the card's own.
    fn step_target(&mut self, forward: bool) {
        let Some((_, d)) = &self.open else {
            return;
        };
        let Some(now) = self.target().map(|c| c.id.as_str()) else {
            return;
        };
        let ids: Vec<&String> = self
            .columns
            .iter()
            .map(|c| &c.id)
            .filter(|id| **id != d.column)
            .collect();
        let Some(i) = ids.iter().position(|id| **id == now) else {
            return;
        };
        let n = ids.len();
        let j = if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
        self.target = Some(ids[j].clone());
    }

    /// Ask for the confirm of the move the open card shows. Nothing is sent
    /// here, and not while a read or write is out.
    fn ask_move(&mut self) {
        if self.busy() || self.approving.is_some() {
            return;
        }
        match &self.access {
            Some(a) if a.allows(Kind::Move) => {}
            Some(_) => {
                self.notice = Some("Read-only: this credential cannot move cards.".into());
                return;
            }
            None => {
                self.notice = Some("Not ready: what this credential may do is unknown.".into());
                return;
            }
        }
        let Some((id, d)) = &self.open else {
            return;
        };
        let (Some(to), Some(if_rev)) = (self.target(), d.rev) else {
            self.notice =
                Some("Not moved: no column to move to, or no revision to fence on.".into());
            return;
        };
        self.moving = Some(Write::Move {
            id: id.clone(),
            to: to.id.clone(),
            state: None,
            if_rev,
        });
    }

    /// Where Approve would take the open card: the board's pending filing if
    /// it holds one, else the one gate the board marks out of its column.
    /// `None` when the board marks no gate or more than one, when pending
    /// filings disagree, or, for a merge (into Done), unless the card's refs
    /// name exactly one canonical pull request and the pending filing gives one
    /// full head (the tab never picks or repairs). Both come from this one card
    /// read: the PR from the refs, the head only from the pending filing.
    fn gate_of(&self, d: &Detail) -> Option<Gate> {
        let (to, filed) = match d.waiting.first() {
            Some(first) => {
                if !d.waiting.iter().all(|w| w == first) {
                    return None;
                }
                (first.to.clone(), first.pr_head.clone())
            }
            None => {
                let col = self.columns.iter().find(|c| c.id == d.column)?;
                match col.gates.as_slice() {
                    [to] => (to.clone(), None),
                    _ => return None,
                }
            }
        };
        if to != "done" {
            return Some(Gate {
                to,
                pr: None,
                pr_head: filed,
            });
        }
        // A merge names exactly one canonical PR from the card's refs and one
        // full head from the pending filing, all from this read; anything
        // malformed, missing, short or conflicting is withheld. A head is never
        // taken from a ref: the board writes none.
        let mut prs: Vec<&str> = d.prs.iter().map(|p| p.pr.as_str()).collect();
        prs.sort_unstable();
        prs.dedup();
        let ([pr], Some(head)) = (prs.as_slice(), filed.as_deref()) else {
            return None;
        };
        (canonical_pr(pr) && full_head(head)).then(|| Gate {
            to,
            pr: Some((*pr).to_owned()),
            pr_head: Some(head.to_owned()),
        })
    }

    fn no_gate(d: &Detail) -> String {
        let name = d.number.map_or("This card".into(), |n| format!("#{n}"));
        format!(
            "{name} has no single gate to approve (none marked, several, pending filings that differ, or a merge without exactly one valid pull request and full head)."
        )
    }

    /// `A` on the open card: read the card back for the confirm. Nothing is
    /// written yet. `None` with a read out, no gate, or a credential that may
    /// not approve (or is not known yet).
    fn begin_approve(&mut self) -> Option<Read> {
        if self.busy() || self.moving.is_some() || self.approving.is_some() {
            return None;
        }
        let (id, d) = self.open.as_ref()?;
        match &self.access {
            Some(a) if a.allows(Kind::Approve) => {}
            Some(_) => {
                self.notice = Some("Read-only: this credential cannot approve.".into());
                return None;
            }
            None => {
                self.notice = Some("Not ready: what this credential may do is unknown.".into());
                return None;
            }
        }
        if self.gate_of(d).is_none() {
            self.notice = Some(Self::no_gate(d));
            return None;
        }
        let id = id.clone();
        self.failed = None;
        self.asking = Some(id.clone());
        self.step = Some(Step::Readback);
        Some(Read::Card { id })
    }

    /// The fresh read the confirm is drawn from. The card may have moved on
    /// since it was opened, so the gate is worked out again from this read.
    fn got_readback(&mut self, body: &str) -> Option<Read> {
        let d = match view::detail(body) {
            Ok(d) => d,
            Err(e) => return self.fail(e.to_string()),
        };
        let id = self.asking.take().unwrap_or_default();
        self.step = None;
        let Some(rev) = d.rev else {
            self.notice = Some("Not approved: the board gave no revision to bind it to.".into());
            self.open = Some((id, d));
            return None;
        };
        let Some(Gate { to, pr, pr_head }) = self.gate_of(&d).filter(|_| !d.digest.is_empty())
        else {
            self.notice = Some(Self::no_gate(&d));
            self.open = Some((id, d));
            return None;
        };
        let name = d.number.map_or_else(|| id.clone(), |n| format!("#{n}"));
        let mut text = format!(
            "{name}  {}\nGate: {} to {}",
            d.title,
            self.label(&d.column),
            self.label(&to)
        );
        if let Some(p) = &pr {
            text.push_str(&format!("\nPull request: {p}"));
        }
        if let Some(h) = &pr_head {
            text.push_str(&format!("\nPull request head: {h}"));
        }
        self.approving = Some(Readback {
            id: id.clone(),
            number: d.number,
            to,
            digest: d.digest.clone(),
            rev,
            pr_head,
            text,
        });
        self.open = Some((id, d));
        None
    }

    fn label(&self, column: &str) -> String {
        self.columns
            .iter()
            .find(|c| c.id == column)
            .map_or_else(|| column.to_owned(), |c| c.label.clone())
    }

    /// The confirm to show now (title, body): "Move #n to Column?". The
    /// window answers it through [`Tab::pick`].
    pub fn confirm(&self) -> Option<(String, String, &'static str)> {
        if let Some(rb) = &self.approving {
            let title = format!("Approve {}?", rb.name());
            return Some((title, rb.text.clone(), "Approve"));
        }
        let Write::Move { to, .. } = self.moving.as_ref()? else {
            return None;
        };
        let (_, d) = self.open.as_ref()?;
        let card = d
            .number
            .map_or_else(|| d.title.clone(), |n| format!("#{n}"));
        Some((
            "Move card".into(),
            format!("Move {card} to {}?", self.label(to)),
            "Move",
        ))
    }

    /// Button `n` of the confirm: `1` sends the move, anything else cancels.
    /// The write returned is sent once; nothing here resends it.
    pub fn pick(&mut self, n: usize) -> Option<Write> {
        if n == 1 && self.busy() && (self.approving.is_some() || self.moving.is_some()) {
            // Never drop a confirmed write: the confirm stays for another press.
            self.notice = Some("Not sent: a read is out. Confirm again.".into());
            return None;
        }
        let w = match self.approving.take() {
            Some(rb) => rb.write(),
            None => self.moving.take()?,
        };
        if n != 1 {
            return None;
        }
        self.step = Some(Step::Write);
        self.writing = Some(w.clone());
        Some(w)
    }

    /// The board's answer to the write out. A move the board refused is
    /// shown as it came; an accepted one, an unknown outcome or a stale
    /// `if_rev` leads to one read of the card and never a second write.
    pub fn wrote(&mut self, reply: &Reply) -> Option<Read> {
        let w = self.writing.take()?;
        self.step = None;
        let settled = w.settle(reply);
        let said = self.said(&w, &settled);
        self.target = None;
        if matches!((&w, &settled), (Write::Comment { .. }, Settled::Done)) {
            self.compose = None;
        }
        let next = w.after(&settled);
        // The host reads once if the answer itself asks for no read.
        let owed = std::mem::take(&mut self.owed);
        if next.is_some() || owed {
            self.stale = true;
        }
        if self.open.is_none() {
            // Nano left the card: the answer goes in the status line, and the
            // next poll reads the lists again; no card is reopened.
            if !matches!(settled, Settled::Done | Settled::Approved { .. }) {
                self.failed = Some(said.clone());
            }
            self.late = Some(said);
            return None;
        }
        self.notice = Some(said);
        if let Some(Read::Card { id }) = &next {
            self.asking = Some(id.clone());
            self.step = Some(Step::Detail);
        }
        next
    }

    /// What the tab tells Nano about a settled move.
    fn said(&self, w: &Write, settled: &Settled) -> String {
        match (w, settled) {
            (Write::Comment { .. }, Settled::Done | Settled::Approved { .. }) => {
                "Comment posted.".into()
            }
            (Write::Comment { .. }, Settled::Refused(why)) => format!("Not posted: {why}"),
            (Write::Comment { .. }, Settled::Stale) => {
                "Not posted: the card changed. Read again.".into()
            }
            (Write::Comment { .. }, Settled::Unknown(why)) => format!(
                "Unknown: the board did not confirm the comment ({why}). \
                 The card is read again; check it before sending again."
            ),
            (Write::Approve { .. }, Settled::Approved { moved: true } | Settled::Done) => {
                "Approved: the card moved.".into()
            }
            (Write::Approve { .. }, Settled::Approved { moved: false }) => {
                "Approval recorded; the board holds it until its own confirmation.".into()
            }
            (Write::Approve { .. }, Settled::Refused(why)) => format!("Not approved: {why}"),
            (Write::Approve { .. }, Settled::Stale) => {
                "Not approved: the card changed since it was read back. Read it again.".into()
            }
            (Write::Approve { .. }, Settled::Unknown(why)) => format!(
                "Unknown: the board did not confirm the approval ({why}). \
                 The card is read again; check it before approving again."
            ),
            (Write::Move { to, .. }, Settled::Done | Settled::Approved { .. }) => {
                format!("Moved to {}.", self.label(to))
            }
            (_, Settled::Refused(why)) => format!("Not moved: {why}"),
            (_, Settled::Stale) => {
                "Not moved: the card changed since you read it. Read again.".into()
            }
            (_, Settled::Unknown(why)) => format!(
                "Unknown: the board did not confirm the move ({why}). \
                 The card is read again; check it before moving again."
            ),
            (_, Settled::Done | Settled::Approved { .. }) => "Done.".into(),
        }
    }

    /// The board's last word, or that a write is out.
    fn toast(&self) -> Option<String> {
        if let Some(n) = &self.notice {
            return Some(n.clone());
        }
        if !matches!(self.step, Some(Step::Write)) {
            return None;
        }
        let doing = match self.writing.as_ref().map(Write::kind) {
            Some(Kind::Comment) => "Commenting",
            Some(Kind::Approve) => "Approving",
            Some(Kind::InboxAct) => "Acting",
            Some(Kind::Move) | None => "Moving",
        };
        Some(format!("{doing}: waiting for the board."))
    }

    /// The columns the open card can move to, while none is out.
    fn popover(&self) -> Option<Popover> {
        let (_, d) = self.open.as_ref()?;
        if matches!(self.step, Some(Step::Write)) {
            return None;
        }
        if !self.access.as_ref().is_some_and(|a| a.allows(Kind::Move)) {
            return None;
        }
        let to = self.target()?;
        let rows = self
            .columns
            .iter()
            .filter(|c| c.id != d.column)
            .map(|c| (c.label.clone(), c.id == to.id))
            .collect();
        Some(Popover {
            rows,
            hint: "Up and Down choose, Right moves",
        })
    }

    /// The hint for the compose box, shown in the card while none is open.
    fn compose_hint(&self) -> Vec<String> {
        match &self.access {
            _ if self.compose.is_some() => Vec::new(),
            Some(a) if a.allows(super::write::Kind::Comment) => {
                vec!["Enter: write a comment".into()]
            }
            Some(_) => vec!["Read-only: this credential cannot comment.".into()],
            None => Vec::new(),
        }
    }

    /// The comment being written, as a sheet over the card.
    fn compose_sheet(&self, d: &Detail) -> Option<Sheet> {
        let c = self.compose.as_ref()?;
        let kind = CommentKind::WRITTEN[c.kind].name();
        let asks = d.open_asks();
        let answers = match c
            .answers
            .as_ref()
            .and_then(|a| asks.iter().find(|n| n.id.as_deref() == Some(a)))
        {
            Some(n) => format!(
                "resolves {} by {}: {}",
                n.kind,
                n.by,
                n.text.replace('\n', " ")
            ),
            None => "resolves nothing".into(),
        };
        let wait = if matches!(self.step, Some(Step::Write)) {
            "  (sending: waiting for the board)"
        } else {
            ""
        };
        Some(Sheet {
            title: format!("Comment: {kind}, {answers}{wait}"),
            hint: "Up and Down: kind  ·  Left and Right: what it resolves  ·  Enter: send  ·  Esc: discard"
                .into(),
            text: format!("> {}_", c.text),
        })
    }

    /// Go back to the list. A reread of the card still out is dropped, so its
    /// reply cannot open the card again.
    fn close_detail(&mut self) {
        self.open = None;
        self.forget_move();
        if matches!(self.step, Some(Step::Detail | Step::Readback)) {
            self.step = None;
            self.asking = None;
        }
    }

    /// Read the picked card's detail. `None` with no card or a read out.
    fn open_picked(&mut self) -> Option<Read> {
        if self.busy() {
            return None;
        }
        let card = self.column_cards(self.col).nth(self.row)?;
        let id = match (card.id.is_empty(), card.number) {
            (false, _) => card.id.clone(),
            (true, Some(n)) => n.to_string(),
            (true, None) => return None,
        };
        self.failed = None;
        self.asking = Some(id.clone());
        self.step = Some(Step::Detail);
        Some(Read::Card { id })
    }

    fn got_detail(&mut self, body: &str) -> Option<Read> {
        match view::detail(body) {
            Ok(d) => {
                let id = self.asking.take().unwrap_or_default();
                self.open = Some((id, d));
                self.step = None;
                None
            }
            Err(e) => self.fail(e.to_string()),
        }
    }

    fn go(&mut self, col: usize) {
        if col != self.col {
            self.col = col;
            self.row = 0;
        }
    }

    /// The next project, read afresh; columns are the board's, not the project's.
    fn cycle(&mut self) -> Option<Read> {
        if self.busy() || self.projects.len() < 2 {
            return None;
        }
        self.project = (self.project + 1) % self.projects.len();
        self.cards.clear();
        self.needs.clear();
        self.stones.clear();
        self.drop_fresh();
        self.col = 0;
        self.row = 0;
        self.landed = false;
        self.failed = None;
        self.seen.clear();
        self.step = Some(Step::Cards);
        Some(self.page(None, None))
    }

    fn page(&self, tag: Option<&str>, cursor: Option<String>) -> Read {
        Read::Cards {
            project: self.projects[self.project].clone(),
            column: None,
            tag: tag.map(str::to_owned),
            cursor,
        }
    }

    /// The reply to the read out: its body, or the board's reason. Returns the
    /// next read, if any. A reply with no read out is dropped.
    pub fn reply(&mut self, reply: Result<&str, &str>) -> Option<Read> {
        let step = self.step?;
        let body = match reply {
            Ok(body) => body,
            Err(why) => return self.fail(why.to_owned()),
        };
        match step {
            Step::Projects => self.got_projects(body),
            Step::Columns => self.got_columns(body),
            Step::Cards => self.got_cards(body),
            Step::Needs(n) => self.got_needs(n, body),
            Step::Milestones => self.got_milestones(body),
            Step::Events => self.got_events(body),
            Step::Detail => self.got_detail(body),
            Step::Write => None,
            Step::Whoami => self.got_whoami(body),
            Step::Readback => self.got_readback(body),
        }
    }

    /// Ask what changed since the last check. `None` while a read is out,
    /// before anything was read, or while a confirm or draft is open. The
    /// first check only notes where the log is.
    pub fn poll(&mut self) -> Option<Read> {
        // A stale snapshot (an uncertain write's reread failed) must still recover under a
        // kept draft: Refresh is ignored while composing, so the poll is the only way.
        let drafting = self.compose.is_some() && !self.stale;
        let pending = self.approving.is_some() || self.moving.is_some() || drafting;
        if self.busy() || self.is_empty() || pending {
            return None;
        }
        if self.stale {
            return self.start();
        }
        self.step = Some(Step::Events);
        Some(Read::Events {
            after: match &self.log {
                Log::At(c) => Some(c.clone()),
                Log::Unchecked | Log::Empty => None,
            },
        })
    }

    /// New events (or a lost cursor) mean the snapshot is stale: read it all
    /// again, keeping what is shown until that ends. A failed check keeps
    /// the data and says why.
    fn got_events(&mut self, body: &str) -> Option<Read> {
        let c = match view::changes(body) {
            Ok(c) => c,
            Err(e) => return self.fail(e.to_string()),
        };
        let first_entry = c.cursor.is_some() && self.log == Log::Empty;
        let log = match (c.cursor.clone(), &self.log) {
            (Some(n), _) => Log::At(n),
            (None, Log::At(_)) if !c.resync => self.log.clone(),
            (None, _) => Log::Empty,
        };
        // The first check has no log position older than the snapshot, so
        // changes made since that read would go unseen: read once more.
        // A tail of an empty log has no position to lose: only an entry counts.
        self.stale = match self.log {
            Log::Unchecked => true,
            Log::Empty => first_entry,
            Log::At(_) => c.stale(),
        };
        self.log = log;
        self.step = None;
        self.failed = None;
        if self.stale {
            return self.start();
        }
        None
    }

    /// What the credential may do. A bad answer leaves it unknown: the next
    /// full read asks again, and until then no write key is offered.
    fn got_whoami(&mut self, body: &str) -> Option<Read> {
        self.step = None;
        match Access::parse(body) {
            Ok(a) => self.access = Some(a),
            Err(e) => {
                self.failed = Some(format!("could not read what this credential may do: {e}"))
            }
        }
        None
    }

    fn fail(&mut self, why: String) -> Option<Read> {
        // A failed reread of the open card leaves its old text up: read it
        // all again at the next check.
        if matches!(self.step, Some(Step::Detail)) && self.open.is_some() {
            self.stale = true;
        }
        self.step = None;
        self.drop_fresh();
        self.failed = Some(why);
        None
    }

    fn got_projects(&mut self, body: &str) -> Option<Read> {
        let names = match view::projects(body) {
            Ok(n) if !n.is_empty() => n,
            Ok(_) => return self.fail("the board shows no projects to this credential".into()),
            Err(e) => return self.fail(e.to_string()),
        };
        // Keep the project the user is on across a refresh. If it is gone,
        // its cards go too, so they are never shown under another name.
        let on = self.projects.get(self.project).cloned();
        let kept = on.and_then(|p| names.iter().position(|n| *n == p));
        if kept.is_none() {
            self.cards.clear();
            self.needs.clear();
            self.stones.clear();
            self.col = 0;
            self.row = 0;
            self.landed = false;
        }
        self.project = kept.unwrap_or(0);
        self.projects = names;
        self.step = Some(Step::Columns);
        Some(Read::Columns)
    }

    fn got_columns(&mut self, body: &str) -> Option<Read> {
        match view::columns(body) {
            Ok(c) => self.fresh_cols = Some(c),
            Err(e) => return self.fail(e.to_string()),
        }
        self.fresh.clear();
        self.step = Some(Step::Cards);
        Some(self.page(None, None))
    }

    /// The next page of the read out, or `None` when it has no more. A
    /// cursor seen before, or past the page budget, fails the read.
    fn follow(
        &mut self,
        next: Option<String>,
        tag: Option<&str>,
    ) -> Result<Option<Read>, Option<Read>> {
        let Some(next) = next else {
            return Ok(None);
        };
        if self.seen.contains(&next) || self.seen.len() >= MAX_PAGES {
            return Err(self.fail("the board's card pages did not end".into()));
        }
        self.seen.push(next.clone());
        Ok(Some(self.page(tag, Some(next))))
    }

    fn got_cards(&mut self, body: &str) -> Option<Read> {
        let page = match view::cards(body) {
            Ok(p) => p,
            Err(e) => return self.fail(e.to_string()),
        };
        self.fresh.extend(page.cards);
        match self.follow(page.next, None) {
            Ok(Some(read)) => return Some(read),
            Err(stop) => return stop,
            Ok(None) => {}
        }
        self.seen.clear();
        self.step = Some(Step::Needs(0));
        Some(self.page(Some(NEEDS_TAGS[0]), None))
    }

    fn got_needs(&mut self, n: usize, body: &str) -> Option<Read> {
        let page = match view::cards(body) {
            Ok(p) => p,
            Err(e) => return self.fail(e.to_string()),
        };
        self.fresh_needs.extend(page.cards);
        match self.follow(page.next, Some(NEEDS_TAGS[n])) {
            Ok(Some(read)) => return Some(read),
            Err(stop) => return stop,
            Ok(None) => {}
        }
        self.seen.clear();
        if let Some(tag) = NEEDS_TAGS.get(n + 1) {
            self.step = Some(Step::Needs(n + 1));
            return Some(self.page(Some(tag), None));
        }
        self.step = Some(Step::Milestones);
        Some(Read::Milestones {
            project: self.projects[self.project].clone(),
        })
    }

    /// The last reply: the whole read is in, so it replaces what was shown.
    fn got_milestones(&mut self, body: &str) -> Option<Read> {
        let stones = match view::milestones(body) {
            Ok(m) => m,
            Err(e) => return self.fail(e.to_string()),
        };
        self.stones = stones.into_iter().filter(|m| !m.closed).collect();
        self.cards = std::mem::take(&mut self.fresh);
        self.stale = false;
        // A cards-only read (cycling projects) keeps the published layout.
        if let Some(c) = self.fresh_cols.take() {
            self.columns = c;
        }
        let found = std::mem::take(&mut self.fresh_needs);
        self.needs = self.waiting(found);
        self.step = None;
        if !std::mem::replace(&mut self.landed, true) {
            // Open on a column with something in it, not an empty Backlog.
            let first = (0..self.columns.len()).find(|&i| self.column_cards(i).next().is_some());
            self.col = first.unwrap_or(0);
        }
        self.col = self.col.min(self.columns.len().saturating_sub(1));
        self.row = self.row.min(self.in_column().saturating_sub(1));
        // What the credential may do is asked once, after the first full read.
        if self.access.is_none() {
            self.step = Some(Step::Whoami);
            return Some(Read::Whoami);
        }
        // The open card is part of what a refresh brings up to date.
        let (id, _) = self.open.as_ref()?;
        let id = id.clone();
        self.asking = Some(id.clone());
        self.step = Some(Step::Detail);
        Some(Read::Card { id })
    }

    /// Cards carrying either tag, once each by card id, as the board last
    /// had them, minus the ones in a done column: those no longer wait on
    /// anyone. The two tag reads may catch a card at different revisions, so
    /// the highest revision wins before anything is filtered. A tie or a
    /// missing revision counts against the card if any copy is done. Order
    /// is that of first sight.
    fn waiting(&self, found: Vec<Card>) -> Vec<Card> {
        let done = |c: &Card| {
            self.columns
                .iter()
                .any(|k| k.kind == "done" && k.id == c.column)
        };
        let mut out: Vec<Card> = Vec::new();
        for c in found {
            let Some(at) = out.iter().position(|o| !o.id.is_empty() && o.id == c.id) else {
                out.push(c);
                continue;
            };
            let old = &out[at];
            let newer = match (old.rev, c.rev) {
                (Some(a), Some(b)) if a != b => b > a,
                _ => done(&c) && !done(old),
            };
            if newer {
                out[at] = c;
            }
        }
        out.retain(|c| !done(c));
        out
    }

    fn column_cards(&self, i: usize) -> impl Iterator<Item = &Card> {
        let id = self.columns.get(i).map(|c| c.id.as_str());
        self.cards
            .iter()
            .filter(move |c| Some(c.column.as_str()) == id)
    }

    fn in_column(&self) -> usize {
        self.column_cards(self.col).count()
    }

    /// What to draw now.
    pub fn shown(&self) -> Shown {
        let heads = self
            .columns
            .iter()
            .enumerate()
            .map(|(i, c)| Head {
                label: c.label.clone(),
                count: self.column_cards(i).count(),
                picked: i == self.col,
            })
            .collect();
        let lines = self
            .column_cards(self.col)
            .enumerate()
            .map(|(i, c)| line(c, i == self.row))
            .collect();
        let status = match (&self.failed, &self.late, self.busy()) {
            (Some(why), Some(said), _) => Status::Failed(format!("{why} (earlier write: {said})")),
            (Some(why), None, _) => Status::Failed(why.clone()),
            (None, Some(said), _) => Status::Wrote(said.clone()),
            (None, None, true) => Status::Loading,
            (None, None, false) => Status::Ready,
        };
        let stones = self
            .stones
            .iter()
            .take(PANEL_ROWS)
            .map(|m| Stone {
                title: m.title.clone(),
                done: m.done,
                total: m.total,
                blocked: m.blocked,
            })
            .collect();
        Shown {
            project: self.projects.get(self.project).cloned().unwrap_or_default(),
            needs: self
                .needs
                .iter()
                .take(PANEL_ROWS)
                .map(|c| line(c, false))
                .collect(),
            needs_total: self.needs.len(),
            stones,
            heads,
            lines,
            status,
            detail: self.open.as_ref().map(|(_, d)| {
                let mut lines = detail_lines(d);
                let at = 2.min(lines.len());
                // The composer sits at the top with the notice: the card is
                // not scrolled, so a foot line could fall off the window.
                lines.splice(at..at, self.compose_hint());
                lines
            }),
            backend: None,
            over: Over {
                toast: self.open.as_ref().and(self.toast()),
                popover: self.popover(),
                sheet: self.open.as_ref().and_then(|(_, d)| self.compose_sheet(d)),
            },
        }
    }
}

/// The open card as one-line texts: facts first, then recent comments.
fn detail_lines(d: &Detail) -> Vec<String> {
    let mut out = vec![match d.number {
        Some(n) => format!("#{n}  {}", d.title),
        None => d.title.clone(),
    }];
    let mut at = vec![d.column.clone(), d.project.clone()];
    at.extend(d.claim.iter().map(|who| format!("claimed by {who}")));
    at.retain(|p| !p.is_empty());
    out.push(at.join("  ·  "));
    for (label, text) in [
        ("State", &d.state),
        ("Summary", &d.summary),
        ("Acceptance", &d.acceptance),
    ] {
        if !text.is_empty() {
            out.push(format!("{label}: {}", text.replace('\n', " ")));
        }
    }
    if !d.tags.is_empty() {
        out.push(format!("Tags: {}", d.tags.join(", ")));
    }
    if !d.notes.is_empty() {
        let more = match d.omitted {
            0 => String::new(),
            n => format!(" ({n} older not shown)"),
        };
        out.push(format!("Recent comments{more}"));
        for n in &d.notes {
            out.push(format!(
                "{} ({}): {}",
                n.by,
                n.kind,
                n.text.replace('\n', " ")
            ));
        }
    }
    out
}

fn line(c: &Card, picked: bool) -> Line {
    let title = match c.number {
        Some(n) => format!("#{n}  {}", c.title),
        None => c.title.clone(),
    };
    let mut parts = Vec::new();
    if let Some(who) = &c.claim {
        parts.push(format!("claimed by {who}"));
    }
    if !c.state.is_empty() {
        parts.push(c.state.clone());
    }
    if !c.tags.is_empty() {
        parts.push(c.tags.join(", "));
    }
    Line {
        id: c.id.clone(),
        title,
        detail: parts.join("  ·  "),
        picked,
    }
}

/// A key the tab understands, already mapped from the window's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Refresh,
    Cycle,
    /// Open the picked card; in an open card, start a comment; while one is
    /// being written, send it.
    Enter,
    /// While a comment is being written: delete the last character.
    Backspace,
    /// While a comment is being written: discard it.
    Escape,
    /// Read the open card back for approval. Never an approval by itself.
    Approve,
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECTS: &str = r#"{"projects":{"wheelhouse":{},"mill_board":{}}}"#;
    const COLUMNS: &str = r#"{"columns":[{"id":"ready","label":"Ready","kind":"queue"},
        {"id":"done","label":"Done","kind":"done"}]}"#;
    const PAGE1: &str = r#"{"cards":[
        {"number":1,"title":"One","project":"mill_board","column":"ready","claim":"a#1","tags":["x"]},
        {"number":2,"title":"Two","project":"mill_board","column":"ready","tags":[]}],
        "next_cursor":"c2"}"#;
    const PAGE2: &str = r#"{"cards":[
        {"number":3,"title":"Three","project":"mill_board","column":"done","tags":[]}]}"#;

    const NEEDS_A: &str = r#"{"cards":[
        {"id":"b2","number":2,"title":"Two","project":"mill_board","column":"ready","tags":["needs-nano"]},
        {"id":"b3","number":3,"title":"Three","project":"mill_board","column":"done","tags":["needs-nano"]}]}"#;
    const NEEDS_B: &str = r#"{"cards":[
        {"id":"b2","number":2,"title":"Two (renamed)","project":"mill_board","column":"ready","tags":["gate:owner"]},
        {"id":"b1","number":1,"title":"One","project":"mill_board","column":"ready","tags":["gate:owner"]}]}"#;
    const STONES: &str = r#"{"milestones":[
        {"title":"M1","done_ms":null,"progress":{"total":4,"done":1,"blocked":1,"ready_to_close":false}},
        {"title":"Old","done_ms":9,"progress":{"total":2,"done":2,"blocked":0,"ready_to_close":false}}]}"#;

    /// Replies to the reads after the cards: the two needs tags, then milestones.
    fn tail(t: &mut Tab) {
        assert!(
            matches!(t.reply(Ok(NEEDS_A)), Some(Read::Cards { tag: Some(g), .. }) if g == "gate:owner")
        );
        assert!(matches!(
            t.reply(Ok(NEEDS_B)),
            Some(Read::Milestones { .. })
        ));
        // The first full read ends by asking what the credential may do.
        if let Some(next) = t.reply(Ok(STONES)) {
            assert_eq!(next, Read::Whoami);
            assert_eq!(t.reply(Ok(WHO)), None);
        }
    }

    /// A signed-in credential that may comment.
    const WHO: &str = r#"{"authenticated":true,"capabilities":["comment"]}"#;

    /// A tab that finished its first read: project `mill_board`, 2 ready, 1 done.
    fn loaded() -> Tab {
        let mut t = Tab::default();
        assert_eq!(t.start(), Some(Read::Projects));
        assert_eq!(t.reply(Ok(PROJECTS)), Some(Read::Columns));
        assert!(matches!(
            t.reply(Ok(COLUMNS)),
            Some(Read::Cards { cursor: None, .. })
        ));
        let next = t.reply(Ok(PAGE1));
        assert!(matches!(&next, Some(Read::Cards { cursor: Some(c), .. }) if c == "c2"));
        assert!(
            matches!(t.reply(Ok(PAGE2)), Some(Read::Cards { tag: Some(n), .. }) if n == "needs-nano")
        );
        tail(&mut t);
        t
    }

    fn picked_row(t: &Tab) -> Option<usize> {
        t.shown().lines.iter().position(|l| l.picked)
    }

    #[test]
    fn a_click_picks_a_column_or_a_card_within_range_and_nothing_else() {
        let mut t = loaded();
        t.pick_row(1);
        assert_eq!(picked_row(&t), Some(1));
        t.pick_row(2);
        assert_eq!(picked_row(&t), Some(1), "past the last card: ignored");
        t.pick_column(1);
        assert!(t.shown().heads[1].picked);
        assert_eq!(
            picked_row(&t),
            Some(0),
            "a new column starts at its first card"
        );
        t.pick_column(9);
        assert!(t.shown().heads[1].picked, "past the last column: ignored");
        assert!(t.shown().detail.is_none(), "a click never opens a card");
    }

    #[test]
    fn the_wheel_moves_the_pick_within_the_column() {
        let mut t = loaded();
        t.wheel(1);
        assert_eq!(picked_row(&t), Some(1));
        t.wheel(5);
        assert_eq!(picked_row(&t), Some(1), "stops at the last card");
        t.wheel(-5);
        assert_eq!(picked_row(&t), Some(0), "stops at the first card");
        t.wheel(0);
        assert_eq!(picked_row(&t), Some(0));
    }

    #[test]
    fn the_pointer_leaves_an_open_card_and_a_comment_to_the_keys() {
        let mut t = loaded();
        let read = t.key(Key::Enter);
        assert!(read.is_some(), "Enter opens the picked card");
        let before = (
            picked_row(&t),
            t.shown().heads.iter().position(|h| h.picked),
        );
        t.pick_row(1);
        t.pick_column(1);
        t.wheel(1);
        assert_eq!(
            (
                picked_row(&t),
                t.shown().heads.iter().position(|h| h.picked)
            ),
            before
        );
    }

    #[test]
    fn reads_projects_columns_then_every_card_page() {
        let t = loaded();
        let s = t.shown();
        assert_eq!(s.status, Status::Ready);
        assert_eq!(s.project, "mill_board");
        assert_eq!(s.heads.iter().map(|h| h.count).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(s.lines[0].title, "#1  One");
        assert_eq!(s.lines[0].detail, "claimed by a#1  ·  x");
    }

    /// The same board with an empty Backlog column in front.
    const COLS3: &str = r#"{"columns":[{"id":"backlog","label":"Backlog","kind":"queue"},
        {"id":"ready","label":"Ready","kind":"queue"},
        {"id":"done","label":"Done","kind":"done"}]}"#;

    fn with_empty_backlog() -> Tab {
        let mut t = Tab::default();
        t.start();
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLS3));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        tail(&mut t);
        t
    }

    #[test]
    fn it_opens_on_the_first_column_with_cards_not_an_empty_one() {
        let t = with_empty_backlog();
        let s = t.shown();
        assert_eq!(
            s.heads.iter().map(|h| h.count).collect::<Vec<_>>(),
            [0, 2, 1]
        );
        assert_eq!(s.lines[0].title, "#1  One", "Ready is showing");
    }

    #[test]
    fn a_refresh_keeps_the_column_the_user_moved_to() {
        let mut t = with_empty_backlog();
        t.key(Key::Left);
        assert_eq!(t.shown().lines.len(), 0, "the user went back to Backlog");
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLS3));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        tail(&mut t);
        assert_eq!(t.shown().lines.len(), 0, "a refresh does not move them");
    }

    #[test]
    fn needs_nano_lists_each_tagged_card_once_and_not_the_done_ones() {
        let s = loaded().shown();
        let titles: Vec<_> = s.needs.iter().map(|l| l.title.as_str()).collect();
        assert_eq!(
            titles,
            ["#2  Two", "#1  One"],
            "once each; #3 is in a done column"
        );
        assert_eq!(s.needs_total, 2);
    }

    /// Needs replies for the two tags, then the milestones, after a loaded tab's refresh.
    fn needs_from(a: &str, b: &str) -> Vec<Card> {
        let mut t = loaded();
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        t.reply(Ok(a));
        t.reply(Ok(b));
        assert_eq!(t.reply(Ok(STONES)), None);
        t.needs
    }

    fn row(id: &str, rev: u64, title: &str, column: &str) -> String {
        format!(
            r#"{{"id":"{id}","rev":{rev},"number":5,"title":"{title}","project":"mill_board","column":"{column}","tags":[]}}"#
        )
    }

    fn cards(rows: &[String]) -> String {
        format!(r#"{{"cards":[{}]}}"#, rows.join(","))
    }

    #[test]
    fn a_newer_done_row_beats_an_older_ready_one_in_either_order() {
        let ready = cards(&[row("x", 1, "Five", "ready")]);
        let done = cards(&[row("x", 2, "Five", "done")]);
        assert!(needs_from(&ready, &done).is_empty(), "done seen second");
        assert!(needs_from(&done, &ready).is_empty(), "done seen first");
    }

    #[test]
    fn the_newest_row_gives_the_title_and_a_tie_with_a_done_copy_drops_the_card() {
        let old = cards(&[row("x", 1, "Old", "ready")]);
        let new = cards(&[row("x", 2, "New", "ready")]);
        let n = needs_from(&old, &new);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].title, "New");
        let n = needs_from(&new, &old);
        assert_eq!(n[0].title, "New", "whatever the order");
        let a = cards(&[row("x", 3, "Five", "ready")]);
        let b = cards(&[row("x", 3, "Five", "done")]);
        assert!(needs_from(&a, &b).is_empty(), "a tie leans to done");
        assert!(needs_from(&b, &a).is_empty());
    }

    #[test]
    fn needs_keep_the_order_they_were_first_seen_in() {
        let a = cards(&[row("a", 1, "A", "ready"), row("b", 1, "B", "ready")]);
        let b = cards(&[row("c", 1, "C", "ready"), row("a", 2, "A2", "ready")]);
        let titles: Vec<_> = needs_from(&a, &b).into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["A2", "B", "C"]);
    }

    #[test]
    fn progress_shows_open_milestones_only() {
        let s = loaded().shown();
        assert_eq!(s.stones.len(), 1);
        assert_eq!(
            (
                s.stones[0].title.as_str(),
                s.stones[0].done,
                s.stones[0].total,
                s.stones[0].blocked
            ),
            ("M1", 1, 4, 1)
        );
    }

    #[test]
    fn a_failure_in_the_last_read_keeps_the_whole_old_snapshot() {
        let mut t = loaded();
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(r#"{"cards":[]}"#));
        t.reply(Ok(r#"{"cards":[]}"#));
        t.reply(Ok(r#"{"cards":[]}"#));
        assert_eq!(t.reply(Err("HTTP 500")), None);
        let s = t.shown();
        assert!(matches!(s.status, Status::Failed(_)));
        assert_eq!((s.lines.len(), s.needs.len(), s.stones.len()), (2, 2, 1));
    }

    #[test]
    fn panels_show_at_most_three_rows_but_count_all() {
        let mut t = loaded();
        t.needs = (1..=5)
            .map(|n| Card {
                id: format!("id{n}"),
                rev: Some(1),
                number: Some(n),
                title: format!("c{n}"),
                project: "p".into(),
                column: "ready".into(),
                claim: None,
                tags: vec![],
                state: String::new(),
            })
            .collect();
        let s = t.shown();
        assert_eq!((s.needs.len(), s.needs_total), (PANEL_ROWS, 5));
    }

    #[test]
    fn keys_move_within_bounds_and_change_the_column() {
        let mut t = loaded();
        t.key(Key::Down);
        t.key(Key::Down);
        assert!(t.shown().lines[1].picked);
        t.key(Key::Up);
        t.key(Key::Up);
        assert!(t.shown().lines[0].picked);
        t.key(Key::Right);
        t.key(Key::Right);
        let s = t.shown();
        assert!(s.heads[1].picked && s.lines.len() == 1 && s.lines[0].picked);
        t.key(Key::Left);
        t.key(Key::Left);
        assert!(t.shown().heads[0].picked);
    }

    #[test]
    fn one_read_at_a_time() {
        let mut t = Tab::default();
        assert!(t.start().is_some());
        assert_eq!(t.start(), None);
        assert_eq!(t.key(Key::Refresh), None);
        assert_eq!(t.shown().status, Status::Loading);
    }

    #[test]
    fn a_failure_keeps_the_last_good_data_and_refresh_tries_again() {
        let mut t = loaded();
        assert_eq!(t.key(Key::Refresh), Some(Read::Projects));
        assert_eq!(t.reply(Err("HTTP 502")), None);
        let s = t.shown();
        assert_eq!(s.status, Status::Failed("HTTP 502".into()));
        assert_eq!(s.lines.len(), 2, "last good cards stay");
        assert_eq!(t.key(Key::Refresh), Some(Read::Projects));
        assert_eq!(t.shown().status, Status::Loading);
    }

    #[test]
    fn a_bad_page_midway_keeps_the_old_cards() {
        let mut t = loaded();
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(PAGE1));
        t.reply(Ok("not json"));
        let s = t.shown();
        assert!(matches!(s.status, Status::Failed(_)));
        assert_eq!(s.heads.iter().map(|h| h.count).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn no_projects_is_a_failure_not_an_empty_board() {
        let mut t = Tab::default();
        t.start();
        t.reply(Ok(r#"{"projects":{}}"#));
        assert!(matches!(t.shown().status, Status::Failed(_)));
        assert!(t.is_empty());
    }

    #[test]
    fn cycle_moves_to_the_next_project_and_reads_its_cards() {
        let mut t = loaded();
        let read = t.key(Key::Cycle);
        assert!(matches!(&read, Some(Read::Cards { project, .. }) if project == "wheelhouse"));
        assert!(
            t.shown().lines.is_empty(),
            "the other project's cards are dropped"
        );
        for _ in 0..3 {
            t.reply(Ok(r#"{"cards":[]}"#));
        }
        assert_eq!(t.reply(Ok(r#"{"milestones":[]}"#)), None);
        assert_eq!(t.shown().project, "wheelhouse");
        assert!(t.key(Key::Cycle).is_some());
    }

    #[test]
    fn a_changed_layout_with_a_failed_page_keeps_the_old_view_until_a_retry_succeeds() {
        let mut t = loaded();
        let old = t.shown();
        let layout = r#"{"columns":[{"id":"later","label":"Later","kind":"queue"}]}"#;
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(layout));
        assert!(t.reply(Ok(PAGE1)).is_some());
        assert_eq!(t.reply(Err("boom")), None);
        let s = t.shown();
        assert!(matches!(s.status, Status::Failed(_)));
        let labels = |s: &Shown| {
            s.heads
                .iter()
                .map(|h| (h.label.clone(), h.count))
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&s), labels(&old), "old labels and counts");
        assert_eq!(s.lines.len(), old.lines.len(), "old rows");
        // A retry that succeeds swaps columns and cards together.
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(layout));
        let page = r#"{"cards":[{"number":9,"title":"Nine","project":"mill_board","column":"later","tags":[]}]}"#;
        assert!(t.reply(Ok(page)).is_some());
        tail(&mut t);
        let s = t.shown();
        assert_eq!(labels(&s), [("Later".to_string(), 1)]);
        assert_eq!(s.lines[0].title, "#9  Nine");
    }

    #[test]
    fn cycling_projects_keeps_the_published_columns() {
        let mut t = loaded();
        t.key(Key::Cycle);
        let page = r#"{"cards":[{"number":7,"title":"Seven","project":"wheelhouse","column":"ready","tags":[]}]}"#;
        assert!(t.reply(Ok(page)).is_some());
        tail(&mut t);
        let s = t.shown();
        assert_eq!(s.heads.iter().map(|h| h.count).collect::<Vec<_>>(), [1, 0]);
        assert_eq!(s.lines[0].title, "#7  Seven");
    }

    #[test]
    fn nothing_is_polled_before_the_first_read_ends_or_while_one_is_out() {
        let mut t = Tab::default();
        assert_eq!(t.poll(), None);
        t.start();
        assert_eq!(t.poll(), None, "a read is out");
    }

    /// Finish the read that `start` began (its first read, `Projects`, is out).
    fn reread(t: &mut Tab) {
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        tail(t);
    }

    #[test]
    fn a_poll_rereads_only_when_the_log_moved() {
        let mut t = loaded();
        assert_eq!(t.poll(), Some(Read::Events { after: None }));
        let quiet = r#"{"events":[],"cursor":"7","resync":false}"#;
        assert_eq!(
            t.reply(Ok(quiet)),
            Some(Read::Projects),
            "the first check read the log after the snapshot: read once more"
        );
        reread(&mut t);
        let next = Read::Events {
            after: Some("7".into()),
        };
        assert_eq!(t.poll(), Some(next));
        assert_eq!(t.reply(Ok(quiet)), None, "nothing new");
        t.poll();
        let moved = r#"{"events":[{"id":8}],"cursor":"8","resync":false}"#;
        assert_eq!(t.reply(Ok(moved)), Some(Read::Projects), "a new event");
        assert!(t.busy());
        assert_eq!(t.shown().lines.len(), 2, "what was shown stays meanwhile");
    }

    #[test]
    fn an_empty_log_is_polled_quietly_until_its_first_event() {
        let mut t = loaded();
        t.poll();
        let empty = r#"{"events":[],"cursor":null,"resync":false}"#;
        assert_eq!(
            t.reply(Ok(empty)),
            Some(Read::Projects),
            "the baseline read"
        );
        reread(&mut t);
        assert_eq!(t.poll(), Some(Read::Events { after: None }));
        assert_eq!(t.reply(Ok(empty)), None, "still empty: quiet");
        t.poll();
        assert_eq!(t.reply(Ok(empty)), None, "and again");
        t.poll();
        let first = r#"{"events":[],"cursor":"1","resync":false}"#;
        assert_eq!(t.reply(Ok(first)), Some(Read::Projects), "the first event");
        reread(&mut t);
        let next = Read::Events {
            after: Some("1".into()),
        };
        assert_eq!(t.poll(), Some(next));
    }

    #[test]
    fn a_gone_cursor_on_an_empty_log_rereads_once() {
        let mut t = loaded();
        t.poll();
        t.reply(Ok(r#"{"events":[],"cursor":"7","resync":false}"#));
        reread(&mut t);
        t.poll();
        let gone = r#"{"events":[],"cursor":null,"resync":true}"#;
        assert_eq!(t.reply(Ok(gone)), Some(Read::Projects), "one resync");
        reread(&mut t);
        assert_eq!(t.poll(), Some(Read::Events { after: None }), "now it tails");
        let quiet = r#"{"events":[],"cursor":null,"resync":false}"#;
        assert_eq!(
            t.reply(Ok(quiet)),
            None,
            "a quiet empty reply rereads nothing"
        );
    }

    #[test]
    fn a_failed_refresh_is_retried_by_the_next_quiet_poll() {
        let mut t = loaded();
        t.poll();
        t.reply(Ok(r#"{"events":[],"cursor":"7","resync":false}"#));
        reread(&mut t);
        t.poll();
        let moved = r#"{"events":[{"id":8}],"cursor":"8","resync":false}"#;
        assert_eq!(t.reply(Ok(moved)), Some(Read::Projects));
        assert_eq!(t.reply(Err("down")), None, "the refresh fails");
        assert_eq!(t.poll(), Some(Read::Projects), "the event is not forgotten");
        reread(&mut t);
        assert!(matches!(t.poll(), Some(Read::Events { .. })), "caught up");
    }

    #[test]
    fn a_lost_cursor_rereads_and_a_failed_poll_keeps_the_data() {
        let mut t = loaded();
        t.poll();
        t.reply(Ok(r#"{"events":[],"cursor":"7","resync":false}"#));
        reread(&mut t);
        t.poll();
        let lost = r#"{"events":[],"cursor":"9","resync":true}"#;
        assert_eq!(t.reply(Ok(lost)), Some(Read::Projects));
        reread(&mut t);
        t.poll();
        assert_eq!(t.reply(Err("down")), None);
        let s = t.shown();
        assert!(matches!(s.status, Status::Failed(_)));
        assert_eq!(s.lines.len(), 2);
        assert!(t.poll().is_some(), "the next check tries again");
    }

    const CARD: &str = r#"{"card":{"id":"u1","number":1,"title":"One","project":"mill_board",
        "column":"ready","claim":"a#1","state":"going","summary":"Sum","acceptance":"",
        "tags":["x"],"comments":[{"by":"me","kind":"note","text":"hi"}]},"comments_omitted":3}"#;

    #[test]
    fn enter_reads_the_picked_card_and_left_closes_it() {
        let mut t = loaded();
        let read = t.key(Key::Enter);
        assert!(matches!(&read, Some(Read::Card { id }) if id == "u1" || id == "1"));
        assert!(t.busy());
        assert_eq!(t.key(Key::Enter), None, "one read at a time");
        assert_eq!(t.reply(Ok(CARD)), None);
        let lines = t.shown().detail.expect("open");
        assert_eq!(lines[0], "#1  One");
        assert!(lines.contains(&"Recent comments (3 older not shown)".to_string()));
        assert!(lines.contains(&"me (note): hi".to_string()));
        assert_eq!(t.key(Key::Down), None, "the list does not move behind it");
        t.key(Key::Left);
        assert_eq!(t.shown().detail, None);
        t.key(Key::Enter);
        t.reply(Ok(CARD));
        t.key(Key::Enter);
        assert!(
            t.shown().detail.is_some(),
            "Enter starts a comment, not a close"
        );
        assert!(t.captures_text());
    }

    #[test]
    fn a_refresh_reads_the_open_card_again_and_retries_it_if_that_fails() {
        let mut t = loaded();
        t.key(Key::Enter);
        t.reply(Ok(CARD));
        let first = t.key(Key::Refresh);
        assert_eq!(first, Some(Read::Projects));
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        t.reply(Ok(NEEDS_A));
        t.reply(Ok(NEEDS_B));
        let again = t.reply(Ok(STONES));
        assert!(matches!(&again, Some(Read::Card { .. })), "the open card");
        let newer = CARD.replace("going", "done");
        assert_eq!(t.reply(Ok(&newer)), None);
        let lines = t.shown().detail.expect("still open");
        assert!(lines.contains(&"State: done".to_string()));
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        t.reply(Ok(NEEDS_A));
        t.reply(Ok(NEEDS_B));
        t.reply(Ok(STONES));
        assert_eq!(t.reply(Err("down")), None, "the card read fails");
        assert!(t.shown().detail.is_some(), "the old text stays up");
        assert_eq!(
            t.poll(),
            Some(Read::Projects),
            "and the next poll tries all again"
        );
    }

    #[test]
    fn going_back_drops_a_reread_of_the_card_still_out() {
        let mut t = loaded();
        t.key(Key::Enter);
        t.reply(Ok(CARD));
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        t.reply(Ok(NEEDS_A));
        t.reply(Ok(NEEDS_B));
        assert!(matches!(t.reply(Ok(STONES)), Some(Read::Card { .. })));
        t.key(Key::Left);
        assert!(!t.busy(), "the reread is dropped");
        assert_eq!(t.reply(Ok(CARD)), None, "its late reply changes nothing");
        assert_eq!(t.shown().detail, None, "still on the list");
        t.key(Key::Down);
        assert!(t.key(Key::Cycle).is_some(), "and nothing blocks the list");
    }

    #[test]
    fn a_failed_card_read_stays_on_the_list_and_says_why() {
        let mut t = loaded();
        t.key(Key::Enter);
        assert_eq!(t.reply(Err("gone")), None);
        let s = t.shown();
        assert!(s.detail.is_none() && matches!(s.status, Status::Failed(_)));
        assert_eq!(s.lines.len(), 2);
    }

    #[test]
    fn a_refresh_keeps_the_project_the_user_is_on() {
        let mut t = loaded();
        t.key(Key::Cycle);
        t.reply(Ok(r#"{"cards":[]}"#));
        t.reply(Ok(r#"{"cards":[]}"#));
        t.reply(Ok(r#"{"cards":[]}"#));
        t.reply(Ok(r#"{"milestones":[]}"#));
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        assert_eq!(t.shown().project, "wheelhouse");
    }

    #[test]
    fn a_repeated_cursor_fails_the_read_and_keeps_the_old_cards() {
        let mut t = loaded();
        t.key(Key::Refresh);
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        assert!(t.reply(Ok(PAGE1)).is_some());
        assert_eq!(t.reply(Ok(PAGE1)), None, "the same cursor again");
        let s = t.shown();
        assert!(matches!(s.status, Status::Failed(_)));
        assert_eq!(s.lines.len(), 2, "the last complete snapshot stays");
        assert_eq!(
            t.key(Key::Refresh),
            Some(Read::Projects),
            "and Refresh works again"
        );
    }

    #[test]
    fn endless_fresh_cursors_stop_at_the_page_budget() {
        let mut t = Tab::default();
        t.start();
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        let mut pages = 0;
        loop {
            let body = format!(r#"{{"cards":[],"next_cursor":"c{pages}"}}"#);
            pages += 1;
            if t.reply(Ok(&body)).is_none() {
                break;
            }
            assert!(pages < 1000, "never stopped");
        }
        assert!(matches!(t.shown().status, Status::Failed(_)));
        assert!(pages <= MAX_PAGES + 1);
    }

    #[test]
    fn a_project_that_disappears_takes_its_cards_with_it() {
        let mut t = loaded();
        assert_eq!(t.shown().project, "mill_board");
        t.key(Key::Refresh);
        t.reply(Ok(r#"{"projects":{"wheelhouse":{}}}"#));
        let s = t.shown();
        assert_eq!(s.project, "wheelhouse");
        assert!(
            s.lines.is_empty(),
            "the old project's cards are not shown under it"
        );
        t.reply(Err("HTTP 502"));
        assert!(t.shown().lines.is_empty());
    }

    #[test]
    fn a_reply_with_nothing_out_is_dropped() {
        let mut t = Tab::default();
        assert_eq!(t.reply(Ok(PROJECTS)), None);
        assert!(t.is_empty());
    }

    #[test]
    fn an_empty_column_has_no_lines_and_the_cursor_stays_put() {
        let mut t = loaded();
        t.key(Key::Right);
        t.key(Key::Right);
        t.key(Key::Down);
        assert_eq!(t.shown().lines.len(), 1);
        let mut e = Tab::default();
        assert_eq!(e.key(Key::Down), None);
        assert!(e.shown().lines.is_empty());
    }

    const REV_CARD: &str = r#"{"card":{"id":"u1","rev":7,"number":1,"title":"One",
        "project":"mill_board","column":"ready","tags":[],"comments":[]}}"#;

    /// Card #1 open in the list's first column, read at rev 7.
    fn opened() -> Tab {
        let mut t = loaded();
        t.key(Key::Enter);
        assert_eq!(t.reply(Ok(REV_CARD)), None);
        t
    }

    /// The open card's lines and what floats over it, as text.
    fn lines(t: &Tab) -> Vec<String> {
        let s = t.shown();
        let mut out = s.detail.expect("open");
        let o = s.over;
        out.extend(o.toast);
        if let Some(p) = o.popover {
            let to = p.rows.iter().find(|r| r.1).map(|r| r.0.as_str());
            out.push(format!("Move to: {}  ({})", to.unwrap_or(""), p.hint));
        }
        if let Some(sh) = o.sheet {
            out.extend([sh.title, sh.hint, sh.text]);
        }
        out
    }

    fn moved(if_rev: u64) -> Write {
        Write::Move {
            id: "1".into(),
            to: "done".into(),
            state: None,
            if_rev,
        }
    }

    #[test]
    fn a_move_asks_a_confirm_first_and_sends_the_rev_it_saw() {
        let mut t = opened();
        assert!(lines(&t).contains(&"Move to: Done  (Up and Down choose, Right moves)".into()));
        assert_eq!(t.confirm(), None, "choosing sends nothing");
        t.key(Key::Right);
        assert_eq!(
            t.confirm(),
            Some(("Move card".into(), "Move #1 to Done?".into(), "Move"))
        );
        assert_eq!(t.pick(0), None, "Cancel sends nothing");
        assert_eq!(t.confirm(), None);
        t.key(Key::Right);
        assert_eq!(t.pick(1), Some(moved(7)));
        assert!(t.busy(), "one write at a time");
        assert_eq!(t.pick(1), None, "the confirm is spent");
        t.key(Key::Right);
        assert_eq!(t.confirm(), None, "no second move while one is out");
    }

    #[test]
    fn a_due_poll_never_makes_the_open_confirm_a_no_op() {
        let mut t = opened();
        t.key(Key::Right);
        assert_eq!(t.poll(), None, "no poll under a confirm");
        assert_eq!(t.pick(1), Some(moved(7)));
    }

    #[test]
    fn a_confirm_pressed_while_a_read_is_out_says_so_and_stays() {
        let mut t = opened();
        t.key(Key::Right);
        t.step = Some(Step::Events);
        assert_eq!(t.pick(1), None);
        assert!(lines(&t).iter().any(|l| l.starts_with("Not sent:")));
        assert!(t.confirm().is_some(), "the confirm stays");
        t.step = None;
        assert_eq!(t.pick(1), Some(moved(7)));
    }

    #[test]
    fn a_draft_open_pauses_the_poll_and_a_busy_send_says_so() {
        let mut t = composing(REV_CARD);
        assert_eq!(t.poll(), None, "no poll under a draft");
        t.stale = true;
        assert_eq!(
            t.poll(),
            Some(Read::Projects),
            "a stale read still recovers"
        );
        assert!(t.captures_text(), "and the draft stays");
        t.step = None;
        t.stale = false;
        typed(&mut t, "hi");
        t.step = Some(Step::Events);
        t.key(Key::Enter);
        assert!(lines(&t).iter().any(|l| l.starts_with("Not sent:")));
        assert!(t.captures_text(), "the draft stays");
    }

    #[test]
    fn the_board_saying_yes_shows_it_and_reads_the_card_once() {
        let mut t = opened();
        t.key(Key::Right);
        t.pick(1);
        let next = t.wrote(&Reply {
            ok: true,
            body: "{}".into(),
        });
        assert_eq!(next, Some(Read::Card { id: "1".into() }));
        assert!(lines(&t).contains(&"Moved to Done.".into()));
        assert_eq!(t.reply(Ok(REV_CARD)), None);
        assert!(
            lines(&t).contains(&"Moved to Done.".into()),
            "kept until a key"
        );
        t.key(Key::Down);
        assert!(!lines(&t).iter().any(|l| l.starts_with("Moved")));
        assert_eq!(t.poll(), Some(Read::Projects), "the list reads again too");
    }

    #[test]
    fn a_stale_rev_is_shown_as_the_board_said_it_and_never_resent() {
        let mut t = opened();
        t.key(Key::Right);
        t.pick(1);
        let why = "card_move: HTTP 409: card is at rev 9, not the rev 7 you saw (if_rev); \
                   read the card again and confirm";
        let next = t.wrote(&Reply::failed(why));
        assert_eq!(next, Some(Read::Card { id: "1".into() }), "one read");
        assert!(lines(&t).contains(&format!("Not moved: {why}")));
        let newer = REV_CARD.replace("\"rev\":7", "\"rev\":9");
        t.reply(Ok(&newer));
        t.key(Key::Right);
        assert_eq!(
            t.pick(1),
            Some(moved(9)),
            "only a new confirm on the new rev sends again"
        );
    }

    #[test]
    fn another_refusal_changes_nothing_and_reads_nothing() {
        let mut t = opened();
        t.key(Key::Right);
        t.pick(1);
        let why = "card_move: HTTP 403: requires capability Admin";
        assert_eq!(t.wrote(&Reply::failed(why)), None);
        assert!(!t.busy());
        assert!(lines(&t).contains(&format!("Not moved: {why}")));
    }

    #[test]
    fn a_timeout_says_unknown_and_reads_the_card_without_resending() {
        let mut t = opened();
        t.key(Key::Right);
        t.pick(1);
        let next = t.wrote(&Reply::failed("The board did not answer within 40 s"));
        assert_eq!(next, Some(Read::Card { id: "1".into() }));
        assert!(lines(&t).iter().any(|l| l.starts_with("Unknown: ")));
        assert_eq!(t.wrote(&Reply::failed("late")), None, "one answer only");
    }

    #[test]
    fn up_and_down_choose_a_column_other_than_the_cards_own() {
        let mut t = opened();
        t.key(Key::Down);
        t.key(Key::Right);
        assert_eq!(t.pick(1).map(|w| w.args().contains("\"done\"")), Some(true));
        let mut t = opened();
        t.key(Key::Up);
        t.key(Key::Right);
        assert!(
            t.confirm().is_some_and(|c| c.1.ends_with("Done?")),
            "wraps, never to its own"
        );
    }

    #[test]
    fn no_rev_means_no_move() {
        let mut t = loaded();
        t.key(Key::Enter);
        t.reply(Ok(CARD));
        t.key(Key::Right);
        assert_eq!(t.confirm(), None);
        assert!(lines(&t).iter().any(|l| l.starts_with("Not moved: ")));
    }

    #[test]
    fn leaving_the_card_drops_the_move() {
        let mut t = opened();
        t.key(Key::Right);
        t.key(Key::Left);
        assert_eq!(t.confirm(), None);
        assert_eq!(t.pick(1), None);
    }

    #[test]
    fn leaving_the_card_while_a_move_is_out_still_settles_its_answer() {
        let mut t = opened();
        t.key(Key::Right);
        t.pick(1);
        t.key(Key::Left);
        assert!(t.busy(), "the write is still out");
        let why = "card_move: HTTP 403: requires capability Admin";
        assert_eq!(t.wrote(&Reply::failed(why)), None);
        assert!(!t.busy(), "free again");
        assert_eq!(t.shown().detail, None, "no card is reopened");
        assert!(matches!(t.shown().status, Status::Failed(m) if m.contains(why)));
        let mut t = opened();
        t.key(Key::Right);
        t.pick(1);
        t.key(Key::Left);
        assert_eq!(
            t.wrote(&Reply {
                ok: true,
                body: "{}".into()
            }),
            None
        );
        assert_eq!(t.poll(), Some(Read::Projects), "lists read again");
    }

    /// Card #1 with an open question and blocker, one answered question and an
    /// old comment without an id.
    const ASK_CARD: &str = r#"{"card":{"id":"u1","rev":7,"number":1,"title":"One",
        "project":"mill_board","column":"ready","tags":[],"comments":[
        {"by":"a","kind":"question","text":"which?","id":"q1"},
        {"by":"b","kind":"blocker","text":"waits","id":"b1"},
        {"by":"a","kind":"question","text":"done?","id":"q2"},
        {"by":"me","kind":"note","text":"yes","id":"n1","resolves":"q2"},
        {"by":"old","kind":"question","text":"no id"}]}}"#;

    fn composing(card: &str) -> Tab {
        let mut t = loaded();
        t.key(Key::Enter);
        t.reply(Ok(card));
        t.key(Key::Enter);
        assert!(t.captures_text(), "Enter in an open card starts a comment");
        t
    }

    fn typed(t: &mut Tab, text: &str) {
        t.text(text);
    }

    #[test]
    fn a_read_only_credential_gets_no_compose_box() {
        let mut t = loaded();
        t.access = Some(Access::parse(r#"{"authenticated":false,"capabilities":[]}"#).unwrap());
        t.key(Key::Enter);
        t.reply(Ok(REV_CARD));
        t.key(Key::Enter);
        assert!(!t.captures_text());
        assert!(lines(&t).iter().any(|l| l.starts_with("Read-only:")));
        t.text("x");
        assert_eq!(t.outgoing(), None);
    }

    #[test]
    fn whoami_is_asked_once_and_a_bad_answer_leaves_it_unknown() {
        let mut t = Tab::default();
        t.start();
        t.reply(Ok(PROJECTS));
        t.reply(Ok(COLUMNS));
        t.reply(Ok(PAGE1));
        t.reply(Ok(PAGE2));
        t.reply(Ok(NEEDS_A));
        t.reply(Ok(NEEDS_B));
        assert_eq!(t.reply(Ok(STONES)), Some(Read::Whoami));
        assert_eq!(t.reply(Err("HTTP 502")), None);
        assert!(t.access.is_none(), "unknown, so no write key");
        t.key(Key::Enter);
        t.reply(Ok(REV_CARD));
        t.key(Key::Enter);
        assert!(!t.captures_text());
        assert!(t.key(Key::Refresh).is_some());
    }

    #[test]
    fn typing_edits_the_draft_and_escape_discards_it() {
        let mut t = composing(REV_CARD);
        typed(&mut t, "hel\nlo");
        t.key(Key::Backspace);
        assert!(
            lines(&t).contains(&"> hell_".to_string()),
            "one line, one char gone"
        );
        t.key(Key::Escape);
        assert!(!t.captures_text());
        assert_eq!(t.outgoing(), None, "nothing was sent");
        assert!(t.shown().detail.is_some(), "the card stays open");
    }

    #[test]
    fn enter_sends_one_comment_with_the_kind_and_what_it_resolves() {
        let mut t = composing(ASK_CARD);
        typed(&mut t, "  it is X ");
        t.key(Key::Down);
        t.key(Key::Down);
        t.key(Key::Right);
        t.key(Key::Right);
        t.key(Key::Enter);
        assert_eq!(
            t.outgoing(),
            Some(Write::Comment {
                id: "1".into(),
                text: "it is X".into(),
                kind: CommentKind::Decision,
                resolves: Some("b1".into()),
            }),
            "q2 is answered and the id-less one cannot be resolved"
        );
        assert_eq!(t.outgoing(), None, "taken once");
        assert!(t.busy());
        t.text("more");
        t.key(Key::Enter);
        assert_eq!(t.outgoing(), None, "nothing while it is out");
        assert!(
            lines(&t)
                .iter()
                .any(|l| l.contains("waiting for the board"))
        );
    }

    #[test]
    fn an_empty_comment_is_not_sent() {
        let mut t = composing(REV_CARD);
        typed(&mut t, "   ");
        t.key(Key::Enter);
        assert_eq!(t.outgoing(), None);
        assert!(lines(&t).iter().any(|l| l.starts_with("Nothing to send")));
        assert!(!t.busy());
    }

    #[test]
    fn left_and_right_cycle_through_the_open_asks_and_back_to_none() {
        let mut t = composing(ASK_CARD);
        typed(&mut t, "x");
        let sent = |t: &mut Tab| {
            t.key(Key::Enter);
            let w = t.outgoing();
            t.wrote(&Reply::failed("card_comment: HTTP 400: no"));
            w
        };
        let to = |t: &mut Tab| match sent(t) {
            Some(Write::Comment { resolves, .. }) => resolves,
            other => panic!("not a comment: {other:?}"),
        };
        t.key(Key::Left);
        assert_eq!(
            to(&mut t).as_deref(),
            Some("b1"),
            "Left from none: the last"
        );
        t.key(Key::Left);
        assert_eq!(to(&mut t).as_deref(), Some("q1"));
        t.key(Key::Right);
        assert_eq!(to(&mut t).as_deref(), Some("b1"));
        t.key(Key::Right);
        assert_eq!(to(&mut t), None, "and round to none");
    }

    #[test]
    fn a_posted_comment_clears_the_draft_and_reads_the_card_again() {
        let mut t = composing(REV_CARD);
        typed(&mut t, "hi");
        t.key(Key::Enter);
        t.outgoing();
        let next = t.wrote(&Reply {
            ok: true,
            body: "{}".into(),
        });
        assert_eq!(next, Some(Read::Card { id: "1".into() }));
        assert!(!t.captures_text());
        assert!(lines(&t).iter().any(|l| l == "Comment posted."));
        let newer = REV_CARD.replace(
            r#""comments":[]"#,
            r#""comments":[{"by":"me","kind":"note","text":"hi"}]"#,
        );
        assert_eq!(t.reply(Ok(&newer)), None);
        assert!(
            lines(&t).contains(&"me (note): hi".to_string()),
            "shows after the re-read"
        );
    }

    #[test]
    fn a_refusal_is_shown_verbatim_and_keeps_the_draft_without_reading() {
        let mut t = composing(REV_CARD);
        typed(&mut t, "hi");
        t.key(Key::Enter);
        t.outgoing();
        let why = "card_comment: HTTP 403: you may not comment here";
        assert_eq!(
            t.wrote(&Reply::failed(why)),
            None,
            "nothing changed: no read"
        );
        assert!(lines(&t).contains(&format!("Not posted: {why}")));
        assert!(
            lines(&t).contains(&"> hi_".to_string()),
            "the draft is kept"
        );
        assert!(t.captures_text());
        assert_eq!(t.outgoing(), None, "never resent on its own");
    }

    #[test]
    fn a_timeout_says_unknown_keeps_the_draft_and_reads_the_card_without_resending() {
        let mut t = composing(REV_CARD);
        typed(&mut t, "hi");
        t.key(Key::Enter);
        t.outgoing();
        let next = t.wrote(&Reply::failed("The board did not answer within 40 s"));
        assert_eq!(next, Some(Read::Card { id: "1".into() }));
        assert!(lines(&t).iter().any(|l| l.starts_with("Unknown: ")));
        assert!(t.captures_text());
        assert_eq!(t.outgoing(), None);
    }

    #[test]
    fn leaving_the_card_drops_the_draft_and_a_hidden_tab_captures_nothing() {
        let mut t = composing(REV_CARD);
        typed(&mut t, "hi");
        t.cancel();
        assert!(!t.captures_text());
        let mut t = composing(REV_CARD);
        t.key(Key::Escape);
        t.key(Key::Left);
        assert_eq!(t.shown().detail, None);
    }

    #[test]
    fn a_chosen_question_is_bound_by_id_and_never_rebinds_when_the_card_changes() {
        let mut t = composing(ASK_CARD);
        typed(&mut t, "x");
        t.key(Key::Left);
        t.key(Key::Left);
        // Someone resolves q1 meanwhile; the card is read again.
        let changed = ASK_CARD.replace(
            r#"{"by":"old","kind":"question","text":"no id"}"#,
            r#"{"by":"z","kind":"note","text":"r","id":"n2","resolves":"q1"}"#,
        );
        t.stale = true;
        t.asking = Some("1".into());
        t.step = Some(Step::Detail);
        t.reply(Ok(&changed));
        t.key(Key::Enter);
        assert_eq!(t.outgoing(), None, "no send against another ask");
        assert!(lines(&t).iter().any(|l| l.contains("no longer open")));
        t.key(Key::Enter);
        assert!(
            matches!(t.outgoing(), Some(Write::Comment { resolves: None, .. })),
            "after the notice the choice is none, until chosen again"
        );
    }

    #[test]
    fn the_draft_floats_as_a_sheet_over_the_card_not_in_its_lines() {
        let mut t = composing(ASK_CARD);
        typed(&mut t, "draft");
        let s = t.shown();
        let sheet = s.over.sheet.expect("a sheet while composing");
        assert_eq!(sheet.text, "> draft_");
        assert!(sheet.title.starts_with("Comment: "));
        let card = s.detail.expect("the card stays");
        assert!(card.iter().any(|l| l.starts_with("Recent comments")));
        assert!(!card.iter().any(|l| l.contains("draft")));
    }

    #[test]
    fn the_move_choice_is_a_popover_and_the_board_s_word_a_toast() {
        let mut t = opened();
        let s = t.shown();
        let p = s.over.popover.expect("a choice");
        assert_eq!(p.rows.iter().filter(|r| r.1).count(), 1, "one target");
        assert!(p.rows.iter().all(|r| r.0 != "Ready"), "not its own column");
        assert_eq!(s.over.toast, None);
        t.key(Key::Right);
        t.pick(0);
        t.key(Key::Left);
        assert_eq!(
            t.shown().over,
            Over::default(),
            "closed card, nothing floats"
        );
    }

    #[test]
    fn a_read_only_credential_is_offered_no_move() {
        let mut t = opened();
        t.access = Some(Access::parse(r#"{"authenticated":true,"capabilities":[]}"#).unwrap());
        assert!(t.shown().over.popover.is_none(), "no choice is drawn");
        t.key(Key::Right);
        assert_eq!(t.confirm(), None, "no Move confirm");
        assert!(said(&t).contains("Read-only"), "{}", said(&t));
        t.access = None;
        t.key(Key::Right);
        assert_eq!(t.confirm(), None, "unknown access offers none either");
    }

    #[test]
    fn the_waiting_toast_names_the_write_in_flight() {
        let mut t = opened();
        t.step = Some(Step::Write);
        for (w, word) in [
            (
                Write::Move {
                    id: "u1".into(),
                    to: "done".into(),
                    state: None,
                    if_rev: 7,
                },
                "Moving",
            ),
            (
                Write::Comment {
                    id: "u1".into(),
                    text: "x".into(),
                    kind: CommentKind::WRITTEN[0],
                    resolves: None,
                },
                "Commenting",
            ),
        ] {
            t.writing = Some(w);
            assert_eq!(t.toast(), Some(format!("{word}: waiting for the board.")));
        }
    }

    const GATED: &str = r#"{"columns":[{"id":"ready","label":"Ready","kind":"queue"},
        {"id":"review","label":"Review","kind":"work"},{"id":"done","label":"Done","kind":"done"}],
        "transitions":[{"from":"ready","to":"review","cap":"move","gate":true},
        {"from":"review","to":"done","cap":"close","gate":true}]}"#;
    const WHO_ADMIN: &str = r#"{"authenticated":true,"capabilities":["approve","admin"]}"#;
    const WHO_READER: &str = r#"{"authenticated":true,"capabilities":["read"]}"#;
    const AT_GATE: &str = r#"{"text_digest":"03e5680676b8a12c","card":{"id":"u1","number":1,
        "title":"One","project":"mill_board","column":"ready","rev":7,"tags":[]}}"#;

    /// A tab whose card #1 (column `ready`, one gate to `review`) is open.
    fn at_gate() -> Tab {
        Tab {
            columns: view::columns(GATED).unwrap(),
            open: Some(("u1".into(), view::detail(AT_GATE).unwrap())),
            access: Some(Access::parse(WHO_ADMIN).unwrap()),
            ..Tab::default()
        }
    }

    /// Approve pressed and answered up to the confirm.
    fn confirming(t: &mut Tab) {
        assert_eq!(t.key(Key::Approve), Some(Read::Card { id: "u1".into() }));
        assert_eq!(t.reply(Ok(AT_GATE)), None);
    }

    fn sent(t: &mut Tab) -> Write {
        t.pick(1).expect("the Approve button sends the write")
    }

    fn ok_reply(body: &str) -> Reply {
        Reply {
            ok: true,
            body: body.into(),
        }
    }

    /// What the open card says about the last Approve.
    fn said(t: &Tab) -> String {
        t.notice.clone().unwrap_or_default()
    }

    #[test]
    fn approve_reads_who_may_then_the_card_and_asks_before_writing() {
        let mut t = at_gate();
        confirming(&mut t);
        let (title, body, button) = t.confirm().expect("confirm");
        assert_eq!(title, "Approve #1?");
        assert_eq!(body, "#1  One\nGate: Ready to Review");
        assert_eq!(button, "Approve");
        assert_eq!(t.pick(0), None, "Cancel writes nothing");
        assert!(t.confirm().is_none());
    }

    #[test]
    fn only_the_confirms_button_sends_and_it_carries_the_readback_and_digest() {
        let mut t = at_gate();
        confirming(&mut t);
        assert_eq!(t.key(Key::Enter), None, "Enter never approves");
        assert!(
            t.writing.is_none() && t.outbox.is_none(),
            "Enter sends nothing"
        );
    }

    #[test]
    fn the_approval_carries_the_readback_digest_and_neutral_audit_text() {
        let mut t = at_gate();
        confirming(&mut t);
        let Write::Approve {
            id,
            to,
            digest,
            verbatim,
            source,
            pr_head,
            if_rev,
        } = sent(&mut t)
        else {
            panic!("not an approval");
        };
        assert_eq!(
            (id.as_str(), to.as_str(), digest.as_str()),
            ("u1", "review", "03e5680676b8a12c")
        );
        assert_eq!(
            verbatim,
            "#1  One\nGate: Ready to Review\nApprove pressed in the Wheelhouse confirm"
        );
        assert!(!verbatim.contains("Nano"), "no claim of who pressed");
        assert_eq!(source, "wheelhouse:board:card-1:03e5680676b8a12c");
        assert_eq!(pr_head, None, "a head is never guessed");
        assert_eq!(
            if_rev, 7,
            "the rev of the readback, so a moved card is refused"
        );
        assert!(t.busy(), "one write out, no second");
        assert_eq!(t.pick(1), None);
        assert_eq!(t.key(Key::Approve), None);
    }

    #[test]
    fn an_accepted_approval_says_so_and_reads_the_card_once() {
        let mut t = at_gate();
        confirming(&mut t);
        sent(&mut t);
        let again = t.wrote(&ok_reply(r#"{"outcome":"moved"}"#));
        assert_eq!(again, Some(Read::Card { id: "u1".into() }));
        assert_eq!(t.reply(Ok(AT_GATE)), None);
        assert!(said(&t).contains("Approved"), "{}", said(&t));
    }

    #[test]
    fn a_filed_approval_is_shown_as_recorded_not_as_done() {
        let mut t = at_gate();
        confirming(&mut t);
        sent(&mut t);
        t.wrote(&ok_reply(r#"{"outcome":"recorded"}"#));
        t.reply(Ok(AT_GATE));
        assert!(said(&t).contains("recorded"), "{}", said(&t));
    }

    #[test]
    fn both_stale_answers_void_the_confirm_and_reread_without_a_second_write() {
        let refusal = Reply {
            ok: false,
            body: "card_approve: HTTP 409: the title or body changed since it was read back".into(),
        };
        for reply in [refusal, ok_reply(r#"{"outcome":"expired"}"#)] {
            let mut t = at_gate();
            confirming(&mut t);
            sent(&mut t);
            assert_eq!(t.wrote(&reply), Some(Read::Card { id: "u1".into() }));
            assert!(t.confirm().is_none(), "the confirmation is void");
            assert_eq!(t.reply(Ok(AT_GATE)), None);
            assert_eq!(t.pick(1), None, "nothing resends");
            assert!(said(&t).contains("changed since"), "{}", said(&t));
        }
    }

    #[test]
    fn a_refusal_is_shown_as_the_board_said_it_and_nothing_is_read_or_resent() {
        let why = "card_approve: HTTP 403: you authored this card";
        let mut t = at_gate();
        confirming(&mut t);
        sent(&mut t);
        assert_eq!(
            t.wrote(&Reply {
                ok: false,
                body: why.into()
            }),
            None
        );
        assert!(said(&t).contains(why), "{}", said(&t));
        assert_eq!(t.pick(1), None);
    }

    #[test]
    fn a_timeout_leaves_the_outcome_unknown_and_reads_the_card_once() {
        let mut t = at_gate();
        confirming(&mut t);
        sent(&mut t);
        let late = Reply::failed("The board did not answer in time");
        assert_eq!(t.wrote(&late), Some(Read::Card { id: "u1".into() }));
        t.reply(Ok(AT_GATE));
        assert!(said(&t).contains("Unknown"), "{}", said(&t));
        assert_eq!(t.pick(1), None);
    }

    #[test]
    fn a_credential_that_cannot_approve_reads_nothing() {
        let mut t = at_gate();
        t.access = Some(Access::parse(WHO_READER).unwrap());
        assert_eq!(t.key(Key::Approve), None);
        assert!(!t.busy() && t.confirm().is_none());
        assert!(said(&t).contains("Read-only"), "{}", said(&t));
    }

    #[test]
    fn a_card_at_no_gate_or_at_several_offers_no_approval() {
        let mut t = at_gate();
        t.columns[0].gates.clear();
        assert_eq!(t.key(Key::Approve), None);
        t.columns[0].gates = vec!["review".into(), "done".into()];
        assert_eq!(
            t.key(Key::Approve),
            None,
            "the tab never picks between gates"
        );
        assert!(!t.busy());
        let mut list = Tab::default();
        assert_eq!(list.key(Key::Approve), None, "no card open");
    }

    #[test]
    fn a_card_that_left_its_gate_before_the_readback_is_not_offered() {
        let mut t = at_gate();
        assert_eq!(t.key(Key::Approve), Some(Read::Card { id: "u1".into() }));
        assert_eq!(t.reply(Ok(&AT_GATE.replace("ready", "done"))), None);
        assert!(t.confirm().is_none());
    }

    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// A merge card (a pending filing into Done) with `filed` head and `refs`.
    fn merge_card(filed: Option<&str>, refs: &[&str]) -> String {
        let head = filed.map_or(String::new(), |h| format!(r#","pr_head":"{h}""#));
        let refs: Vec<String> = refs
            .iter()
            .map(|r| format!(r#"{{"ref":"{r}","relation":"evidence","status":"listed"}}"#))
            .collect();
        format!(
            r#"{{"text_digest":"03e5680676b8a12c","card":{{"id":"u1","number":1,"title":"One",
            "project":"p","column":"review","rev":9,"duties":[
            {{"duty":"approval","pending":true,"from":"review","to":"done"{head}}}]}},"refs":[{}]}}"#,
            refs.join(",")
        )
    }

    /// Approve pressed on `card`: the confirm text, or `None` if withheld.
    fn merge_confirm(card: &str) -> (Tab, Option<String>) {
        let mut t = at_gate();
        t.open = Some(("u1".into(), view::detail(card).unwrap()));
        if t.key(Key::Approve).is_none() {
            return (t, None);
        }
        t.reply(Ok(card));
        let text = t.confirm().map(|c| c.1);
        (t, text)
    }

    #[test]
    fn the_merge_confirm_names_the_typed_pr_and_the_filed_head() {
        let card = merge_card(Some(HEAD), &["pr:o/r#7"]);
        let (mut t, text) = merge_confirm(&card);
        assert!(
            text.unwrap()
                .ends_with(&format!("Pull request: o/r#7\nPull request head: {HEAD}"))
        );
        let Write::Approve { pr_head, .. } = sent(&mut t) else {
            panic!()
        };
        assert_eq!(pr_head.as_deref(), Some(HEAD));
    }

    #[test]
    fn a_github_pull_link_is_the_same_pr_as_its_typed_ref() {
        for refs in [
            vec!["url:https://github.com/o/r/pull/7"],
            vec!["pr:o/r#7", "url:https://github.com/o/r/pull/7#x"],
        ] {
            let (_, text) = merge_confirm(&merge_card(Some(HEAD), &refs));
            assert!(text.unwrap().contains("Pull request: o/r#7"), "{refs:?}");
        }
    }

    #[test]
    fn a_merge_without_exactly_one_typed_pr_and_a_filed_full_head_is_withheld() {
        let pinned = format!("pr:o/r#7@{HEAD}");
        let bad_prs = [
            "pr:o/r",
            "pr:o#7",
            "pr:o/r#0",
            "pr:o/r#07",
            "pr:o/r#",
            "pr:/r#7",
            "pr:o/r/x#7",
            "pr:o/r#7x",
            "pr:o/r#18446744073709551616",
            "pr:o/ r#7",
            "url:https://github.com/o/r/pull/x",
        ];
        let upper = HEAD.to_uppercase();
        let odd = "a".repeat(41);
        let mut cases: Vec<(Option<&str>, Vec<&str>)> = vec![
            (Some(HEAD), vec![]),                // no PR
            (None, vec!["pr:o/r#7"]),            // typed PR alone, no filing
            (None, vec![pinned.as_str()]),       // a raw @head pin alone
            (Some(HEAD), vec![pinned.as_str()]), // a pin is not a typed PR
            (Some("abc123"), vec!["pr:o/r#7"]),  // short filed head
            (Some(upper.as_str()), vec!["pr:o/r#7"]),
            (Some(odd.as_str()), vec!["pr:o/r#7"]),
            (Some(HEAD), vec!["pr:o/r#7", "pr:o/r#8"]), // several PRs
            (
                Some(HEAD),
                vec!["pr:o/r#7", "url:https://github.com/o/r/pull/8"],
            ), // alias to another
            (Some(HEAD), vec!["pr:o/r#7", "pr:o/r"]),   // malformed beside a good one
        ];
        cases.extend(bad_prs.iter().map(|r| (Some(HEAD), vec![*r])));
        for (filed, refs) in cases {
            let (t, text) = merge_confirm(&merge_card(filed, &refs));
            assert!(text.is_none(), "{filed:?} {refs:?}");
            assert!(said(&t).contains("no single gate"), "{filed:?} {refs:?}");
        }
    }

    #[test]
    fn pending_filings_with_different_heads_withhold_a_merge() {
        let card = format!(
            r#"{{"text_digest":"d","card":{{"id":"u1","number":1,"title":"One","project":"p",
            "column":"review","rev":9,"duties":[
            {{"duty":"approval","pending":true,"from":"review","to":"done","pr_head":"{HEAD}"}},
            {{"duty":"approval","pending":true,"from":"review","to":"done","pr_head":"{OTHER}"}}]}},
            "refs":[{{"ref":"pr:o/r#7","relation":"evidence"}}]}}"#
        );
        let (_, text) = merge_confirm(&card);
        assert!(text.is_none());
    }

    #[test]
    fn pending_filings_that_differ_are_not_resolved_by_the_tab() {
        let card = r#"{"text_digest":"03e5680676b8a12c","card":{"id":"u1","number":1,"title":"One",
            "project":"p","column":"review","rev":9,"duties":[
            {"duty":"approval","pending":true,"from":"review","to":"done","pr_head":"aaa"},
            {"duty":"approval","pending":true,"from":"review","to":"done","pr_head":"bbb"}]}}"#;
        let mut t = at_gate();
        t.open = Some(("u1".into(), view::detail(card).unwrap()));
        assert_eq!(t.key(Key::Approve), None, "no choice is made for Nano");
    }

    #[test]
    fn going_back_drops_an_approve_read_and_a_poll_waits_for_the_confirm() {
        let mut t = at_gate();
        t.key(Key::Approve);
        t.key(Key::Left);
        assert!(!t.busy());
        assert_eq!(t.reply(Ok(AT_GATE)), None, "its late reply changes nothing");
        let mut t = at_gate();
        confirming(&mut t);
        assert_eq!(t.poll(), None, "no read while the confirm is up");
    }

    #[test]
    fn approve_and_move_confirms_never_overlap() {
        let mut t = at_gate();
        confirming(&mut t);
        assert_eq!(t.key(Key::Right), None);
        assert_eq!(
            t.confirm().unwrap().2,
            "Approve",
            "Right did not start a move"
        );
    }

    #[test]
    fn an_unknown_credential_is_not_offered_approval() {
        let mut t = at_gate();
        t.access = None;
        assert_eq!(t.key(Key::Approve), None);
        assert!(said(&t).contains("Not ready"), "{}", said(&t));
    }

    #[test]
    fn typing_a_letter_into_a_comment_never_starts_an_approval() {
        let mut t = at_gate();
        t.start_compose();
        assert!(t.captures_text());
        assert_eq!(t.key(Key::Approve), None);
        assert!(!t.busy() && t.confirm().is_none());
    }

    #[test]
    fn the_boards_stale_rev_refusal_voids_the_confirm_and_rereads_without_a_second_write() {
        let mut t = at_gate();
        confirming(&mut t);
        sent(&mut t);
        let why = "card_approve: HTTP 409: card is at rev 8, not the rev 7 you saw (if_rev); \
                   read the card again and confirm";
        let next = t.wrote(&Reply {
            ok: false,
            body: why.into(),
        });
        assert_eq!(next, Some(Read::Card { id: "u1".into() }));
        assert!(said(&t).contains("rev 8, not the rev 7"), "{}", said(&t));
        assert!(t.confirm().is_none());
        assert_eq!(t.pick(1), None, "nothing resends");
    }

    #[test]
    fn a_read_with_no_rev_cannot_be_approved() {
        let mut t = at_gate();
        assert_eq!(t.key(Key::Approve), Some(Read::Card { id: "u1".into() }));
        assert_eq!(t.reply(Ok(&AT_GATE.replace(r#""rev":7,"#, ""))), None);
        assert!(t.confirm().is_none());
        assert!(said(&t).contains("no revision"), "{}", said(&t));
    }

    /// A comment sent, then the tab hidden before the answer lands.
    fn comment_out_then_hidden() -> Tab {
        let mut t = composing(REV_CARD);
        typed(&mut t, "hi");
        t.key(Key::Enter);
        assert!(t.outgoing().is_some());
        t.cancel();
        t
    }

    #[test]
    fn a_write_answered_while_hidden_is_shown_after_the_reopen_read() {
        let mut t = comment_out_then_hidden();
        assert!(t.writing(), "the wait for the answer survives hiding");
        assert_eq!(t.start(), None, "no second call while the write is out");
        assert_eq!(t.wrote(&ok_reply("{}")), None, "hidden: nothing is read");
        assert!(!t.writing() && !t.busy());
        assert!(t.stale(), "the re-read is owed");
        let again = t.start();
        assert_eq!(again, Some(Read::Projects), "opening reads afresh");
        assert_eq!(
            t.shown().status,
            Status::Wrote("Comment posted.".into()),
            "the re-read does not wipe the outcome"
        );
        t.key(Key::Down);
        assert_eq!(t.shown().status, Status::Loading, "the next key clears it");
    }

    #[test]
    fn a_refusal_or_unknown_answered_while_hidden_is_not_lost() {
        let mut t = comment_out_then_hidden();
        t.wrote(&Reply::failed("card_comment: HTTP 403: no"));
        t.start();
        let Status::Wrote(why) = t.shown().status else {
            panic!("the refusal outlives the re-read")
        };
        assert!(why.contains("Not posted"), "{why}");
        let mut t = comment_out_then_hidden();
        t.wrote(&Reply::failed("The board did not answer within 40 s"));
        let Status::Failed(why) = t.shown().status else {
            panic!("unknown is said too")
        };
        assert!(why.starts_with("Unknown: "), "{why}");
        assert!(t.stale());
    }

    #[test]
    fn hiding_never_resends_a_write() {
        let mut t = comment_out_then_hidden();
        assert_eq!(t.outgoing(), None, "the outbox is empty after hiding");
        assert_eq!(t.pick(1), None, "no confirm is left to press");
        t.wrote(&ok_reply("{}"));
        assert_eq!(t.outgoing(), None);
        assert_eq!(t.wrote(&ok_reply("{}")), None, "one answer only");
    }

    #[test]
    fn a_reopen_mid_write_owes_exactly_one_read_whatever_the_answer() {
        let answers = [
            ok_reply("{}"),
            Reply::failed("card_comment: HTTP 403: no"),
            Reply::failed("The board did not answer within 40 s"),
            ok_reply("not json"),
        ];
        for reply in answers {
            let mut t = comment_out_then_hidden();
            assert_eq!(t.start(), None, "the reopen read waits for the write");
            t.wrote(&reply);
            assert!(t.stale(), "{reply:?}: the owed read is kept");
            assert_eq!(t.poll(), Some(Read::Projects), "{reply:?}: one read");
            assert_eq!(t.poll(), None, "{reply:?}: only one");
            assert_eq!(t.outgoing(), None, "{reply:?}: nothing resent");
            assert_eq!(t.wrote(&reply), None, "{reply:?}: one answer only");
            assert!(
                matches!(t.shown().status, Status::Wrote(_) | Status::Failed(_)),
                "{reply:?}: one outcome is kept"
            );
        }
    }

    #[test]
    fn a_discharged_owed_read_is_not_owed_again_by_a_later_write() {
        for first in [
            ok_reply("{}"),
            Reply::failed("The board did not answer within 40 s"),
        ] {
            let mut t = comment_out_then_hidden();
            assert_eq!(t.start(), None, "reopen while the write is out");
            t.wrote(&first);
            assert!(!t.owed, "{first:?}: discharged by the answer");
            // The full refresh it asked for completes.
            t.stale = false;
            // An unrelated write on a card opened afresh, no reopen mid-write, then a
            // confirmed refusal: no extra read is owed.
            assert!(matches!(t.key(Key::Enter), Some(Read::Card { .. })));
            assert_eq!(t.reply(Ok(REV_CARD)), None);
            t.key(Key::Right);
            assert!(t.pick(1).is_some());
            t.wrote(&Reply::failed("card_move: HTTP 403: no"));
            assert!(!t.owed && !t.stale, "{first:?}: no leftover owed read");
        }
    }

    #[test]
    fn a_refusal_with_no_reopen_mid_write_reads_nothing_extra() {
        let mut t = comment_out_then_hidden();
        t.wrote(&Reply::failed("card_comment: HTTP 403: no"));
        assert!(!t.stale(), "opening reads afresh anyway; nothing is owed");
    }

    #[test]
    fn a_failed_reopen_read_does_not_mask_a_write_outcome_nor_lose_it_to_a_key() {
        for (reply, want) in [
            (ok_reply("{}"), "Comment posted."),
            (
                Reply::failed("The board did not answer within 40 s"),
                "Unknown: ",
            ),
        ] {
            let mut t = comment_out_then_hidden();
            t.wrote(&reply);
            assert_eq!(t.start(), Some(Read::Projects), "the reopen read");
            t.reply(Err("HTTP 500"));
            let Status::Failed(why) = t.shown().status else {
                panic!("the read failed")
            };
            assert!(why.contains("HTTP 500") && why.contains(want), "{why}");
            t.key(Key::Down);
            let Status::Failed(why) = t.shown().status else {
                panic!("still failed")
            };
            assert!(why.contains(want), "a key must not drop it: {why}");
            // A retry that succeeds shows the outcome once more, then a key clears it.
            t.key(Key::Refresh);
            assert!(matches!(t.shown().status, Status::Wrote(s) if s.contains(want)));
            t.key(Key::Down);
            assert!(!matches!(t.shown().status, Status::Wrote(_)));
        }
    }

    #[test]
    fn a_move_answered_while_hidden_is_said_too() {
        let mut t = opened();
        t.key(Key::Right);
        assert!(t.pick(1).is_some());
        t.cancel();
        t.wrote(&ok_reply(r#"{"card":{}}"#));
        assert!(matches!(t.shown().status, Status::Wrote(s) if s.starts_with("Moved to")));
    }
}
