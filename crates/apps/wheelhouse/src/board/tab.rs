//! The Mill Board tab's controller (card #1744, slice S2): reads in order
//! (projects, columns, card pages), keeps what it read, and turns keys into
//! the next read. Pure: no pixels, no I/O. The host runs each [`Read`] and
//! feeds back the reply; one read is out at a time.
//!
//! A failed read keeps the last good data and says why; the next Refresh
//! tries again. Read-only: no key changes the board.

use super::Read;
use super::view::{self, Card, Column};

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

/// What the read in flight is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Projects,
    Columns,
    Cards,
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

/// What the painter draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub project: String,
    pub heads: Vec<Head>,
    pub lines: Vec<Line>,
    pub status: Status,
}

#[derive(Debug, Default)]
pub(crate) struct Tab {
    projects: Vec<String>,
    project: usize,
    columns: Vec<Column>,
    cards: Vec<Card>,
    /// Cards of a read in progress; replaces `cards` when it ends.
    fresh: Vec<Card>,
    /// Columns of a read in progress; swapped in with `fresh`, never alone.
    fresh_cols: Option<Vec<Column>>,
    col: usize,
    row: usize,
    step: Option<Step>,
    /// The cursors the read in progress has followed.
    seen: Vec<String>,
    failed: Option<String>,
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
        self.fresh.clear();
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
        match key {
            Key::Up => self.row = self.row.saturating_sub(1),
            Key::Down => self.row = (self.row + 1).min(self.in_column().saturating_sub(1)),
            Key::Left => self.go(self.col.saturating_sub(1)),
            Key::Right => self.go((self.col + 1).min(self.columns.len().saturating_sub(1))),
            Key::Refresh => return self.start(),
            Key::Cycle => return self.cycle(),
        }
        None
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
        self.fresh.clear();
        self.col = 0;
        self.row = 0;
        self.failed = None;
        self.seen.clear();
        self.step = Some(Step::Cards);
        Some(self.page(None))
    }

    fn page(&self, cursor: Option<String>) -> Read {
        Read::Cards {
            project: self.projects[self.project].clone(),
            column: None,
            tag: None,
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
        }
    }

    fn fail(&mut self, why: String) -> Option<Read> {
        self.step = None;
        self.fresh.clear();
        self.fresh_cols = None;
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
        Some(self.page(None))
    }

    fn got_cards(&mut self, body: &str) -> Option<Read> {
        let page = match view::cards(body) {
            Ok(p) => p,
            Err(e) => return self.fail(e.to_string()),
        };
        self.fresh.extend(page.cards);
        if let Some(next) = page.next {
            if self.seen.contains(&next) || self.seen.len() >= MAX_PAGES {
                return self.fail("the board's card pages did not end".into());
            }
            self.seen.push(next.clone());
            return Some(self.page(Some(next)));
        }
        self.cards = std::mem::take(&mut self.fresh);
        // A cards-only read (cycling projects) keeps the published layout.
        if let Some(c) = self.fresh_cols.take() {
            self.columns = c;
        }
        self.step = None;
        self.col = self.col.min(self.columns.len().saturating_sub(1));
        self.row = self.row.min(self.in_column().saturating_sub(1));
        None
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
        Shown {
            project: self.projects.get(self.project).cloned().unwrap_or_default(),
            heads,
            lines,
            status,
        }
    }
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
        assert_eq!(t.reply(Ok(PAGE2)), None);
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
        assert_eq!(t.reply(Ok(r#"{"cards":[]}"#)), None);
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
        assert_eq!(t.reply(Ok(page)), None);
        let s = t.shown();
        assert_eq!(labels(&s), [("Later".to_string(), 1)]);
        assert_eq!(s.lines[0].title, "#9  Nine");
    }

    #[test]
    fn cycling_projects_keeps_the_published_columns() {
        let mut t = loaded();
        t.key(Key::Cycle);
        let page = r#"{"cards":[{"number":7,"title":"Seven","project":"wheelhouse","column":"ready","tags":[]}]}"#;
        assert_eq!(t.reply(Ok(page)), None);
        let s = t.shown();
        assert_eq!(s.heads.iter().map(|h| h.count).collect::<Vec<_>>(), [1, 0]);
        assert_eq!(s.lines[0].title, "#7  Seven");
    }

    #[test]
    fn a_refresh_keeps_the_project_the_user_is_on() {
        let mut t = loaded();
        t.key(Key::Cycle);
        t.reply(Ok(r#"{"cards":[]}"#));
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
}
