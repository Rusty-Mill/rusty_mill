use crate::error::ConfigError;
use crate::toml::{self, Doc, Fields, Table, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Team {
    Blue,
    Orange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skill {
    Beginner,
    Rookie,
    Pro,
    Allstar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launcher {
    Steam,
    Epic,
    Custom,
    NoLaunch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Soccer,
    Hoops,
    Dropshot,
    Hockey,
    Rumble,
    Heatseeker,
    Gridiron,
    Knockout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExistingMatchBehavior {
    Restart,
    RestartIfDifferent,
    ContinueAndSpawn,
}

/// What drives a car. A bot always has its `bot.toml`; the others never do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CarKind {
    Bot { config_file: PathBuf },
    Human,
    Psyonix { skill: Skill },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Car {
    pub team: Team,
    pub kind: CarKind,
    /// Overrides the bot's own name.
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub config_file: PathBuf,
}

/// A parsed `match.toml`: at least one car, config paths resolved against the file's folder.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchConfig {
    pub launcher: Launcher,
    pub auto_start_agents: bool,
    pub wait_for_agents: bool,
    pub game_mode: GameMode,
    pub game_map_upk: Option<String>,
    pub skip_replays: bool,
    pub start_without_countdown: bool,
    pub existing_match_behavior: ExistingMatchBehavior,
    pub enable_rendering: bool,
    pub enable_state_setting: bool,
    pub auto_save_replay: bool,
    pub freeplay: bool,
    /// `[mutators]` as written (name to value); typed per mutator when a consumer needs one.
    pub mutators: BTreeMap<String, String>,
    cars: Vec<Car>,
    pub scripts: Vec<Script>,
}

impl MatchConfig {
    /// The cars in file order; never empty.
    pub fn cars(&self) -> &[Car] {
        &self.cars
    }
}

/// Parse `src`, resolving relative paths against `base` (the folder holding the file).
pub fn parse_match(src: &str, base: &Path) -> Result<MatchConfig, ConfigError> {
    let doc = toml::parse(src)?;
    doc.expect_kinds(&["rlbot", "match", "mutators"], &["cars", "scripts"])?;
    let rl = fields(&doc, "rlbot");
    let m = fields(&doc, "match");
    let cars = doc
        .arrays
        .get("cars")
        .map(Vec::as_slice)
        .unwrap_or_default();
    let cars = cars
        .iter()
        .map(|t| car(t, base))
        .collect::<Result<Vec<_>, _>>()?;
    if cars.is_empty() {
        return Err(ConfigError::Missing {
            section: "cars".into(),
            key: "[[cars]]",
        });
    }
    let scripts = doc
        .arrays
        .get("scripts")
        .map(Vec::as_slice)
        .unwrap_or_default();
    Ok(MatchConfig {
        launcher: choice(
            &rl,
            "launcher",
            Launcher::Steam,
            &[
                ("steam", Launcher::Steam),
                ("epic", Launcher::Epic),
                ("custom", Launcher::Custom),
                ("nolaunch", Launcher::NoLaunch),
            ],
        )?,
        auto_start_agents: rl.bool("auto_start_agents", true)?,
        wait_for_agents: rl.bool("wait_for_agents", true)?,
        game_mode: choice(
            &m,
            "game_mode",
            GameMode::Soccer,
            &[
                ("soccer", GameMode::Soccer),
                ("soccar", GameMode::Soccer),
                ("hoops", GameMode::Hoops),
                ("dropshot", GameMode::Dropshot),
                ("hockey", GameMode::Hockey),
                ("rumble", GameMode::Rumble),
                ("heatseeker", GameMode::Heatseeker),
                ("gridiron", GameMode::Gridiron),
                ("knockout", GameMode::Knockout),
            ],
        )?,
        game_map_upk: m.str("game_map_upk")?.map(String::from),
        skip_replays: m.bool("skip_replays", false)?,
        start_without_countdown: m.bool("start_without_countdown", false)?,
        existing_match_behavior: choice(
            &m,
            "existing_match_behavior",
            ExistingMatchBehavior::Restart,
            &[
                ("restart", ExistingMatchBehavior::Restart),
                (
                    "restartifdifferent",
                    ExistingMatchBehavior::RestartIfDifferent,
                ),
                ("continueandspawn", ExistingMatchBehavior::ContinueAndSpawn),
            ],
        )?,
        enable_rendering: m.bool("enable_rendering", false)?,
        enable_state_setting: m.bool("enable_state_setting", true)?,
        auto_save_replay: m.bool("auto_save_replay", false)?,
        freeplay: m.bool("freeplay", false)?,
        mutators: mutators(&doc)?,
        cars,
        scripts: scripts
            .iter()
            .map(|t| script(t, base))
            .collect::<Result<_, _>>()?,
    })
}

static EMPTY: Table = Table::new();

fn fields<'a>(doc: &'a Doc, name: &str) -> Fields<'a> {
    Fields {
        section: name.into(),
        table: doc.tables.get(name).unwrap_or(&EMPTY),
    }
}

/// Case-insensitive enum lookup that ignores `_` and `-`, so `Continue_And_Spawn` works.
fn choice<T: Copy>(
    f: &Fields,
    key: &'static str,
    default: T,
    names: &[(&str, T)],
) -> Result<T, ConfigError> {
    let Some(raw) = f.str(key)? else {
        return Ok(default);
    };
    let norm: String = raw
        .chars()
        .filter(|c| !matches!(c, '_' | '-'))
        .collect::<String>()
        .to_lowercase();
    names
        .iter()
        .find(|(n, _)| *n == norm)
        .map(|&(_, v)| v)
        .ok_or_else(|| f.bad(key, format!("unknown value `{raw}`")))
}

fn mutators(doc: &Doc) -> Result<BTreeMap<String, String>, ConfigError> {
    let Some(t) = doc.tables.get("mutators") else {
        return Ok(BTreeMap::new());
    };
    t.iter()
        .map(|(k, v)| match v {
            Value::Str(s) => Ok((k.clone(), s.clone())),
            _ => Err(ConfigError::Invalid {
                section: "mutators".into(),
                key: "mutators",
                msg: format!("`{k}` must be a string"),
            }),
        })
        .collect()
}

fn car(t: &Table, base: &Path) -> Result<Car, ConfigError> {
    let f = Fields {
        section: "cars".into(),
        table: t,
    };
    let team = match f.get("team") {
        None => return Err(f.missing("team")),
        Some(Value::Int(0)) => Team::Blue,
        Some(Value::Int(1)) => Team::Orange,
        Some(Value::Int(n)) => return Err(f.bad("team", format!("team {n} is not 0 or 1"))),
        Some(Value::Str(s)) if s.eq_ignore_ascii_case("blue") => Team::Blue,
        Some(Value::Str(s)) if s.eq_ignore_ascii_case("orange") => Team::Orange,
        Some(Value::Str(s)) => return Err(f.bad("team", format!("unknown team `{s}`"))),
        Some(_) => return Err(f.bad("team", "expected 0, 1, \"blue\" or \"orange\"".into())),
    };
    let kind = match f.req_str("type")?.to_lowercase().as_str() {
        "rlbot" => CarKind::Bot {
            config_file: base.join(f.req_str("config_file")?),
        },
        "human" => CarKind::Human,
        "psyonix" => CarKind::Psyonix {
            skill: choice(
                &f,
                "skill",
                Skill::Allstar,
                &[
                    ("beginner", Skill::Beginner),
                    ("rookie", Skill::Rookie),
                    ("pro", Skill::Pro),
                    ("allstar", Skill::Allstar),
                ],
            )?,
        },
        other => return Err(f.bad("type", format!("unknown car type `{other}`"))),
    };
    Ok(Car {
        team,
        kind,
        name: f.str("name")?.map(String::from),
    })
}

fn script(t: &Table, base: &Path) -> Result<Script, ConfigError> {
    let f = Fields {
        section: "scripts".into(),
        table: t,
    };
    Ok(Script {
        config_file: base.join(f.req_str("config_file")?),
    })
}
