//! The repository list GitHub owns (card #1716): what GitHub says exists, and how that lines up
//! with the registry's repositories. Pure: the GitHub adapter is [`crate::github::GithubRepos`].
//!
//! Identity is the numeric GitHub id, so a rename or transfer is not "gone plus new".

use serde::{Deserialize, Serialize};

/// What GitHub says about one repository. Read-only; never typed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observed {
    /// GitHub's stable id.
    pub id: u64,
    /// `owner/name` now.
    pub slug: String,
    /// The branch new work targets.
    pub default_branch: String,
    /// Archived (read-only) on GitHub.
    pub archived: bool,
    /// Not publicly visible.
    pub private: bool,
    /// Slugs this repository had before, oldest first (kept across refreshes, so a rename is
    /// still told after the next one).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<String>,
}

/// An owner whose repositories are listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Owner {
    /// A user's repositories: private ones too when the token is that user's own, else only
    /// the public ones; never another account's list.
    User(String),
    /// An organization's repositories.
    Org(String),
}

/// Why a list could not be read. The previous snapshot is kept and marked stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError(pub String);

/// The port: where the list comes from.
pub trait RepoSource {
    /// Every repository of `owners`, all or an error (never a partial list).
    ///
    /// # Errors
    /// If GitHub cannot be reached, refuses the token, or answers something unexpected.
    fn list(&self, owners: &[Owner]) -> Result<Vec<Observed>, SourceError>;
}

/// The last good list, and whether the latest refresh failed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// When the list was last read in full, in epoch milliseconds.
    pub fetched_ms: u64,
    /// The last refresh failed: `repos` is the one before it.
    pub stale: bool,
    /// The repositories.
    pub repos: Vec<Observed>,
}

impl Snapshot {
    /// The snapshot after a refresh at `now_ms`: the new list, or the old one marked stale.
    pub fn refreshed(self, now_ms: u64, listed: Result<Vec<Observed>, SourceError>) -> Self {
        match listed {
            Ok(mut repos) => {
                for r in &mut repos {
                    if let Some(old) = self.repos.iter().find(|o| o.id == r.id) {
                        r.former = old.former.clone();
                        if !same(&old.slug, &r.slug) {
                            r.former.push(old.slug.clone());
                        }
                    }
                }
                Self {
                    fetched_ms: now_ms,
                    stale: false,
                    repos,
                }
            }
            Err(_) => Self {
                stale: true,
                ..self
            },
        }
    }
}

/// How one repository stands against GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
#[allow(missing_docs)] // fields are `repo` (registry name), `slug`, `from`, `to`: see the variant docs
pub enum RepoState {
    /// On GitHub and in the registry.
    Linked { repo: String, slug: String },
    /// On GitHub, no registry repository carries its slug.
    Unassigned { slug: String },
    /// Linked, and archived on GitHub.
    Archived { repo: String, slug: String },
    /// In the registry with a slug GitHub no longer lists. Never dropped.
    Missing { repo: String, slug: String },
    /// The registry slug is the old name of a repository GitHub lists under `to`.
    Renamed {
        repo: String,
        from: String,
        to: String,
    },
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Line the registry's `(repository, github slug)` pairs up with `now`. A slug that is one of a
/// repository's `former` ones is a rename. Repositories without a slug are not on GitHub and
/// are left out. Registry order, then unassigned ones in `now` order.
pub fn reconcile(registry: &[(String, String)], now: &[Observed]) -> Vec<RepoState> {
    let mut claimed: Vec<u64> = Vec::new();
    let mut out: Vec<RepoState> = registry
        .iter()
        .map(|(repo, slug)| {
            let (repo, slug) = (repo.clone(), slug.clone());
            if let Some(o) = now.iter().find(|o| same(&o.slug, &slug)) {
                claimed.push(o.id);
                return if o.archived {
                    RepoState::Archived { repo, slug }
                } else {
                    RepoState::Linked { repo, slug }
                };
            }
            match now.iter().find(|o| o.former.iter().any(|f| same(f, &slug))) {
                Some(o) => {
                    claimed.push(o.id);
                    RepoState::Renamed {
                        repo,
                        from: slug,
                        to: o.slug.clone(),
                    }
                }
                None => RepoState::Missing { repo, slug },
            }
        })
        .collect();
    out.extend(
        now.iter()
            .filter(|o| !claimed.contains(&o.id))
            .map(|o| RepoState::Unassigned {
                slug: o.slug.clone(),
            }),
    );
    out
}

impl RepoState {
    /// The registry repository this concerns, if it has one.
    pub fn repo(&self) -> Option<&str> {
        match self {
            Self::Unassigned { .. } => None,
            Self::Linked { repo, .. }
            | Self::Archived { repo, .. }
            | Self::Missing { repo, .. }
            | Self::Renamed { repo, .. } => Some(repo),
        }
    }

    /// Whether it needs a person's eye (everything but linked and unassigned).
    pub fn is_flag(&self) -> bool {
        !matches!(self, Self::Linked { .. } | Self::Unassigned { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(id: u64, slug: &str, archived: bool) -> Observed {
        Observed {
            id,
            slug: slug.into(),
            default_branch: "main".into(),
            archived,
            private: false,
            former: vec![],
        }
    }

    fn reg(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect()
    }

    #[test]
    fn matches_registry_and_lists_the_rest_as_unassigned() {
        let now = [o(1, "a/x", false), o(2, "a/new", false)];
        let got = reconcile(&reg(&[("x", "A/X")]), &now);
        assert_eq!(
            got,
            [
                RepoState::Linked {
                    repo: "x".into(),
                    slug: "A/X".into()
                },
                RepoState::Unassigned {
                    slug: "a/new".into()
                },
            ]
        );
    }

    #[test]
    fn rename_is_told_by_id_not_as_missing_plus_new() {
        let first = Snapshot::default().refreshed(1, Ok(vec![o(1, "a/old", false)]));
        let second = first.refreshed(2, Ok(vec![o(1, "a/renamed", false)]));
        let third = second.refreshed(3, Ok(vec![o(1, "a/renamed", false)]));
        let got = reconcile(&reg(&[("x", "a/old")]), &third.repos);
        assert_eq!(
            got,
            [RepoState::Renamed {
                repo: "x".into(),
                from: "a/old".into(),
                to: "a/renamed".into()
            }]
        );
    }

    #[test]
    fn archived_is_flagged_and_vanished_is_missing_never_dropped() {
        let now = [o(1, "a/x", true)];
        let got = reconcile(&reg(&[("x", "a/x"), ("gone", "a/gone")]), &now);
        assert_eq!(
            got,
            [
                RepoState::Archived {
                    repo: "x".into(),
                    slug: "a/x".into()
                },
                RepoState::Missing {
                    repo: "gone".into(),
                    slug: "a/gone".into()
                },
            ]
        );
    }

    #[test]
    fn repos_without_a_slug_are_not_asked_about() {
        assert!(reconcile(&[], &[]).is_empty());
    }

    #[test]
    fn failed_refresh_keeps_last_good_list_marked_stale() {
        let good = Snapshot::default().refreshed(10, Ok(vec![o(1, "a/x", false)]));
        assert!(!good.stale);
        let bad = good.clone().refreshed(20, Err(SourceError("down".into())));
        assert!(bad.stale);
        assert_eq!(bad.repos, good.repos);
        assert_eq!(bad.fetched_ms, 10, "age is that of the last good list");
        assert!(!bad.refreshed(30, Ok(vec![])).stale);
    }
}
