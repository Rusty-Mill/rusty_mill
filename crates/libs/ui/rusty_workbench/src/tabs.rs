//! The tab strip's state (card #1868), extracted from Wheelhouse's tab seam:
//! which tabs there are, which one's page is open (at most one), and each
//! tab's badge. Pure state: opening returns what changed and the host does
//! the side effects (closing overlays, starting reads). Strip layout, the
//! chip's label-to-count fallback and key routing (Esc, text capture) stay
//! with the host.

use std::fmt;

/// A tab's identity, chosen by the caller; unique within a [`Tabs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(pub u32);

/// What waits on a tab: the count and the tab's own words for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub count: usize,
    pub label: String,
}

/// One tab in the strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: TabId,
    pub title: String,
    pub badge: Option<Badge>,
}

/// The open page before and after an action; equal when nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub from: Option<TabId>,
    pub to: Option<TabId>,
}

impl Change {
    /// Whether the open page differs.
    pub fn changed(self) -> bool {
        self.from != self.to
    }
}

/// An id that no tab has, or that a tab already has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabError {
    Unknown(TabId),
    Duplicate(TabId),
}

impl fmt::Display for TabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(id) => write!(f, "no tab with id {}", id.0),
            Self::Duplicate(id) => write!(f, "a tab with id {} already exists", id.0),
        }
    }
}

impl std::error::Error for TabError {}

/// The strip: tabs in order, and which one is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tabs {
    tabs: Vec<Tab>,
    open: Option<usize>,
}

impl Tabs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a tab, closed. Its id must be new.
    pub fn add(&mut self, tab: Tab) -> Result<(), TabError> {
        if self.position(tab.id).is_some() {
            return Err(TabError::Duplicate(tab.id));
        }
        self.tabs.push(tab);
        Ok(())
    }

    /// The tabs in strip order.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// The tab whose page is open, if any.
    pub fn open_id(&self) -> Option<TabId> {
        self.open.map(|i| self.tabs[i].id)
    }

    /// Open `id`'s page, closing the one that was open.
    pub fn open(&mut self, id: TabId) -> Result<Change, TabError> {
        let at = self.position(id).ok_or(TabError::Unknown(id))?;
        Ok(self.go(Some(at)))
    }

    /// Close the open page, if any.
    pub fn close(&mut self) -> Change {
        self.go(None)
    }

    /// Open the tab after the open one, wrapping; with none open, the first.
    /// Nothing changes in an empty strip.
    pub fn open_next(&mut self) -> Change {
        let n = self.tabs.len();
        let to = self.open.map_or(0, |i| (i + 1) % n.max(1));
        self.go_in_strip(to)
    }

    /// Open the tab before the open one, wrapping; with none open, the last.
    /// Nothing changes in an empty strip.
    pub fn open_prev(&mut self) -> Change {
        let n = self.tabs.len();
        let to = self
            .open
            .map_or(n.saturating_sub(1), |i| (i + n - 1) % n.max(1));
        self.go_in_strip(to)
    }

    /// Set or clear `id`'s badge. Works whether or not the tab is open, so a
    /// chip shows before its page is ever opened.
    pub fn set_badge(&mut self, id: TabId, badge: Option<Badge>) -> Result<(), TabError> {
        let at = self.position(id).ok_or(TabError::Unknown(id))?;
        self.tabs[at].badge = badge;
        Ok(())
    }

    fn position(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn go_in_strip(&mut self, to: usize) -> Change {
        self.go((to < self.tabs.len()).then_some(to))
    }

    fn go(&mut self, to: Option<usize>) -> Change {
        let from = self.open_id();
        self.open = to;
        Change {
            from,
            to: self.open_id(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u32, title: &str) -> Tab {
        Tab {
            id: TabId(id),
            title: title.to_owned(),
            badge: None,
        }
    }

    fn strip() -> Tabs {
        let mut t = Tabs::new();
        for (id, title) in [(1, "Terminal"), (2, "Board"), (3, "Portfolio")] {
            t.add(tab(id, title)).expect("new id");
        }
        t
    }

    #[test]
    fn at_most_one_page_is_open_and_opening_reports_the_change() {
        let mut t = strip();
        assert_eq!(t.open_id(), None);
        let c = t.open(TabId(2)).expect("known");
        assert_eq!((c.from, c.to), (None, Some(TabId(2))));
        let c = t.open(TabId(3)).expect("known");
        assert_eq!((c.from, c.to), (Some(TabId(2)), Some(TabId(3))));
        assert_eq!(t.open_id(), Some(TabId(3)));
        let again = t.open(TabId(3)).expect("known");
        assert!(!again.changed(), "reopening the open tab is no change");
    }

    #[test]
    fn close_reports_what_was_open_and_is_idempotent() {
        let mut t = strip();
        t.open(TabId(1)).expect("known");
        let c = t.close();
        assert_eq!((c.from, c.to), (Some(TabId(1)), None));
        assert!(!t.close().changed());
    }

    #[test]
    fn unknown_and_duplicate_ids_are_errors_and_change_nothing() {
        let mut t = strip();
        t.open(TabId(1)).expect("known");
        assert_eq!(t.open(TabId(9)), Err(TabError::Unknown(TabId(9))));
        assert_eq!(t.add(tab(2, "Again")), Err(TabError::Duplicate(TabId(2))));
        assert_eq!(
            t.set_badge(TabId(9), None),
            Err(TabError::Unknown(TabId(9)))
        );
        assert_eq!(t.open_id(), Some(TabId(1)));
        assert_eq!(t.tabs().len(), 3);
    }

    #[test]
    fn next_and_prev_wrap_and_start_from_the_ends_when_none_is_open() {
        let mut t = strip();
        assert_eq!(t.open_next().to, Some(TabId(1)), "none open: first");
        assert_eq!(t.open_next().to, Some(TabId(2)));
        assert_eq!(t.open_next().to, Some(TabId(3)));
        assert_eq!(t.open_next().to, Some(TabId(1)), "wraps");
        assert_eq!(t.open_prev().to, Some(TabId(3)), "wraps back");
        t.close();
        assert_eq!(t.open_prev().to, Some(TabId(3)), "none open: last");
    }

    #[test]
    fn an_empty_strip_has_nothing_to_move_to() {
        let mut t = Tabs::new();
        assert!(!t.open_next().changed());
        assert!(!t.open_prev().changed());
        assert_eq!(t.open_id(), None);
    }

    #[test]
    fn a_badge_can_be_set_while_no_tab_is_open() {
        let mut t = strip();
        let badge = Badge {
            count: 3,
            label: "3 decisions waiting".to_owned(),
        };
        t.set_badge(TabId(2), Some(badge.clone())).expect("known");
        assert_eq!(t.open_id(), None);
        assert_eq!(t.tabs()[1].badge, Some(badge));
        t.set_badge(TabId(2), None).expect("known");
        assert_eq!(t.tabs()[1].badge, None);
    }
}
