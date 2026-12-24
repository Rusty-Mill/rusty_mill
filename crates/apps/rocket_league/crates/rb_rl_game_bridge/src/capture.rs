//! Records the game's ticks as `rb_capture_ingest` frames: the BakkesMod capture plugin's data,
//! from the `-rlbot` socket instead of an injected DLL. Offline only (the socket exists only
//! when the game is launched with `-rlbot`). Pure: feed it [`Clump`]s, write the frames out.

use std::collections::HashMap;

use rb_domain::{ControllerInput, PhysicsFrame};
use rb_rlbot_bridge::observation;
use rb_rlbot_wire::GamePacket;

use crate::tick::{Clump, TickTracker};

/// Nominal physics step, used to keep timestamps strictly increasing (as the plugin does).
const STEP: f32 = 1.0 / 120.0;

/// The input a car is recorded with until [`Recorder::set_input`] says otherwise: sticks at rest,
/// buttons up, and `pitch`/`yaw`/`roll` unset, i.e. "not recovered" (ADR-0005), not "held neutral".
const UNKNOWN_INPUT: ControllerInput = ControllerInput {
    throttle: 0.0,
    steer: 0.0,
    pitch: None,
    yaw: None,
    roll: None,
    jump: false,
    boost: false,
    handbrake: false,
};

/// Who a slot's car is, as far as the packet says; an input is only trusted for the same one.
type Who = (String, u32, bool);

#[derive(Debug)]
struct Bound {
    input: ControllerInput,
    /// The slot's occupant when the input was reported.
    who: Who,
}

/// Folds the game's messages into one frame per physics tick.
///
/// A tick is a message that advanced game time ([`TickTracker`], as RLBot decides it); repeats,
/// ball-less messages (menus, between matches) and ticks whose clock cannot be stamped
/// strictly after the last (non-finite, or too large for `f32` to move) produce nothing.
/// Timestamps start at 0: a restarted match clock is rebased, like the plugin's respawned ball.
///
/// The socket carries no input for a car we do not drive (`PlayerInputChange` is not decoded),
/// so the caller that sends inputs reports them with [`Recorder::set_input`], by packet slot.
/// An input binds to the slot's occupant in the latest packet seen (no packet, no binding) and is
/// dropped (the car reads as unrecovered again) on a map load, when the slot's name, team or bot
/// flag changes, or when the slot disappears. A same-slot, same-name replacement within one map
/// is not detectable here. A slot with no live car is left out of the frame (it is not a car at
/// the origin); the other cars keep their slot numbers as `player_id`.
#[derive(Debug, Default)]
pub struct Recorder {
    tracker: TickTracker,
    inputs: HashMap<u32, Bound>,
    /// Who held each slot in the latest packet.
    slots: Vec<Who>,
    origin: Option<f32>,
    last: Option<f32>,
}

impl Recorder {
    pub fn new() -> Recorder {
        Recorder::default()
    }

    /// The input the game is applying to the car in packet slot `index` from now on. Bound to
    /// that slot's occupant in the latest packet; `false` (nothing recorded) if no packet has
    /// shown the slot yet, since the occupant is then unknown.
    pub fn set_input(&mut self, index: u32, input: ControllerInput) -> bool {
        let Some(who) = self.slots.get(index as usize).cloned() else {
            return false;
        };
        self.inputs.insert(index, Bound { input, who });
        true
    }

    /// The frame for this message, if it began a new tick with a ball in play.
    pub fn on_clump(&mut self, clump: &Clump) -> Option<PhysicsFrame> {
        let info = &clump.packet.match_info;
        let advanced = self.tracker.observe(info.seconds_elapsed, info.frame_num);
        if clump.map_just_loaded {
            self.tracker.map_loaded();
            self.inputs.clear();
        }
        self.rebind(&clump.packet);
        if !advanced {
            return None;
        }
        let mut frame = observation(&clump.packet)?;
        frame.timestamp_secs = self.stamp(frame.timestamp_secs)?;
        // A slot with no live car is kept by the folder with default physics: not a car.
        let live = |id: u32| clump.packet.players[id as usize].demolished_timeout != 0.0;
        frame.cars.retain(|car| live(car.player_id));
        for car in &mut frame.cars {
            let bound = self.inputs.get(&car.player_id);
            car.input = Some(bound.map_or(UNKNOWN_INPUT, |b| b.input));
        }
        Some(frame)
    }

    /// Drops inputs whose slot is gone or now holds someone else, then notes the occupants.
    fn rebind(&mut self, packet: &GamePacket) {
        let now: Vec<Who> = packet
            .players
            .iter()
            .map(|p| (p.name.clone(), p.team, p.is_bot))
            .collect();
        self.inputs
            .retain(|&index, bound| now.get(index as usize) == Some(&bound.who));
        self.slots = now;
    }

    /// Seconds since the first tick, strictly increasing; `None` if that cannot be kept.
    fn stamp(&mut self, clock: f32) -> Option<f32> {
        let origin = self.origin.unwrap_or(clock);
        let mut t = clock - origin;
        // Finite extremes of opposite sign overflow; nothing is kept unless it is all finite.
        if !t.is_finite() {
            return None;
        }
        let mut new_origin = origin;
        if let Some(last) = self.last.filter(|&last| t <= last) {
            t = last + STEP;
            new_origin = clock - t;
            if t <= last || !t.is_finite() || !new_origin.is_finite() {
                return None;
            }
        }
        (self.origin, self.last) = (Some(new_origin), Some(t));
        Some(t)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use rb_domain::PhysicsStateSource;
    use rb_rlbot_wire::{
        AirState, BallInfo, GamePacket, MatchInfo, MatchPhase, Physics, PlayerInfo,
    };

    fn clump(seconds: f32, frame: u32, ball: bool, cars: usize) -> Clump {
        let car = PlayerInfo {
            physics: Physics::default(),
            air_state: AirState::OnGround,
            demolished_timeout: -1.0,
            is_bot: true,
            name: String::new(),
            team: 0,
            boost: 0.0,
            player_id: 0,
        };
        Clump {
            packet: GamePacket {
                players: vec![car; cars],
                boost_pads: Vec::new(),
                balls: if ball {
                    vec![BallInfo {
                        physics: Physics::default(),
                    }]
                } else {
                    Vec::new()
                },
                match_info: MatchInfo {
                    seconds_elapsed: seconds,
                    game_time_remaining: 0.0,
                    is_overtime: false,
                    is_unlimited_time: false,
                    match_phase: MatchPhase::Active,
                    world_gravity_z: -650.0,
                    game_speed: 1.0,
                    frame_num: frame,
                },
                teams: Vec::new(),
            },
            map_just_loaded: false,
        }
    }

    #[test]
    fn repeated_and_ballless_messages_make_no_frame() {
        let mut r = Recorder::new();
        assert!(r.on_clump(&clump(10.0, 1, true, 1)).is_some());
        assert!(r.on_clump(&clump(10.0, 1, true, 1)).is_none(), "repeat");
        assert!(r.on_clump(&clump(10.01, 2, false, 1)).is_none(), "no ball");
    }

    #[test]
    fn time_starts_at_zero_and_never_goes_back() {
        let mut r = Recorder::new();
        let t = |r: &mut Recorder, s, f| r.on_clump(&clump(s, f, true, 0)).unwrap().timestamp_secs;
        assert_eq!(t(&mut r, 10.0, 1), 0.0);
        assert!((t(&mut r, 10.1, 2) - 0.1).abs() < 1e-5);
        // The match clock restarts: one nominal step on, then it follows the new clock.
        assert!((t(&mut r, 0.0, 3) - (0.1 + STEP)).abs() < 1e-5);
        assert!((t(&mut r, 0.1, 4) - (0.2 + STEP)).abs() < 1e-5);
    }

    #[test]
    fn cars_carry_the_reported_input_else_the_unrecovered_default() {
        let mut r = primed(2);
        let driven = ControllerInput {
            throttle: 1.0,
            pitch: Some(0.5),
            ..UNKNOWN_INPUT
        };
        assert!(r.set_input(1, driven));
        let frame = r.on_clump(&clump(1.0, 1, true, 2)).unwrap();
        assert_eq!(frame.cars[0].input, Some(UNKNOWN_INPUT));
        assert_eq!(frame.cars[1].input, Some(driven));
    }

    #[test]
    fn frames_survive_the_capture_writer_and_reader() {
        let mut r = Recorder::new();
        let frames: Vec<_> = (0..3)
            .filter_map(|i| r.on_clump(&clump(1.0 + i as f32 * STEP, i + 1, true, 1)))
            .collect();
        let mut bytes = Vec::new();
        rb_capture_ingest::write_frames(&frames, &mut bytes).unwrap();
        let path = std::env::temp_dir().join("rb_rl_game_bridge_recorder_test.jsonl");
        std::fs::write(&path, bytes).unwrap();
        let back = rb_capture_ingest::CaptureFileSource::new(path.clone()).frames();
        std::fs::remove_file(&path).ok();
        assert_eq!(back.unwrap(), frames);
    }

    fn driven() -> ControllerInput {
        ControllerInput {
            throttle: 1.0,
            pitch: Some(0.5),
            ..UNKNOWN_INPUT
        }
    }

    /// Shows the recorder one tick so slots are known (`set_input` needs an occupant to bind to).
    fn primed(cars: usize) -> Recorder {
        let mut r = Recorder::new();
        assert!(r.on_clump(&clump(0.5, 0, true, cars)).is_some());
        r
    }

    fn input_of(r: &mut Recorder, c: &Clump) -> Option<ControllerInput> {
        r.on_clump(c).unwrap().cars[0].input
    }

    #[test]
    fn a_map_load_forgets_inputs() {
        let mut r = primed(1);
        assert!(r.set_input(0, driven()));
        assert_eq!(input_of(&mut r, &clump(1.0, 1, true, 1)), Some(driven()));
        let mut load = clump(2.0, 2, true, 1);
        load.map_just_loaded = true;
        assert_eq!(input_of(&mut r, &load), Some(UNKNOWN_INPUT));
        assert_eq!(
            input_of(&mut r, &clump(3.0, 3, true, 1)),
            Some(UNKNOWN_INPUT)
        );
    }

    #[test]
    fn a_slot_taken_by_another_player_or_removed_loses_its_input() {
        let mut r = primed(1);
        assert!(r.set_input(0, driven()));
        assert_eq!(input_of(&mut r, &clump(1.0, 1, true, 1)), Some(driven()));
        let mut other = clump(2.0, 2, true, 1);
        other.packet.players[0].name = "someone else".into();
        assert_eq!(input_of(&mut r, &other), Some(UNKNOWN_INPUT));
        // The original player coming back does not resurrect it.
        assert_eq!(
            input_of(&mut r, &clump(3.0, 3, true, 1)),
            Some(UNKNOWN_INPUT)
        );

        assert!(r.set_input(0, driven()));
        assert_eq!(input_of(&mut r, &clump(4.0, 4, true, 1)), Some(driven()));
        assert!(r.on_clump(&clump(5.0, 5, true, 0)).unwrap().cars.is_empty());
        assert_eq!(
            input_of(&mut r, &clump(6.0, 6, true, 1)),
            Some(UNKNOWN_INPUT)
        );
    }

    #[test]
    fn a_slot_without_a_car_is_not_recorded_and_the_others_keep_their_ids() {
        let mut r = primed(3);
        assert!(r.set_input(2, driven()));
        let mut gone = clump(1.0, 1, true, 3);
        gone.packet.players[1].demolished_timeout = 0.0;
        let frame = r.on_clump(&gone).unwrap();
        let ids: Vec<_> = frame.cars.iter().map(|c| c.player_id).collect();
        assert_eq!(ids, [0, 2]);
        assert_eq!(frame.cars[1].input, Some(driven()));
    }

    #[test]
    fn an_unstampable_clock_makes_no_frame() {
        let mut r = Recorder::new();
        assert!(r.on_clump(&clump(1.0, 1, true, 0)).is_some());
        assert!(r.on_clump(&clump(f32::NAN, 2, true, 0)).is_none());
        assert!(r.on_clump(&clump(f32::INFINITY, 3, true, 0)).is_none());
        // 1e9 s: one step no longer moves an f32, so a tick that does not advance the clock
        // cannot be stamped after the last.
        assert!(r.on_clump(&clump(1.0e9, 4, true, 0)).is_some());
        assert!(r.on_clump(&clump(1.0e9, 5, true, 0)).is_none());
        // Nothing was stamped out of order in between.
        let t = r
            .on_clump(&clump(1.0e9 + 128.0, 6, true, 0))
            .unwrap()
            .timestamp_secs;
        assert!(t > 0.0 && t.is_finite());
    }

    #[test]
    fn an_input_with_no_known_occupant_is_refused() {
        let mut r = Recorder::new();
        assert!(!r.set_input(0, driven()), "no packet yet");
        let mut r = primed(1);
        assert!(!r.set_input(1, driven()), "no such slot");
        assert_eq!(
            input_of(&mut r, &clump(1.0, 1, true, 1)),
            Some(UNKNOWN_INPUT)
        );
    }

    #[test]
    fn finite_extremes_that_overflow_do_not_poison_the_recorder() {
        let mut r = Recorder::new();
        let t =
            |r: &mut Recorder, s, f| r.on_clump(&clump(s, f, true, 0)).map(|f| f.timestamp_secs);
        assert_eq!(t(&mut r, -3.0e38, 1), Some(0.0));
        // 3e38 - (-3e38) overflows f32 to +inf: no frame, and nothing is kept.
        assert_eq!(t(&mut r, 3.0e38, 2), None);
        // The clock coming back near the first one stamps again, after the last tick.
        let next = t(&mut r, -3.0e38 + 1.0e31, 3).unwrap();
        assert!(next.is_finite() && next > 0.0);
        let after = t(&mut r, -3.0e38 + 2.0e31, 4).unwrap();
        assert!(after > next);
    }
}
