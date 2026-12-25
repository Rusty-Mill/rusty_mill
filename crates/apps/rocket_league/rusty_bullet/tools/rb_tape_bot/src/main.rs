//! Tape-player bot for RLBot v5: sets a scenario's start state on its first
//! packet, then replays the scenario's input timeline one input per game
//! packet, so the BakkesMod capture plugin records a repeatable run.
//! See docs/research/BOT-CAPTURE-PLAN.md.
//!
//! Set `RB_TAPE` to the scenario JSON path before RLBot starts the bot.

use rb_rlbot_client::{run_bots, Agent, Connection, Environment, Outbox};
use rb_rlbot_wire::{ConnectionSettings, GamePacket, MatchPhase, PlayerInput};
use rb_scenario::{Input, Scenario};
use rb_tape_bot::{controller, start_state};

struct TapeBot {
    index: u32,
    scenario: Scenario,
    /// Physics frame of the previous packet, to tell a ticking game from a
    /// paused one.
    last_frame: Option<u32>,
    /// Physics frame where the tape's tick 0 is sent: the first packet that shows the car at the
    /// scenario's start.
    start_frame: Option<u32>,
    /// Physics frame of the packet where the start state was sent.
    state_frame: Option<u32>,
    /// The tape tick whose input was sent last.
    sent_tick: Option<u64>,
}

/// How far (uu) the car may be from the scenario's start location and still count as placed.
/// The car moves at most a few tens of uu in the tick the state lands, and a spawn point is
/// thousands away.
const PLACED_WITHIN_UU: f32 = 100.0;

/// Frames to wait for the state to show before the tape starts anyway (about two seconds).
const PLACE_PATIENCE_FRAMES: u32 = 240;

/// Whether the car this bot drives is at the scenario's start location. A scenario with no start
/// location (or a packet without the car) counts as placed at once.
fn placed(scenario: &Scenario, index: u32, packet: &GamePacket) -> bool {
    let (Some(want), Some(car)) = (scenario.car.location, packet.players.get(index as usize))
    else {
        return true;
    };
    let at = car.physics.location;
    let d = ((at.x - want[0]).powi(2) + (at.y - want[1]).powi(2) + (at.z - want[2]).powi(2)).sqrt();
    d <= PLACED_WITHIN_UU
}

impl TapeBot {
    fn new(index: u32) -> Self {
        let path = std::env::var("RB_TAPE").expect("set RB_TAPE to the scenario JSON path");
        let text = std::fs::read_to_string(&path).expect("read the scenario file");
        let scenario = Scenario::from_json(&text).expect("parse the scenario");
        println!(
            "tape bot: '{}' ({} ticks)",
            scenario.name,
            scenario.total_ticks()
        );
        Self {
            index,
            scenario,
            last_frame: None,
            start_frame: None,
            state_frame: None,
            sent_tick: None,
        }
    }
}

impl TapeBot {
    /// The input to send for `tick`. The game sometimes reports two physics ticks in one packet,
    /// so a tick can pass with no packet; a one-tick press (a jump that starts a flip) that falls
    /// on such a tick would be lost, and the flip with it. Such a press is sent on the next packet
    /// instead, one or two ticks late, which is far closer than never.
    fn input_for(&self, tick: u64) -> Input {
        let input = self.scenario.input_at(tick);
        let Some(sent) = self.sent_tick else {
            return input;
        };
        if input.jump {
            return input;
        }
        (sent + 1..tick)
            .rev()
            .map(|skipped| self.scenario.input_at(skipped))
            .find(|skipped| skipped.jump)
            .unwrap_or(input)
    }
}

impl Agent for TapeBot {
    fn tick(&mut self, game_packet: &GamePacket, packet_queue: &mut Outbox) {
        // Only the first car plays the tape; any other stays neutral.
        if self.index != 0 {
            return;
        }
        let info = &game_packet.match_info;
        // Freeplay started by RLBot core reports `MatchPhase::Paused` even
        // while physics runs (observed 2026-10-06, core rc17), and a game
        // paused with Escape repeats one packet 240 times a second with the
        // same frame number. So the gate is the physics frame counter, not
        // the phase: act only when the frame advanced since the last packet.
        if matches!(
            info.match_phase,
            MatchPhase::Replay | MatchPhase::Ended | MatchPhase::GoalScored
        ) {
            return;
        }
        let frame = info.frame_num;
        let Some(last) = self.last_frame.replace(frame) else {
            return;
        };
        if frame == last {
            return;
        }
        let Some(state_frame) = self.state_frame else {
            println!(
                "tape bot: physics ticking at frame {frame} (phase {:?}), setting the start state",
                info.match_phase
            );
            self.state_frame = Some(frame);
            packet_queue.push(start_state(&self.scenario));
            // Nothing is pressed on the packet that sets the state.
            packet_queue.push(PlayerInput {
                player_index: self.index,
                controller_state: controller(Input::default()),
            });
            return;
        };
        // The state lands some ticks after it is sent (a game behind a bridge took about twenty),
        // so the tape starts at the first packet that shows the car placed, not at a fixed count
        // after sending. A car that never shows (no location, or the wait ran out) starts the
        // tape one frame after the state, as before.
        let start = match self.start_frame {
            Some(start) => start,
            None => {
                let waited = frame.wrapping_sub(state_frame);
                if !placed(&self.scenario, self.index, game_packet)
                    && waited <= PLACE_PATIENCE_FRAMES
                {
                    return;
                }
                println!("tape bot: car placed at frame {frame}, {waited} frames after the state");
                self.start_frame = Some(frame);
                frame
            }
        };
        // The packet that shows the placed car sends tape tick 0, indexed by physics frame so a
        // dropped packet does not shift the tape.
        let tick = u64::from(frame - start);
        let input = self.input_for(tick);
        self.sent_tick = Some(tick);
        packet_queue.push(PlayerInput {
            player_index: self.index,
            controller_state: controller(input),
        });
    }
}

fn main() {
    let Environment {
        server_addr,
        agent_id,
    } = Environment::from_env();
    let agent_id = agent_id.unwrap_or_else(|| "rusty_bullet/tape_bot".into());
    let mut connection = Connection::connect(&server_addr).expect("connect to RLBot core");
    let settings = ConnectionSettings {
        agent_id: agent_id.clone(),
        wants_ball_predictions: false,
        wants_comms: false,
        close_between_matches: true,
    };
    run_bots(&mut connection, settings, |init, _| {
        TapeBot::new(init.controllable.index)
    })
    .expect("run_bots crashed");
    println!("tape bot `{agent_id}` exited");
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn bot(json: &str) -> TapeBot {
        let scenario = Scenario::from_json(json).unwrap();
        TapeBot {
            index: 0,
            scenario,
            last_frame: None,
            start_frame: None,
            state_frame: None,
            sent_tick: None,
        }
    }

    const TAPE: &str = r#"{"name":"t","settle_ticks":0,"car":{"location":[0,0,17]},
        "steps":[{"ticks":2},{"ticks":1,"jump":true,"pitch":-1.0},{"ticks":3}]}"#;

    #[test]
    fn a_press_on_a_skipped_tick_is_sent_on_the_next_packet() {
        let mut b = bot(TAPE);
        assert!(!b.input_for(0).jump);
        b.sent_tick = Some(1);
        // Tick 2 (the jump) never arrived; the packet for tick 3 carries it.
        let late = b.input_for(3);
        assert!(late.jump && late.pitch == -1.0);
        // On time, the press is just the tick's own input.
        b.sent_tick = Some(1);
        assert!(b.input_for(2).jump);
        // Nothing skipped, nothing added.
        b.sent_tick = Some(2);
        assert!(!b.input_for(3).jump);
    }

    #[test]
    fn a_car_with_no_packet_entry_counts_as_placed() {
        let b = bot(TAPE);
        let packet = GamePacket {
            players: Vec::new(),
            boost_pads: Vec::new(),
            balls: Vec::new(),
            match_info: rb_rlbot_wire::MatchInfo {
                seconds_elapsed: 0.0,
                game_time_remaining: 0.0,
                is_overtime: false,
                is_unlimited_time: false,
                match_phase: MatchPhase::Active,
                world_gravity_z: -650.0,
                game_speed: 1.0,
                frame_num: 0,
            },
            teams: Vec::new(),
        };
        assert!(placed(&b.scenario, 0, &packet));
    }
}
