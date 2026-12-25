//! Episodes: the moments behind the aggregate metrics.
//!
//! Each emitter holds the scan loop of one metric, and the metric is a reducer
//! over its episodes — so the list a player sees and the score they get cannot
//! drift apart. Design: `docs/episodes-design.md`.

use replay_analyzer::field::{BACK_WALL_Y, BALL_RADIUS, SIDE_WALL_X};
use replay_analyzer::model::{CanonicalMatch, Event, StatKind, Vec3};
use serde::Serialize;

use crate::chains::ChainEnd;
use crate::config::ScoreConfig;
use crate::features::{build_frames, dist, frame_at_time, sub, CarView, FrameView};
use crate::roles::{self, ManRole, Roles};
use crate::xg::XgModel;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Episode {
    /// Airborne end → wheels-down, upright and facing the ball. `dur` is capped at
    /// `recovery_cap_s`; `done` means it completed within the cap.
    Recovery {
        pri: i32,
        t0: f32,
        dur: f32,
        done: bool,
    },
    /// A 1st-man ↔ opponent-1st-man contest of the ball. `miss` holds the failed
    /// arrival tests (`MISS_*`); `dur` is how long the contest lasted.
    Challenge {
        pri: i32,
        opp: i32,
        t0: f32,
        dur: f32,
        miss: u8,
    },
    /// A touch whose next known touch is the other team's. `danger` is the depth
    /// of the ball in the player's own half (0 = midfield or beyond, 1 = back
    /// wall); `opp_dist` is the nearest opponent to the ball. `class` and
    /// `last_man` are provisional inferred labels (see [`classify_loss`] and
    /// [`is_last_man`]); they are not Spire-derived.
    Loss {
        pri: i32,
        t: f32,
        at: [f32; 2],
        danger: f32,
        opp_dist: f32,
        class: LossClass,
        last_man: bool,
    },
    /// A shot on the opponent goal. `t` is the shooter's touch just before the
    /// scoreboard counter ticked; `aim` is where the ball crosses the goal plane
    /// (x, z; +x is the shooter's right), from its post-touch velocity under gravity, and `tta` the time to get there.
    Shot {
        pri: i32,
        t: f32,
        speed: f32,
        aim: Option<[f32; 2]>,
        tta: Option<f32>,
        on_target: bool,
        outcome: Outcome,
        /// Ball position at the strike in the shooter's frame (+y toward the goal, +x right).
        at: [f32; 2],
        /// Opponents (keeper included) between the ball and the goal line, within a goal-width lane.
        def: u8,
        /// Chance of scoring, from the [`XgModel`] the episodes were extracted with.
        xg: f32,
    },
    /// A team's run of touches (see [`crate::chains`]); `pri` is who started it.
    Chain {
        pri: i32,
        team: i32,
        t: f32,
        dur: f32,
        touches: u8,
        /// Ball progress toward the goal the team attacks, first to last touch (uu).
        gained: f32,
        end: ChainEnd,
        /// Σ ΔV of the chain's touches.
        dv: f32,
        /// Σ xG of the shots it produced.
        xg: f32,
    },
    /// `pri` drove into `victim` hard enough to knock them off their line, without a demo.
    /// Inferred from car–car proximity and a sudden velocity change — the replay has no
    /// bump event. `impulse` is the victim's speed change along the contact (uu/s).
    Bump {
        pri: i32,
        victim: i32,
        t: f32,
        impulse: f32,
    },
    /// `pri` demolished `victim`. `down` is how long the victim was out (until their
    /// car reappears, at most `DEMO_DOWN_CAP_S`); `goal` is whether the demolisher's
    /// team scored within `GOAL_AFTER_DEMO_S` of it.
    Demo {
        pri: i32,
        victim: i32,
        t: f32,
        down: f32,
        goal: bool,
    },
}

/// How a shot ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Goal,
    Saved,
    Off,
}

/// Why a possession was lost. Provisional: inferred from touch timing and
/// proximity, not derived from or checked against Spire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LossClass {
    /// The opponent challenged: it touched the ball within [`FORCED_WITHIN_S`], the
    /// player was in a 50/50 at the touch, or an opponent was within
    /// [`PRESSURE_RADIUS_UU`] of the ball.
    Forced,
    /// None of the above: an unpressured touch that still lost possession.
    Avoidable,
    /// No positive evidence of a challenge, but no opponent was tracked at the touch
    /// (`opp_dist` is infinite), so the touch cannot be called unpressured. Never
    /// treated as avoidable; a report without a class reads the same way.
    Unknown,
}

/// Provisional: an opponent touch this soon after the player's touch counts as a
/// challenge (s). Inferred; 0.5 s is about one car length of closing at boost speed
/// plus a touch. Not Spire-derived and unmeasured.
pub const FORCED_WITHIN_S: f32 = 0.5;
/// Provisional: an opponent this close to the ball at the touch is applying pressure (uu).
/// Inferred; below the 900 uu 50/50 radius so a bare contest radius alone is not pressure.
pub const PRESSURE_RADIUS_UU: f32 = 800.0;

/// Slack on the closed contest interval (s): absorbs f32 roundoff in `t0 + dur`, orders
/// of magnitude below one frame (33 ms at 30 Hz).
const CONTEST_EDGE_EPS_S: f32 = 1e-4;

/// Classify a loss. `gap_s` is the time from the player's touch to the opponent's next
/// touch, `opp_dist` the nearest opponent to the ball at the touch (uu), `in_contest`
/// whether the player was in a 50/50 at the touch. Every bound is inclusive. A
/// non-finite `opp_dist` (no opponent tracked) cannot show the touch was unpressured:
/// without other evidence of a challenge the class is `Unknown`. Pure.
pub fn classify_loss(gap_s: f32, opp_dist: f32, in_contest: bool) -> LossClass {
    if in_contest || gap_s <= FORCED_WITHIN_S || opp_dist <= PRESSURE_RADIUS_UU {
        LossClass::Forced
    } else if !opp_dist.is_finite() {
        LossClass::Unknown
    } else {
        LossClass::Avoidable
    }
}

/// Last man: no teammate of `pri` is between `pri` and their own goal along the
/// field (y) axis, i.e. no live teammate has a strictly smaller attacking-frame y.
/// A teammate level in y is not between. A player with no live teammate (1v1, or the
/// teammate is demolished or untracked this frame) is last man. `false` if `pri` is absent.
pub fn is_last_man(f: &FrameView, pri: i32) -> bool {
    let Some(me) = f.car(pri) else { return false };
    !f.team_cars(me.team)
        .any(|c| c.pri != pri && c.pa.y < me.pa.y)
}

pub const MISS_BOOST: u8 = 1;
pub const MISS_FACE: u8 = 2;
pub const MISS_LATE: u8 = 4;

impl Episode {
    /// Start time (s).
    pub fn t(&self) -> f32 {
        match self {
            Self::Recovery { t0: t, .. }
            | Self::Challenge { t0: t, .. }
            | Self::Loss { t, .. }
            | Self::Shot { t, .. }
            | Self::Demo { t, .. }
            | Self::Chain { t, .. }
            | Self::Bump { t, .. } => *t,
        }
    }
    pub fn pri(&self) -> i32 {
        match self {
            Self::Recovery { pri, .. }
            | Self::Challenge { pri, .. }
            | Self::Loss { pri, .. }
            | Self::Shot { pri, .. }
            | Self::Demo { pri, .. }
            | Self::Chain { pri, .. }
            | Self::Bump { pri, .. } => *pri,
        }
    }
    pub fn dur(&self) -> f32 {
        match self {
            Self::Recovery { dur, .. } | Self::Challenge { dur, .. } => *dur,
            Self::Demo { down, .. } => *down,
            Self::Chain { dur, .. } => *dur,
            Self::Loss { .. } | Self::Shot { .. } | Self::Bump { .. } => 0.0,
        }
    }
}

/// `pri`'s recoveries, in time order.
pub(crate) fn recoveries(frames: &[FrameView], pri: i32, cfg: &ScoreConfig) -> Vec<Episode> {
    let mut out = Vec::new();
    let mut air_end: Option<f32> = None;
    for f in frames {
        let Some(c) = f.car(pri) else {
            air_end = None; // track gap (dead) — abandon any pending recovery
            continue;
        };
        if c.airborne {
            air_end = Some(f.t);
            continue;
        }
        let Some(t0) = air_end else { continue };
        let dur = f.t - t0;
        let facing = f
            .ball
            .and_then(|b| c.forward_align(sub(b.p, c.p)))
            .is_some_and(|a| a >= cfg.facing_cos_min);
        let recovered = c.upright && facing;
        if recovered || dur > cfg.recovery_cap_s {
            let done = recovered && dur <= cfg.recovery_cap_s;
            out.push(Episode::Recovery {
                pri,
                t0,
                dur: dur.min(cfg.recovery_cap_s),
                done,
            });
            air_end = None;
        }
    }
    out
}

impl Episode {
    /// Own-half depth of a `Loss` (0 for other kinds).
    pub fn danger(&self) -> f32 {
        match self {
            Self::Loss { danger, .. } => *danger,
            _ => 0.0,
        }
    }
    /// Expected goals of a `Shot`, or of the shots behind a `Chain` (0 otherwise).
    pub fn xg(&self) -> f32 {
        match self {
            Self::Shot { xg, .. } | Self::Chain { xg, .. } => *xg,
            _ => 0.0,
        }
    }
    /// A `Loss` classed [`LossClass::Forced`].
    pub fn is_forced_loss(&self) -> bool {
        matches!(
            self,
            Self::Loss {
                class: LossClass::Forced,
                ..
            }
        )
    }
    /// A `Loss` classed [`LossClass::Avoidable`].
    pub fn is_avoidable_loss(&self) -> bool {
        matches!(
            self,
            Self::Loss {
                class: LossClass::Avoidable,
                ..
            }
        )
    }
    /// A `Loss` classed [`LossClass::Unknown`] (no opponent tracked at the touch).
    pub fn is_unknown_loss(&self) -> bool {
        matches!(
            self,
            Self::Loss {
                class: LossClass::Unknown,
                ..
            }
        )
    }
    /// A `Loss` made as last man.
    pub fn is_last_man_loss(&self) -> bool {
        matches!(self, Self::Loss { last_man: true, .. })
    }
    /// A challenge that passed every arrival test.
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Challenge { miss: 0, .. })
    }
}

/// A detected 50/50 at frame `i`: the target (1st man, valid) and the opponent's
/// 1st man are both inside `challenge_radius_uu` of the ball. Returns the target
/// car, the opponent's 1st man, and the target→ball vector.
fn contest_at<'a>(
    f: &'a FrameView,
    roles: &Roles,
    i: usize,
    pri: i32,
    team: i32,
    cfg: &ScoreConfig,
) -> Option<(&'a CarView, &'a CarView, Vec3)> {
    if roles.role_of(i, team, pri, f) != Some(ManRole::First) {
        return None;
    }
    let c = f.car(pri)?;
    if !c.valid_pos {
        return None;
    }
    let ball = f.ball?;
    let opp_team = f.cars.iter().find(|o| o.team != team).map(|o| o.team)?;
    let opp = f.car(roles.first(i, opp_team)?)?;
    if dist(ball.p, c.p) <= cfg.challenge_radius_uu
        && dist(ball.p, opp.p) <= cfg.challenge_radius_uu
    {
        Some((c, opp, sub(ball.p, c.p)))
    } else {
        None
    }
}

/// `pri`'s contests as 1st man, in time order; arrival is judged at contest start.
pub(crate) fn challenges(
    frames: &[FrameView],
    roles: &Roles,
    pri: i32,
    team: i32,
    cfg: &ScoreConfig,
) -> Vec<Episode> {
    let mut out: Vec<Episode> = Vec::new();
    let mut open = false; // the last episode is still in contact
    for (i, f) in frames.iter().enumerate() {
        let Some((c, opp, to_ball)) = contest_at(f, roles, i, pri, team, cfg) else {
            open = false;
            continue;
        };
        if open {
            if let Some(Episode::Challenge { t0, dur, .. }) = out.last_mut() {
                *dur = f.t - *t0;
            }
            continue;
        }
        open = true;
        let boost_ok = c
            .boost
            .is_some_and(|b| b as f32 / 2.55 >= cfg.challenge_boost_min);
        let face_ok = c
            .forward_align(to_ball)
            .is_some_and(|a| a >= cfg.facing_cos_min);
        let on_time = c.time_to_ball <= opp.time_to_ball * cfg.challenge_late_margin;
        let miss = [
            (boost_ok, MISS_BOOST),
            (face_ok, MISS_FACE),
            (on_time, MISS_LATE),
        ]
        .iter()
        .filter(|(ok, _)| !ok)
        .fold(0, |m, (_, bit)| m | bit);
        out.push(Episode::Challenge {
            pri,
            opp: opp.pri,
            t0: f.t,
            dur: 0.0,
            miss,
        });
    }
    out
}

/// `pri`'s touches that have a following touch (the loss-rate denominator).
pub(crate) fn followed_touches(events: &[Event], pri: i32) -> usize {
    touches(events).windows(2).filter(|w| w[0].0 == pri).count()
}

fn touches(events: &[Event]) -> Vec<(i32, Option<i32>, f32)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Touch { pri, team, t, .. } => Some((*pri, *team, *t)),
            _ => None,
        })
        .collect()
}

/// `pri`'s possession losses, in time order. Dead-ball and goal-ended
/// possessions have no next touch, so they are not losses. `contests` are `pri`'s
/// [`challenges`], used to spot a loss made inside a 50/50.
pub(crate) fn losses(
    frames: &[FrameView],
    events: &[Event],
    pri: i32,
    team: i32,
    contests: &[Episode],
) -> Vec<Episode> {
    let mut out = Vec::new();
    for w in touches(events).windows(2) {
        if w[0].0 != pri || !matches!(w[1].1, Some(nt) if nt != team) {
            continue;
        }
        let Some(i) = frame_at_time(frames, w[0].2) else {
            continue;
        };
        let f = &frames[i];
        let (Some(c), Some(ball)) = (f.car(pri), f.ball) else {
            continue;
        };
        // Forward (+) is toward the opponent goal; the deep own half is negative.
        let fwd = ball.p.y * c.attack_sign as f32;
        let opp_dist = f
            .cars
            .iter()
            .filter(|o| o.team != team)
            .map(|o| dist(o.p, ball.p))
            .fold(f32::INFINITY, f32::min);
        // `t0 + dur` is rebuilt from a difference of f32 frame times and can round below
        // the last frame's time, so the closed interval gets a slack far under a tick.
        let in_contest = contests.iter().any(|e| {
            matches!(e, Episode::Challenge { t0, dur, .. }
                if (*t0 - CONTEST_EDGE_EPS_S..=*t0 + *dur + CONTEST_EDGE_EPS_S).contains(&w[0].2))
        });
        out.push(Episode::Loss {
            pri,
            t: w[0].2,
            at: [ball.p.x, ball.p.y],
            danger: (-fwd / BACK_WALL_Y).clamp(0.0, 1.0),
            opp_dist,
            class: classify_loss(w[1].2 - w[0].2, opp_dist, in_contest),
            last_man: is_last_man(f, pri),
        });
    }
    out
}

/// A victim that hasn't reappeared by now is counted as down this long.
const DEMO_DOWN_CAP_S: f32 = 10.0;
/// The victim of a demo must leave the grid within this long of the event.
const DEMO_GONE_S: f32 = 1.0;
/// A goal this soon after a demo is credited to it.
const GOAL_AFTER_DEMO_S: f32 = 8.0;
/// Opposing car centres closer than this are in contact (uu).
const BUMP_DIST: f32 = 200.0;
/// The bumped car's speed change along the contact within one frame for a bump (uu/s).
const BUMP_DV: f32 = 400.0;
/// A car this close to the ball is contesting it, not bumping (uu).
const BUMP_BALL_NEAR: f32 = 350.0;
/// A pair is not counted again for this long (s).
const BUMP_REFRACTORY_S: f32 = 1.0;
/// A demo this close in time to a contact explains it.
const BUMP_DEMO_S: f32 = 0.5;
const GRAVITY: f32 = 650.0;
/// Ball bounce restitution off the floor.
const RESTITUTION: f32 = 0.6;
/// Goal mouth half-width and height (uu).
const GOAL_HALF_W: f32 = 892.755;
const GOAL_H: f32 = 642.775;
/// A shot counter's tick may lag the strike; a touch this far back is still the shooter's.
const STRIKE_LAG_S: f32 = 1.5;
/// A save follows its shot by at most this long.
const SAVE_WITHIN_S: f32 = 5.0;
/// A goal follows its shot by at most this long.
const GOAL_WITHIN_S: f32 = 10.0;
/// Half-width (uu) of the lane in front of the ball in which an opponent counts as a defender.
const DEF_LANE: f32 = 900.0;
/// Trajectories that take longer than this to reach the goal plane are not projected.
const MAX_TTA_S: f32 = 5.0;

/// Where a ball at `p` with velocity `v` crosses the plane `y = goal_y`: `(x, z, time)`.
/// Steps at 60 Hz under gravity, bouncing off the floor and the side walls; `None` if
/// it isn't heading to the plane within `MAX_TTA_S`.
fn goal_plane_crossing(mut p: Vec3, mut v: Vec3, goal_y: f32) -> Option<(f32, f32, f32)> {
    const DT: f32 = 1.0 / 60.0;
    if (goal_y - p.y) * v.y <= 0.0 {
        return None;
    }
    let mut t = 0.0;
    while t < MAX_TTA_S {
        let prev = p;
        v.z -= GRAVITY * DT;
        p = Vec3 {
            x: p.x + v.x * DT,
            y: p.y + v.y * DT,
            z: p.z + v.z * DT,
        };
        t += DT;
        if p.z < BALL_RADIUS {
            p.z = BALL_RADIUS;
            v.z = if v.z < -GRAVITY * DT {
                -v.z * RESTITUTION
            } else {
                0.0
            };
        }
        if p.x.abs() > SIDE_WALL_X - BALL_RADIUS {
            v.x = -v.x;
            p.x = prev.x;
        }
        if (p.y - goal_y) * (prev.y - goal_y) <= 0.0 {
            return Some((p.x, p.z, t));
        }
    }
    None
}

/// The shot episode for a strike by `pri` (of `team`, attacking toward `sign`) at time `strike`,
/// measured from the ball a frame after the touch. `None` without frames or a ball there.
/// The outcome starts as [`Outcome::Off`]; the caller resolves it.
pub(crate) fn strike_shot(
    frames: &[FrameView],
    pri: i32,
    team: i32,
    sign: i32,
    strike: f32,
    xg: &XgModel,
) -> Option<Episode> {
    let i = frame_at_time(frames, strike)?;
    // The ball a frame after the touch carries the post-touch velocity.
    let ball = frames[(i + 1).min(frames.len() - 1)].ball?;
    let s = sign as f32;
    let cross = goal_plane_crossing(ball.p, ball.v, s * BACK_WALL_Y);
    let on_target = cross
        .is_some_and(|(x, z, _)| x.abs() <= GOAL_HALF_W - BALL_RADIUS && z <= GOAL_H - BALL_RADIUS);
    let at = [ball.p.x * s, ball.p.y * s];
    let def = frames[i]
        .cars
        .iter()
        .filter(|c| c.team != team)
        .filter(|c| c.p.y * s > at[1] && (c.p.x * s - at[0]).abs() < DEF_LANE)
        .count() as u8;
    let mut shot = Episode::Shot {
        pri,
        t: strike,
        speed: dist(
            ball.v,
            Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
        ),
        aim: cross.map(|(x, z, _)| [x * s, z]),
        tta: cross.map(|(_, _, t)| t),
        on_target,
        outcome: Outcome::Off,
        at,
        def,
        xg: 0.0,
    };
    let p = xg.predict(&shot);
    if let Episode::Shot { xg: x, .. } = &mut shot {
        *x = p;
    }
    Some(shot)
}

/// Every shot (scoreboard `Shot` counter), in time order. A goal is credited to the
/// scorer's latest earlier shot, a save to the latest unresolved opposing shot before
/// it; anything else is `Off`.
pub(crate) fn shots(m: &CanonicalMatch, frames: &[FrameView], xg: &XgModel) -> Vec<Episode> {
    let mut out = Vec::new();
    let mut shooters = Vec::new(); // (player name, team) per shot, aligned with `out`
    for e in &m.events {
        let Event::Stat {
            t: stat_t,
            pri,
            player,
            team: Some(team),
            kind: StatKind::Shot,
        } = e
        else {
            continue;
        };
        let strike = (m.events.iter())
            .filter_map(|e| match e {
                Event::Touch { t, pri: p, .. }
                    if p == pri && *t <= *stat_t && stat_t - t <= STRIKE_LAG_S =>
                {
                    Some(*t)
                }
                _ => None,
            })
            .next_back()
            .unwrap_or(*stat_t);
        let Some(&sign) = m.resampled.team_attack_sign.get(team) else {
            continue;
        };
        let Some(shot) = strike_shot(frames, *pri, *team, sign, strike, xg) else {
            continue;
        };
        out.push(shot);
        shooters.push((player.clone(), *team));
    }
    // Resolve outcomes in time order so each goal/save claims one shot.
    let mut claimed = vec![false; out.len()];
    let mut claim =
        |out: &mut [Episode], at: f32, within: f32, ok: &dyn Fn(usize) -> bool, to: Outcome| {
            let hit = (0..out.len())
                .rev()
                .find(|&k| !claimed[k] && ok(k) && out[k].t() <= at && at - out[k].t() <= within);
            if let Some(k) = hit {
                claimed[k] = true;
                if let Episode::Shot {
                    outcome, on_target, ..
                } = &mut out[k]
                {
                    (*outcome, *on_target) = (to, true);
                }
            }
        };
    // Goals are authoritative, so they claim first; saves take what is left.
    for e in &m.events {
        if let Event::Goal {
            t,
            scorer: Some(name),
            ..
        } = e
        {
            claim(
                &mut out,
                *t,
                GOAL_WITHIN_S,
                &|k| shooters[k].0.as_deref() == Some(name),
                Outcome::Goal,
            );
        }
    }
    for e in &m.events {
        if let Event::Stat {
            t,
            team: Some(team),
            kind: StatKind::Save,
            ..
        } = e
        {
            claim(
                &mut out,
                *t,
                SAVE_WITHIN_S,
                &|k| shooters[k].1 != *team,
                Outcome::Saved,
            );
        }
    }
    out
}

/// Inferred bumps between opposing cars, in time order (see [`Episode::Bump`]).
pub(crate) fn bumps(frames: &[FrameView], events: &[Event]) -> Vec<Episode> {
    let demo_near = |t: f32| {
        events
            .iter()
            .any(|e| matches!(e, Event::Demo { t: d, .. } if (d - t).abs() <= BUMP_DEMO_S))
    };
    let mut last: Vec<((i32, i32), f32)> = Vec::new(); // when each pair last bumped
    let mut out = Vec::new();
    for w in frames.windows(2) {
        let (prev, f) = (&w[0], &w[1]);
        for a in f.cars.iter().filter(|c| c.valid_pos) {
            for b in f.cars.iter().filter(|c| c.valid_pos && c.team > a.team) {
                let (Some(pa), Some(pb)) = (prev.car(a.pri), prev.car(b.pri)) else {
                    continue;
                };
                let d = dist(a.p, b.p);
                if !(1.0..=BUMP_DIST).contains(&d) {
                    continue;
                }
                if f.ball
                    .is_some_and(|ball| dist(ball.p, a.p).min(dist(ball.p, b.p)) < BUMP_BALL_NEAR)
                {
                    continue;
                }
                // Contact axis a→b; who was driving into whom before contact.
                let n = sub(b.p, a.p);
                let n = Vec3 {
                    x: n.x / d,
                    y: n.y / d,
                    z: n.z / d,
                };
                let along = |v: Vec3| v.x * n.x + v.y * n.y + v.z * n.z;
                let (dva, dvb) = (along(sub(a.v, pa.v)), along(sub(b.v, pb.v)));
                let (into_b, into_a) = (along(pa.v), -along(pb.v));
                // The one driven into gains speed away from the other; the driver is whoever
                // was closing faster.
                let (bumper, victim, impulse) = if into_b >= into_a {
                    (a.pri, b.pri, dvb)
                } else {
                    (b.pri, a.pri, -dva)
                };
                if impulse < BUMP_DV || demo_near(f.t) {
                    continue;
                }
                let pair = (bumper.min(victim), bumper.max(victim));
                if last
                    .iter()
                    .any(|(p, t)| *p == pair && f.t - t < BUMP_REFRACTORY_S)
                {
                    continue;
                }
                last.retain(|(p, _)| *p != pair);
                last.push((pair, f.t));
                out.push(Episode::Bump {
                    pri: bumper,
                    victim,
                    t: f.t,
                    impulse,
                });
            }
        }
    }
    out
}

/// Every demolition with a known attacker and victim, in time order.
pub(crate) fn demos(m: &CanonicalMatch, frames: &[FrameView]) -> Vec<Episode> {
    let team_of = |pri: i32| m.tracks.iter().find(|t| t.pri == pri).and_then(|t| t.team);
    m.events
        .iter()
        .filter_map(|e| {
            let Event::Demo {
                t,
                attacker_pri: Some(a),
                victim_pri: Some(v),
                ..
            } = e
            else {
                return None;
            };
            // The victim is out from the demo until their car is back on the grid; one that
            // never leaves it within `DEMO_GONE_S` of the event was not actually removed.
            let mut later = frames.iter().skip_while(|f| f.t < *t - 0.2);
            let gone = later.find(|f| f.t <= *t + DEMO_GONE_S && f.car(*v).is_none());
            let down = gone.map_or(0.0, |_| {
                let back = later.find(|f| f.car(*v).is_some());
                back.map_or(DEMO_DOWN_CAP_S, |f| f.t - t)
                    .min(DEMO_DOWN_CAP_S)
            });
            let goal = m.events.iter().any(|g| {
                matches!(g, Event::Goal { t: gt, team, .. }
                    if *team == team_of(*a) && (*t..=*t + GOAL_AFTER_DEMO_S).contains(gt))
            });
            Some(Episode::Demo {
                pri: *a,
                victim: *v,
                t: *t,
                down,
                goal,
            })
        })
        .collect()
}

/// Every player's episodes, in time order (shots scored by the prior xG model).
pub fn extract(m: &CanonicalMatch, cfg: &ScoreConfig) -> Vec<Episode> {
    extract_with(m, cfg, &XgModel::default())
}

/// [`extract`] with a fitted xG model.
pub fn extract_with(m: &CanonicalMatch, cfg: &ScoreConfig, xg: &XgModel) -> Vec<Episode> {
    let frames = build_frames(m, cfg);
    let roles = roles::assign(&frames, &crate::teams(m), cfg);
    let mut out: Vec<Episode> = Vec::new();
    for t in &m.tracks {
        out.extend(recoveries(&frames, t.pri, cfg));
        let team = t.team.unwrap_or(0);
        let contests = challenges(&frames, &roles, t.pri, team, cfg);
        out.extend(losses(&frames, &m.events, t.pri, team, &contests));
        out.extend(contests);
    }
    out.extend(shots(m, &frames, xg));
    out.extend(demos(m, &frames));
    out.extend(bumps(&frames, &m.events));
    out.sort_by(|a, b| a.t().total_cmp(&b.t()).then(a.pri().cmp(&b.pri())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{CarView, Third};
    use replay_analyzer::model::{Kin, Rot3, Vec3};

    const Z: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// One frame at `i × 0.1 s`; the ball sits ahead at +x, so `yaw` 0 faces it and π faces away.
    fn frame(i: usize, car: Option<(bool, f32)>) -> FrameView {
        let cars = car.map_or(vec![], |(airborne, yaw)| {
            vec![CarView {
                pri: 1,
                team: 0,
                p: Z,
                v: Z,
                pa: Z,
                boost: None,
                valid_pos: true,
                dist_to_ball: 0.0,
                closing_speed: 0.0,
                time_to_ball: 0.0,
                goalside: true,
                ball_third: Third::Mid,
                rot: Some(Rot3 {
                    pitch: 0.0,
                    yaw,
                    roll: 0.0,
                }),
                airborne,
                upright: true,
                attack_sign: 1,
            }]
        });
        let ball = Some(Kin {
            p: Vec3 { x: 1000.0, ..Z },
            v: Z,
        });
        FrameView {
            t: i as f32 * 0.1,
            ball,
            cars,
        }
    }

    fn run(cars: &[Option<(bool, f32)>]) -> Vec<Episode> {
        let frames: Vec<_> = cars.iter().enumerate().map(|(i, c)| frame(i, *c)).collect();
        recoveries(&frames, 1, &ScoreConfig::default())
    }

    #[test]
    fn landing_facing_the_ball_is_a_done_recovery() {
        let eps = run(&[Some((true, 0.0)), Some((true, 0.0)), Some((false, 0.0))]);
        let [Episode::Recovery {
            pri: 1,
            t0,
            dur,
            done: true,
        }] = eps[..]
        else {
            panic!("{eps:?}")
        };
        assert!(
            (t0 - 0.1).abs() < 1e-5 && (dur - 0.1).abs() < 1e-5,
            "{eps:?}"
        );
    }

    #[test]
    fn never_facing_the_ball_times_out_at_the_cap() {
        let mut cars = vec![Some((true, 0.0))];
        cars.extend((0..40).map(|_| Some((false, std::f32::consts::PI))));
        let eps = run(&cars);
        let cap = ScoreConfig::default().recovery_cap_s;
        assert!(
            matches!(eps[..], [Episode::Recovery { dur, done: false, .. }] if dur == cap),
            "{eps:?}"
        );
    }

    #[test]
    fn a_track_gap_abandons_the_pending_recovery() {
        assert!(run(&[Some((true, 0.0)), None, Some((false, 0.0))]).is_empty());
    }

    /// One frame: pri 1 (blue) vs pri 2 (orange) at the ball; pri 1 has the given
    /// boost byte, yaw and time-to-ball, pri 2 arrives at 1.0 s.
    fn duel(i: usize, boost: u8, yaw: f32, ttb: f32) -> FrameView {
        let mut f = frame(i, Some((false, yaw)));
        let mut me = f.cars.remove(0);
        me.p = Vec3 { x: 500.0, ..Z };
        me.boost = Some(boost);
        me.time_to_ball = ttb;
        let opp = CarView {
            pri: 2,
            team: 1,
            p: Vec3 { x: 1500.0, ..Z },
            time_to_ball: 1.0,
            ..me
        };
        f.cars = vec![me, opp];
        f
    }

    fn miss_of(boost: u8, yaw: f32, ttb: f32) -> Vec<Episode> {
        let cfg = ScoreConfig::default();
        let frames: Vec<_> = (0..3).map(|i| duel(i, boost, yaw, ttb)).collect();
        let roles = roles::assign(&frames, &[0, 1], &cfg);
        challenges(&frames, &roles, 1, 0, &cfg)
    }

    #[test]
    fn a_clean_arrival_is_one_ok_challenge_spanning_the_contest() {
        let eps = miss_of(255, 0.0, 0.5);
        let [Episode::Challenge {
            opp: 2,
            t0,
            dur,
            miss: 0,
            ..
        }] = eps[..]
        else {
            panic!("{eps:?}")
        };
        assert!(t0 == 0.0 && (dur - 0.2).abs() < 1e-5, "{eps:?}");
    }

    #[test]
    fn each_failed_test_sets_its_own_bit() {
        let miss = |e: Vec<Episode>| match e[..] {
            [Episode::Challenge { miss, .. }] => miss,
            _ => panic!("{e:?}"),
        };
        assert_eq!(miss(miss_of(0, 0.0, 0.5)), MISS_BOOST);
        assert_eq!(miss(miss_of(255, std::f32::consts::PI, 0.5)), MISS_FACE);
        assert_eq!(miss(miss_of(255, 0.0, 2.0)), MISS_LATE);
        assert_eq!(miss(miss_of(0, std::f32::consts::PI, 2.0)), 7);
    }

    fn touch(t: f32, pri: i32, team: Option<i32>) -> Event {
        Event::Touch {
            t,
            pri,
            player: None,
            team,
        }
    }

    #[test]
    fn a_loss_needs_a_known_opposing_next_touch() {
        // pri 1 (blue) at y = -2560 with the ball, attacking +y: half the back wall deep.
        let mut f = duel(0, 255, 0.0, 0.5);
        f.ball = Some(replay_analyzer::model::Kin {
            p: Vec3 {
                x: 0.0,
                y: -2560.0,
                z: 0.0,
            },
            v: Z,
        });
        f.cars[0].attack_sign = 1;
        f.cars[1].p = Vec3 {
            x: 300.0,
            y: -2560.0,
            z: 0.0,
        };
        let frames = [f];
        let run = |next: Option<i32>| {
            losses(
                &frames,
                &[touch(0.0, 1, Some(0)), touch(1.0, 2, next)],
                1,
                0,
                &[],
            )
        };
        let [Episode::Loss {
            t,
            danger,
            opp_dist,
            ..
        }] = run(Some(1))[..]
        else {
            panic!("{:?}", run(Some(1)))
        };
        assert!(t == 0.0 && (danger - 0.5).abs() < 1e-3 && (opp_dist - 300.0).abs() < 1e-3);
        assert!(
            run(None).is_empty(),
            "unknown-team next touch is not a loss"
        );
        assert!(
            run(Some(0)).is_empty(),
            "a teammate's touch keeps possession"
        );
    }

    // ---- forced vs avoidable, last man (provisional inferred definitions) ----

    #[test]
    fn classify_loss_boundaries_are_inclusive() {
        let far = PRESSURE_RADIUS_UU + 1.0;
        let late = FORCED_WITHIN_S + 0.01;
        // Unpressured, no contest, slow handover: avoidable.
        assert_eq!(classify_loss(late, far, false), LossClass::Avoidable);
        // Opponent touch exactly at the window is forced; just past it is not.
        assert_eq!(
            classify_loss(FORCED_WITHIN_S, far, false),
            LossClass::Forced
        );
        assert_eq!(classify_loss(late, far, false), LossClass::Avoidable);
        // Opponent exactly at the pressure radius is forced; just beyond is not.
        assert_eq!(
            classify_loss(late, PRESSURE_RADIUS_UU, false),
            LossClass::Forced
        );
        assert_eq!(classify_loss(late, far, false), LossClass::Avoidable);
        // A 50/50 at the touch is forced whatever the timing and distance.
        assert_eq!(classify_loss(late, far, true), LossClass::Forced);
    }

    /// Blue pri 1 at `y1` with the ball, blue teammate pri 3 at `y3` (None = absent),
    /// orange pri 2 far away; all attack +y for blue.
    fn lineup(y1: f32, y3: Option<f32>) -> FrameView {
        let mut f = duel(0, 255, 0.0, 0.5);
        let at = |y: f32| Vec3 { x: 0.0, y, z: 0.0 };
        f.cars[0].p = at(y1);
        f.cars[0].pa = at(y1);
        f.cars[1].p = at(5000.0);
        f.cars[1].pa = at(-5000.0);
        if let Some(y) = y3 {
            let mate = CarView {
                pri: 3,
                p: at(y),
                pa: at(y),
                ..f.cars[0]
            };
            f.cars.push(mate);
        }
        f
    }

    #[test]
    fn last_man_means_no_teammate_nearer_their_own_goal() {
        // Teammate behind (more negative y, nearer own goal): not last man.
        assert!(!is_last_man(&lineup(0.0, Some(-1000.0)), 1));
        // Teammate ahead: last man.
        assert!(is_last_man(&lineup(0.0, Some(1000.0)), 1));
        // Level in y is not "between": last man (strict boundary).
        assert!(is_last_man(&lineup(0.0, Some(0.0)), 1));
        // Just behind by the smallest step: not last man.
        assert!(!is_last_man(&lineup(0.0, Some(-0.5)), 1));
        // No live teammate: last man by definition.
        assert!(is_last_man(&lineup(0.0, None), 1));
        // Seen from the teammate's side the same pair flips.
        assert!(!is_last_man(&lineup(0.0, Some(1000.0)), 3));
        // Player absent from the frame: false.
        assert!(!is_last_man(&lineup(0.0, None), 9));
    }

    fn lost(f: FrameView, gap: f32, contests: &[Episode]) -> Episode {
        let evs = [touch(0.0, 1, Some(0)), touch(gap, 2, Some(1))];
        let mut out = losses(&[f], &evs, 1, 0, contests);
        assert_eq!(out.len(), 1, "{out:?}");
        out.remove(0)
    }

    /// `lineup` with the ball at the player and the opponent `d` uu away.
    fn pressured(d: f32, y3: Option<f32>) -> FrameView {
        let mut f = lineup(0.0, y3);
        f.ball = Some(replay_analyzer::model::Kin { p: Z, v: Z });
        f.cars[1].p = Vec3 { x: d, ..Z };
        f
    }

    #[test]
    fn a_loss_carries_its_class_and_last_man_flag() {
        let e = lost(pressured(2000.0, Some(1000.0)), 2.0, &[]);
        assert!(e.is_avoidable_loss() && e.is_last_man_loss(), "{e:?}");
        let e = lost(pressured(300.0, Some(-1000.0)), 2.0, &[]);
        assert!(e.is_forced_loss() && !e.is_last_man_loss(), "{e:?}");
        let e = lost(pressured(2000.0, Some(1000.0)), 0.3, &[]);
        assert!(e.is_forced_loss(), "{e:?}");
    }

    #[test]
    fn a_loss_inside_a_fifty_fifty_is_forced_and_the_contest_edges_count() {
        let contest = |t0: f32, dur: f32| Episode::Challenge {
            pri: 1,
            opp: 2,
            t0,
            dur,
            miss: 0,
        };
        let run = |c: Episode| lost(pressured(2000.0, None), 2.0, &[c]);
        assert!(run(contest(-0.5, 1.0)).is_forced_loss(), "inside");
        assert!(
            run(contest(0.0, 0.5)).is_forced_loss(),
            "starts at the touch"
        );
        assert!(
            run(contest(-0.5, 0.5)).is_forced_loss(),
            "ends at the touch"
        );
        assert!(
            run(contest(0.25, 0.5)).is_avoidable_loss(),
            "starts after the touch"
        );
        assert!(
            run(contest(-1.0, 0.5)).is_avoidable_loss(),
            "ended before the touch"
        );
    }

    const V: fn(f32, f32, f32) -> Vec3 = |x, y, z| Vec3 { x, y, z };

    #[test]
    fn a_straight_shot_crosses_the_goal_plane_where_it_is_aimed() {
        // 2000 uu/s down the field from mid-air, centred: drops under gravity to z ≈ 0.5·g·t².
        let (x, z, t) =
            goal_plane_crossing(V(0.0, 0.0, 400.0), V(0.0, 2000.0, 0.0), BACK_WALL_Y).unwrap();
        assert!((t - BACK_WALL_Y / 2000.0).abs() < 0.02 && x.abs() < 1e-3);
        assert!(
            (z - (400.0 - 0.5 * GRAVITY * t * t).max(BALL_RADIUS)).abs() < 40.0,
            "{z}"
        );
    }

    #[test]
    fn a_rolling_ball_stays_on_the_floor_and_a_backwards_one_never_arrives() {
        let (_, z, _) =
            goal_plane_crossing(V(0.0, 0.0, BALL_RADIUS), V(0.0, 1500.0, 0.0), BACK_WALL_Y)
                .unwrap();
        assert!((z - BALL_RADIUS).abs() < 1.0, "{z}");
        assert!(
            goal_plane_crossing(V(0.0, 0.0, 100.0), V(0.0, -1500.0, 0.0), BACK_WALL_Y).is_none()
        );
        assert!(
            goal_plane_crossing(V(0.0, 0.0, 100.0), V(0.0, 100.0, 0.0), BACK_WALL_Y).is_none(),
            "too slow"
        );
    }

    /// Two opposing cars 150 uu apart on the x axis; `a` drives at `b`, and `b` is knocked
    /// away (or not) by the second frame. The ball is far away unless `ball_x` says otherwise.
    fn contact(b_dv: f32, ball_y: f32) -> Vec<FrameView> {
        let mk = |t: f32, ax: f32, av: f32, bx: f32, bv: f32| {
            let mut f = frame(0, Some((false, 0.0)));
            f.t = t;
            let a = CarView {
                pri: 1,
                team: 0,
                p: V(ax, 0.0, 17.0),
                v: V(av, 0.0, 0.0),
                valid_pos: true,
                ..f.cars[0]
            };
            let b = CarView {
                pri: 2,
                team: 1,
                p: V(bx, 0.0, 17.0),
                v: V(bv, 0.0, 0.0),
                ..a
            };
            f.cars = vec![a, b];
            f.ball = Some(replay_analyzer::model::Kin {
                p: V(100.0, ball_y, 93.0),
                v: Z,
            });
            f
        };
        vec![
            mk(0.0, 0.0, 1500.0, 300.0, 0.0),
            mk(1.0 / 30.0, 50.0, 1500.0, 200.0, b_dv),
        ]
    }

    #[test]
    fn a_hard_hit_between_opponents_is_a_bump_by_the_faster_car() {
        let eps = bumps(&contact(900.0, 3000.0), &[]);
        let [Episode::Bump {
            pri: 1,
            victim: 2,
            impulse,
            ..
        }] = eps[..]
        else {
            panic!("{eps:?}")
        };
        assert!((impulse - 900.0).abs() < 1.0);
    }

    #[test]
    fn a_nudge_a_distant_pass_a_ball_contest_or_a_demo_is_not_a_bump() {
        assert!(bumps(&contact(100.0, 3000.0), &[]).is_empty(), "too gentle");
        let mut far = contact(900.0, 3000.0);
        far[1].cars[1].p = V(2000.0, 0.0, 17.0);
        assert!(bumps(&far, &[]).is_empty(), "not touching");
        assert!(
            bumps(&contact(900.0, 0.0), &[]).is_empty(),
            "both at the ball: a challenge"
        );
        let demo = Event::Demo {
            t: 0.03,
            attacker_pri: Some(1),
            attacker: None,
            victim_pri: Some(2),
            victim: None,
        };
        assert!(
            bumps(&contact(900.0, 3000.0), &[demo]).is_empty(),
            "a demo explains it"
        );
    }

    #[test]
    fn the_same_pair_is_not_counted_twice_within_the_refractory() {
        let mut fs = contact(900.0, 3000.0);
        let mut again = fs.clone();
        again.iter_mut().for_each(|f| f.t += 1.0 / 15.0);
        fs.extend(again);
        assert_eq!(bumps(&fs, &[]).len(), 1);
    }

    /// A head-on hit (centres 118 uu apart at contact, victim knocked to 0.65 of the
    /// bumper's speed) sampled at 15, 30 and 60 fps with 50 sampling phases each: the
    /// detector must find it every time. Synthetic, so it shows the thresholds do not
    /// depend on the frame rate under an instant velocity change, not that real replays agree.
    #[test]
    fn a_synthetic_head_on_bump_is_found_at_every_frame_rate_and_phase() {
        let kin = |p: f32, v: f32| (V(p, 0.0, 17.0), V(v, 0.0, 0.0));
        for fps in [15.0_f32, 30.0, 60.0] {
            for va in [800.0_f32, 1400.0, 2000.0, 2300.0] {
                for k in 0..50 {
                    let dt = 1.0 / fps;
                    let phase = dt * k as f32 / 50.0;
                    let tc = (1000.0 - 118.0) / va;
                    let (vb, va2) = (0.65 * va, 0.5 * va);
                    let fs: Vec<FrameView> = (0..200)
                        .map(|i| {
                            let t = phase + i as f32 * dt;
                            let (a, b) = if t < tc {
                                (kin(va * t, va), kin(1000.0, 0.0))
                            } else {
                                let s = t - tc;
                                (kin(va * tc + va2 * s, va2), kin(1000.0 + vb * s, vb))
                            };
                            let mut f = frame(0, Some((false, 0.0)));
                            f.t = t;
                            let a = CarView {
                                pri: 1,
                                team: 0,
                                p: a.0,
                                v: a.1,
                                valid_pos: true,
                                ..f.cars[0]
                            };
                            let b = CarView {
                                pri: 2,
                                team: 1,
                                p: b.0,
                                v: b.1,
                                ..a
                            };
                            f.cars = vec![a, b];
                            f.ball = Some(replay_analyzer::model::Kin {
                                p: V(0.0, 5000.0, 93.0),
                                v: Z,
                            });
                            f
                        })
                        .collect();
                    assert_eq!(bumps(&fs, &[]).len(), 1, "fps {fps} va {va} phase {k}");
                }
            }
        }
    }

    /// A contest sampled at 30 Hz from tick 4 to tick 13 with a loss on its last frame.
    /// The opponent sits 850 uu from the ball (inside the 900 uu contest radius, outside
    /// the 800 uu pressure radius), so only the 50/50 can force the loss.
    fn thirty_hz_contest(loss_tick: usize) -> (Vec<FrameView>, Vec<Event>) {
        let frames: Vec<FrameView> = (0..20)
            .map(|i| {
                let mut f = duel(0, 255, 0.0, 0.5);
                f.t = i as f32 * (1.0 / 30.0);
                f.ball = Some(replay_analyzer::model::Kin { p: Z, v: Z });
                f.cars[0].p = Vec3 { x: -500.0, ..Z };
                let far = if (4..=13).contains(&i) { 850.0 } else { 5000.0 };
                f.cars[1].p = Vec3 { x: far, ..Z };
                f
            })
            .collect();
        let t = frames[loss_tick].t;
        let evs = vec![touch(t, 1, Some(0)), touch(t + 2.0, 2, Some(1))];
        (frames, evs)
    }

    #[test]
    fn a_loss_on_the_last_sampled_frame_of_a_30hz_contest_is_forced() {
        let cfg = ScoreConfig::default();
        let (frames, evs) = thirty_hz_contest(13);
        let roles = roles::assign(&frames, &[0, 1], &cfg);
        let contests = challenges(&frames, &roles, 1, 0, &cfg);
        let [Episode::Challenge { t0, dur, .. }] = contests[..] else {
            panic!("{contests:?}")
        };
        // The roundoff this guards: the rebuilt endpoint falls below the frame time.
        assert!(
            t0 + dur < frames[13].t,
            "premise: {} vs {}",
            t0 + dur,
            frames[13].t
        );
        let out = losses(&frames, &evs, 1, 0, &contests);
        assert!(out.len() == 1 && out[0].is_forced_loss(), "{out:?}");
        // One tick past the contest is still outside it.
        let (frames, evs) = thirty_hz_contest(14);
        let out = losses(&frames, &evs, 1, 0, &contests);
        assert!(out.len() == 1 && out[0].is_avoidable_loss(), "{out:?}");
    }

    #[test]
    fn a_loss_with_no_tracked_opponent_is_unknown_not_avoidable() {
        let mut f = pressured(2000.0, Some(1000.0));
        f.cars.retain(|c| c.team == 0);
        let e = lost(f.clone(), 2.0, &[]);
        assert!(!e.is_avoidable_loss() && !e.is_forced_loss(), "{e:?}");
        assert!(e.is_unknown_loss() && e.is_last_man_loss(), "{e:?}");
        assert!(matches!(e, Episode::Loss { opp_dist, .. } if opp_dist.is_infinite()));
        // Positive evidence still forces it; the danger is unchanged.
        assert!(lost(f, 0.3, &[]).is_forced_loss());
        assert_eq!(classify_loss(2.0, f32::INFINITY, false), LossClass::Unknown);
        assert_eq!(classify_loss(2.0, f32::INFINITY, true), LossClass::Forced);
    }
}
