//! P1A source vocabulary. Stored with the card, never a second authority store.
//! The bounded model supports one authoritative source card per PR. It does not
//! interpret card completion as merge evidence or decide eligibility.

use crate::domain::{BoardError, Card};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Versioned source identity; unknown identities fail closed.
pub const SOURCE: &str = "mill-board-pr-v1";
/// Maximum records and dependency annotations; exhaustion is an error.
pub const LIMIT: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Stable provider repository and pull request identity.
pub struct Pull {
    /// Exact provider owner/name.
    pub repository: String,
    /// Immutable provider repository id.
    pub repository_id: u64,
    /// Repository-local PR number.
    pub pr: u64,
    /// Immutable provider PR id.
    pub pr_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Exact declared source head and target, optionally scoped to a base.
pub struct Candidate {
    /// Stable PR identity.
    pub pull: Pull,
    /// Full source SHA; None on a placement means the entire PR.
    pub head: String,
    /// Required target branch, main.
    pub target: String,
    /// Present only for base-scoped declarations.
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Exact required PR/head on an existing card dependency edge.
pub struct Required {
    /// Annotation on an existing dependency edge, never an additional edge.
    pub card: Uuid,
    /// Stable PR identity.
    pub pull: Pull,
    /// Full source SHA; None on a placement means the entire PR.
    pub head: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
/// One immutable source operation.
pub enum Change {
    /// Replace the complete declaration, retaining all prior hold incarnations.
    Declare {
        /// Exact candidate.
        candidate: Candidate,
        /// Explicit complete singleton coverage for this bounded source model.
        coverage: Vec<Uuid>,
        /// Complete annotations matching the existing edges.
        dependencies: Vec<Required>,
    },
    /// Place a new hold incarnation.
    Place {
        /// None is PR-wide; Some pins one full source SHA.
        head: Option<String>,
        /// Nonempty reason, at most 1024 bytes.
        reason: String,
    },
    /// Release exactly one placement incarnation.
    Release {
        /// Id of the still-active placement.
        placement: Uuid,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Idempotent delivery identity and mandatory card revision fence.
pub struct Update {
    /// Unique operation id retained across duplicate delivery.
    pub id: Uuid,
    /// Expected revision before this operation.
    pub if_rev: u64,
    /// Typed declaration or hold update.
    pub change: Change,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Attributed operation committed with the card and its Board event.
pub struct Record {
    /// Original delivery, including its revision fence.
    pub update: Update,
    /// Authenticated Board actor.
    pub actor: String,
    /// Commit time in Unix milliseconds.
    pub at_ms: i64,
    /// Committed card revision.
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Versioned append-only card source history.
pub struct Source {
    /// Versioned Board source identity.
    pub source: String,
    /// Complete immutable history, never truncated.
    pub history: Vec<Record>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Complete bounded projection from one card revision.
pub struct Projection {
    /// Versioned Board source identity.
    pub source: String,
    /// Authoritative source card.
    pub card_id: Uuid,
    /// Committed card revision.
    pub revision: u64,
    /// Explicit, complete PR-to-card coverage: this one authoritative aggregate.
    pub coverage: Vec<Uuid>,
    /// True only after source validation with capacity for another hold record.
    pub complete: bool,
    /// Exact declaration.
    pub candidate: Candidate,
    /// Complete exact annotations on the existing dependency edges.
    pub dependencies: Vec<Required>,
    /// Placement ids retain incarnation identity through release/place ABA.
    pub holds: Vec<Uuid>,
    /// Complete immutable history, never truncated.
    pub history: Vec<Record>,
}

fn invalid() -> BoardError {
    BoardError::Invalid("invalid or incomplete PR source")
}

fn sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Pull {
    fn validate(&self) -> Result<(), BoardError> {
        let mut parts = self.repository.split('/');
        let valid = |s: &str| {
            !s.is_empty()
                && s.len() <= 100
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        if !parts.next().is_some_and(valid)
            || !parts.next().is_some_and(valid)
            || parts.next().is_some()
            || self.repository_id == 0
            || self.pr == 0
            || self.pr_id == 0
        {
            return Err(invalid());
        }
        Ok(())
    }
}

impl Candidate {
    fn validate(&self) -> Result<(), BoardError> {
        self.pull.validate()?;
        if !sha(&self.head) || self.target != "main" || self.base.as_ref().is_some_and(|b| !sha(b))
        {
            return Err(invalid());
        }
        Ok(())
    }
}

impl Source {
    /// Replay the immutable bounded source history. A malformed history never
    /// becomes an empty declaration. Ordinary card edits may advance its revision.
    ///
    /// # Errors
    /// Malformed, truncated, contradictory or incomplete source history.
    pub fn project(&self, card: &Card) -> Result<Projection, BoardError> {
        if self.source != SOURCE || self.history.is_empty() || self.history.len() > LIMIT {
            return Err(invalid());
        }
        let mut candidate: Option<Candidate> = None;
        let mut dependencies = Vec::new();
        let mut coverage = Vec::new();
        let mut placements = std::collections::BTreeMap::new();
        let mut ids = std::collections::BTreeSet::new();
        let mut last = 0;
        for r in &self.history {
            if r.actor.is_empty()
                || r.update.id.is_nil()
                || !ids.insert(r.update.id)
                || r.update.if_rev.checked_add(1) != Some(r.revision)
                || r.revision <= last
                || r.revision > card.rev
            {
                return Err(invalid());
            }
            last = r.revision;
            match &r.update.change {
                Change::Declare {
                    candidate: c,
                    coverage: declared_coverage,
                    dependencies: ds,
                } => {
                    c.validate()?;
                    if declared_coverage != &[card.id] {
                        return Err(invalid());
                    }
                    coverage = declared_coverage.clone();
                    if candidate.as_ref().is_some_and(|old| old.pull != c.pull) || ds.len() > LIMIT
                    {
                        return Err(invalid());
                    }
                    let mut edges = std::collections::BTreeSet::new();
                    let mut pulls = std::collections::BTreeSet::new();
                    let mut pull_ids = std::collections::BTreeSet::new();
                    for d in ds {
                        d.pull.validate()?;
                        if !sha(&d.head)
                            || d.card == card.id
                            || d.pull.pr == c.pull.pr
                            || d.pull.pr_id == c.pull.pr_id
                            || d.pull.repository != c.pull.repository
                            || d.pull.repository_id != c.pull.repository_id
                            || !edges.insert(d.card)
                            || !pulls.insert(d.pull.pr)
                            || !pull_ids.insert(d.pull.pr_id)
                        {
                            return Err(invalid());
                        }
                    }
                    candidate = Some(c.clone());
                    dependencies = ds.clone();
                }
                Change::Place { head, reason } => {
                    if candidate.is_none()
                        || head.as_ref().is_some_and(|h| !sha(h))
                        || reason.trim().is_empty()
                        || reason.len() > 1024
                    {
                        return Err(invalid());
                    }
                    placements.insert(r.update.id, (head.clone(), false));
                }
                Change::Release { placement } => {
                    let Some((_, released)) = placements.get_mut(placement) else {
                        return Err(invalid());
                    };
                    if *released {
                        return Err(invalid());
                    }
                    *released = true;
                }
            }
        }
        let c = candidate.ok_or_else(invalid)?;
        let edges: std::collections::BTreeSet<_> = card.deps.iter().copied().collect();
        if edges.len() != card.deps.len() || edges != dependencies.iter().map(|d| d.card).collect()
        {
            return Err(invalid());
        }
        let holds = placements
            .into_iter()
            .filter_map(|(id, (head, released))| {
                (!released && head.as_ref().is_none_or(|h| h == &c.head)).then_some(id)
            })
            .collect();
        Ok(Projection {
            source: SOURCE.into(),
            card_id: card.id,
            revision: card.rev,
            coverage,
            // A valid saturated log cannot accept the next hold. Preserve its
            // history, but never certify clearance from that state.
            complete: self.history.len() < LIMIT,
            candidate: c,
            dependencies,
            holds,
            history: self.history.clone(),
        })
    }

    /// Append a validated operation, or return unchanged for identical delivery.
    ///
    /// # Errors
    /// Stale revision, conflicting operation id or malformed/incomplete source.
    pub fn updated(
        card: &Card,
        update: &Update,
        actor: &str,
        now: i64,
    ) -> Result<Card, BoardError> {
        let mut source = card.pr_source.clone().unwrap_or(Self {
            source: SOURCE.into(),
            history: vec![],
        });
        if let Some(old) = source.history.iter().find(|r| r.update.id == update.id) {
            return if old.update == *update && old.actor == actor {
                Ok(card.clone())
            } else {
                Err(invalid())
            };
        }
        if card.rev != update.if_rev {
            return Err(BoardError::Conflict);
        }
        let rev = card.rev.checked_add(1).ok_or_else(invalid)?;
        source.history.push(Record {
            update: update.clone(),
            actor: actor.into(),
            at_ms: now,
            revision: rev,
        });
        let mut next = card.clone();
        next.rev = rev;
        next.updated_ms = now;
        next.pr_source = Some(source);
        next.pr_source
            .as_ref()
            .ok_or_else(invalid)?
            .project(&next)?;
        Ok(next)
    }
}

/// Store-level invariant: generic edits cannot erase or rewrite source history.
/// Source ownership is unique per immutable PR identity, in the same transaction.
pub fn check_commit(card: &Card, old: Option<&Card>, others: &[Card]) -> Result<(), BoardError> {
    if let Some(previous) = old.and_then(|c| c.pr_source.as_ref()) {
        let Some(next) = &card.pr_source else {
            return Err(invalid());
        };
        if !next.history.starts_with(&previous.history) {
            return Err(invalid());
        }
    }
    let Some(source) = &card.pr_source else {
        return Ok(());
    };
    // Unrelated card edits may invalidate dependency coverage; projection then
    // fails closed until a new complete declaration is appended.
    let candidate = source
        .history
        .iter()
        .rev()
        .find_map(|r| match &r.update.change {
            Change::Declare { candidate, .. } => Some(candidate),
            _ => None,
        })
        .ok_or_else(invalid)?;
    for other in others.iter().filter(|c| c.id != card.id) {
        if let Some(other) = &other.pr_source {
            for record in &other.history {
                if let Change::Declare { candidate: c, .. } = &record.update.change
                    && (c.pull.pr_id == candidate.pull.pr_id
                        || ((c.pull.repository_id == candidate.pull.repository_id
                            || c.pull.repository == candidate.pull.repository)
                            && c.pull.pr == candidate.pull.pr))
                {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}
