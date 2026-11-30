//! Lessons (#599 §3, D58, D81, D286, D288): facts read from a claim's
//! history, never a model's judgment. Three triggers fire a lesson:
//!
//! - `drop-line`: a candidate (a claim that answers a question) dropped by
//!   the drop line while executed counter evidence counted in that epoch.
//! - `choose`: a candidate dropped when a human chose another answer.
//! - `revert`: an accepted claim's merge reverted within
//!   [`REVERT_WINDOW_SECS`], timed by the two commits' committer dates.
//!
//! One lesson per (task, claim, trigger): the first step that fires it.
//! Pure: the shell reads the history, the repository and the store.

use crate::class::DataClass;
use crate::config::LensConfig;

/// A revert counts within 14 days of the merge (D81).
pub const REVERT_WINDOW_SECS: i64 = 14 * 86_400;

/// The longest slice of the claim's first line a lesson quotes.
pub const QUOTE_CHARS: usize = 200;

/// What fired a lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trigger {
    DropLine,
    Choose,
    Revert,
}

impl Trigger {
    /// The trigger's word, as tagged and keyed.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DropLine => "drop-line",
            Self::Choose => "choose",
            Self::Revert => "revert",
        }
    }

    /// The trigger a word names.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::DropLine, Self::Choose, Self::Revert]
            .into_iter()
            .find(|t| t.as_str() == word)
    }
}

/// The part of a claim's `bbp why --claim` history lessons read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub id: u64,
    pub text: String,
    /// The question the claim answers, if it is a candidate.
    pub answers: Option<u64>,
    pub domains: Vec<String>,
    pub steps: Vec<Step>,
}

/// One history step: the event's rev, and the claim just after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub rev: u64,
    pub epoch: u32,
    pub dropped: bool,
    pub change: Change,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// An evidence message; `executed_counter` when it is executed counter
    /// evidence, `scoring` as appended.
    Evidence {
        msg: u64,
        executed_counter: bool,
        scoring: bool,
    },
    /// A status change, its rule and the items a reopen woke into its epoch.
    Status {
        rule: Rule,
        woke: Vec<u64>,
    },
    /// The host began acting on the claim through `reference` (D288).
    Acting {
        mark: u64,
        reference: String,
    },
    /// Action mark `mark` finished `done`.
    Done {
        mark: u64,
    },
    Other,
}

/// The status rules lessons tell apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    DropLine,
    Choose { question: u64 },
    Other,
}

/// A trigger that fired, at the rev of the step that fired it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fired {
    pub rev: u64,
    pub why: Why,
}

impl Fired {
    pub fn trigger(&self) -> Trigger {
        match self.why {
            Why::DropLine { .. } => Trigger::DropLine,
            Why::Choose { .. } => Trigger::Choose,
            Why::Revert { .. } => Trigger::Revert,
        }
    }
}

/// What the lesson's sentence names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// The executed counter evidence that counted toward the drop.
    DropLine {
        evidence: Vec<u64>,
    },
    Choose {
        question: u64,
    },
    Revert {
        merged: String,
        reverted: String,
        days: i64,
    },
}

/// The first drop by the drop line of a candidate with executed counter
/// evidence counted in the drop's epoch: appended scoring in it, or woken
/// into it by a reopen (D286).
pub fn drop_line(c: &Claim) -> Option<Fired> {
    c.answers?;
    c.steps.iter().enumerate().find_map(|(i, s)| {
        let fired = s.dropped
            && matches!(
                &s.change,
                Change::Status {
                    rule: Rule::DropLine,
                    ..
                }
            );
        if !fired {
            return None;
        }
        let evidence = counted_counter(&c.steps[..i], s.epoch);
        (!evidence.is_empty()).then_some(Fired {
            rev: s.rev,
            why: Why::DropLine { evidence },
        })
    })
}

/// Executed counter evidence in `before` that counts in `epoch`.
fn counted_counter(before: &[Step], epoch: u32) -> Vec<u64> {
    let woke: Vec<u64> = before
        .iter()
        .filter(|s| s.epoch == epoch)
        .filter_map(|s| match &s.change {
            Change::Status { woke, .. } => Some(woke.iter().copied()),
            _ => None,
        })
        .flatten()
        .collect();
    before
        .iter()
        .filter_map(|s| match s.change {
            Change::Evidence {
                msg,
                executed_counter: true,
                scoring,
            } if (scoring && s.epoch == epoch) || woke.contains(&msg) => Some(msg),
            _ => None,
        })
        .collect()
}

/// The first drop by a human `choose` of another answer.
pub fn choose(c: &Claim) -> Option<Fired> {
    c.steps.iter().find_map(|s| match s.change {
        Change::Status {
            rule: Rule::Choose { question },
            ..
        } if s.dropped => Some(Fired {
            rev: s.rev,
            why: Why::Choose { question },
        }),
        _ => None,
    })
}

/// An action mark that finished `done`: what the host acted through, at
/// the rev of its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    pub rev: u64,
    pub reference: String,
}

/// Each done action mark on the claim, in order.
pub fn merges(c: &Claim) -> Vec<Merge> {
    c.steps
        .iter()
        .filter_map(|s| match s.change {
            Change::Done { mark } => Some((s.rev, mark)),
            _ => None,
        })
        .filter_map(|(rev, mark)| {
            let reference = c.steps.iter().find_map(|s| match &s.change {
                Change::Acting { mark: m, reference } if *m == mark => Some(reference.clone()),
                _ => None,
            })?;
            Some(Merge { rev, reference })
        })
        .collect()
}

/// A commit and its committer time, in Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub time: i64,
}

/// The revert lesson for `merge`, when `reverted` reverts `merged` within
/// [`REVERT_WINDOW_SECS`]. A revert dated before its merge (clock skew)
/// counts as 0 days.
pub fn revert(merge: &Merge, merged: &Commit, reverted: &Commit) -> Option<Fired> {
    let gap = reverted.time.saturating_sub(merged.time).max(0);
    (gap <= REVERT_WINDOW_SECS).then(|| Fired {
        rev: merge.rev,
        why: Why::Revert {
            merged: merged.sha.clone(),
            reverted: reverted.sha.clone(),
            days: gap / 86_400,
        },
    })
}

/// `body` (a commit message) carries git's revert marker for `merged` as a
/// whole line: `This reverts commit <merged>.`, or, for a merge commit,
/// `This reverts commit <merged>, reversing`. A mention elsewhere in a line
/// is not a revert.
pub fn reverts(body: &str, merged: &str) -> bool {
    let plain = format!("This reverts commit {merged}.");
    let merge = format!("This reverts commit {merged}, reversing");
    body.lines()
        .map(str::trim_end)
        .any(|l| l == plain || l == merge)
}

/// The claim's class: the highest of its domains' classes (`internal`
/// when it has none), raised by its stored taint, as a lens card is.
pub fn class(domains: &[String], config: &LensConfig, taint: Option<DataClass>) -> DataClass {
    let own = domains
        .iter()
        .map(|d| config.domain_class(d))
        .max()
        .unwrap_or(DataClass::Internal);
    taint.map_or(own, |t| own.max(t))
}

/// The idempotency key of a lesson, also stored as its tag.
///
/// `instance` tells apart two tasks with the same name on different BBP
/// directories, so one never confirms the other's memory.
pub fn key(task: &str, instance: &str, claim: u64, trigger: Trigger) -> String {
    format!("lesson:{task}:{instance}:{claim}:{}", trigger.as_str())
}

/// A task instance's stable id: FNV-1a 64 of orch's board string (the
/// canonical BBP directory and the task), as 16 hex digits. It names the
/// instance without sending its path.
pub fn instance(board: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in board.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// One lesson as remind-me stores it (D286's template).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    pub task: String,
    /// The task instance ([`instance`]).
    pub instance: String,
    pub claim: u64,
    pub trigger: Trigger,
    pub rev: u64,
    pub key: String,
    pub content: String,
    /// `lesson`, the trigger, each domain and the key.
    pub tags: Vec<String>,
    pub sensitive: bool,
}

/// The `learning` remind-me stores for `fired` on claim `c` of task
/// instance `instance` of `task`.
pub fn lesson(task: &str, instance: &str, c: &Claim, fired: &Fired, class: DataClass) -> Lesson {
    let trigger = fired.trigger();
    let key = key(task, instance, c.id, trigger);
    let quote: String = c
        .text
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(QUOTE_CHARS)
        .collect();
    let content = format!(
        "Lesson ({}): task {task} claim msg:{} \"{quote}\" {}. Domains: {}.",
        trigger.as_str(),
        c.id,
        sentence(fired),
        c.domains.join(", "),
    );
    let mut tags = vec!["lesson".to_owned(), trigger.as_str().to_owned()];
    tags.extend(c.domains.iter().cloned());
    tags.push(key.clone());
    Lesson {
        task: task.to_owned(),
        instance: instance.to_owned(),
        claim: c.id,
        trigger,
        rev: fired.rev,
        key,
        content,
        tags,
        sensitive: class == DataClass::Sensitive,
    }
}

fn sentence(f: &Fired) -> String {
    match &f.why {
        Why::DropLine { evidence } => {
            let ids: Vec<String> = evidence.iter().map(|m| format!("msg:{m}")).collect();
            format!(
                "dropped by the drop line at rev {} with executed counter evidence {}",
                f.rev,
                ids.join(", ")
            )
        }
        Why::Choose { question } => format!(
            "dropped at rev {} when a human chose another answer to question msg:{question}",
            f.rev
        ),
        Why::Revert {
            merged,
            reverted,
            days,
        } => format!("accepted, merged as {merged} and reverted by {reverted} after {days} days"),
    }
}

/// orch-store's `lesson_written` row for one (task instance, claim,
/// trigger) (D58, D286): saved before any request byte is sent, so a crash
/// never sends a lesson twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub claim: u64,
    pub trigger: Trigger,
    pub rev: u64,
    pub sent: Sent,
}

/// How far a lesson's send got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    /// It may have been sent: looked up, never resent blind.
    Pending,
    /// The request provably never left (no request byte was written): sent
    /// again on the next run.
    Unsent,
    /// remind-me confirmed it under this memory id.
    Written(String),
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn step(rev: u64, epoch: u32, dropped: bool, change: Change) -> Step {
        Step {
            rev,
            epoch,
            dropped,
            change,
        }
    }

    fn counter(msg: u64, scoring: bool) -> Change {
        Change::Evidence {
            msg,
            executed_counter: true,
            scoring,
        }
    }

    fn status(rule: Rule, woke: &[u64]) -> Change {
        Change::Status {
            rule,
            woke: woke.to_vec(),
        }
    }

    fn candidate(steps: Vec<Step>) -> Claim {
        Claim {
            id: 4,
            text: "Use a btree\nbecause order matters".to_owned(),
            answers: Some(2),
            domains: vec!["storage".to_owned(), "perf".to_owned()],
            steps,
        }
    }

    #[test]
    fn a_drop_line_with_counted_executed_counter_evidence_fires() {
        let c = candidate(vec![
            step(5, 1, false, Change::Other),
            step(6, 1, false, counter(7, true)),
            step(8, 1, true, status(Rule::DropLine, &[])),
        ]);
        assert_eq!(
            drop_line(&c),
            Some(Fired {
                rev: 8,
                why: Why::DropLine { evidence: vec![7] }
            })
        );
    }

    #[test]
    fn a_drop_line_needs_a_candidate_and_counted_executed_counter_evidence() {
        let opinion = Change::Evidence {
            msg: 7,
            executed_counter: false,
            scoring: true,
        };
        let drop = || step(9, 2, true, status(Rule::DropLine, &[]));
        // Counted in an earlier epoch only, not woken: does not fire.
        let earlier = candidate(vec![step(6, 1, false, counter(7, true)), drop()]);
        assert_eq!(drop_line(&earlier), None);
        // Not scoring when appended (on a settled claim): does not fire.
        let recorded = candidate(vec![step(6, 2, false, counter(7, false)), drop()]);
        assert_eq!(drop_line(&recorded), None);
        let not_executed = candidate(vec![step(6, 2, false, opinion), drop()]);
        assert_eq!(drop_line(&not_executed), None);
        let mut plain = candidate(vec![step(6, 2, false, counter(7, true)), drop()]);
        plain.answers = None;
        assert_eq!(drop_line(&plain), None, "not a candidate");
        let human = candidate(vec![
            step(6, 1, false, counter(7, true)),
            step(9, 1, true, status(Rule::Other, &[])),
        ]);
        assert_eq!(drop_line(&human), None, "a human drop is not the line");
    }

    #[test]
    fn evidence_woken_into_the_drop_epoch_counts() {
        let c = candidate(vec![
            step(6, 1, false, counter(7, false)),
            step(8, 2, false, status(Rule::Other, &[7])),
            step(9, 2, true, status(Rule::DropLine, &[])),
        ]);
        assert_eq!(
            drop_line(&c).map(|f| f.why),
            Some(Why::DropLine { evidence: vec![7] })
        );
    }

    #[test]
    fn the_first_firing_drop_is_the_lesson() {
        let c = candidate(vec![
            step(6, 1, false, counter(7, true)),
            step(8, 1, true, status(Rule::DropLine, &[])),
            step(9, 2, false, status(Rule::Other, &[7])),
            step(10, 2, true, status(Rule::DropLine, &[])),
        ]);
        assert_eq!(drop_line(&c).map(|f| f.rev), Some(8));
    }

    #[test]
    fn a_choose_drop_fires_and_a_choose_accept_does_not() {
        let accepted = candidate(vec![step(
            8,
            1,
            false,
            status(Rule::Choose { question: 2 }, &[]),
        )]);
        assert_eq!(choose(&accepted), None);
        let dropped = candidate(vec![step(
            8,
            1,
            true,
            status(Rule::Choose { question: 2 }, &[]),
        )]);
        assert_eq!(
            choose(&dropped),
            Some(Fired {
                rev: 8,
                why: Why::Choose { question: 2 }
            })
        );
    }

    #[test]
    fn merges_are_done_marks_with_their_reference() {
        let c = candidate(vec![
            step(
                8,
                1,
                false,
                Change::Acting {
                    mark: 1,
                    reference: "aaa".to_owned(),
                },
            ),
            step(
                9,
                1,
                false,
                Change::Acting {
                    mark: 2,
                    reference: "bbb".to_owned(),
                },
            ),
            step(10, 1, false, Change::Done { mark: 2 }),
            step(11, 1, false, Change::Done { mark: 9 }),
        ]);
        assert_eq!(
            merges(&c),
            [Merge {
                rev: 10,
                reference: "bbb".to_owned()
            }]
        );
    }

    #[test]
    fn a_revert_counts_within_fourteen_days_only() {
        let merge = Merge {
            rev: 10,
            reference: "main".to_owned(),
        };
        let at = |sha: &str, time: i64| Commit {
            sha: sha.to_owned(),
            time,
        };
        let merged = at("m", 1_000);
        let edge = revert(&merge, &merged, &at("r", 1_000 + REVERT_WINDOW_SECS));
        assert_eq!(
            edge,
            Some(Fired {
                rev: 10,
                why: Why::Revert {
                    merged: "m".to_owned(),
                    reverted: "r".to_owned(),
                    days: 14
                }
            })
        );
        assert_eq!(
            revert(&merge, &merged, &at("r", 1_001 + REVERT_WINDOW_SECS)),
            None
        );
        let skewed = revert(&merge, &merged, &at("r", 500)).map(|f| f.why);
        assert!(matches!(skewed, Some(Why::Revert { days: 0, .. })));
    }

    #[test]
    fn the_lesson_follows_the_template() {
        let c = candidate(Vec::new());
        let fired = Fired {
            rev: 8,
            why: Why::DropLine {
                evidence: vec![7, 9],
            },
        };
        let l = lesson("t1", "00ab", &c, &fired, DataClass::Internal);
        assert_eq!(
            l.content,
            "Lesson (drop-line): task t1 claim msg:4 \"Use a btree\" dropped by the drop line at rev 8 with executed counter evidence msg:7, msg:9. Domains: storage, perf."
        );
        assert_eq!(l.key, "lesson:t1:00ab:4:drop-line");
        assert_eq!(
            l.tags,
            [
                "lesson",
                "drop-line",
                "storage",
                "perf",
                "lesson:t1:00ab:4:drop-line"
            ]
        );
        assert!(!l.sensitive);
        assert!(lesson("t1", "00ab", &c, &fired, DataClass::Sensitive).sensitive);
        let choose = Fired {
            rev: 8,
            why: Why::Choose { question: 2 },
        };
        assert!(lesson("t1", "00ab", &c, &choose, DataClass::Public)
            .content
            .contains("dropped at rev 8 when a human chose another answer to question msg:2."));
        let revert = Fired {
            rev: 10,
            why: Why::Revert {
                merged: "m".to_owned(),
                reverted: "r".to_owned(),
                days: 3,
            },
        };
        assert!(lesson("t1", "00ab", &c, &revert, DataClass::Public)
            .content
            .contains("accepted, merged as m and reverted by r after 3 days."));
    }

    #[test]
    fn a_long_first_line_is_cut_at_two_hundred_chars() {
        let mut c = candidate(Vec::new());
        c.text = "é".repeat(300);
        let fired = Fired {
            rev: 1,
            why: Why::Choose { question: 2 },
        };
        let l = lesson("t", "00ab", &c, &fired, DataClass::Public);
        assert_eq!(l.content.matches('é').count(), QUOTE_CHARS);
    }

    #[test]
    fn instances_tell_apart_one_task_name_on_two_directories() {
        let a = instance("/srv/a\0t1");
        assert_eq!(a.len(), 16);
        assert_eq!(a, instance("/srv/a\0t1"), "stable");
        assert_ne!(a, instance("/srv/b\0t1"));
        assert_eq!(instance(""), "cbf29ce484222325");
        assert_ne!(
            key("t1", &a, 4, Trigger::Choose),
            key("t1", &instance("/srv/b\0t1"), 4, Trigger::Choose)
        );
    }

    #[test]
    fn only_a_whole_revert_marker_line_is_a_revert() {
        let sha = "a".repeat(40);
        assert!(reverts(
            &format!("Revert \"x\"\n\nThis reverts commit {sha}.\n"),
            &sha
        ));
        assert!(reverts(
            &format!("Revert \"m\"\n\nThis reverts commit {sha}, reversing\nchanges made to b."),
            &sha
        ));
        for mention in [
            format!("docs: quote \"This reverts commit {sha}.\""),
            format!("> This reverts commit {sha}."),
            format!("This reverts commit {sha}"),
            format!("This reverts commit {sha}0."),
            "This reverts commit b.".to_owned(),
        ] {
            assert!(!reverts(&mention, &sha), "{mention}");
        }
    }

    #[test]
    fn triggers_round_trip_their_words() {
        for t in [Trigger::DropLine, Trigger::Choose, Trigger::Revert] {
            assert_eq!(Trigger::parse(t.as_str()), Some(t));
        }
        assert_eq!(Trigger::parse("other"), None);
    }
}
