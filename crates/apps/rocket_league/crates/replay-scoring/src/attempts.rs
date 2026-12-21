//! Shot attempts: the touches Spire counts for xG, not only the scoreboard's shots.
//!
//! The scoreboard `Shot` counter ticks about 40% goals, so xG summed over it is 1.52x Spire's
//! (see `rleval/docs/detection-catalog.md`). An **attempt** is a touch that sends the ball toward
//! the opponent goal fast enough and accurately enough to threaten it. [`attempts`] is every
//! scoreboard shot plus every such touch; [`crate::episodes::extract`] still gives the scoreboard
//! version. Thresholds live in [`AttemptConfig`], versioned like the other configs.

use replay_analyzer::field::BALL_RADIUS;
use replay_analyzer::model::{CanonicalMatch, Event};
use serde::{Deserialize, Serialize};

use crate::config::ScoreConfig;
use crate::episodes::{shots, strike_shot, Episode};
use crate::features::build_frames;
use crate::xg::XgModel;

/// Bump when a default below changes.
pub const ATTEMPT_CONFIG_VERSION: &str = "attempts-v1";

/// Goal mouth half-width and height (uu).
const GOAL_HALF_W: f32 = 892.755;
const GOAL_H: f32 = 642.775;

/// What makes a touch an attempt. The defaults are first guesses, to be tuned on a declared
/// tuning subset only (never on the held-out matches).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttemptConfig {
    pub version: String,
    /// Ball speed right after the touch (uu/s) at or above which it is a strike.
    pub min_speed: f32,
    /// The projected goal-plane crossing must come within this long (s).
    pub max_tta_s: f32,
    /// How far outside the posts and crossbar (uu) a crossing still counts as aimed at the goal.
    pub aim_slack: f32,
    /// The ball must be at least this far upfield of the shooter's midline (uu, + toward the goal).
    pub min_attack_y: f32,
    /// A player's touches within this long (s) of an earlier attempt are the same attempt.
    pub refractory_s: f32,
}

impl Default for AttemptConfig {
    fn default() -> Self {
        Self {
            version: ATTEMPT_CONFIG_VERSION.into(),
            min_speed: 800.0,
            max_tta_s: 3.0,
            aim_slack: 300.0,
            min_attack_y: 0.0,
            refractory_s: 1.0,
        }
    }
}

impl AttemptConfig {
    /// Whether a shot-shaped touch (post-touch `speed`, goal-plane crossing `aim` and `tta`, ball
    /// position `at` in the shooter's frame) is an attempt.
    pub fn accepts(
        &self,
        speed: f32,
        aim: Option<[f32; 2]>,
        tta: Option<f32>,
        at: [f32; 2],
    ) -> bool {
        let (Some([x, z]), Some(tta)) = (aim, tta) else {
            return false;
        };
        speed >= self.min_speed
            && tta <= self.max_tta_s
            && at[1] >= self.min_attack_y
            && x.abs() <= GOAL_HALF_W + self.aim_slack - BALL_RADIUS
            && z <= GOAL_H + self.aim_slack - BALL_RADIUS
    }
}

/// Every scoreboard shot plus every other touch that [`AttemptConfig::accepts`], in time order.
/// Extra attempts have no scoreboard outcome, so they are [`crate::episodes::Outcome::Off`].
pub fn attempts(
    m: &CanonicalMatch,
    cfg: &ScoreConfig,
    xg: &XgModel,
    a: &AttemptConfig,
) -> Vec<Episode> {
    let frames = build_frames(m, cfg);
    let mut out = shots(m, &frames, xg);
    for e in &m.events {
        let Event::Touch {
            t,
            pri,
            team: Some(team),
            ..
        } = e
        else {
            continue;
        };
        let near = |s: &Episode| matches!(s, Episode::Shot { pri: p, t: st, .. } if p == pri && (st - t).abs() <= a.refractory_s);
        if out.iter().any(near) {
            continue;
        }
        let Some(&sign) = m.resampled.team_attack_sign.get(team) else {
            continue;
        };
        let Some(shot) = strike_shot(&frames, *pri, *team, sign, *t, xg) else {
            continue;
        };
        if matches!(&shot, Episode::Shot { speed, aim, tta, at, .. } if a.accepts(*speed, *aim, *tta, *at))
        {
            out.push(shot);
        }
    }
    out.sort_by(|x, y| x.t().total_cmp(&y.t()).then(x.pri().cmp(&y.pri())));
    out
}

/// Σ xG over the shots among `eps`.
pub fn xg_total(eps: &[Episode]) -> f32 {
    eps.iter()
        .filter(|e| matches!(e, Episode::Shot { .. }))
        .map(Episode::xg)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: fn() -> AttemptConfig = AttemptConfig::default;
    const MID: [f32; 2] = [0.0, 2000.0];

    /// A strike of `speed` crossing the goal plane at `[x, z]` after `tta` seconds.
    fn ok(speed: f32, x: f32, z: f32, tta: f32, at: [f32; 2]) -> bool {
        CFG().accepts(speed, Some([x, z]), Some(tta), at)
    }

    #[test]
    fn a_fast_centred_strike_is_an_attempt() {
        assert!(ok(2000.0, 0.0, 200.0, 1.0, MID));
    }

    #[test]
    fn a_ball_that_never_reaches_the_goal_plane_is_not() {
        assert!(!CFG().accepts(2000.0, None, None, MID));
    }

    #[test]
    fn speed_is_inclusive_at_the_threshold() {
        assert!(!ok(799.0, 0.0, 200.0, 1.0, MID));
        assert!(ok(800.0, 0.0, 200.0, 1.0, MID));
    }

    #[test]
    fn the_horizon_is_inclusive() {
        assert!(ok(2000.0, 0.0, 200.0, 3.0, MID));
        assert!(!ok(2000.0, 0.0, 200.0, 3.01, MID));
    }

    #[test]
    fn aim_may_miss_the_post_by_the_slack_but_no_more() {
        let edge = GOAL_HALF_W + 300.0 - BALL_RADIUS;
        assert!(ok(2000.0, edge, 200.0, 1.0, MID));
        assert!(ok(2000.0, -edge, 200.0, 1.0, MID));
        assert!(!ok(2000.0, edge + 1.0, 200.0, 1.0, MID));
    }

    #[test]
    fn aim_may_clear_the_bar_by_the_slack_but_no_more() {
        let top = GOAL_H + 300.0 - BALL_RADIUS;
        assert!(ok(2000.0, 0.0, top, 1.0, MID));
        assert!(!ok(2000.0, 0.0, top + 1.0, 1.0, MID));
    }

    #[test]
    fn a_strike_from_the_own_half_is_not() {
        assert!(!ok(2000.0, 0.0, 200.0, 2.0, [0.0, -1.0]));
        assert!(ok(2000.0, 0.0, 200.0, 2.0, [0.0, 0.0]));
    }
}
