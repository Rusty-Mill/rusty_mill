//! Project names that differ only in spelling, like `portfolio-intelligence` beside
//! `portfolio_intelligence` (card #1716). Finding them is a dry run: merging is a separate
//! act that waits for a person's go on this report.

use serde::Serialize;

/// One project name and what it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Spelling {
    /// The name as stored.
    pub name: String,
    /// Open cards (not Done).
    pub open: usize,
    /// Done cards on the board.
    pub done: usize,
    /// Archived cards.
    pub archived: usize,
    /// `active`, `paused`, `experiment` or `archived`.
    pub status: String,
    /// Repositories its registry entry links (none when it is only in cards or the status list).
    pub repos: Vec<String>,
    /// The name is also a repository's own name, so it is that repository's own project: it
    /// cannot be removed, only emptied of cards and returned to `active`.
    pub repo_project: bool,
}

impl Spelling {
    /// A name holding no cards yet.
    pub fn new(name: &str, status: &str, repos: Vec<String>) -> Self {
        Self {
            name: name.to_owned(),
            open: 0,
            done: 0,
            archived: 0,
            status: status.to_owned(),
            repos,
            repo_project: false,
        }
    }

    /// Mark this name as a repository's own project.
    #[must_use]
    pub fn named_like_a_repository(mut self, yes: bool) -> Self {
        self.repo_project = yes;
        self
    }

    fn cards(&self) -> usize {
        self.open + self.done + self.archived
    }
}

/// Spellings of one name; `canonical` is the one to keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpellingGroup {
    /// Which spelling to keep: the one holding most cards, then the one in the registry, then
    /// the one written with underscores, then the first by name.
    pub canonical: String,
    /// Every spelling, canonical first.
    pub spellings: Vec<Spelling>,
}

/// A name with case folded and `-`, `.` and spaces read as `_`.
pub fn normal(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '-' | '.' | ' ' => '_',
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

/// The groups of two or more spellings, in the order of their normal form.
pub fn spelling_groups(all: Vec<Spelling>) -> Vec<SpellingGroup> {
    let mut by_form: std::collections::BTreeMap<String, Vec<Spelling>> = Default::default();
    for s in all {
        by_form.entry(normal(&s.name)).or_default().push(s);
    }
    by_form
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|mut g| {
            g.sort_by(|a, b| {
                b.cards()
                    .cmp(&a.cards())
                    .then(b.repos.len().cmp(&a.repos.len()))
                    .then(b.name.contains('_').cmp(&a.name.contains('_')))
                    .then(a.name.cmp(&b.name))
            });
            SpellingGroup {
                canonical: g[0].name.clone(),
                spellings: g,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp(name: &str, cards: usize, repos: &[&str]) -> Spelling {
        Spelling {
            done: cards,
            ..Spelling::new(
                name,
                "active",
                repos.iter().map(|r| (*r).to_owned()).collect(),
            )
        }
    }

    #[test]
    fn spellings_of_one_name_group_and_the_one_with_cards_wins() {
        let got = spelling_groups(vec![
            sp("converge-continuum", 1, &[]),
            sp("converge_continuum", 0, &["converge"]),
            sp("other", 5, &[]),
        ]);
        assert_eq!(got.len(), 1, "a name alone is not a group");
        assert_eq!(got[0].canonical, "converge-continuum");
        assert_eq!(got[0].spellings.len(), 2);
    }

    #[test]
    fn with_no_cards_the_registry_entry_then_underscores_win() {
        let a = spelling_groups(vec![
            sp("portfolio-intelligence", 0, &[]),
            sp("portfolio_intelligence", 0, &["portfolio"]),
        ]);
        assert_eq!(a[0].canonical, "portfolio_intelligence");
        let b = spelling_groups(vec![sp("a-b", 0, &[]), sp("a_b", 0, &[])]);
        assert_eq!(b[0].canonical, "a_b");
    }

    #[test]
    fn case_dots_and_spaces_are_spellings_too() {
        assert_eq!(normal("Rusty.Mill x"), "rusty_mill_x");
        assert_eq!(
            spelling_groups(vec![sp("A.b", 0, &[]), sp("a_b", 0, &[])]).len(),
            1
        );
    }
}
