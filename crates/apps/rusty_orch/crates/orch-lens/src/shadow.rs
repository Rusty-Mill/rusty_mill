//! #596 Phase A: one row per shadowed round (lel:596:shadow-record), and the read-only
//! summary `rusty_orch lens shadow` prints (lel:596:lens-shadow-report).
//!
//! A row holds what the run policy ran, what the shadow policy would have
//! run, both in order, and the value of every card the lens saw. The
//! summary measures divergence only; Phase A decides nothing.

use std::collections::BTreeSet;

use crate::schedule::Slot;

/// One job of a round: its claim and slot (the lens is the row's).
pub type Pick = (u64, Slot);

/// One shadowed round: one lens in one pass of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShadowRow {
    /// The board identity the run keys its state by.
    pub task: String,
    /// The `lens run` this round belongs to.
    pub run: String,
    pub pass: u32,
    pub lens: String,
    /// The policies, as `--policy` and `--shadow` named them.
    pub policy: String,
    pub shadow_policy: String,
    pub ran: Vec<Pick>,
    pub shadow: Vec<Pick>,
    /// Each card's value ([`crate::value::values`]) as the round began.
    pub values: Vec<(u64, u64)>,
}

/// What `lens shadow` reports over a task's rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub rounds: u32,
    /// Rounds whose two picks hold different jobs.
    pub differ: u32,
    /// Rounds with the same jobs in a different order.
    pub reordered: u32,
    /// Jobs only the run policy ran, and only the shadow would have.
    pub only_run: u32,
    pub only_shadow: u32,
    /// Nearest-rank percentiles over every nonzero value: a 0 is a settled
    /// or spent claim, which no policy runs. `None` with no such value.
    pub p50: Option<u64>,
    /// #708's `min_value` (D75 Q1).
    pub p80: Option<u64>,
    pub max: Option<u64>,
}

/// Summarise `rows`. Pure.
pub fn summarize(rows: &[ShadowRow]) -> Summary {
    let mut out = Summary::default();
    let mut values: Vec<u64> = Vec::new();
    for row in rows {
        out.rounds += 1;
        let run: BTreeSet<&Pick> = row.ran.iter().collect();
        let shadow: BTreeSet<&Pick> = row.shadow.iter().collect();
        out.only_run += count(run.difference(&shadow).count());
        out.only_shadow += count(shadow.difference(&run).count());
        if run != shadow {
            out.differ += 1;
        } else if row.ran != row.shadow {
            out.reordered += 1;
        }
        values.extend(row.values.iter().map(|(_, v)| *v).filter(|v| *v > 0));
    }
    values.sort_unstable();
    out.p50 = rank(&values, 50);
    out.p80 = rank(&values, 80);
    out.max = values.last().copied();
    out
}

/// The nearest-rank `p`th percentile of sorted `values`.
fn rank(values: &[u64], p: usize) -> Option<u64> {
    let n = values.len();
    if n == 0 {
        return None;
    }
    let at = (p * n).div_ceil(100).max(1);
    values.get(at - 1).copied()
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ran: Vec<Pick>, shadow: Vec<Pick>, values: Vec<(u64, u64)>) -> ShadowRow {
        ShadowRow {
            task: "t".to_owned(),
            run: "r".to_owned(),
            pass: 1,
            lens: "adversary".to_owned(),
            policy: "event".to_owned(),
            shadow_policy: "value:1".to_owned(),
            ran,
            shadow,
            values,
        }
    }

    #[test]
    fn no_rows_is_an_empty_summary() {
        assert_eq!(summarize(&[]), Summary::default());
    }

    #[test]
    fn divergence_counts_sets_then_order() {
        let a = (1, Slot::Review);
        let b = (2, Slot::Review);
        let c = (3, Slot::Propose(0));
        let rows = [
            row(vec![a, b], vec![a, b], vec![]),
            row(vec![a, b], vec![b, a], vec![]),
            row(vec![a, b, c], vec![b], vec![]),
            row(vec![], vec![c], vec![]),
        ];
        let s = summarize(&rows);
        assert_eq!(s.rounds, 4);
        assert_eq!(s.differ, 2);
        assert_eq!(s.reordered, 1);
        assert_eq!(s.only_run, 2);
        assert_eq!(s.only_shadow, 1);
    }

    #[test]
    fn percentiles_are_nearest_rank_over_nonzero_values() {
        let values: Vec<(u64, u64)> = (1..=10).map(|v| (v, v * 10)).collect();
        let s = summarize(&[
            row(vec![], vec![], values),
            row(vec![], vec![], vec![(9, 0)]),
        ]);
        assert_eq!(s.p50, Some(50));
        assert_eq!(s.p80, Some(80));
        assert_eq!(s.max, Some(100));
    }

    #[test]
    fn one_value_is_every_percentile_and_zeros_alone_are_none() {
        let s = summarize(&[row(vec![], vec![], vec![(1, 7)])]);
        assert_eq!((s.p50, s.p80, s.max), (Some(7), Some(7), Some(7)));
        let z = summarize(&[row(vec![], vec![], vec![(1, 0)])]);
        assert_eq!((z.p50, z.p80, z.max), (None, None, None));
    }
}
