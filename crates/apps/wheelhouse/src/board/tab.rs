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
//! The other is Approve (card #1812, W4): `A` in an open card reads
//! `board_whoami`, then the card again, and asks for a confirm that shows that
//! readback; only the confirm's Approve button sends the one `card_approve`,
//! with that read's digest. A stale or unknown answer leads to one re-read.

use super::Read;
use super::view::{self, Card, Column, Detail, Milestone};
use super::write::{Access, Kind, Settled, Write};
use crate::lel::Reply;

/// The line the board's `verbatim` ends with. It says what happened, a press
/// in the confirm, and not who: the board only knows the credential.
const PRESSED: &str = "Approve pressed in the Wheelhouse confirm";

/// The most card pages one read follows (100 cards each): a board that never
/// stops paging fails the read instead of growing without end.
const MAX_PAGES: usize = 50;

/// What the tab says about its reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Status {
    /// A read is out.
    Loading,
    /// The last read finished.
    Ready,
    /// The last read failed, with the board's reason.
    Failed(String),
}

/// The board's own tags for work that waits on Nano. The tab computes no
/// rule of its own: it shows the cards that carry them.
const NEEDS_TAGS: [&str; 2] = ["needs-nano", "gate:owner"];

/// The most rows each extra panel (Needs Nano, progress) shows.
pub(crate) const PANEL_ROWS: usize = 3;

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
    /// `board_whoami`, before an Approve readback.
    Access,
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
        }
    }
}

/// One line of the card list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub title: String,
    pub detail: String,
    pub picked: bool,
}

/// One entry of the column strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub label: String,
    pub count: usize,
    pub picked: bool,
}

/// One open milestone's progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stone {
    pub title: String,
    pub done: u64,
    pub total: u64,
    pub blocked: u64,
}

/// What the painter draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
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
pub(crate) struct Tab {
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
    /// An Approve readback waiting for Nano's confirm.
    approving: Option<Readback>,
    /// The write out, until the board answers.
    writing: Option<Write>,
    /// The board's last word on a move, shown in the open card.
    notice: Option<String>,
}

impl Tab {
    /// Whether a read is out.
    pub(crate) fn busy(&self) -> bool {
        self.step.is_some()
    }

    /// Whether anything was read yet.
    pub(crate) fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    /// Drop the read out (the tab was hidden); what was read stays.
    pub(crate) fn cancel(&mut self) {
        self.step = None;
        self.open = None;
        self.writing = None;
        self.forget_move();
        self.drop_fresh();
    }

    /// Drop the choice, a confirm and the notice. A write already out stays:
    /// its answer must still be settled ([`Tab::wrote`]) after Nano left the card.
    fn forget_move(&mut self) {
        self.target = None;
        self.moving = None;
        self.approving = None;
        self.notice = None;
    }

    fn drop_fresh(&mut self) {
        self.fresh.clear();
        self.fresh_needs.clear();
        self.fresh_cols = None;
    }

    /// Start reading everything again, keeping what is shown until it ends.
    /// `None` while a read is out.
    pub(crate) fn start(&mut self) -> Option<Read> {
        if self.busy() {
            return None;
        }
        self.failed = None;
        self.seen.clear();
        self.step = Some(Step::Projects);
        Some(Read::Projects)
    }

    /// A key: `Some(read)` when it asks the board for something.
    pub(crate) fn key(&mut self, key: Key) -> Option<Read> {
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
            Key::Approve => {}
        }
        None
    }

    /// Keys while a card is open: Left or Enter go back, Refresh reads all
    /// again, a new project closes it; the rest do nothing.
    fn key_in_detail(&mut self, key: Key) -> Option<Read> {
        self.notice = None;
        match key {
            Key::Left | Key::Enter => self.close_detail(),
            Key::Refresh => return self.start(),
            Key::Cycle => {
                self.close_detail();
                return self.cycle();
            }
            Key::Up => self.step_target(false),
            Key::Down => self.step_target(true),
            Key::Right => self.ask_move(),
            Key::Approve => return self.begin_approve(),
        }
        None
    }

    /// Where Approve would take the open card: the board's pending filing if
    /// it holds one, else the one gate the board marks out of its column.
    /// `None` when the board marks no gate or more than one, or when pending
    /// filings disagree (the tab never picks between gates or heads). The pull
    /// request head comes only from the board's pending filing.
    fn gate_of(&self, d: &Detail) -> Option<(String, Option<String>)> {
        if let Some(first) = d.waiting.first() {
            return d
                .waiting
                .iter()
                .all(|w| w == first)
                .then(|| (first.to.clone(), first.pr_head.clone()));
        }
        let col = self.columns.iter().find(|c| c.id == d.column)?;
        match col.gates.as_slice() {
            [to] => Some((to.clone(), None)),
            _ => None,
        }
    }

    fn no_gate(d: &Detail) -> String {
        let name = d.number.map_or("This card".into(), |n| format!("#{n}"));
        format!(
            "{name} has no single gate to approve (none marked, several, or pending filings that differ)."
        )
    }

    /// `A` on the open card: ask the board what the credential may do, then
    /// read the card back. Nothing is written yet. `None` with a read out or
    /// no gate to approve.
    fn begin_approve(&mut self) -> Option<Read> {
        if self.busy() || self.moving.is_some() || self.approving.is_some() {
            return None;
        }
        let (id, d) = self.open.as_ref()?;
        if self.gate_of(d).is_none() {
            self.notice = Some(Self::no_gate(d));
            return None;
        }
        self.failed = None;
        self.asking = Some(id.clone());
        self.step = Some(Step::Access);
        Some(Read::Whoami)
    }

    fn got_access(&mut self, body: &str) -> Option<Read> {
        let access = match Access::parse(body) {
            Ok(a) => a,
            Err(e) => return self.fail(e.to_string()),
        };
        let id = self.asking.clone()?;
        if !access.allows(Kind::Approve) {
            self.step = None;
            self.asking = None;
            self.notice = Some("Read-only: this credential cannot approve.".into());
            return None;
        }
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
        let Some((to, pr_head)) = self.gate_of(&d).filter(|_| !d.digest.is_empty()) else {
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
        if let Some(h) = &pr_head {
            text.push_str(&format!("\nPull request head: {h}"));
        }
        self.approving = Some(Readback {
            id: id.clone(),
            number: d.number,
            to,
            digest: d.digest.clone(),
            pr_head,
            text,
        });
        self.open = Some((id, d));
        None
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

    fn label(&self, column: &str) -> String {
        self.columns
            .iter()
            .find(|c| c.id == column)
            .map_or_else(|| column.to_owned(), |c| c.label.clone())
    }

    /// The confirm to show now (title, body, the primary button): "Move #n to
    /// Column?" or an Approve readback naming the card. The window answers it
    /// through [`Tab::pick`]; Cancel is always the first button.
    pub(crate) fn confirm(&self) -> Option<(String, String, &'static str)> {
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

    /// Button `n` of the confirm: `1` sends the write, anything else cancels.
    /// The write returned is sent once; nothing here resends it.
    pub(crate) fn pick(&mut self, n: usize) -> Option<Write> {
        let w = match self.approving.take() {
            Some(rb) => rb.write(),
            None => self.moving.take()?,
        };
        if n != 1 || self.busy() {
            return None;
        }
        self.step = Some(Step::Write);
        self.writing = Some(w.clone());
        Some(w)
    }

    /// The board's answer to the write out. A move the board refused is
    /// shown as it came; an accepted one, an unknown outcome or a stale
    /// `if_rev` leads to one read of the card and never a second write.
    pub(crate) fn wrote(&mut self, reply: &Reply) -> Option<Read> {
        let w = self.writing.take()?;
        self.step = None;
        let settled = w.settle(reply);
        let said = self.said(&w, &settled);
        self.target = None;
        let next = w.after(&settled);
        if next.is_some() {
            self.stale = true;
        }
        if self.open.is_none() {
            // Nano left the card: the answer goes in the status line, and the
            // next poll reads the lists again; no card is reopened.
            if !matches!(settled, Settled::Done | Settled::Approved { .. }) {
                self.failed = Some(said);
            }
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
            (Write::Move { to, .. }, Settled::Done | Settled::Approved { .. }) => {
                format!("Moved to {}.", self.label(to))
            }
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

    /// The notice and the move choice, for the open card.
    fn move_lines(&self) -> Vec<String> {
        let mut out: Vec<String> = self.notice.iter().cloned().collect();
        if matches!(self.step, Some(Step::Write)) {
            out.push("Moving: waiting for the board.".into());
        } else if let Some(c) = self.target() {
            out.push(format!(
                "Move to: {}  (Up and Down choose, Right moves)",
                c.label
            ));
        }
        out
    }

    /// Go back to the list. A reread of the card still out is dropped, so its
    /// reply cannot open the card again.
    fn close_detail(&mut self) {
        self.open = None;
        self.forget_move();
        if matches!(
            self.step,
            Some(Step::Detail | Step::Access | Step::Readback)
        ) {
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
    pub(crate) fn reply(&mut self, reply: Result<&str, &str>) -> Option<Read> {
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
            Step::Access => self.got_access(body),
            Step::Readback => self.got_readback(body),
        }
    }

    /// Ask what changed since the last check. `None` while a read is out or
    /// before anything was read. The first check only notes where the log is.
    pub(crate) fn poll(&mut self) -> Option<Read> {
        if self.busy() || self.is_empty() || self.approving.is_some() {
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
        self.col = self.col.min(self.columns.len().saturating_sub(1));
        self.row = self.row.min(self.in_column().saturating_sub(1));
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
    pub(crate) fn shown(&self) -> Shown {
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
        let status = match (&self.failed, self.busy()) {
            (Some(why), _) => Status::Failed(why.clone()),
            (None, true) => Status::Loading,
            (None, false) => Status::Ready,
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
                lines.splice(at..at, self.move_lines());
                lines
            }),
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
        title,
        detail: parts.join("  ·  "),
        picked,
    }
}

/// A key the tab understands, already mapped from the window's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Up,
    Down,
    Left,
    Right,
    Refresh,
    Cycle,
    /// Open the picked card; closes the open one.
    Enter,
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
        assert_eq!(t.reply(Ok(STONES)), None);
    }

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
    fn enter_reads_the_picked_card_and_left_or_enter_close_it() {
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
        assert_eq!(t.shown().detail, None, "Enter closes too");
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

    fn lines(t: &Tab) -> Vec<String> {
        t.shown().detail.expect("open")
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

    const GATED: &str = r#"{"columns":[{"id":"ready","label":"Ready","kind":"queue"},
        {"id":"review","label":"Review","kind":"work"},{"id":"done","label":"Done","kind":"done"}],
        "transitions":[{"from":"ready","to":"review","cap":"move","gate":true},
        {"from":"review","to":"done","cap":"close","gate":true}]}"#;
    const WHO_ADMIN: &str = r#"{"authenticated":true,"capabilities":["approve","admin"]}"#;
    const WHO_READER: &str = r#"{"authenticated":true,"capabilities":["read"]}"#;
    const AT_GATE: &str = r#"{"text_digest":"03e5680676b8a12c","card":{"id":"u1","number":1,
        "title":"One","project":"mill_board","column":"ready","tags":[]}}"#;

    /// A tab whose card #1 (column `ready`, one gate to `review`) is open.
    fn at_gate() -> Tab {
        Tab {
            columns: view::columns(GATED).unwrap(),
            open: Some(("u1".into(), view::detail(AT_GATE).unwrap())),
            ..Tab::default()
        }
    }

    /// Approve pressed and answered up to the confirm.
    fn confirming(t: &mut Tab) {
        assert_eq!(t.key(Key::Approve), Some(Read::Whoami));
        assert_eq!(t.reply(Ok(WHO_ADMIN)), Some(Read::Card { id: "u1".into() }));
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
        assert!(t.open.is_none(), "it only goes back");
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
    fn a_credential_that_cannot_approve_reads_nothing_more() {
        let mut t = at_gate();
        assert_eq!(t.key(Key::Approve), Some(Read::Whoami));
        assert_eq!(t.reply(Ok(WHO_READER)), None);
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
        assert_eq!(t.key(Key::Approve), Some(Read::Whoami));
        t.reply(Ok(WHO_ADMIN));
        assert_eq!(t.reply(Ok(&AT_GATE.replace("ready", "done"))), None);
        assert!(t.confirm().is_none());
    }

    #[test]
    fn a_pending_merge_approval_supplies_the_head_and_the_head_is_read_back() {
        let card = r#"{"text_digest":"03e5680676b8a12c","card":{"id":"u1","number":1,"title":"One",
            "project":"p","column":"review","duties":[
            {"duty":"approval","pending":true,"from":"review","to":"done","pr_head":"abc123"}]}}"#;
        let mut t = at_gate();
        t.open = Some(("u1".into(), view::detail(card).unwrap()));
        assert_eq!(t.key(Key::Approve), Some(Read::Whoami));
        t.reply(Ok(WHO_ADMIN));
        t.reply(Ok(card));
        assert!(
            t.confirm()
                .unwrap()
                .1
                .ends_with("Pull request head: abc123")
        );
        let Write::Approve { to, pr_head, .. } = sent(&mut t) else {
            panic!()
        };
        assert_eq!((to.as_str(), pr_head.as_deref()), ("done", Some("abc123")));
    }

    #[test]
    fn pending_filings_that_differ_are_not_resolved_by_the_tab() {
        let card = r#"{"text_digest":"03e5680676b8a12c","card":{"id":"u1","number":1,"title":"One",
            "project":"p","column":"review","duties":[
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
        assert_eq!(
            t.reply(Ok(WHO_ADMIN)),
            None,
            "its late reply changes nothing"
        );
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
}
