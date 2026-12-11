//! The workspace explorer panel's view state (gui-design D99, card #1573).
//!
//! The source owns the tree and its calls; the panel holds what it was told
//! to show ([`Snapshot`]), the scroll that keeps the cursor in view, and
//! turns keys into [`Intent`]s for the source. Pure: no pixels, no I/O.
//!
//! Card-wide scope (gui-design D109, rusty_term D379/D380): `[` and `]`
//! move the tree between the blocks of one card shown in the window;
//! [`card_blocks`] and [`card_step`] pick them, the window moves the focus.

use super::source::OverviewCard;

/// One visible row of the tree, as the source flattened it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Nesting depth; the root's children are 0.
    pub depth: u16,
    /// The name to show (unescaped); the cut summary's text for a summary.
    pub name: String,
    pub dir: bool,
    /// Whether a directory shows its children.
    pub open: bool,
    /// The change letter, or `*` for a directory with a change below it.
    pub mark: Option<char>,
    /// A cut-listing summary, such as "3 not shown": drawn quiet, never selected.
    pub summary: bool,
    /// One wrapped line of the snapshot's note, which the view puts above
    /// the rows: drawn in the state style, never selected (gui-design D108).
    pub note: bool,
}

impl Row {
    /// Neither selected, lit nor clicked: a summary or a note line.
    #[must_use]
    pub fn inert(&self) -> bool {
        self.summary || self.note
    }

    /// A line of the note, as the view wraps it.
    #[must_use]
    pub fn note_line(text: String) -> Self {
        Self {
            depth: 0,
            name: text,
            dir: false,
            open: false,
            mark: None,
            summary: false,
            note: true,
        }
    }
}

/// What the panel shows besides rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Reading the folder at this path.
    Loading(String),
    /// The tree.
    #[default]
    Tree,
    /// The workspace has no entries.
    Empty,
    /// The server refused, in one line.
    Refused(String),
    /// An owner-only block this client does not hold: take over first.
    TakeOver,
    /// Another block of the card whose lease this client (named) holds:
    /// said, never taken over (gui-design D109, rusty_term D380 (1)).
    LeasedElsewhere(String),
}

impl State {
    /// What a card peer's tree says: a lease this client lacks because
    /// `holder` has it reads "leased elsewhere", not "take over" (D109).
    #[must_use]
    pub fn on_peer(self, holder: Option<&str>) -> Self {
        match (self, holder) {
            (Self::TakeOver, Some(h)) => Self::LeasedElsewhere(h.to_owned()),
            (state, _) => state,
        }
    }
}

/// Everything the panel draws, pushed whole by the source on each change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub state: State,
    pub rows: Vec<Row>,
    /// Index into `rows` of the selected row.
    pub cursor: usize,
    /// The selected row's path in the workspace (`.` for the root): what
    /// copy puts on the clipboard.
    pub path: String,
    /// Size and age of the selected row, when the server tells them.
    pub footer: Option<String>,
    /// Said above the rows while the marks are attributed ones (gui-design
    /// D108); the view wraps it into leading [`Row::note`] lines.
    pub note: Option<String>,
}

/// What the user asked of the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Move the cursor by this many rows.
    Step(isize),
    /// Open the selected directory.
    Enter,
    /// Close it, or go to its parent.
    Leave,
    /// Select row `n` of the snapshot (a click).
    Select(usize),
}

/// A key the panel understands, already mapped from the window's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    PageUp,
    PageDown,
    Copy,
    Close,
    /// `[`: the previous block of the card (D109).
    PrevBlock,
    /// `]`: the next block of the card (D109).
    NextBlock,
}

/// What a key or click did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Ask(Intent),
    /// Put this path on the clipboard.
    Copy(String),
    Close,
    /// Move the tree to the next (`true`) or previous block of the card;
    /// asked only while the scope is card-wide (D109).
    Card(bool),
}

/// The open panel.
#[derive(Debug, Default)]
pub struct Panel {
    /// The block the tree belongs to; `None` while closed.
    key: Option<u64>,
    snap: Snapshot,
    /// Index of the first row drawn.
    top: usize,
    /// How many rows fit; set by the view each paint.
    page: usize,
    /// The tree's block is block `i` of `n` (1-based) of its card in the
    /// window; `None` when there is no widening (D109).
    scope: Option<(usize, usize)>,
}

impl Panel {
    /// Opens the panel for block `key`, showing nothing until a snapshot comes.
    pub fn open(&mut self, key: u64) {
        *self = Self {
            key: Some(key),
            page: 1,
            ..Self::default()
        };
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.key.is_some()
    }

    /// The block the open panel belongs to.
    #[must_use]
    pub fn block(&self) -> Option<u64> {
        self.key
    }

    #[must_use]
    pub fn snapshot(&self) -> &Snapshot {
        &self.snap
    }

    /// The card-wide position, "{i} of {n}", when widening applies (D109).
    #[must_use]
    pub fn scope(&self) -> Option<(usize, usize)> {
        self.scope
    }

    /// Sets the card-wide position; one of fewer than two blocks is none.
    pub fn set_scope(&mut self, scope: Option<(usize, usize)>) {
        self.scope = scope.filter(|&(_, n)| n >= 2);
    }

    /// Index of the first row to draw.
    #[must_use]
    pub fn top(&self) -> usize {
        self.top
    }

    /// Takes the source's newest snapshot for block `key`; one for a block
    /// the panel is not open on is dropped.
    pub fn set(&mut self, key: u64, mut snap: Snapshot) -> bool {
        if self.key != Some(key) {
            return false;
        }
        snap.cursor = snap.cursor.min(snap.rows.len().saturating_sub(1));
        self.snap = snap;
        self.scroll();
        true
    }

    /// Tells the panel how many rows fit, from the last paint.
    pub fn fit(&mut self, page: usize) {
        self.page = page.max(1);
        self.scroll();
    }

    fn scroll(&mut self) {
        let (cursor, page) = (self.snap.cursor, self.page);
        let last = self.snap.rows.len().saturating_sub(page);
        self.top = self.top.min(last);
        if cursor < self.top {
            self.top = cursor;
        } else if cursor >= self.top + page {
            self.top = cursor + 1 - page;
        }
    }

    /// A key while the panel is open; `None` for a card key with no
    /// widening (inert, D109).
    #[must_use]
    pub fn key(&self, key: Key) -> Option<Out> {
        let page = isize::try_from(self.page).unwrap_or(isize::MAX);
        Some(Out::Ask(match key {
            Key::PrevBlock | Key::NextBlock => {
                return self.scope.map(|_| Out::Card(key == Key::NextBlock));
            }
            Key::Close => return Some(Out::Close),
            Key::Copy => return Some(Out::Copy(self.snap.path.clone())),
            Key::Up => Intent::Step(-1),
            Key::Down => Intent::Step(1),
            Key::PageUp => Intent::Step(-page),
            Key::PageDown => Intent::Step(page),
            Key::Left => Intent::Leave,
            Key::Right | Key::Enter => Intent::Enter,
        }))
    }

    /// A click on visible row `n` (counted from the first drawn); one past
    /// the rows, or on a summary or note line, asks nothing. The row asked
    /// for is counted as the source counts it, without the note lines.
    #[must_use]
    pub fn click(&self, n: usize) -> Option<Out> {
        let at = self.top + n;
        let row = self.snap.rows.get(at)?;
        let notes = self.snap.rows.iter().take_while(|r| r.note).count();
        (!row.inert()).then(|| Out::Ask(Intent::Select(at - notes)))
    }
}

/// The blocks of `key`'s card among `shown` (the window's blocks that can
/// show a workspace, in walk order), `key` included; empty when its block
/// has no card, or no other block of the card is shown (D109, D379). The
/// card is the launcher's unverified label: it only groups blocks the
/// window already holds.
#[must_use]
pub fn card_blocks(cards: &[OverviewCard], shown: &[u64], key: u64) -> Vec<u64> {
    let Some(card) = cards
        .iter()
        .filter(|c| c.card.is_some())
        .find(|c| c.tiles.iter().any(|t| t.key == key))
    else {
        return Vec::new();
    };
    let of_card = |k: &u64| card.tiles.iter().any(|t| t.key == *k && !t.detached);
    let blocks: Vec<u64> = shown.iter().copied().filter(of_card).collect();
    match blocks.len() >= 2 && blocks.contains(&key) {
        true => blocks,
        false => Vec::new(),
    }
}

/// The block after (or before) `from` in `blocks`, wrapping at the ends as
/// the TUI's walk does; `None` when there is nowhere else to go.
#[must_use]
pub fn card_step(blocks: &[u64], from: u64, forward: bool) -> Option<u64> {
    let n = blocks.len();
    let at = blocks.iter().position(|&b| b == from)?;
    let to = if forward {
        (at + 1) % n
    } else {
        (at + n - 1) % n
    };
    blocks.get(to).copied().filter(|&b| b != from)
}

/// `key`'s place in `blocks` as "{i} of {n}", 1-based.
#[must_use]
pub fn card_place(blocks: &[u64], key: u64) -> Option<(usize, usize)> {
    let at = blocks.iter().position(|&b| b == key)?;
    Some((at + 1, blocks.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::source::OverviewTile;

    fn row(name: &str) -> Row {
        Row {
            depth: 0,
            name: name.into(),
            dir: false,
            open: false,
            mark: None,
            summary: false,
            note: false,
        }
    }

    fn snap(n: usize, cursor: usize) -> Snapshot {
        Snapshot {
            rows: (0..n).map(|i| row(&i.to_string())).collect(),
            cursor,
            ..Snapshot::default()
        }
    }

    fn open(page: usize) -> Panel {
        let mut p = Panel::default();
        p.open(7);
        p.fit(page);
        p
    }

    #[test]
    fn closed_panel_drops_snapshots() {
        let mut p = Panel::default();
        assert!(!p.set(7, snap(3, 0)));
        p.open(7);
        assert!(!p.set(8, snap(3, 0)));
        assert!(p.set(7, snap(3, 0)));
        p.close();
        assert!(!p.is_open());
    }

    #[test]
    fn cursor_is_kept_in_view() {
        let mut p = open(4);
        p.set(7, snap(10, 0));
        assert_eq!(p.top(), 0);
        p.set(7, snap(10, 6));
        assert_eq!(p.top(), 3, "the cursor sits on the last visible row");
        p.set(7, snap(10, 2));
        assert_eq!(p.top(), 2, "scrolls back up to the cursor");
    }

    #[test]
    fn cursor_past_the_rows_is_clamped() {
        let mut p = open(4);
        p.set(7, snap(3, 9));
        assert_eq!(p.snapshot().cursor, 2);
        p.set(7, snap(0, 9));
        assert_eq!(p.snapshot().cursor, 0);
    }

    #[test]
    fn keys_become_intents() {
        let mut p = open(5);
        assert_eq!(p.key(Key::Down), Some(Out::Ask(Intent::Step(1))));
        assert_eq!(p.key(Key::PageUp), Some(Out::Ask(Intent::Step(-5))));
        assert_eq!(p.key(Key::Left), Some(Out::Ask(Intent::Leave)));
        assert_eq!(p.key(Key::Right), Some(Out::Ask(Intent::Enter)));
        assert_eq!(p.key(Key::Enter), Some(Out::Ask(Intent::Enter)));
        let mut s = snap(1, 0);
        s.path = "src/lib.rs".into();
        p.set(7, s);
        assert_eq!(p.key(Key::Copy), Some(Out::Copy("src/lib.rs".into())));
        assert_eq!(p.key(Key::Close), Some(Out::Close));
    }

    #[test]
    fn click_selects_a_row_of_the_scrolled_view() {
        let mut p = open(3);
        p.set(7, snap(10, 5));
        assert_eq!(p.top(), 3);
        assert_eq!(p.click(1), Some(Out::Ask(Intent::Select(4))));
        assert_eq!(p.click(9), None, "past the last row");
    }

    #[test]
    fn click_on_a_summary_asks_nothing() {
        let mut p = open(3);
        let mut s = snap(2, 0);
        s.rows[1].summary = true;
        p.set(7, s);
        assert_eq!(p.click(1), None);
        assert_eq!(p.click(0), Some(Out::Ask(Intent::Select(0))));
    }

    #[test]
    fn a_click_on_a_note_asks_nothing_and_rows_below_it_count_without_it() {
        let mut p = open(10);
        let mut s = snap(3, 2);
        s.rows.insert(0, Row::note_line("a".into()));
        s.rows.insert(1, Row::note_line("b".into()));
        assert!(p.set(7, s));
        assert_eq!(p.click(0), None);
        assert_eq!(p.click(1), None);
        assert_eq!(p.click(2), Some(Out::Ask(Intent::Select(0))));
        assert_eq!(p.click(4), Some(Out::Ask(Intent::Select(2))));
    }

    fn tile(key: u64, detached: bool) -> OverviewTile {
        OverviewTile {
            key,
            window: 1,
            name: String::new(),
            role: String::new(),
            agent: false,
            exited: false,
            detached,
            holder: None,
        }
    }

    fn cards() -> Vec<OverviewCard> {
        vec![
            OverviewCard {
                card: Some("#1573".into()),
                tiles: vec![
                    tile(1, false),
                    tile(3, false),
                    tile(5, true),
                    tile(9, false),
                ],
            },
            OverviewCard {
                card: None,
                tiles: vec![tile(2, false), tile(4, false)],
            },
        ]
    }

    #[test]
    fn a_card_groups_its_shown_blocks_in_walk_order() {
        // 9 is in another window (not shown), 5 is detached.
        let shown = [3, 2, 5, 1, 4];
        assert_eq!(card_blocks(&cards(), &shown, 1), vec![3, 1]);
        assert_eq!(card_blocks(&cards(), &shown, 3), vec![3, 1]);
    }

    #[test]
    fn no_card_or_a_lone_block_has_no_widening() {
        assert!(card_blocks(&cards(), &[1, 2, 4], 2).is_empty(), "no card");
        assert!(card_blocks(&cards(), &[1, 2], 1).is_empty(), "only block");
        assert!(
            card_blocks(&cards(), &[3, 9], 1).is_empty(),
            "key not shown"
        );
        assert!(
            card_blocks(&cards(), &[1, 3], 7).is_empty(),
            "unknown block"
        );
        assert!(card_blocks(&[], &[1, 3], 1).is_empty(), "no overview");
    }

    #[test]
    fn steps_wrap_at_both_ends() {
        let b = [3, 1, 9];
        assert_eq!(card_step(&b, 3, true), Some(1));
        assert_eq!(card_step(&b, 9, true), Some(3));
        assert_eq!(card_step(&b, 3, false), Some(9));
        assert_eq!(card_step(&b, 1, false), Some(3));
        assert_eq!(card_step(&[3], 3, true), None);
        assert_eq!(card_step(&b, 7, true), None);
        assert_eq!(card_place(&b, 9), Some((3, 3)));
        assert_eq!(card_place(&b, 7), None);
    }

    #[test]
    fn a_peer_held_elsewhere_says_so_and_offers_no_take_over() {
        assert_eq!(
            State::TakeOver.on_peer(Some("laptop")),
            State::LeasedElsewhere("laptop".into())
        );
        assert_eq!(
            State::TakeOver.on_peer(None),
            State::TakeOver,
            "holder unknown"
        );
        assert_eq!(State::Tree.on_peer(Some("laptop")), State::Tree);
    }

    #[test]
    fn card_keys_ask_only_while_widened() {
        let mut p = open(5);
        assert_eq!(p.key(Key::NextBlock), None, "inert without a scope");
        p.set_scope(Some((1, 1)));
        assert_eq!(p.scope(), None, "one block is no widening");
        p.set_scope(Some((1, 2)));
        assert_eq!(p.key(Key::NextBlock), Some(Out::Card(true)));
        assert_eq!(p.key(Key::PrevBlock), Some(Out::Card(false)));
        p.open(8);
        assert_eq!(p.scope(), None, "a reopened panel starts unscoped");
    }
}
