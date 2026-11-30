//! Calibration that acts (#1397, 1397-calibration-design.md): how often
//! claims accepted at a line held up, and at most one bounded change to the
//! confidence rule. Pure: the shell reads `bbp why` and orch-store's
//! `settlement_seen` stamps, and nothing here is stored.
//!
//! The unit is one `AcceptLine` settlement in one epoch of one claim. Its
//! outcome is folded from the claim's history up to its horizon rev:
//!
//! - **reversed**: the claim left `Accepted` through contrary evidence, a
//!   human, or a reopen after action; or a `golden:` profile failed in the
//!   holdout report named on the settlement (D112);
//! - **held**: none of those, and the 14-day horizon has passed;
//! - **unknown**: horizon not reached, or the claim left `Accepted` for a
//!   reason that doesn't show the acceptance was wrong (dep, intent, void,
//!   superseded). Counted, never in a rate.

use std::collections::{BTreeMap, BTreeSet};

use rusty_bbp::Direction;
pub use rusty_bbp::{ArtId, MsgId};

/// D37's horizon: an acceptance that stood this long held.
pub const HORIZON_MS: u64 = 14 * 24 * 60 * 60 * 1000;

/// A first look past the horizon later than this after it missed it: the
/// log can't date a reversal, so the outcome is unknown.
pub const GRACE_MS: u64 = 24 * 60 * 60 * 1000;

/// D37: no proposal from a cell with fewer known outcomes.
pub const MIN_KNOWN: u32 = 20;

/// The two-sided 90% normal quantile, for the Wilson interval.
const Z90: f64 = 1.644_853_6;

/// The profile prefix of a golden set: Nano signs it off, so it is truth.
const GOLDEN: &str = "golden:";

/// An evidence kind, in tie-break order: executed carries before cited,
/// cited before opinion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Executed,
    Cited,
    Opinion,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Executed => "executed",
            Kind::Cited => "cited",
            Kind::Opinion => "opinion",
        }
    }
}

/// Why a claim left `Accepted`, as calibration reads the rule that fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// Contrary evidence reopened it, a human reopened, dropped or chose
    /// against it, or contrary evidence escalated it after action (D28).
    Reversal,
    /// A dep, the intent, a void or a supersession: says nothing about
    /// whether the acceptance was right.
    Neutral,
}

/// What one history step did, trimmed to what calibration reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Evidence {
        msg: MsgId,
        kind: Kind,
        direction: Direction,
        delta: i64,
        scoring: bool,
    },
    /// An `AcceptLine` status change into `Accepted`, with the holdout
    /// report that spoke for the code then.
    Accept {
        line: Line,
        holdout: Option<ArtId>,
    },
    /// A status change out of `Accepted`.
    Leave(Leave),
    /// A reopen into a new epoch, with the earlier items it woke.
    Reopen {
        woke: Vec<MsgId>,
    },
    /// A final holdout report: did any `golden:` profile fail?
    Report {
        report: ArtId,
        golden_failed: bool,
    },
    Other,
}

/// One step of a claim's history (`bbp why --claim`), trimmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub rev: u64,
    pub epoch: u32,
    pub change: Change,
}

/// One `AcceptLine` settlement: the unit calibration counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub claim: MsgId,
    pub epoch: u32,
    /// The rev of the settlement step: with claim and epoch, its identity.
    pub rev: u64,
    /// The accept line it crossed, with the task's author minimum.
    pub line: Line,
    /// The kind that gave the most support score; `None` with no support.
    pub carrying: Option<Kind>,
    /// The scoring support items at settlement.
    pub support: BTreeSet<MsgId>,
    holdout: Option<ArtId>,
}

/// How an acceptance turned out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Held,
    Reversed,
    Unknown,
}

/// When orch first saw a settlement (orch-store's `settlement_seen`): the
/// BBP log has no wall time. `horizon_rev` is the claim's last rev at the
/// first look past [`HORIZON_MS`], made at `horizon_ms`; the outcome is read
/// up to it, so a later reversal never changes it. Both are set together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub claim: MsgId,
    pub epoch: u32,
    pub rev: u64,
    pub seen_ms: u64,
    pub horizon_rev: Option<u64>,
    pub horizon_ms: Option<u64>,
}

/// Where a settlement stands against its horizon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Horizon {
    /// Not reached: only a reversal is known.
    Pending,
    /// Reached on time: read the history up to this rev.
    At(u64),
    /// First looked at more than [`GRACE_MS`] after it.
    Missed,
}

impl Seen {
    /// A first sighting at `now_ms`.
    pub fn first(u: &Unit, now_ms: u64) -> Self {
        Seen {
            claim: u.claim,
            epoch: u.epoch,
            rev: u.rev,
            seen_ms: now_ms,
            horizon_rev: None,
            horizon_ms: None,
        }
    }

    /// This stamp at `now_ms`, with `last_rev` the claim's latest rev: the
    /// horizon is fixed once, at the first look past [`HORIZON_MS`].
    pub fn at(self, now_ms: u64, last_rev: u64) -> Self {
        if self.horizon_rev.is_some() || now_ms.saturating_sub(self.seen_ms) < HORIZON_MS {
            return self;
        }
        Seen {
            horizon_rev: Some(last_rev),
            horizon_ms: Some(now_ms),
            ..self
        }
    }

    /// Where this stamp stands against its horizon.
    pub fn horizon(&self) -> Horizon {
        match (self.horizon_rev, self.horizon_ms) {
            (Some(rev), Some(ms)) if ms.saturating_sub(self.seen_ms) <= HORIZON_MS + GRACE_MS => {
                Horizon::At(rev)
            }
            (Some(_), _) => Horizon::Missed,
            (None, _) => Horizon::Pending,
        }
    }
}

/// Every `AcceptLine` settlement in `claim`'s history.
pub fn units(claim: MsgId, steps: &[Step]) -> Vec<Unit> {
    steps
        .iter()
        .enumerate()
        .filter_map(|(i, s)| match &s.change {
            Change::Accept { line, holdout } => Some(Unit {
                claim,
                epoch: s.epoch,
                rev: s.rev,
                line: *line,
                carrying: carrying(&steps[..i], s.epoch),
                support: support(&steps[..i], s.epoch).map(|(m, _, _)| m).collect(),
                holdout: *holdout,
            }),
            _ => None,
        })
        .collect()
}

/// The scoring support items in `epoch` before a settlement: items appended
/// in it, and earlier items a reopen into it woke.
fn support(before: &[Step], epoch: u32) -> impl Iterator<Item = (MsgId, Kind, i64)> + '_ {
    let woke: BTreeSet<MsgId> = before
        .iter()
        .filter(|s| s.epoch == epoch)
        .filter_map(|s| match &s.change {
            Change::Reopen { woke } => Some(woke.iter().copied()),
            _ => None,
        })
        .flatten()
        .collect();
    before.iter().filter_map(move |s| match s.change {
        Change::Evidence {
            msg,
            kind,
            direction: Direction::Support,
            delta,
            scoring,
        } if (s.epoch == epoch && scoring) || woke.contains(&msg) => Some((msg, kind, delta)),
        _ => None,
    })
}

/// The kind that gave the most support score; ties go to [`Kind`]'s order.
fn carrying(before: &[Step], epoch: u32) -> Option<Kind> {
    let mut by_kind: BTreeMap<Kind, i64> = BTreeMap::new();
    for (_, kind, delta) in support(before, epoch) {
        *by_kind.entry(kind).or_default() += delta;
    }
    // Ascending kind order, so `max_by_key` (which keeps the last maximum)
    // walks it reversed to keep the first.
    by_kind
        .into_iter()
        .rev()
        .max_by_key(|&(_, score)| score)
        .map(|(kind, _)| kind)
}

/// How `u` turned out against `horizon`. A failed golden report on the
/// settlement is dated by the settlement itself, so it counts even when the
/// horizon was missed.
pub fn outcome(u: &Unit, steps: &[Step], horizon: Horizon) -> Outcome {
    if golden_failed(u, steps) {
        return Outcome::Reversed;
    }
    let horizon_rev = match horizon {
        Horizon::Missed => return Outcome::Unknown,
        Horizon::At(rev) => Some(rev),
        Horizon::Pending => None,
    };
    let after = steps
        .iter()
        .filter(|s| s.rev > u.rev && horizon_rev.is_none_or(|h| s.rev <= h));
    for s in after {
        match s.change {
            Change::Leave(Leave::Reversal) => return Outcome::Reversed,
            Change::Leave(Leave::Neutral) => return Outcome::Unknown,
            _ => {}
        }
    }
    match horizon_rev {
        Some(_) => Outcome::Held,
        None => Outcome::Unknown,
    }
}

/// Did a `golden:` profile fail in the report named on the settlement?
fn golden_failed(u: &Unit, steps: &[Step]) -> bool {
    let Some(named) = u.holdout else {
        return false;
    };
    steps.iter().any(
        |s| matches!(s.change, Change::Report { report, golden_failed: true } if report == named),
    )
}

/// Whether a holdout report's failed profiles include a golden one.
pub fn any_golden<S: AsRef<str>>(failed: &[S]) -> bool {
    failed.iter().any(|p| p.as_ref().starts_with(GOLDEN))
}

/// An accept line as a settlement's rule step records it: the score and
/// the task's distinct-author minimum. Settlements under different lines
/// are never pooled. (Weights are D29's constants for every task until a
/// rule carries them; slice 3 adds them here.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Line {
    pub at: i64,
    pub min_authors: u32,
}

/// A report row: one accept line, optionally narrowed to a carrying kind
/// or a lens. Ordered bands first, so a proposal tie picks a line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cell {
    Band(Line),
    Kind(Line, Kind),
    Lens(Line, String),
}

impl Cell {
    pub fn line(&self) -> Line {
        match self {
            Cell::Band(l) | Cell::Kind(l, _) | Cell::Lens(l, _) => *l,
        }
    }
}

/// Outcome counts in one cell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub held: u32,
    pub reversed: u32,
    pub unknown: u32,
}

impl Count {
    fn add(&mut self, o: Outcome) {
        match o {
            Outcome::Held => self.held += 1,
            Outcome::Reversed => self.reversed += 1,
            Outcome::Unknown => self.unknown += 1,
        }
    }

    /// Outcomes that count toward a rate.
    pub fn known(&self) -> u32 {
        self.held + self.reversed
    }

    /// The hold rate; `None` with nothing known.
    pub fn rate(&self) -> Option<f64> {
        (self.known() > 0).then(|| f64::from(self.held) / f64::from(self.known()))
    }

    /// The 90% Wilson interval on the hold rate; `None` with nothing known.
    pub fn wilson(&self) -> Option<(f64, f64)> {
        let n = f64::from(self.known());
        let p = self.rate()?;
        let z2 = Z90 * Z90;
        let denom = 1.0 + z2 / n;
        let centre = (p + z2 / (2.0 * n)) / denom;
        let half = Z90 * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / denom;
        Some(((centre - half).max(0.0), (centre + half).min(1.0)))
    }
}

/// The addendum's confidence at `score`: `1 / (1 + 3^(−score/4))`.
pub fn nominal(score: i64) -> f64 {
    1.0 / (1.0 + 3f64.powf(-(score as f64) / 4.0))
}

/// A unit with its outcome and the lenses whose saved reviews posted one
/// of its support items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub unit: Unit,
    pub outcome: Outcome,
    pub lenses: BTreeSet<String>,
}

/// Every cell's counts.
pub fn tally(judged: &[Judged]) -> BTreeMap<Cell, Count> {
    let mut cells: BTreeMap<Cell, Count> = BTreeMap::new();
    for j in judged {
        let line = j.unit.line;
        let mut keys = vec![Cell::Band(line)];
        keys.extend(j.unit.carrying.map(|k| Cell::Kind(line, k)));
        keys.extend(j.lenses.iter().map(|l| Cell::Lens(line, l.clone())));
        for key in keys {
            cells.entry(key).or_default().add(j.outcome);
        }
    }
    cells
}

/// The confidence rule a proposal changes: D29's lines and weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    /// Picks which cells speak for this rule; no proposal moves it.
    pub min_authors: u32,
    pub accept_at: i64,
    pub accept_at_strict: i64,
    pub executed_pass: i64,
    pub executed_fail: i64,
    pub cited: i64,
    pub opinion: i64,
}

impl Default for Rule {
    /// D29, rule v0.
    fn default() -> Self {
        Rule {
            min_authors: 2,
            accept_at: 8,
            accept_at_strict: 12,
            executed_pass: 4,
            executed_fail: 8,
            cited: 2,
            opinion: 1,
        }
    }
}

impl Rule {
    /// The floors no proposal crosses: positive lines and weights,
    /// opinion < cited < executed pass, fail at twice pass, and the strict
    /// line at least 2 above the normal one. (Opinion can never accept on
    /// its own: BBP's `grounded` check, not a number here.)
    pub fn valid(&self) -> bool {
        self.accept_at > 0
            && self.accept_at_strict >= self.accept_at + 2
            && self.opinion >= 1
            && self.opinion < self.cited
            && self.cited < self.executed_pass
            && self.executed_fail == 2 * self.executed_pass
    }
}

/// One proposed change, with the cell that called for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub cell: Cell,
    pub count: Count,
    pub nominal: f64,
    pub interval: (f64, f64),
    pub from: Rule,
    pub to: Rule,
}

/// At most one bounded change to `rule`: from the band or band × kind cell
/// with at least [`MIN_KNOWN`] known outcomes whose 90% interval misses its
/// line's nominal hold rate by the most, that stays inside the floors.
/// Lens cells are informational and never propose.
pub fn propose(cells: &BTreeMap<Cell, Count>, rule: &Rule) -> Option<Proposal> {
    let mut best: Option<(f64, Proposal)> = None;
    for (cell, count) in cells {
        if matches!(cell, Cell::Lens(..)) || count.known() < MIN_KNOWN {
            continue;
        }
        let (Some(interval), p) = (count.wilson(), nominal(cell.line().at)) else {
            continue;
        };
        let (miss, tighten) = if interval.1 < p {
            (p - interval.1, true)
        } else if interval.0 > p {
            (interval.0 - p, false)
        } else {
            continue;
        };
        let Some(to) = step(cell, rule, tighten).filter(Rule::valid) else {
            continue;
        };
        if best.as_ref().is_some_and(|(m, _)| *m >= miss) {
            continue;
        }
        let proposal = Proposal {
            cell: cell.clone(),
            count: *count,
            nominal: p,
            interval,
            from: *rule,
            to,
        };
        best = Some((miss, proposal));
    }
    best.map(|(_, p)| p)
}

/// `rule` one step tighter (accepting less readily) or looser for `cell`;
/// `None` when the cell's line or author minimum isn't `rule`'s.
fn step(cell: &Cell, rule: &Rule, tighten: bool) -> Option<Rule> {
    let sign = if tighten { 1 } else { -1 };
    let mut to = *rule;
    let line = cell.line();
    if line.min_authors != rule.min_authors {
        return None;
    }
    let (strict, normal) = (line.at == rule.accept_at_strict, line.at == rule.accept_at);
    match cell {
        Cell::Band(_) if strict => to.accept_at_strict += 2 * sign,
        Cell::Band(_) if normal => to.accept_at += 2 * sign,
        Cell::Kind(_, kind) if strict || normal => match kind {
            Kind::Executed => {
                to.executed_pass -= sign;
                to.executed_fail -= 2 * sign;
            }
            Kind::Cited => to.cited -= sign,
            Kind::Opinion => to.opinion -= sign,
        },
        _ => return None,
    }
    Some(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(rev: u64, epoch: u32, msg: u64, kind: Kind, dir: Direction, delta: i64) -> Step {
        Step {
            rev,
            epoch,
            change: Change::Evidence {
                msg: MsgId(msg),
                kind,
                direction: dir,
                delta,
                scoring: true,
            },
        }
    }

    /// Accept line `at` under D29's author minimum.
    fn l(at: i64) -> Line {
        Line { at, min_authors: 2 }
    }

    fn accept(rev: u64, epoch: u32, holdout: Option<u64>) -> Step {
        Step {
            rev,
            epoch,
            change: Change::Accept {
                line: l(8),
                holdout: holdout.map(ArtId),
            },
        }
    }

    fn leave(rev: u64, epoch: u32, l: Leave) -> Step {
        Step {
            rev,
            epoch,
            change: Change::Leave(l),
        }
    }

    /// Two cited supports and one executed pass: executed carries.
    fn accepted() -> Vec<Step> {
        vec![
            ev(1, 0, 2, Kind::Cited, Direction::Support, 2),
            ev(2, 0, 3, Kind::Executed, Direction::Support, 4),
            ev(3, 0, 4, Kind::Cited, Direction::Support, 2),
            accept(4, 0, None),
        ]
    }

    #[test]
    fn a_unit_is_each_accept_line_settlement() {
        let mut steps = accepted();
        steps.push(leave(5, 0, Leave::Reversal));
        steps.push(Step {
            rev: 6,
            epoch: 1,
            change: Change::Reopen {
                woke: vec![MsgId(9)],
            },
        });
        steps.push(ev(7, 1, 10, Kind::Opinion, Direction::Support, 1));
        steps.push(ev(8, 1, 11, Kind::Opinion, Direction::Counter, -1));
        steps.push(accept(9, 1, None));
        let units = units(MsgId(1), &steps);
        assert_eq!(units.len(), 2);
        assert_eq!((units[0].epoch, units[0].rev, units[0].line), (0, 4, l(8)));
        assert_eq!(units[0].carrying, Some(Kind::Executed));
        assert_eq!(
            units[0].support,
            BTreeSet::from([MsgId(2), MsgId(3), MsgId(4)])
        );
        // Only epoch 1's items, plus none woken that are evidence here.
        assert_eq!(units[1].carrying, Some(Kind::Opinion));
        assert_eq!(units[1].support, BTreeSet::from([MsgId(10)]));
    }

    #[test]
    fn carrying_ties_go_executed_then_cited() {
        let steps = vec![
            ev(1, 0, 2, Kind::Cited, Direction::Support, 4),
            ev(2, 0, 3, Kind::Executed, Direction::Support, 4),
            accept(3, 0, None),
        ];
        assert_eq!(units(MsgId(1), &steps)[0].carrying, Some(Kind::Executed));
        let steps = vec![
            ev(1, 0, 2, Kind::Opinion, Direction::Support, 2),
            ev(2, 0, 3, Kind::Cited, Direction::Support, 2),
            accept(3, 0, None),
        ];
        assert_eq!(units(MsgId(1), &steps)[0].carrying, Some(Kind::Cited));
    }

    #[test]
    fn woken_items_count_in_the_new_epoch() {
        let steps = vec![
            ev(1, 0, 2, Kind::Executed, Direction::Support, 4),
            Step {
                rev: 2,
                epoch: 1,
                change: Change::Reopen {
                    woke: vec![MsgId(2)],
                },
            },
            ev(3, 1, 3, Kind::Cited, Direction::Support, 2),
            accept(4, 1, None),
        ];
        let u = &units(MsgId(1), &steps)[0];
        assert_eq!(u.support, BTreeSet::from([MsgId(2), MsgId(3)]));
        assert_eq!(u.carrying, Some(Kind::Executed));
    }

    #[test]
    fn outcomes_follow_the_design() {
        let base = accepted();
        let u = units(MsgId(1), &base).remove(0);
        // Before the horizon, nothing happened yet: unknown.
        assert_eq!(outcome(&u, &base, Horizon::Pending), Outcome::Unknown);
        // Past it, still accepted: held.
        assert_eq!(outcome(&u, &base, Horizon::At(4)), Outcome::Held);
        // A reversal is known before the horizon.
        let mut rev = base.clone();
        rev.push(leave(5, 0, Leave::Reversal));
        assert_eq!(outcome(&u, &rev, Horizon::Pending), Outcome::Reversed);
        assert_eq!(outcome(&u, &rev, Horizon::At(9)), Outcome::Reversed);
        // A neutral leave says nothing.
        let mut neutral = base.clone();
        neutral.push(leave(5, 0, Leave::Neutral));
        assert_eq!(outcome(&u, &neutral, Horizon::At(9)), Outcome::Unknown);
        // A reversal after the horizon never changes a held outcome.
        assert_eq!(outcome(&u, &rev, Horizon::At(4)), Outcome::Held);
        // A missed horizon can't date anything: unknown.
        assert_eq!(outcome(&u, &rev, Horizon::Missed), Outcome::Unknown);
        assert_eq!(outcome(&u, &base, Horizon::Missed), Outcome::Unknown);
    }

    #[test]
    fn a_failed_golden_on_the_named_report_is_a_reversal() {
        let mut steps = vec![Step {
            rev: 1,
            epoch: 0,
            change: Change::Report {
                report: ArtId(7),
                golden_failed: true,
            },
        }];
        steps.push(accept(2, 0, Some(7)));
        let u = units(MsgId(1), &steps).remove(0);
        assert_eq!(outcome(&u, &steps, Horizon::Pending), Outcome::Reversed);
        // Another report's failure doesn't count, and a passed golden never
        // marks it held before the horizon.
        steps[1] = accept(2, 0, Some(8));
        let u = units(MsgId(1), &steps).remove(0);
        assert_eq!(outcome(&u, &steps, Horizon::Pending), Outcome::Unknown);
        assert!(any_golden(&["holdout:a", "golden:b"]));
        assert!(!any_golden(&["holdout:a"]));
    }

    #[test]
    fn the_horizon_is_fixed_once_after_fourteen_days() {
        let u = units(MsgId(1), &accepted()).remove(0);
        let seen = Seen::first(&u, 1_000);
        assert_eq!(seen.at(1_000 + HORIZON_MS - 1, 9).horizon_rev, None);
        let fixed = seen.at(1_000 + HORIZON_MS, 9);
        assert_eq!(fixed.horizon_rev, Some(9));
        assert_eq!(fixed.at(1_000 + 2 * HORIZON_MS, 20).horizon_rev, Some(9));
        assert_eq!(fixed.horizon(), Horizon::At(9));
        assert_eq!(seen.horizon(), Horizon::Pending);
        let on_time = seen.at(1_000 + HORIZON_MS + GRACE_MS, 9);
        assert_eq!(on_time.horizon(), Horizon::At(9));
        let late = seen.at(1_000 + HORIZON_MS + GRACE_MS + 1, 9);
        assert_eq!(late.horizon(), Horizon::Missed);
    }

    #[test]
    fn nominal_matches_d29() {
        assert!((nominal(8) - 0.9).abs() < 1e-9);
        assert!((nominal(12) - 27.0 / 28.0).abs() < 1e-9);
        assert!((nominal(0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn wilson_brackets_the_rate() {
        assert_eq!(Count::default().wilson(), None);
        let c = Count {
            held: 18,
            reversed: 2,
            unknown: 5,
        };
        assert_eq!(c.known(), 20);
        let (lo, hi) = c.wilson().expect("interval");
        assert!(lo < 0.9 && 0.9 < hi, "{lo} {hi}");
        assert!(
            (lo - 0.7383).abs() < 1e-3 && (hi - 0.9663).abs() < 1e-3,
            "{lo} {hi}"
        );
    }

    fn judged(line: Line, carrying: Kind, outcome: Outcome, lens: &str) -> Judged {
        Judged {
            unit: Unit {
                claim: MsgId(1),
                epoch: 0,
                rev: 1,
                line,
                carrying: Some(carrying),
                support: BTreeSet::new(),
                holdout: None,
            },
            outcome,
            lenses: BTreeSet::from([lens.to_owned()]),
        }
    }

    #[test]
    fn tally_counts_band_kind_and_lens_cells() {
        let cells = tally(&[
            judged(l(8), Kind::Cited, Outcome::Held, "a"),
            judged(l(8), Kind::Executed, Outcome::Reversed, "a"),
            judged(l(12), Kind::Cited, Outcome::Unknown, "b"),
        ]);
        assert_eq!(cells[&Cell::Band(l(8))].known(), 2);
        assert_eq!(cells[&Cell::Kind(l(8), Kind::Cited)].held, 1);
        assert_eq!(cells[&Cell::Lens(l(8), "a".to_owned())].reversed, 1);
        assert_eq!(cells[&Cell::Band(l(12))].unknown, 1);
    }

    #[test]
    fn different_author_minimums_are_never_pooled_or_proposed_for() {
        let three = Line {
            at: 8,
            min_authors: 3,
        };
        let cells = tally(&[
            judged(l(8), Kind::Cited, Outcome::Held, "a"),
            judged(three, Kind::Cited, Outcome::Reversed, "a"),
        ]);
        assert_eq!(cells[&Cell::Band(l(8))].held, 1);
        assert_eq!(cells[&Cell::Band(l(8))].reversed, 0);
        assert_eq!(cells[&Cell::Band(three)].reversed, 1);
        let only_three = BTreeMap::from([(
            Cell::Band(three),
            Count {
                held: 10,
                reversed: 10,
                unknown: 0,
            },
        )]);
        assert_eq!(propose(&only_three, &Rule::default()), None);
    }

    fn cells(cell: Cell, held: u32, reversed: u32) -> BTreeMap<Cell, Count> {
        BTreeMap::from([(
            cell,
            Count {
                held,
                reversed,
                unknown: 0,
            },
        )])
    }

    #[test]
    fn too_confident_band_raises_its_line() {
        let r = Rule::default();
        let p = propose(&cells(Cell::Band(l(8)), 12, 8), &r).expect("proposal");
        assert_eq!(p.to.accept_at, 10);
        assert_eq!(p.to.accept_at_strict, 12);
        let p = propose(&cells(Cell::Band(l(12)), 15, 5), &r).expect("proposal");
        assert_eq!(p.to.accept_at_strict, 14);
    }

    #[test]
    fn too_cautious_band_lowers_its_line_inside_the_floors() {
        let r = Rule::default();
        let p = propose(&cells(Cell::Band(l(8)), 40, 0), &r).expect("proposal");
        assert_eq!(p.to.accept_at, 6);
        // Lowering the strict line to the normal one's +2 is the floor.
        let tight = Rule {
            accept_at_strict: 10,
            ..r
        };
        assert_eq!(propose(&cells(Cell::Band(l(10)), 200, 0), &tight), None);
    }

    #[test]
    fn kind_cells_move_one_weight_and_executed_stays_two_to_one() {
        let r = Rule::default();
        let p = propose(&cells(Cell::Kind(l(8), Kind::Executed), 40, 0), &r).expect("raise");
        assert_eq!((p.to.executed_pass, p.to.executed_fail), (5, 10));
        // Lowering executed pass to 3 keeps cited (2) below it.
        let p = propose(&cells(Cell::Kind(l(8), Kind::Executed), 10, 10), &r).expect("lower");
        assert_eq!((p.to.executed_pass, p.to.executed_fail), (3, 6));
        // Raising cited to 3 still sits below pass (4); to 4 would not.
        let p = propose(&cells(Cell::Kind(l(8), Kind::Cited), 40, 0), &r).expect("cited");
        assert_eq!(p.to.cited, 3);
        let r3 = Rule { cited: 3, ..r };
        assert_eq!(
            propose(&cells(Cell::Kind(l(8), Kind::Cited), 40, 0), &r3),
            None
        );
        // Opinion can't fall below 1.
        assert_eq!(
            propose(&cells(Cell::Kind(l(8), Kind::Opinion), 10, 10), &r),
            None
        );
    }

    #[test]
    fn no_proposal_below_twenty_known_or_inside_the_interval_or_for_lenses() {
        let r = Rule::default();
        assert_eq!(propose(&cells(Cell::Band(l(8)), 10, 9), &r), None);
        assert_eq!(propose(&cells(Cell::Band(l(8)), 18, 2), &r), None);
        assert_eq!(
            propose(&cells(Cell::Lens(l(8), "a".to_owned()), 10, 10), &r),
            None
        );
        // A line no rule uses proposes nothing.
        assert_eq!(propose(&cells(Cell::Band(l(9)), 10, 10), &r), None);
    }

    #[test]
    fn the_furthest_miss_wins_and_only_one_change_is_proposed() {
        let mut c = cells(Cell::Band(l(8)), 15, 5);
        c.extend(cells(Cell::Kind(l(8), Kind::Executed), 5, 15));
        let p = propose(&c, &Rule::default()).expect("proposal");
        assert_eq!(p.cell, Cell::Kind(l(8), Kind::Executed));
        assert_eq!(
            p.to,
            Rule {
                executed_pass: 3,
                executed_fail: 6,
                ..Rule::default()
            }
        );
        // A bigger miss whose step would break a floor is passed over.
        c.insert(
            Cell::Kind(l(8), Kind::Cited),
            Count {
                held: 0,
                reversed: 20,
                unknown: 0,
            },
        );
        let p = propose(&c, &Rule::default()).expect("proposal");
        assert_eq!(p.cell, Cell::Kind(l(8), Kind::Executed));
    }

    #[test]
    fn the_default_rule_is_valid() {
        assert!(Rule::default().valid());
    }
}
