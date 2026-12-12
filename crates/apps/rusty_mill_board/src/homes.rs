//! Document homes (card #1782): each document names one home, which owns its latest version.
//!
//! The home is a repo path on the default branch, else an artifact or Doc id. `/mnt/project-files`
//! is scratch: it can be listed as a copy seen, never as a home. A document with no home is
//! reported as `unhomed`. The registry holds only the pointer; the version is looked up through
//! [`Versions`], so it cannot drift from the owner.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::domain::BoardError;
use crate::refs::{Pin, Ref, Versions};

/// Longest title, in characters.
pub const MAX_TITLE: usize = 200;
/// Most copies listed per document.
pub const MAX_COPIES: usize = 8;
const MAX_COPY: usize = 300;

/// One document and where its latest version lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Home {
    /// The project it belongs to; decides who may see it.
    pub project: String,
    /// What people call it; unique within the project.
    pub title: String,
    /// Its home: an unpinned `file:`, `artifact:` or `doc:` ref. `None`: unhomed.
    pub home: Option<Ref>,
    /// Other places it was seen (paths, links): to retire, never to trust.
    #[serde(default)]
    pub copies: Vec<String>,
}

impl Home {
    /// A validated entry.
    ///
    /// # Errors
    /// A blank or overlong title, a home that is not a document ref or that is pinned, or
    /// too many or malformed copies.
    pub fn new(
        project: &str,
        title: &str,
        home: Option<Ref>,
        copies: Vec<String>,
    ) -> Result<Self, BoardError> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > MAX_TITLE {
            return Err(BoardError::Invalid(
                "a document needs a title of 1 to 200 characters",
            ));
        }
        match &home {
            None => {}
            Some(r) if !matches!(r, Ref::File { .. } | Ref::Artifact { .. } | Ref::Doc { .. }) => {
                return Err(BoardError::Invalid(
                    "a home is a `file:`, `artifact:` or `doc:` ref",
                ));
            }
            Some(r) if r.pin() != Some(&Pin::Latest) => {
                return Err(BoardError::Invalid(
                    "a home is where the current version lives: leave the pin off",
                ));
            }
            Some(_) => {}
        }
        if copies.len() > MAX_COPIES
            || copies
                .iter()
                .any(|c| c.trim().is_empty() || c.len() > MAX_COPY || c.contains(['\n', '\r']))
        {
            return Err(BoardError::Invalid(
                "copies: at most 8 one-line entries of 300 bytes",
            ));
        }
        Ok(Self {
            project: project.to_owned(),
            title: title.to_owned(),
            home,
            copies,
        })
    }

    /// Where the home can be opened, when it is a repo file.
    #[must_use]
    pub fn url(&self) -> Option<String> {
        match &self.home {
            Some(Ref::File { repo, path, .. }) => {
                Some(format!("https://github.com/{repo}/blob/main/{path}"))
            }
            _ => None,
        }
    }

    /// Whether `query` names this document: its title (any case, a part of it), its home, or
    /// a copy.
    #[must_use]
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim();
        let by_ref = Ref::parse(q)
            .ok()
            .is_some_and(|r| self.home.as_ref().is_some_and(|h| same_document(h, &r)));
        by_ref
            || self.title.to_lowercase().contains(&q.to_lowercase())
            || self.copies.iter().any(|c| c == q)
    }
}

/// Two refs to the same document, ignoring the pin.
fn same_document(a: &Ref, b: &Ref) -> bool {
    match (a, b) {
        (
            Ref::File {
                repo: r1, path: p1, ..
            },
            Ref::File {
                repo: r2, path: p2, ..
            },
        ) => r1 == r2 && p1 == p2,
        (Ref::Artifact { slug: a, .. }, Ref::Artifact { slug: b, .. }) => a == b,
        (Ref::Doc { id: a, .. }, Ref::Doc { id: b, .. }) => a == b,
        _ => false,
    }
}

/// The registry's storage. Last write wins: it is a small pointer table, not a ledger.
pub trait HomeStore: Send + Sync {
    /// Every entry.
    ///
    /// # Errors
    /// If the store fails.
    fn homes(&self) -> Result<Vec<Home>, BoardError>;
    /// Add the entry, or replace the one with the same project and title.
    ///
    /// # Errors
    /// If the store fails.
    fn put(&self, home: &Home) -> Result<(), BoardError>;
}

/// Homes in memory, for tests and a board without a database.
#[derive(Default)]
pub struct MemHomes(Mutex<BTreeMap<(String, String), Home>>);

impl HomeStore for MemHomes {
    fn homes(&self) -> Result<Vec<Home>, BoardError> {
        let all = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(all.values().cloned().collect())
    }

    fn put(&self, home: &Home) -> Result<(), BoardError> {
        let mut all = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        all.insert((home.project.clone(), home.title.clone()), home.clone());
        Ok(())
    }
}

/// One answer of `board_where`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Where {
    /// The document.
    pub title: String,
    /// Its project.
    pub project: String,
    /// Where its latest version lives; `None` when unhomed.
    pub home: Option<Ref>,
    /// `repo_file`, `artifact` or `doc`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    /// No home is named: fix this first.
    pub unhomed: bool,
    /// The home's current version, if its owner could say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// A link to the home, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Other places it was seen.
    pub copies_seen: Vec<String>,
}

/// The entries `query` names that `visible` allows, with their current versions.
#[must_use]
pub fn answer(
    all: Vec<Home>,
    query: &str,
    visible: impl Fn(&str) -> bool,
    versions: Option<&dyn Versions>,
) -> Vec<Where> {
    all.into_iter()
        .filter(|h| visible(&h.project) && h.matches(query))
        .map(|h| Where {
            url: h.url(),
            kind: h.home.as_ref().map(|r| match r {
                Ref::File { .. } => "repo_file",
                Ref::Artifact { .. } => "artifact",
                _ => "doc",
            }),
            unhomed: h.home.is_none(),
            version: h
                .home
                .as_ref()
                .zip(versions)
                .and_then(|(r, v)| v.current(r).ok().flatten()),
            title: h.title,
            project: h.project,
            home: h.home,
            copies_seen: h.copies,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(project: &str, title: &str, home: Option<&str>, copies: &[&str]) -> Home {
        let home = home.map(|h| Ref::parse(h).expect("ref"));
        Home::new(
            project,
            title,
            home,
            copies.iter().map(|c| (*c).to_owned()).collect(),
        )
        .expect("home")
    }

    struct At(&'static str);
    impl Versions for At {
        fn current(&self, _: &Ref) -> Result<Option<String>, String> {
            Ok(Some(self.0.to_owned()))
        }
    }

    fn all() -> Vec<Home> {
        vec![
            home(
                "mill_board",
                "Cross-linking design",
                Some("file:Rusty-Mill/rusty_mill/docs/d.md"),
                &["/mnt/project-files/d.md"],
            ),
            home("mill_board", "Release plan", None, &[]),
            home("secret", "Secret doc", Some("doc:abc"), &[]),
        ]
    }

    #[test]
    fn found_by_title_ref_or_copy_with_version_url_and_copies() {
        let v = At("c0ffee");
        for q in [
            "cross-linking",
            "file:Rusty-Mill/rusty_mill/docs/d.md@old",
            "/mnt/project-files/d.md",
        ] {
            let got = answer(all(), q, |_| true, Some(&v));
            assert_eq!(got.len(), 1, "{q}");
            let w = &got[0];
            assert_eq!(w.version.as_deref(), Some("c0ffee"));
            assert_eq!(w.kind, Some("repo_file"));
            assert_eq!(w.copies_seen, ["/mnt/project-files/d.md"]);
            assert_eq!(
                w.url.as_deref(),
                Some("https://github.com/Rusty-Mill/rusty_mill/blob/main/docs/d.md")
            );
            assert!(!w.unhomed);
        }
    }

    #[test]
    fn a_document_with_no_home_is_flagged() {
        let got = answer(all(), "release", |_| true, None);
        assert!(got[0].unhomed && got[0].home.is_none() && got[0].version.is_none());
    }

    #[test]
    fn what_the_caller_cannot_read_is_absent() {
        let got = answer(all(), "secret", |p| p != "secret", None);
        assert!(got.is_empty(), "same as a document that does not exist");
        assert!(answer(all(), "doc:abc", |p| p != "secret", None).is_empty());
    }

    #[test]
    fn a_home_must_be_a_current_document_ref() {
        let ok = |h: &str| Home::new("p", "t", Some(Ref::parse(h).expect("ref")), vec![]);
        assert!(ok("doc:x").is_ok() && ok("artifact:x@latest").is_ok());
        assert!(ok("doc:x@v2").is_err(), "pinned");
        assert!(ok("card:1").is_err(), "not a document");
        assert!(Home::new("p", " ", None, vec![]).is_err());
        assert!(Home::new("p", "t", None, vec!["a\nb".into()]).is_err());
        assert!(Home::new("p", "t", None, vec!["x".into(); 9]).is_err());
    }

    #[test]
    fn put_replaces_by_project_and_title() {
        let store = MemHomes::default();
        store.put(&home("p", "T", None, &[])).expect("put");
        store.put(&home("p", "T", Some("doc:x"), &[])).expect("put");
        let all = store.homes().expect("homes");
        assert_eq!(all.len(), 1);
        assert!(all[0].home.is_some());
    }
}
