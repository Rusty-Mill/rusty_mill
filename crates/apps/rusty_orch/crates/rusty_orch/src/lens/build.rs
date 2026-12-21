//! The builder loop inside `lens run` (#1848, D66 §8, 1320-followup §1).
//!
//! The scheduler reviews a candidate only once it is built, or given up on
//! (`Card::exhausted`). This module is the shell's half: it reads the stored
//! builder session rows to mark each card, and when the lenses go quiet it
//! starts a builder session for every candidate claim that wants one. The
//! session itself is the caller's `launch` (`builder run`); it holds no store
//! lock here, so the caller must have let go of its own first.

use std::fmt::Write as _;

use orch_lens::builder::{exhausted, wants_build, Builders, Session};
use orch_lens::card::Card;
use orch_lens::meter::Meter;
use rusty_bbp::MsgId;

/// What a run needs to build: the limits, the stored rows and a launcher.
pub struct Builds<'a> {
    pub limits: Builders,
    /// The board's stored builder sessions, read fresh each call.
    pub sessions: &'a mut dyn FnMut() -> Result<Vec<Session>, String>,
    /// Run one session on a claim to its end; the row it prints.
    pub launch: &'a mut dyn FnMut(MsgId) -> Result<String, String>,
    /// The shared meter as the store holds it now: a session may charge it
    /// (`--call-meter-experiment`), so the run takes it back after a round.
    pub meter: &'a mut dyn FnMut() -> Result<Meter, String>,
    /// Unix milliseconds.
    pub now: fn() -> u64,
}

/// `cards` with `exhausted` set from the stored `sessions`.
pub fn mark(mut cards: Vec<Card>, sessions: &[Session]) -> Vec<Card> {
    for c in &mut cards {
        c.exhausted = exhausted(c, sessions);
    }
    cards
}

impl Builds<'_> {
    /// One session, in turn, on each claim of `cards` that wants a builder.
    /// Returns how many sessions the store now holds beyond before: a launch
    /// that admitted nothing counts for nothing, so a refusal cannot loop.
    ///
    /// # Errors
    ///
    /// When the stored sessions cannot be read.
    pub fn round(&mut self, cards: &[Card], log: &mut String) -> Result<usize, String> {
        let mut sessions = (self.sessions)()?;
        let mut started = 0;
        for card in cards {
            if !wants_build(&self.limits, card, &sessions, (self.now)()) {
                continue;
            }
            match (self.launch)(card.id) {
                Ok(row) => {
                    let _ = writeln!(log, "builder {}: {row}", card.id);
                }
                Err(e) => {
                    let _ = writeln!(log, "builder {}: {e}", card.id);
                }
            }
            let after = (self.sessions)()?;
            if after.len() > sessions.len() {
                started += 1;
            }
            sessions = after;
        }
        Ok(started)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use orch_lens::builder::{End, Phase};
    use orch_lens::meter::Ceilings;
    use orch_lens::DataClass;
    use rusty_bbp::{ClaimStatus, PrincipalId, Stakes};

    use super::*;

    fn ended(n: u32, end: End) -> Session {
        Session {
            claim: MsgId(7),
            n,
            started: 1,
            phase: Phase::Ended { end, at: 2 },
            tokens_in: 0,
            tokens_out: 0,
            run: None,
        }
    }

    const CEILINGS: Ceilings = Ceilings {
        experiment: 1,
        task: 1,
        task_calls: 1,
    };

    fn card() -> Card {
        Card {
            id: MsgId(7),
            author: PrincipalId("architect".to_owned()),
            text: "Hash by size first".to_owned(),
            domains: vec!["dedup".to_owned()],
            status: ClaimStatus::Open,
            score: 0,
            accept_at: 8,
            epoch: 0,
            stakes: Stakes::Medium,
            reversible: true,
            answers: Some(MsgId(3)),
            deps: vec![],
            spent: 0,
            budget: 16,
            evidence: vec![],
            candidates: vec![],
            current: None,
            built: false,
            exhausted: false,
            class: DataClass::Internal,
        }
    }

    #[test]
    fn mark_sets_exhausted_from_the_rows() {
        let cards = vec![card()];
        let rows = [ended(1, End::Failed), ended(2, End::Failed)];
        assert!(mark(cards.clone(), &rows)[0].exhausted);
        assert!(!mark(cards, &rows[..1])[0].exhausted);
    }

    #[test]
    fn round_launches_once_and_counts_only_admitted_sessions() {
        let rows = RefCell::new(Vec::<Session>::new());
        let launched = RefCell::new(0);
        let mut read = || Ok(rows.borrow().clone());
        let mut launch = |_: MsgId| {
            *launched.borrow_mut() += 1;
            rows.borrow_mut().push(ended(1, End::Failed));
            Ok("row".to_owned())
        };
        let mut b = Builds {
            limits: Builders::default(),
            sessions: &mut read,
            launch: &mut launch,
            meter: &mut || Ok(Meter::new(CEILINGS, 0)),
            now: || 9,
        };
        let cards = vec![card()];
        let mut log = String::new();
        assert_eq!(b.round(&cards, &mut log).unwrap(), 1);
        assert_eq!(b.round(&cards, &mut log).unwrap(), 1, "one retry");
        assert_eq!(b.round(&cards, &mut log).unwrap(), 0, "then given up");
        assert_eq!(*launched.borrow(), 2);
    }

    #[test]
    fn a_launch_that_admits_nothing_counts_for_nothing() {
        let mut read = || Ok(Vec::new());
        let mut launch = |_: MsgId| Err("refused".to_owned());
        let mut b = Builds {
            limits: Builders::default(),
            sessions: &mut read,
            launch: &mut launch,
            meter: &mut || Ok(Meter::new(CEILINGS, 0)),
            now: || 9,
        };
        let mut log = String::new();
        let n = b.round(&[card()], &mut log).unwrap();
        assert_eq!(n, 0);
        assert!(log.contains("refused"));
    }
}
