//! A runnable RLBot v5 bot that plays `rb_env`'s scripted chaser: connects to core, takes every
//! car it is given, and drives each at the ball. Started by RLBot core from `chaser.bot.toml`
//! (core sets `RLBOT_SERVER_PORT` and `RLBOT_AGENT_ID`; `RLBOT_SERVER_ADDR` overrides the host and port), or by hand for a
//! match somebody else started.
//!
//! Usage: `rb_chaser_bot` (no arguments). `RB_CHASER_STATUS_SECS` sets the seconds between status
//! lines (default 10, `0` for none); a line also prints at once when no packet has come for 2 s.

use std::error::Error;

use rb_rlbot_bridge::{chaser, interval_from, spawn_reporter, PolicyBot, Status, Watched};
use rb_rlbot_client::{run_bots, Connection, Environment};
use rb_rlbot_wire::ConnectionSettings;

const DEFAULT_AGENT_ID: &str = "rusty_bullet/chaser_bot";

fn main() -> Result<(), Box<dyn Error>> {
    let Environment {
        server_addr,
        agent_id,
    } = Environment::from_env();
    let agent_id = agent_id.unwrap_or_else(|| DEFAULT_AGENT_ID.into());
    let interval = interval_from(std::env::var("RB_CHASER_STATUS_SECS").ok().as_deref())?;
    let mut connection = Connection::connect(&server_addr)?;
    let settings = ConnectionSettings {
        agent_id: agent_id.clone(),
        wants_ball_predictions: false,
        wants_comms: false,
        close_between_matches: true,
    };
    let status = Status::new();
    if let Some(interval) = interval {
        spawn_reporter(status.clone(), interval);
    }
    run_bots(&mut connection, settings, |init, _| {
        println!(
            "chaser bot `{agent_id}`: car {} on team {}",
            init.controllable.index, init.team
        );
        let mut policy = chaser(init.team as usize);
        let recorder = status.clone();
        let policy = move |frame: &_, car| {
            let input = policy(frame, car);
            recorder.record_action(&input);
            input
        };
        Watched::new(
            PolicyBot::new(policy, init.controllable.index),
            status.clone(),
        )
    })?;
    println!("chaser bot `{agent_id}` exited");
    Ok(())
}
