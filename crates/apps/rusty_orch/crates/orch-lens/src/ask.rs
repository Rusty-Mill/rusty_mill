//! "The board asks" (#596 slice 2): the gap that stops a claim settling
//! (lel:596:gap-detection), the lens asked to close it
//! (lel:596:gap-routing), and the ask job itself (lel:596:ask-slot).
//!
//! Pure. Asks are offered only to a policy that asks
//! ([`crate::policy::Policy::asks`]); the scheduler's own jobs are
//! unchanged.

use std::collections::{BTreeMap, BTreeSet};

use orch_core::AgentId;
use rusty_bbp::{ClaimStatus, Direction, EvidenceKind, MsgId, PrincipalId};

use crate::card::{Card, Item};
use crate::config::LensConfig;
use crate::context::Phase;
use crate::schedule::{
    allowed, foreign, is_question, review_ready, schedule, Job, JobKey, Slot, State,
};
use crate::tier::route;

/// What stops an open claim settling, most specific first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gap {
    NoExecution,
    SingleAuthor,
    Contested,
    NoSource,
    UntestedRisk,
}

/// Every gap, in its stored code order.
pub const GAPS: [Gap; 5] = [
    Gap::NoExecution,
    Gap::SingleAuthor,
    Gap::Contested,
    Gap::NoSource,
    Gap::UntestedRisk,
];

impl Gap {
    /// Its word in the lens config's `gaps` list.
    pub fn word(self) -> &'static str {
        match self {
            Self::NoExecution => "no_execution",
            Self::SingleAuthor => "single_author",
            Self::Contested => "contested",
            Self::NoSource => "no_source",
            Self::UntestedRisk => "untested_risk",
        }
    }

    /// The gap a config word names.
    pub fn parse(word: &str) -> Option<Self> {
        GAPS.into_iter().find(|g| g.word() == word)
    }

    /// Its stored code (lel:596:question-record): 0 to 4.
    pub fn code(self) -> u8 {
        match self {
            Self::NoExecution => 0,
            Self::SingleAuthor => 1,
            Self::Contested => 2,
            Self::NoSource => 3,
            Self::UntestedRisk => 4,
        }
    }

    /// The gap a stored code names.
    pub fn of_code(code: u8) -> Option<Self> {
        GAPS.get(usize::from(code)).copied()
    }

    /// The question appended to the asked lens's context.
    pub fn template(self) -> &'static str {
        match self {
            Self::NoExecution => "The board asks you: nothing on this claim has been executed. Run or test exactly what it says and post what you observed, executed, for or against it.",
            Self::SingleAuthor => "The board asks you: only one author supports this claim. Check it independently and post your own evidence, for or against.",
            Self::Contested => "The board asks you: this claim is contested. Find the one fact that decides between the support and the counter evidence, check it, and post it.",
            Self::NoSource => "The board asks you: no evidence on this claim cites a source. Find a primary source that confirms or refutes it and post it, cited.",
            Self::UntestedRisk => "The board asks you: a risk raised against this claim has not been tested. Test that risk exactly and post the executed result.",
        }
    }
}

/// The gap of `card`, if it is an open claim that is not a question; read
/// from its scoring evidence in its current epoch, first match wins.
pub fn gap(card: &Card) -> Option<Gap> {
    if card.status != ClaimStatus::Open || is_question(card) {
        return None;
    }
    let now: Vec<&Item> = card
        .evidence
        .iter()
        .filter(|i| i.scoring && i.epoch == card.epoch)
        .collect();
    let executed = |i: &&Item| i.kind == EvidenceKind::Executed;
    let untested = now.iter().any(|c| {
        c.direction == Direction::Counter
            && !executed(c)
            && !now.iter().any(|e| executed(e) && e.msg > c.msg)
    });
    let has = |d: Direction| now.iter().any(|i| i.direction == d);
    let authors: BTreeSet<&PrincipalId> = now
        .iter()
        .filter(|i| i.direction == Direction::Support)
        .map(|i| &i.author)
        .collect();
    if untested {
        Some(Gap::UntestedRisk)
    } else if has(Direction::Support) && has(Direction::Counter) {
        Some(Gap::Contested)
    } else if !now.iter().any(executed) {
        Some(Gap::NoExecution)
    } else if !now.iter().any(|i| i.kind == EvidenceKind::Cited) {
        Some(Gap::NoSource)
    } else if authors.len() < MIN_AUTHORS {
        Some(Gap::SingleAuthor)
    } else {
        None
    }
}

/// The addendum's default `min_authors` (lel:596:gap-detection).
pub const MIN_AUTHORS: usize = 2;

/// One past ask, as its question record holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub claim: MsgId,
    pub epoch: u32,
    pub gap: Gap,
    pub lens: String,
    /// The provider the call ended on.
    pub provider: AgentId,
    /// It answered (posts or none); otherwise it failed.
    pub answered: bool,
}

/// One ask that made a call, as `questions.mmap` keeps it
/// (lel:596:question-record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionRow {
    /// The board identity the run keys its state by.
    pub task: String,
    pub run: String,
    pub pass: u32,
    pub claim: u64,
    pub epoch: u32,
    pub gap: Gap,
    pub lens: String,
    pub provider: AgentId,
    /// The claim's value when it was asked.
    pub value: u64,
    pub asked_ms: u64,
    pub answered: bool,
    /// The message ids that landed.
    pub posts: Vec<u64>,
}

impl QuestionRow {
    /// What the rotation reads of it.
    pub fn asked(&self) -> Asked {
        Asked {
            claim: MsgId(self.claim),
            epoch: self.epoch,
            gap: self.gap,
            lens: self.lens.clone(),
            provider: self.provider,
            answered: self.answered,
        }
    }
}

/// One ask job per open, non-question claim with a gap, for the lens the
/// rotation picks; none when no lens qualifies with a cleared provider.
/// A candidate is asked only when it is ready for review (`review_ready`).
/// Rotation: the qualifying lens with the fewest asks of that gap
/// in `asked`, ties to config order. Its providers that already answered
/// that gap on that claim go last.
pub fn asks(config: &LensConfig, cards: &[Card], state: &State, asked: &[Asked]) -> Vec<Job> {
    let busy: BTreeSet<(String, MsgId)> = schedule(config, cards, state)
        .0
        .into_iter()
        .map(|j| j.key)
        .chain(state.in_flight.iter().cloned())
        .map(|k| (k.lens, k.claim))
        .collect();
    let mut count: BTreeMap<(&str, Gap), usize> = BTreeMap::new();
    for a in asked {
        *count.entry((a.lens.as_str(), a.gap)).or_default() += 1;
    }
    let by_id: BTreeMap<MsgId, &Card> = cards.iter().map(|c| (c.id, c)).collect();
    let ordinary = crate::schedule::ordinary_slots(config);
    cards
        .iter()
        .filter(|card| review_ready(card, &by_id, state, ordinary))
        .filter_map(|card| {
            let g = gap(card)?;
            // A lens with no provider cleared for the card can't serve the
            // ask; leaving it in would let it win the rotation forever.
            let (lens, providers) = config
                .lenses
                .iter()
                .filter(|l| eligible(l, card, g, state, asked, &busy))
                .map(|l| (l, providers(route(config, l, card), card, g, asked)))
                .filter(|(_, p)| !p.is_empty())
                .min_by_key(|(l, _)| count.get(&(l.id.as_str(), g)).copied().unwrap_or(0))?;
            Some(Job {
                key: JobKey {
                    lens: lens.id.clone(),
                    claim: card.id,
                    slot: Slot::Ask(g),
                },
                phase: Phase::Informed,
                providers,
                allowed: allowed(lens, card, Slot::Ask(g)),
                suffix: Some(g.template()),
                foreign_seen: foreign(card, &lens.id),
                epoch: card.epoch,
                tools: lens.tools,
                on_paper: card.answers.is_some() && !card.built,
                brief: None,
                cite: Vec::new(),
            })
        })
        .collect()
}

/// May `lens` be asked gap `g` on `card` now?
fn eligible(
    lens: &crate::config::Lens,
    card: &Card,
    g: Gap,
    state: &State,
    asked: &[Asked],
    busy: &BTreeSet<(String, MsgId)>,
) -> bool {
    let blind_done = state
        .progress
        .get(&(lens.id.clone(), card.id))
        .is_some_and(|p| p.epoch == card.epoch && p.blind.is_some());
    let asked_before = asked
        .iter()
        .any(|a| a.claim == card.id && a.epoch == card.epoch && a.gap == g && a.lens == lens.id);
    lens.gaps.contains(&g)
        && card.domains.iter().any(|d| lens.follows(d))
        && card.author.0 != lens.id
        && blind_done
        && !busy.contains(&(lens.id.clone(), card.id))
        && !asked_before
}

/// `cleared`, with the providers that already answered `g` on `card` last.
fn providers(cleared: Vec<AgentId>, card: &Card, g: Gap, asked: &[Asked]) -> Vec<AgentId> {
    let used: BTreeSet<AgentId> = asked
        .iter()
        .filter(|a| a.claim == card.id && a.gap == g && a.answered)
        .map(|a| a.provider)
        .collect();
    let (fresh, again): (Vec<AgentId>, Vec<AgentId>) =
        cleared.into_iter().partition(|p| !used.contains(p));
    fresh.into_iter().chain(again).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::fixtures::{card, item};
    use crate::class::DataClass;
    use crate::config::tests::STARTER;
    use crate::schedule::{Attacks, Pass, Progress};

    fn id(s: &str) -> AgentId {
        AgentId::new(s).expect("id")
    }

    fn ev(msg: u64, author: &str, d: Direction, kind: EvidenceKind) -> Item {
        let mut i = item(msg, author, d, DataClass::Internal);
        i.kind = kind;
        i
    }

    fn open(evidence: Vec<Item>) -> Card {
        let mut c = card(evidence);
        c.answers = None;
        c.deps = vec![];
        c
    }

    use Direction::{Counter, Support};
    use EvidenceKind::{Cited, Executed};

    #[test]
    fn gaps_are_read_most_specific_first() {
        let s = |m, a, k| ev(m, a, Support, k);
        let c = |m, a, k| ev(m, a, Counter, k);
        let cases = [
            (vec![], Some(Gap::NoExecution)),
            (vec![c(1, "a", Cited)], Some(Gap::UntestedRisk)),
            (
                vec![c(1, "a", Cited), s(2, "b", Executed)],
                Some(Gap::Contested),
            ),
            (vec![s(1, "a", Cited)], Some(Gap::NoExecution)),
            (vec![s(1, "a", Executed)], Some(Gap::NoSource)),
            (
                vec![s(1, "a", Executed), s(2, "a", Cited)],
                Some(Gap::SingleAuthor),
            ),
            (vec![s(1, "a", Executed), s(2, "b", Cited)], None),
        ];
        for (evidence, want) in cases {
            assert_eq!(gap(&open(evidence.clone())), want, "{evidence:?}");
        }
    }

    #[test]
    fn only_current_scoring_evidence_counts_and_settled_or_questions_have_none() {
        let mut old = ev(1, "a", Counter, Cited);
        old.epoch = 0;
        let mut c = open(vec![old, ev(2, "a", Support, Executed)]);
        c.epoch = 1;
        c.evidence[1].epoch = 1;
        let mut unscored = ev(3, "b", Counter, Cited);
        unscored.epoch = 1;
        unscored.scoring = false;
        c.evidence.push(unscored);
        assert_eq!(
            gap(&c),
            Some(Gap::NoSource),
            "the old and unscored counters drop out"
        );
        let mut settled = open(vec![]);
        settled.status = ClaimStatus::Accepted;
        assert_eq!(gap(&settled), None);
        let mut q = open(vec![]);
        q.domains = vec![crate::schedule::QUESTION_DOMAIN.to_owned()];
        assert_eq!(gap(&q), None);
    }

    #[test]
    fn an_executed_check_after_a_counter_tests_it() {
        let c = open(vec![
            ev(1, "a", Counter, Cited),
            ev(2, "b", Counter, Executed),
        ]);
        assert_eq!(
            gap(&c),
            Some(Gap::SingleAuthor),
            "tested, executed and cited"
        );
        let before = open(vec![
            ev(2, "a", Counter, Cited),
            ev(1, "b", Support, Executed),
        ]);
        assert_eq!(gap(&before), Some(Gap::UntestedRisk));
    }

    #[test]
    fn words_and_codes_round_trip() {
        for g in GAPS {
            assert_eq!(Gap::parse(g.word()), Some(g));
            assert_eq!(Gap::of_code(g.code()), Some(g));
            assert!(g.template().starts_with("The board asks you:"));
        }
        assert_eq!(Gap::parse("contested "), None);
        assert_eq!(Gap::of_code(5), None);
    }

    /// STARTER with `gaps` lists on its review lenses: operator and
    /// research answer `no_execution`, adversary answers everything.
    fn config() -> LensConfig {
        let text = STARTER
            .replace(
                r#""id": "operator","#,
                r#""id": "operator", "gaps": ["no_execution"],"#,
            )
            .replace(
                r#""id": "research","#,
                r#""id": "research", "gaps": ["no_execution"],"#,
            )
            .replace(
                r#""id": "adversary","#,
                r#""id": "adversary", "gaps": ["no_execution", "single_author", "contested", "no_source", "untested_risk"],"#,
            );
        LensConfig::parse(&text).expect("config")
    }

    /// Every review lens has recorded its blind pass on claim 7.
    fn reviewed() -> State {
        let mut s = State::default();
        for l in ["adversary", "operator", "research"] {
            s.progress.insert(
                (l.to_owned(), MsgId(7)),
                Progress {
                    blind: Some(Pass {
                        provider: id("claude"),
                        posted: 0,
                        found_counter: false,
                    }),
                    look_harder: Some(Pass {
                        provider: id("codex"),
                        posted: 0,
                        found_counter: false,
                    }),
                    foreign_seen: 0,
                    epoch: 0,
                },
            );
        }
        s
    }

    fn asked(lens: &str, provider: &str) -> Asked {
        Asked {
            claim: MsgId(7),
            epoch: 0,
            gap: Gap::NoExecution,
            lens: lens.to_owned(),
            provider: id(provider),
            answered: true,
        }
    }

    #[test]
    fn the_least_asked_eligible_lens_is_asked_once_per_epoch() {
        let cfg = config();
        let cards = [open(vec![])];
        let jobs = asks(&cfg, &cards, &reviewed(), &[]);
        assert_eq!(jobs.len(), 1);
        let j = &jobs[0];
        let first = cfg
            .lenses
            .iter()
            .find(|l| l.gaps.contains(&Gap::NoExecution))
            .expect("a lens");
        assert_eq!(j.key.lens, first.id, "ties go to config order");
        assert_eq!(j.key.slot, Slot::Ask(Gap::NoExecution));
        assert_eq!(j.phase, Phase::Informed);
        assert_eq!(j.suffix, Some(Gap::NoExecution.template()));
        assert!(j.allowed.evidence.is_some());
        let once = asked(&j.key.lens, "claude");
        let next = asks(&cfg, &cards, &reviewed(), std::slice::from_ref(&once));
        assert_eq!(next.len(), 1);
        assert_ne!(next[0].key.lens, j.key.lens, "rotation moves on");
        let all: Vec<Asked> = ["adversary", "operator", "research"]
            .iter()
            .map(|l| asked(l, "claude"))
            .collect();
        assert!(asks(&cfg, &cards, &reviewed(), &all).is_empty());
        let mut reopened = open(vec![]);
        reopened.epoch = 1;
        let mut state = reviewed();
        for p in state.progress.values_mut() {
            p.epoch = 1;
        }
        assert_eq!(
            asks(&cfg, &[reopened], &state, &all).len(),
            1,
            "a new epoch asks again"
        );
    }

    #[test]
    fn no_ask_before_the_blind_pass_while_busy_or_of_the_author() {
        let cfg = config();
        let cards = [open(vec![])];
        assert!(
            asks(&cfg, &cards, &State::default(), &[]).is_empty(),
            "blind first"
        );
        let mut busy = reviewed();
        for l in ["adversary", "operator", "research"] {
            busy.in_flight.insert(JobKey {
                lens: l.to_owned(),
                claim: MsgId(7),
                slot: Slot::Review,
            });
        }
        assert!(
            asks(&cfg, &cards, &busy, &[]).is_empty(),
            "one job per lens and claim"
        );
        let mut own = open(vec![]);
        own.author = PrincipalId("adversary".to_owned());
        let jobs = asks(&cfg, &[own], &reviewed(), &[]);
        assert!(jobs.iter().all(|j| j.key.lens != "adversary"));
    }

    #[test]
    fn a_gap_no_lens_lists_is_not_asked_and_answering_providers_go_last() {
        let cfg = config();
        let contested = open(vec![
            ev(1, "x", Counter, Executed),
            ev(2, "y", Support, Executed),
        ]);
        let mut seen = reviewed();
        for p in seen.progress.values_mut() {
            p.foreign_seen = 2;
        }
        let jobs = asks(&cfg, &[contested], &seen, &[]);
        assert_eq!(jobs.len(), 1);
        assert_eq!(
            jobs[0].key.lens, "adversary",
            "only adversary lists contested"
        );
        let cards = [open(vec![])];
        let plain = asks(&cfg, &cards, &reviewed(), &[]);
        let lead = plain[0].providers[0];
        let mut prior = asked(&plain[0].key.lens, lead.as_str());
        prior.lens = "someone-else".to_owned();
        let moved = asks(&cfg, &cards, &reviewed(), &[prior]);
        let job = moved
            .iter()
            .find(|j| j.key.lens == plain[0].key.lens)
            .expect("same lens");
        if job.providers.len() > 1 {
            assert_eq!(job.providers.last(), Some(&lead));
        }
    }

    #[test]
    fn a_lens_with_no_cleared_provider_does_not_win_the_rotation() {
        let cfg = config();
        let mut secret = open(vec![]);
        secret.class = DataClass::Sensitive;
        let jobs = asks(&cfg, &[secret], &reviewed(), &[]);
        assert_eq!(jobs.len(), 1, "the servable lens is asked");
        assert_eq!(
            jobs[0].key.lens, "adversary",
            "research comes first in config order but has only cloud providers"
        );
        assert!(!jobs[0].providers.is_empty());
    }

    /// Question 3 with candidates 7 and 11, past its proposal and rebel
    /// stages; candidate 7 has had `passes_7` attack passes, 11 has had
    /// none. Every review lens has done its blind pass on 7.
    fn candidates(passes_7: u32) -> ([Card; 3], State) {
        let mut q = open(vec![]);
        q.id = MsgId(3);
        q.domains = vec!["question".to_owned()];
        q.candidates = vec![MsgId(7), MsgId(11)];
        let cand = |n| {
            let mut c = open(vec![]);
            c.id = MsgId(n);
            c.answers = Some(MsgId(3));
            c.built = true;
            c
        };
        let mut state = reviewed();
        let seen = state.questions.entry(MsgId(3)).or_default();
        seen.settled = [0, 1].into();
        seen.rebel_landed = true;
        seen.attacks.insert(
            MsgId(7),
            Attacks {
                epoch: 0,
                passes: passes_7,
            },
        );
        ([q, cand(7), cand(11)], state)
    }

    #[test]
    fn a_candidate_ahead_of_its_siblings_is_not_asked() {
        let (cards, state) = candidates(1);
        let jobs = asks(&config(), &cards, &state, &[]);
        assert!(
            jobs.iter().all(|j| j.key.claim != MsgId(7)),
            "7 has more attack passes than open sibling 11, so it waits"
        );
    }

    #[test]
    fn a_candidate_level_with_its_siblings_is_asked() {
        let (cards, state) = candidates(0);
        let jobs = asks(&config(), &cards, &state, &[]);
        assert!(
            jobs.iter().any(|j| j.key.claim == MsgId(7)),
            "7 is ready for review, so it can be asked"
        );
    }
}
