//! Records the game's ticks as `rb_capture_ingest` frames: the BakkesMod capture plugin's data,
//! from the `-rlbot` socket instead of an injected DLL. Offline only (the socket exists only
//! when the game is launched with `-rlbot`). Pure: feed it [`Clump`]s, write the frames out.

use std::collections::HashMap;

use rb_domain::{ControllerInput, PhysicsFrame};
use rb_rlbot_bridge::observation;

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

/// Folds the game's messages into one frame per physics tick.
///
/// A tick is a message that advanced game time ([`TickTracker`], as RLBot decides it); repeats
/// and ball-less messages (menus, between matches) produce nothing. Timestamps start at 0 and
/// never go back: a restarted match clock is rebased, like the plugin's respawned ball.
/// The socket carries no input for a car we do not drive (`PlayerInputChange` is not decoded),
/// so the caller that sends inputs reports them with [`Recorder::set_input`].
#[derive(Debug, Default)]
pub struct Recorder {
    tracker: TickTracker,
    inputs: HashMap<u32, ControllerInput>,
    origin: Option<f32>,
    last: Option<f32>,
}

impl Recorder {
    pub fn new() -> Recorder {
        Recorder::default()
    }

    /// The input the game is applying to car `index` (its position in the packet) from now on.
    pub fn set_input(&mut self, index: u32, input: ControllerInput) {
        self.inputs.insert(index, input);
    }

    /// The frame for this message, if it began a new tick with a ball in play.
    pub fn on_clump(&mut self, clump: &Clump) -> Option<PhysicsFrame> {
        let info = &clump.packet.match_info;
        let advanced = self.tracker.observe(info.seconds_elapsed, info.frame_num);
        if clump.map_just_loaded {
            self.tracker.map_loaded();
        }
        if !advanced {
            return None;
        }
        let mut frame = observation(&clump.packet)?;
        frame.timestamp_secs = self.stamp(frame.timestamp_secs);
        for car in &mut frame.cars {
            car.input = Some(*self.inputs.get(&car.player_id).unwrap_or(&UNKNOWN_INPUT));
        }
        Some(frame)
    }

    fn stamp(&mut self, clock: f32) -> f32 {
        let origin = *self.origin.get_or_insert(clock);
        let mut t = clock - origin;
        if let Some(last) = self.last {
            if t <= last {
                t = last + STEP;
                self.origin = Some(clock - t);
            }
        }
        self.last = Some(t);
        t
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
            demolished_timeout: 0.0,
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
        let mut r = Recorder::new();
        let driven = ControllerInput {
            throttle: 1.0,
            pitch: Some(0.5),
            ..UNKNOWN_INPUT
        };
        r.set_input(1, driven);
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
}
