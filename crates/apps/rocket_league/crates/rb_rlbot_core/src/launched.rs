//! Core starting its own bots from a `match.toml` (RLBOT-PORT.md section 6, step 4): the match
//! file says which bots play, [`rb_rlbot_launch`] starts them with `RLBOT_SERVER_PORT` and
//! `RLBOT_AGENT_ID` set as RLBot core sets them, and core stops them when it ends or one dies.
//!
//! [`MatchPlan`] is the pure half (config in, players and bots out); [`run_launched`] is the
//! process half.

use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use rb_rlbot_launch::{LaunchError, Launcher};
use rb_rlbot_match::{load_bot, load_match, BotConfig, CarKind, ConfigError, MatchConfig, Team};

use crate::{Core, Event, MatchBackend, RunEnd};

/// How long a stopped bot has to leave after the polite signal before it is killed.
const GRACE: Duration = Duration::from_secs(3);
/// How often the watcher looks at the bots.
const WATCH: Duration = Duration::from_millis(20);

/// Why a match file cannot be played by the simulated core.
#[derive(Debug)]
pub enum PlanError {
    /// The match file or a bot file could not be read or is not valid.
    Config(ConfigError),
    /// The file asks for something the simulated core does not play.
    Unsupported(String),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::Config(e) => write!(f, "{e}"),
            PlanError::Unsupported(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for PlanError {}

impl From<ConfigError> for PlanError {
    fn from(e: ConfigError) -> PlanError {
        PlanError::Config(e)
    }
}

/// What a match file means for the simulated core: the cars as `(agent_id, team)` in file order,
/// and the bots to start (one per agent id, so a hivemind is started once).
#[derive(Debug, Clone, PartialEq)]
pub struct MatchPlan {
    pub players: Vec<(String, u32)>,
    pub bots: Vec<BotConfig>,
    /// `auto_start_agents` of the file: when false nothing is launched and the user starts the bots.
    pub auto_start: bool,
}

impl MatchPlan {
    /// Reads `path` and the bot files it names.
    pub fn load(path: &Path) -> Result<MatchPlan, PlanError> {
        let config = load_match(path)?;
        MatchPlan::from_config(&config, load_bot)
    }

    /// The plan for `config`, reading each bot file through `read_bot`.
    pub fn from_config(
        config: &MatchConfig,
        mut read_bot: impl FnMut(&Path) -> Result<BotConfig, ConfigError>,
    ) -> Result<MatchPlan, PlanError> {
        if let Some(script) = config.scripts.first() {
            return Err(PlanError::Unsupported(format!(
                "scripts are not started by the simulated core yet ({})",
                script.config_file.display()
            )));
        }
        let mut players = Vec::new();
        let mut bots: Vec<BotConfig> = Vec::new();
        for (index, car) in config.cars().iter().enumerate() {
            let CarKind::Bot { config_file } = &car.kind else {
                return Err(PlanError::Unsupported(format!(
                    "car {index}: only RLBot bots can play in the simulated core"
                )));
            };
            let bot = read_bot(config_file)?;
            let team = match car.team {
                Team::Blue => 0,
                Team::Orange => 1,
            };
            match bots.iter().find(|b| b.agent_id == bot.agent_id) {
                Some(known) if !known.hivemind => {
                    return Err(PlanError::Unsupported(format!(
                        "car {index}: agent id `{}` is used by two cars but the bot is not a hivemind",
                        bot.agent_id
                    )));
                }
                Some(known) if *known != bot => {
                    return Err(PlanError::Unsupported(format!(
                        "car {index}: agent id `{}` is shared by two different bot configurations",
                        bot.agent_id
                    )));
                }
                Some(_) => {}
                None => bots.push(bot.clone()),
            }
            players.push((bot.agent_id, team));
        }
        Ok(MatchPlan {
            players,
            bots,
            auto_start: config.auto_start_agents,
        })
    }
}

/// Why [`run_launched`] ended without a clean run.
#[derive(Debug)]
pub enum RunError {
    /// The core's own socket work failed. `teardown` is set when the launcher's best-effort
    /// teardown of the bots reported a problem.
    Io {
        error: io::Error,
        teardown: Option<LaunchError>,
    },
    /// A bot could not be started. `teardown` is set when the best-effort teardown of the ones
    /// already started reported a problem.
    Start {
        error: LaunchError,
        teardown: Option<LaunchError>,
    },
    /// A bot ended badly while the match was on; core asked the rest to stop. `teardown` is set
    /// when the best-effort teardown of the others reported a problem.
    BotDied {
        died: LaunchError,
        teardown: Option<LaunchError>,
    },
    /// The best-effort teardown after the match ended reported a problem.
    Teardown(LaunchError),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Io { error, teardown } => {
                write!(f, "{error}")?;
                match teardown {
                    Some(t) => write!(f, "; teardown of the bots reported a problem: {t}"),
                    None => Ok(()),
                }
            }
            RunError::Start { error, teardown } => {
                write!(f, "{error}; ")?;
                match teardown {
                    Some(t) => write!(
                        f,
                        "teardown of the bots already started reported a problem: {t}"
                    ),
                    None => write!(f, "the bots already started were asked to stop"),
                }
            }
            RunError::BotDied { died, teardown } => {
                write!(f, "{died} during the match; the match was stopped")?;
                match teardown {
                    Some(t) => write!(
                        f,
                        ", but teardown of the other bots reported a problem: {t}"
                    ),
                    None => write!(f, " and the other bots were asked to stop"),
                }
            }
            RunError::Teardown(e) => write!(f, "teardown after the match reported a problem: {e}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Sets the flag when dropped, so the watcher also ends when the core unwinds.
struct SetOnDrop<'a>(&'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Starts `plan.bots` against `core`'s port, runs the match, and asks the bots to stop however it
/// ends.
///
/// The bots are started once core is listening, so a bot that connects early waits in the
/// backlog. A bot that ends with a failure while the match runs stops it (sets `stop`) and is
/// the error; a bot that exits cleanly is not (bots exit when core tells them to disconnect, and
/// a bot that quits early only leaves core waiting, as a real core would). Afterwards the
/// launcher's teardown signals every process group it still owns (polite, then forced) and
/// waits a bounded time. That is best effort, not a guarantee: groups are tracked by numeric
/// process-group id, which can be reused, the Linux `/proc` scan can miss a member, and
/// Windows is unverified (`rb_rlbot_launch` README, "Limits", D1268). An `Ok` therefore does
/// not prove every descendant is gone, and an error says what the launcher reported. A panic
/// in `on_event` or the backend unwinds out of here, and dropping the launcher makes the same
/// best-effort attempt.
pub fn run_launched<B: MatchBackend>(
    core: &mut Core<B>,
    plan: &MatchPlan,
    stop: &AtomicBool,
    mut on_event: impl FnMut(Event),
) -> Result<RunEnd, RunError> {
    let port = core
        .local_addr()
        .map_err(|error| RunError::Io {
            error,
            teardown: None,
        })?
        .port();
    let mut launcher = Launcher::new(port);
    let mut unlaunched = BTreeSet::new();
    if plan.auto_start {
        for bot in &plan.bots {
            match launcher.start_bot(bot) {
                Ok(true) => {}
                Ok(false) => {
                    unlaunched.insert(bot.agent_id.clone());
                }
                Err(error) => {
                    let teardown = launcher.shutdown(GRACE).err();
                    return Err(RunError::Start { error, teardown });
                }
            }
        }
    } else {
        unlaunched.extend(plan.bots.iter().map(|b| b.agent_id.clone()));
    }
    for id in &unlaunched {
        eprintln!("rb_rlbot_core: `{id}` is not started by core; start it yourself with RLBOT_SERVER_PORT={port}");
    }

    let finished = AtomicBool::new(false);
    let died: Mutex<Option<LaunchError>> = Mutex::new(None);
    let ran = thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            while !finished.load(Ordering::Relaxed) {
                for exit in launcher.poll() {
                    if exit.code == Some(0) {
                        continue;
                    }
                    if let Err(e) = exit.into_result() {
                        if let Ok(mut slot) = died.lock() {
                            slot.get_or_insert(e);
                        }
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                thread::sleep(WATCH);
            }
        });
        let ran = {
            let _finished = SetOnDrop(&finished);
            core.run(stop, &mut on_event)
        };
        // The watcher only polls; a panic in it would be a bug in the launcher, not a result.
        let _ = watcher.join();
        ran
    });
    let torn_down = launcher.shutdown(GRACE);
    let death = died.into_inner().ok().flatten();
    match (ran, death, torn_down) {
        (_, Some(died), torn) => Err(RunError::BotDied {
            died,
            teardown: torn.err(),
        }),
        (Err(error), None, torn) => Err(RunError::Io {
            error,
            teardown: torn.err(),
        }),
        (Ok(_), None, Err(e)) => Err(RunError::Teardown(e)),
        (Ok(end), None, Ok(_)) => Ok(end),
    }
}
