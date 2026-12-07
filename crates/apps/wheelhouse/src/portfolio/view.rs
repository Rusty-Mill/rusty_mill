//! The tab's state: what it shows for each outcome of reading PI.

use super::{Entity, Finding, FindingKind, Page, PortfolioSource, SCHEMA_VERSION, SourceError};

/// A snapshot older than this (seconds) refreshes when the tab is shown (PT3).
pub const STALE_SECS: u64 = 300;
/// The longest error line shown.
const REASON_MAX: usize = 200;

/// What PI answered, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// When it was read (seconds); a stale one always shows this.
    pub as_of: u64,
    pub entities: Vec<Entity>,
    /// Only findings that kept their evidence and PI's hedge.
    pub findings: Vec<Finding>,
    /// Findings left out for lacking either: the "n hidden: incomplete" line.
    pub hidden: usize,
    /// PI said the answer is partial (exit 2): shows a Partial banner.
    pub partial: bool,
    /// More pages exist than were read.
    pub truncated: bool,
    /// PI's queries do not report the grant size; always `None` from the CLI.
    pub grant_size: Option<u32>,
}

impl Snapshot {
    pub fn is_stale(&self, now: u64) -> bool {
        now.saturating_sub(self.as_of) > STALE_SECS
    }
}

/// The tab's whole state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// A `[portfolio]` key is missing; names it.
    Unconfigured {
        missing: String,
    },
    Loading,
    /// PI answered with nothing to show.
    Empty {
        as_of: u64,
    },
    /// The read failed. `last` is the previous snapshot, shown dimmed.
    Failed {
        reason: String,
        last: Option<Box<Snapshot>>,
    },
    Ready(Snapshot),
}

impl View {
    /// Reads PI and returns the next state, keeping the last good snapshot
    /// when the read fails.
    pub fn refresh(&self, source: &dyn PortfolioSource, now: u64) -> View {
        let read = source
            .entities()
            .and_then(|e| source.findings().map(|f| (e, f)));
        match read {
            Ok((e, f)) => build(e, f, now),
            Err(err) => View::Failed {
                reason: reason(&err),
                last: self.last_good().map(Box::new),
            },
        }
    }

    /// Whether showing the tab should read again (PT3: on show, not on a timer).
    pub fn wants_refresh(&self, now: u64) -> bool {
        match self {
            View::Unconfigured { .. } | View::Loading => false,
            View::Empty { as_of } => now.saturating_sub(*as_of) > STALE_SECS,
            View::Failed { .. } => true,
            View::Ready(s) => s.is_stale(now),
        }
    }

    fn last_good(&self) -> Option<Snapshot> {
        match self {
            View::Ready(s) => Some(s.clone()),
            View::Failed { last, .. } => last.as_deref().cloned(),
            _ => None,
        }
    }
}

fn build(entities: Page<Entity>, findings: Page<Finding>, now: u64) -> View {
    let total = findings.items.len();
    let shown: Vec<Finding> = findings.items.into_iter().filter(insight).collect();
    let incomplete = entities.partial || findings.partial || entities.more || findings.more;
    // A confirmed empty portfolio needs a complete read; otherwise keep the flags.
    if entities.items.is_empty() && total == 0 && !incomplete {
        return View::Empty { as_of: now };
    }
    View::Ready(Snapshot {
        as_of: now,
        entities: entities.items,
        hidden: total - shown.len(),
        findings: shown,
        partial: entities.partial || findings.partial,
        truncated: entities.more || findings.more,
        grant_size: None,
    })
}

/// PT5: an insight needs evidence and PI's hedge.
fn insight(f: &Finding) -> bool {
    !f.evidence.is_empty() && f.hedged
}

fn reason(e: &SourceError) -> String {
    match e {
        SourceError::Schema(v) => {
            format!("unsupported schema version {v} (expected {SCHEMA_VERSION})")
        }
        SourceError::Binding => {
            "derived document is for another scope or grant; run development and derive again"
                .to_owned()
        }
        SourceError::Failed(s) => s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(REASON_MAX)
            .collect(),
    }
}

/// The fixed wording for a finding. Similarity is a candidate, never a
/// duplicate; inactivity is a date and a window, never abandonment.
pub fn headline(f: &Finding) -> String {
    match f.kind {
        FindingKind::Duplicate => format!("Duplicate candidate: {}", f.subject),
        FindingKind::Consolidation => format!("Consolidation candidate: {}", f.subject),
        FindingKind::Link => format!("Unverified name match: {}", f.subject),
        FindingKind::Activity => format!("Activity: {}", f.subject),
        FindingKind::Dormancy => match (&f.since, f.window_days) {
            (Some(d), Some(w)) => format!("No activity since {d} (window {w} days): {}", f.subject),
            _ => format!("No activity observed: {}", f.subject),
        },
    }
}

#[cfg(test)]
mod tests;
