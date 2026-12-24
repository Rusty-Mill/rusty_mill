//! The RLBot lockstep tape of the determinism gate (`RB-SIM-001`, input 5): a [`Simulation`] with
//! two custom bots, a scripted [`ControllerState`] per car per frame number, and one
//! [`DesiredGameState`] injection. No sockets, no clock, no live game: the inputs are a pure
//! function of the frame number, so two processes must produce the same stream.
//!
//! Per frame the stream holds the inner `Env` state hash and a hash of the whole [`GamePacket`].
//! The packet is hashed through its `Debug` text (FNV-1a), which names every field the wire type
//! carries and prints floats by their exact shortest round-trip form, so a new wire field is
//! covered without touching this file.

use crate::{bot_match, Simulation};
use rb_domain::Fnv;
use rb_env::determinism::{check_finite, one_step, ulp_up, Perturb};
use rb_rlbot_wire::{
    ControllerState, DesiredBallState, DesiredGameState, DesiredPhysics, GamePacket,
    MatchLengthMutator, PartialVec3,
};

/// Stream id of the tape, as `rb-hash-streams` prints it.
pub const LOCKSTEP_TAPE_ID: &str = "rlbot-lockstep";
/// The frame at which the state-setting message is applied (after the first countdown).
pub const LOCKSTEP_INJECT_FRAME: u32 = 1000;
/// Height the injection puts the ball at.
const INJECT_BALL_Z: f32 = 500.0;

/// What one frame of the run hashes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockstepHash {
    /// `Env::state_hash` of the match's physics.
    pub state: u64,
    /// FNV-1a of the `GamePacket` core would send at this frame.
    pub packet: u64,
}

/// The input of `car` at `frame`: a pure function of its arguments.
fn scripted(car: u32, frame: u32) -> ControllerState {
    let phase = frame + 53 * car;
    let window = |period: u32, from: u32, to: u32| (from..to).contains(&(phase % period));
    let wave =
        |period: u32| (((phase % period) as f32 / period as f32) * 2.0 - 1.0).abs() * 2.0 - 1.0;
    ControllerState {
        throttle: if window(300, 200, 240) { -1.0 } else { 1.0 },
        steer: wave(200),
        pitch: wave(90),
        yaw: wave(130),
        roll: 0.0,
        jump: window(180, 0, 8) || window(180, 20, 24),
        boost: window(150, 40, 110),
        handbrake: window(200, 150, 170),
        use_item: false,
    }
}

/// The one message a client can send besides controls: put the ball up in the air.
fn injection(perturb: Option<Perturb>) -> DesiredGameState {
    let z = if perturb == Some(Perturb::BallZ) {
        ulp_up(INJECT_BALL_Z)
    } else {
        INJECT_BALL_Z
    };
    DesiredGameState {
        ball_states: vec![DesiredBallState {
            physics: DesiredPhysics {
                location: Some(PartialVec3 {
                    x: Some(300.0),
                    y: Some(-1200.0),
                    z: Some(z),
                }),
                velocity: Some(PartialVec3 {
                    x: Some(0.0),
                    y: Some(400.0),
                    z: Some(0.0),
                }),
                ..DesiredPhysics::default()
            },
        }],
        ..DesiredGameState::default()
    }
}

/// FNV-1a of `packet`'s `Debug` text: every field, floats in exact round-trip form.
pub fn packet_hash(packet: &GamePacket) -> u64 {
    let mut hash = Fnv::default();
    hash.bytes(format!("{packet:?}").as_bytes());
    hash.finish()
}

fn hash_of(sim: &Simulation) -> LockstepHash {
    LockstepHash {
        state: sim.state_hash(),
        packet: packet_hash(&sim.packet()),
    }
}

/// Runs the lockstep tape for `ticks` frames, returning the hashes before the first frame and
/// after each. `perturb` nudges one input by one quantisation step (`Steer`: car 0 at that
/// frame; `BallZ`: the injected ball's height by one ulp). Fails, naming the tape and frame, on
/// non-finite or non-unit physics state (`RB-SIM-001-FR-012`).
pub fn lockstep_stream(ticks: u32, perturb: Option<Perturb>) -> Result<Vec<LockstepHash>, String> {
    let config = bot_match(
        &[("a".into(), 0), ("b".into(), 1)],
        MatchLengthMutator::FiveMinutes,
    );
    // Two fixed, valid players: setup cannot fail, and a failure would be a bug in this file.
    let mut sim = match Simulation::new(config) {
        Ok(sim) => sim,
        Err(e) => unreachable!("the lockstep match is valid: {e}"),
    };
    let mut stream = vec![hash_of(&sim)];
    for frame in 0..ticks {
        for car in 0..2 {
            let mut input = scripted(car, frame);
            if car == 0 && perturb == Some(Perturb::Steer { tick: frame }) {
                input.steer = one_step(input.steer);
            }
            sim.set_input(car, &input);
        }
        if frame == LOCKSTEP_INJECT_FRAME {
            // The message is valid by construction; a refusal would show as a stream change.
            let _ = sim.apply_desired(&injection(perturb));
        }
        sim.step();
        check_finite(frame + 1, sim.physics_frame())
            .map_err(|e| format!("{LOCKSTEP_TAPE_ID}: {e}"))?;
        stream.push(hash_of(&sim));
    }
    Ok(stream)
}

/// The stream as text, in the shape of `rb_env::determinism::format_stream`: a `#` header, then
/// `id tick state packet` per frame, so `first_divergence` and `--compare` work on it unchanged.
pub fn format_lockstep(stream: &[LockstepHash]) -> String {
    let mut out = format!("# {LOCKSTEP_TAPE_ID} tick state packet\n");
    for (tick, h) in stream.iter().enumerate() {
        out += &format!(
            "{LOCKSTEP_TAPE_ID} {tick} {:016x} {:016x}\n",
            h.state, h.packet
        );
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_a_pure_function() {
        assert_eq!(scripted(1, 77), scripted(1, 77));
        assert_ne!(scripted(0, 77), scripted(1, 77));
    }

    #[test]
    fn a_packet_only_change_changes_the_packet_hash() {
        let sim = Simulation::new(bot_match(
            &[("a".into(), 0), ("b".into(), 1)],
            MatchLengthMutator::FiveMinutes,
        ))
        .unwrap();
        let packet = sim.packet();
        let mut edited = packet.clone();
        edited.players[0].boost += 1.0;
        assert_eq!(packet_hash(&packet), packet_hash(&packet.clone()));
        assert_ne!(packet_hash(&packet), packet_hash(&edited));
    }

    #[test]
    fn the_text_has_one_line_per_frame_and_a_header() {
        let text = format_lockstep(&lockstep_stream(3, None).unwrap());
        assert_eq!(text.lines().count(), 5);
        assert!(text.starts_with("# rlbot-lockstep tick state packet\n"));
    }
}
