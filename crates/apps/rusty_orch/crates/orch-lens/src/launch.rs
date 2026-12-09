//! The launch fence and the reconciler's decisions for builder sessions
//! (Let Em Loose card #1635, design `1635-agent-block-rerun-design.md`
//! §6 steps 0 and 0b). Pure: sessions and their launch records in, a
//! refusal or a list of decisions out; the effects (release the slot,
//! revoke credentials, ask the mux) are the launcher's.
//!
//! A session's [`Launch`] lives beside its row, in its own table, so the
//! `builder_session` format is untouched (Nano, 2026-12-07). A session with
//! no launch record is a row from before this fence: it is never touched
//! here, and recovery of it stays #1320's.
//!
//! Every step that acquires something checks [`Launch::fence`] under the
//! store lock. `launch_by` bounds only the steps before the block is
//! opened; once `Running` is authorized, later saves keep the generation
//! and phase checks but have no deadline, so a long run can still record
//! its end.

use std::fmt;

use rusty_bbp::MsgId;

use crate::builder::{End, Phase, Session};

/// What the launch of one session recorded: the fence's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub claim: MsgId,
    pub n: u32,
    /// Starts at 1; the reconciler's abort bumps it, so a launcher that
    /// resumes afterwards finds it stale.
    pub generation: u64,
    /// Pre-launch steps are refused after this (ms).
    pub launch_by: u64,
    /// Set when `Running` was authorized: by this time the mux block
    /// should be bound (ms).
    pub open_by: Option<u64>,
    /// The mux block opened for the session, once known.
    pub block: Option<String>,
}

/// Which phase a step expects the row to be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    Admitted,
    Running,
}

/// Why a step was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// The generation moved on: the reconciler aborted this launch.
    Stale { have: u64, now: u64 },
    /// The row is not in the phase the step needs.
    Phase,
    /// A pre-launch step after `launch_by`.
    Expired { launch_by: u64 },
}

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale { have, now } => {
                write!(f, "launch generation {have} is stale (now {now})")
            }
            Self::Phase => f.write_str("the session is not in the phase this step needs"),
            Self::Expired { launch_by } => write!(f, "past launch_by {launch_by}"),
        }
    }
}

impl std::error::Error for Stopped {}

impl Launch {
    /// A new record for a session just admitted at `now`, which must open
    /// its block within `wall_ms`.
    pub fn new(s: &Session, now: u64, wall_ms: u64) -> Self {
        Self {
            claim: s.claim,
            n: s.n,
            generation: 1,
            launch_by: now.saturating_add(wall_ms),
            open_by: None,
            block: None,
        }
    }

    /// Whether a step of the launcher holding `generation` may go on at
    /// `now`. `pre_launch` steps (a slot hold, a credential mint, the open
    /// itself) also stop at `launch_by`; later saves do not.
    ///
    /// # Errors
    ///
    /// The first [`Stopped`] that holds: stale generation, wrong phase,
    /// expired deadline.
    pub fn fence(
        &self,
        session: &Session,
        generation: u64,
        expect: Expect,
        pre_launch: bool,
        now: u64,
    ) -> Result<(), Stopped> {
        if generation != self.generation {
            return Err(Stopped::Stale {
                have: generation,
                now: self.generation,
            });
        }
        let phase_ok = match expect {
            Expect::Admitted => session.phase == Phase::Admitted,
            Expect::Running => session.phase == Phase::Running,
        };
        if !phase_ok {
            return Err(Stopped::Phase);
        }
        if pre_launch && now > self.launch_by {
            return Err(Stopped::Expired {
                launch_by: self.launch_by,
            });
        }
        Ok(())
    }

    /// `Running` is authorized at `now`: the block must be bound by
    /// `now + open_wall_ms`.
    pub fn authorize_open(self, now: u64, open_wall_ms: u64) -> Self {
        Self {
            open_by: Some(now.saturating_add(open_wall_ms)),
            ..self
        }
    }

    /// The mux block the session runs in.
    pub fn bind(self, block: String) -> Self {
        Self {
            block: Some(block),
            ..self
        }
    }
}

/// What the reconciler decided for one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Admitted, nothing opened, past `launch_by`: end it `aborted`.
    Abort { claim: MsgId, n: u32 },
    /// Opening was authorized, no block is bound, past `open_by`: ask the mux for a block
    /// carrying the session's key before deciding. A live one is adopted, an
    /// ended one terminalizes the row, none aborts it; an unreachable mux
    /// leaves it for the next pass.
    LookUp { claim: MsgId, n: u32 },
}

/// Decide, for every session that has a launch record, whether it is stuck
/// at `now` (ms). Sessions with a bound block, younger than their
/// deadline, ended, or with no record are left alone.
pub fn reconcile(sessions: &[Session], launches: &[Launch], now: u64) -> Vec<Verdict> {
    sessions
        .iter()
        .filter_map(|s| {
            let l = launches.iter().find(|l| l.claim == s.claim && l.n == s.n)?;
            if l.block.is_some() {
                return None;
            }
            let (claim, n) = (s.claim, s.n);
            // Once opening was authorized a block may exist whatever the
            // row says (the row moves to `running` after the open), so it is
            // looked up, never just aborted.
            match (s.phase, l.open_by) {
                (Phase::Admitted, None) if now > l.launch_by => Some(Verdict::Abort { claim, n }),
                (Phase::Admitted | Phase::Running, Some(by)) if now > by => {
                    Some(Verdict::LookUp { claim, n })
                }
                _ => None,
            }
        })
        .collect()
}

/// The idempotency key the mux stamps on the block a launch opens (D691):
/// `<board hash>:<claim>:<n>:<generation>`, so the reconciler can ask whether
/// that launch happened. Claim ids and session numbers only mean something
/// within a board, and boards can share one mux, so the board is part of the
/// key: its 64-bit FNV-1a hash in hex (the board string is a path and a task,
/// too long and not printable). A generation that moved (an abort) names no
/// block.
pub fn key(board: &str, claim: MsgId, n: u32, generation: u64) -> String {
    let hash = board.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}:{}:{n}:{generation}", claim.0)
}

/// End `launch`'s session `aborted` at `now` if its generation is still
/// `generation`, and bump the generation so a late launcher is stopped.
///
/// # Errors
///
/// [`Stopped::Stale`] when the generation moved, [`Stopped::Phase`] when the
/// session is not live.
pub fn abort(
    session: Session,
    launch: Launch,
    generation: u64,
    now: u64,
) -> Result<(Session, Launch), Stopped> {
    if generation != launch.generation {
        return Err(Stopped::Stale {
            have: generation,
            now: launch.generation,
        });
    }
    let ended = session.end(End::Aborted, now).map_err(|_| Stopped::Phase)?;
    Ok((
        ended,
        Launch {
            generation: launch.generation + 1,
            ..launch
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(phase: Phase) -> Session {
        Session {
            claim: MsgId(7),
            n: 1,
            started: 100,
            phase,
            tokens_in: 0,
            tokens_out: 0,
            run: None,
        }
    }

    fn launch() -> Launch {
        Launch::new(&session(Phase::Admitted), 100, 1_000)
    }

    #[test]
    fn the_key_names_the_session_and_its_generation() {
        let a = key("/bbp\0task", MsgId(7), 2, 3);
        assert_eq!(a.len(), 16 + ":7:2:3".len());
        assert!(a.ends_with(":7:2:3"));
        // The same ids on another board, or task, are another key.
        assert_ne!(a, key("/bbp\0other", MsgId(7), 2, 3));
        assert_ne!(a, key("/other\0task", MsgId(7), 2, 3));
        assert_eq!(a, key("/bbp\0task", MsgId(7), 2, 3));
    }

    #[test]
    fn a_launch_is_due_after_its_wall() {
        assert_eq!(launch().launch_by, 1_100);
        assert_eq!(launch().generation, 1);
    }

    #[test]
    fn a_pre_launch_step_stops_at_the_deadline_but_a_late_save_does_not() {
        let (s, l) = (session(Phase::Running), launch());
        assert_eq!(
            l.fence(&s, 1, Expect::Running, true, 1_101),
            Err(Stopped::Expired { launch_by: 1_100 })
        );
        assert_eq!(l.fence(&s, 1, Expect::Running, false, 99_999), Ok(()));
        assert_eq!(l.fence(&s, 1, Expect::Running, true, 1_100), Ok(()));
    }

    #[test]
    fn a_stale_generation_or_wrong_phase_stops_a_step() {
        let l = launch();
        assert_eq!(
            l.fence(&session(Phase::Admitted), 0, Expect::Admitted, true, 1),
            Err(Stopped::Stale { have: 0, now: 1 })
        );
        assert_eq!(
            l.fence(&session(Phase::Running), 1, Expect::Admitted, true, 1),
            Err(Stopped::Phase)
        );
    }

    #[test]
    fn reconcile_aborts_only_an_expired_unopened_row() {
        let (admitted, l) = (session(Phase::Admitted), launch());
        let sessions = [admitted];
        assert!(
            reconcile(&sessions, std::slice::from_ref(&l), 1_100).is_empty(),
            "not yet"
        );
        assert_eq!(
            reconcile(&sessions, std::slice::from_ref(&l), 1_101),
            [Verdict::Abort {
                claim: MsgId(7),
                n: 1
            }]
        );
        assert!(
            reconcile(&sessions, &[], 9_999).is_empty(),
            "no record, no touch (#1320's)"
        );
        let bound = l.bind("b1".into());
        assert!(reconcile(&sessions, &[bound], 9_999).is_empty());
    }

    #[test]
    fn reconcile_looks_up_a_running_row_with_no_block_past_open_by() {
        let l = launch().authorize_open(500, 200);
        let sessions = [session(Phase::Running)];
        assert!(reconcile(&sessions, std::slice::from_ref(&l), 700).is_empty());
        assert_eq!(
            reconcile(&sessions, std::slice::from_ref(&l), 701),
            [Verdict::LookUp {
                claim: MsgId(7),
                n: 1
            }]
        );
        assert!(
            reconcile(&sessions, &[l.bind("b1".into())], 9_999).is_empty(),
            "a bound block is the launcher's to finish"
        );
    }

    #[test]
    fn an_admitted_row_whose_open_was_authorized_is_looked_up_not_aborted() {
        let l = launch().authorize_open(500, 200);
        let sessions = [session(Phase::Admitted)];
        assert_eq!(
            reconcile(&sessions, &[l], 9_999),
            [Verdict::LookUp {
                claim: MsgId(7),
                n: 1
            }]
        );
    }

    #[test]
    fn an_ended_row_is_never_reconciled() {
        let ended = session(Phase::Ended {
            end: End::Failed,
            at: 200,
        });
        assert!(reconcile(&[ended], &[launch()], 9_999).is_empty());
    }

    #[test]
    fn abort_ends_the_row_and_stops_a_late_launcher() {
        let (s, l) = (session(Phase::Admitted), launch());
        let (ended, moved) = abort(s.clone(), l.clone(), 1, 2_000).expect("aborts");
        assert_eq!(
            ended.phase,
            Phase::Ended {
                end: End::Aborted,
                at: 2_000
            }
        );
        assert_eq!(moved.generation, 2);
        // The launcher that held generation 1 is now stopped.
        assert_eq!(
            moved.fence(&s, 1, Expect::Admitted, true, 1),
            Err(Stopped::Stale { have: 1, now: 2 })
        );
        // A second abort with the old generation is refused.
        assert!(matches!(
            abort(ended, moved, 1, 3_000),
            Err(Stopped::Stale { .. })
        ));
    }

    #[test]
    fn abort_refuses_a_row_that_already_ended() {
        let ended = session(Phase::Ended {
            end: End::Failed,
            at: 150,
        });
        assert_eq!(
            abort(ended, launch(), 1, 2_000).unwrap_err(),
            Stopped::Phase
        );
    }
}
