#![allow(clippy::unwrap_used, clippy::panic)]
use rb_rlbot_match::*;
use std::path::{Path, PathBuf};

const MIN: &str = include_str!("fixtures/minimal.match.toml");
const FULL: &str = include_str!("fixtures/full.match.toml");
const BOT: &str = "[settings]\nname = \"B\"\nagent_id = \"a/b\"\n";

fn base() -> &'static Path {
    Path::new("/m")
}
fn m(src: &str) -> Result<MatchConfig, ConfigError> {
    parse_match(src, base())
}
fn msg(src: &str) -> String {
    m(src).unwrap_err().to_string()
}

#[test]
fn minimal_match_two_bots() {
    let c = m(MIN).unwrap();
    assert_eq!(c.cars().len(), 2);
    assert_eq!(c.cars()[0].team, Team::Blue);
    assert_eq!(c.cars()[1].team, Team::Orange);
    assert_eq!(
        c.cars()[0].kind,
        CarKind::Bot {
            config_file: PathBuf::from("/m/bots/a.bot.toml")
        }
    );
    assert_eq!(c.launcher, Launcher::Steam);
    assert_eq!(c.game_mode, GameMode::Soccer);
    assert!(c.enable_state_setting && c.wait_for_agents && !c.enable_rendering);
    assert!(c.mutators.is_empty() && c.scripts.is_empty());
}

#[test]
fn full_match() {
    let c = m(FULL).unwrap();
    assert_eq!(c.launcher, Launcher::Epic);
    assert_eq!(c.game_mode, GameMode::Hoops);
    assert_eq!(c.game_map_upk.as_deref(), Some("HoopsStadium_P"));
    assert_eq!(
        c.existing_match_behavior,
        ExistingMatchBehavior::ContinueAndSpawn
    );
    assert!(
        c.skip_replays && c.start_without_countdown && c.enable_rendering && c.auto_save_replay
    );
    assert!(!c.enable_state_setting && !c.wait_for_agents);
    assert_eq!(c.mutators["gravity"], "Low");
    assert_eq!(c.cars().len(), 3);
    assert_eq!(c.cars()[0].name.as_deref(), Some("Alpha"));
    assert_eq!(c.cars()[1].kind, CarKind::Psyonix { skill: Skill::Pro });
    assert_eq!(c.cars()[2].kind, CarKind::Human);
    assert_eq!(
        c.scripts[0].config_file,
        PathBuf::from("/m/scripts/s.script.toml")
    );
}

#[test]
fn match_failures_name_the_problem() {
    assert!(msg("[match]\n").contains("cars"), "no cars");
    assert!(msg("[[cars]]\nteam = 0\ntype = \"rlbot\"\n").contains("config_file"));
    assert!(msg("[[cars]]\ntype = \"rlbot\"\nconfig_file = \"a\"\n").contains("team"));
    assert!(msg("[[cars]]\nteam = 2\ntype = \"human\"\n").contains("team"));
    assert!(msg("[[cars]]\nteam = \"green\"\ntype = \"human\"\n").contains("green"));
    assert!(msg("[[cars]]\nteam = 0\ntype = \"robot\"\n").contains("robot"));
    assert!(msg("[[cars]]\nteam = 0\ntype = 3\n").contains("type"));
    assert!(
        msg("[[cars]]\nteam = 0\ntype = \"rlbot\"\nconfig_file = \"\"\n").contains("config_file")
    );
    assert!(
        msg("[match]\ngame_mode = \"Chess\"\n[[cars]]\nteam = 0\ntype = \"human\"\n")
            .contains("Chess")
    );
    assert!(
        msg("[rlbot]\nlauncher = \"gog\"\n[[cars]]\nteam = 0\ntype = \"human\"\n").contains("gog")
    );
}

#[test]
fn syntax_errors_carry_line_numbers() {
    let e = m("[[cars]]\nteam 0\n").unwrap_err();
    assert!(matches!(e, ConfigError::Syntax { line: 2, .. }), "{e}");
    assert!(matches!(
        m("[a]\n[a]\n").unwrap_err(),
        ConfigError::Syntax { line: 2, .. }
    ));
    assert!(matches!(
        m("x = 1\nx = 2\n").unwrap_err(),
        ConfigError::Syntax { line: 2, .. }
    ));
    assert!(matches!(
        m("x = \"open\n").unwrap_err(),
        ConfigError::Syntax { line: 1, .. }
    ));
    assert!(matches!(
        m("x = {a = 1}\n").unwrap_err(),
        ConfigError::Syntax { line: 1, .. }
    ));
}

#[test]
fn reader_handles_comments_escapes_and_literals() {
    let b = parse_bot(
        "[settings] # trailing\nname = \"a # b\\\"q\\\\\" # c\nagent_id = 'lit\\eral'\nhivemind = true\n\
         [details]\ntags = [ \"1v1\", 'goalie', ]\n",
        base(),
    )
    .unwrap();
    assert_eq!(b.name, "a # b\"q\\");
    assert_eq!(b.agent_id, "lit\\eral");
    assert!(b.hivemind);
    assert_eq!(b.details.tags, ["1v1", "goalie"]);
}

#[test]
fn minimal_bot_defaults() {
    let b = parse_bot(BOT, base()).unwrap();
    assert_eq!((b.name.as_str(), b.agent_id.as_str()), ("B", "a/b"));
    assert_eq!(b.root_dir, PathBuf::from("/m"));
    assert!(!b.hivemind && b.run_command.is_none() && b.environment.is_empty());
}

#[test]
fn full_bot_resolves_paths_from_the_file() {
    let b = parse_bot(
        "[settings]\nname=\"B\"\nagent_id=\"a/b\"\nroot_dir=\"../root\"\nrun_command=\"go.exe\"\n\
         run_command_linux=\"./go\"\nloadout_file=\"l.toml\"\n[settings.environment]\nK=\"v\"\n",
        base(),
    )
    .unwrap();
    assert_eq!(b.root_dir, PathBuf::from("/m/../root"));
    assert_eq!(b.loadout_file, Some(PathBuf::from("/m/l.toml")));
    assert_eq!(b.run_command_linux.as_deref(), Some("./go"));
    assert_eq!(b.environment["K"], "v");
}

#[test]
fn bot_failures() {
    let e = |s| parse_bot(s, base()).unwrap_err().to_string();
    assert!(e("[details]\n").contains("settings"));
    assert!(e("[settings]\nagent_id=\"a\"\n").contains("name"));
    assert!(e("[settings]\nname=\"a\"\n").contains("agent_id"));
    assert!(e("[settings]\nname=\"a\"\nagent_id=\"a\"\nhivemind=\"yes\"\n").contains("hivemind"));
    assert!(
        e("[settings]\nname=\"a\"\nagent_id=\"a\"\n[settings.environment]\nK=1\n").contains("K")
    );
}

#[test]
fn repo_bot_files_parse() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let chaser = load_bot(&root.join("../rb_rlbot_bridge/chaser.bot.toml")).unwrap();
    assert_eq!(chaser.agent_id, "rusty_bullet/chaser_bot");
    let tape = load_bot(&root.join("../../rusty_bullet/tools/rb_tape_bot/bot.toml")).unwrap();
    assert_eq!(tape.environment["RB_TAPE"], "scenarios/prompt_dodge.json");
    for f in std::fs::read_dir(root.join("../../rusty_bullet/tools/rb_tape_bot/bots")).unwrap() {
        let p = f.unwrap().path();
        load_bot(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

#[test]
fn load_reports_io_errors_with_the_path() {
    let e = load_match(Path::new("/nonexistent/match.toml")).unwrap_err();
    assert!(
        matches!(e, ConfigError::Io { .. }) && e.to_string().contains("/nonexistent/match.toml")
    );
}

#[test]
fn load_match_uses_the_files_folder() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/minimal.match.toml");
    let c = load_match(&p).unwrap();
    assert!(
        matches!(&c.cars()[0].kind, CarKind::Bot { config_file } if config_file.ends_with("fixtures/bots/a.bot.toml"))
    );
}

#[test]
fn fails_closed_on_wrong_container_kinds() {
    let car = "[[cars]]\nteam = 0\ntype = \"human\"\n";
    assert!(msg(&format!("[[match]]\nenable_state_setting = false\n{car}")).contains("[match]"));
    assert!(msg("[cars]\nteam = 0\ntype = \"human\"\n").contains("[[cars]]"));
    assert!(parse_bot("[[settings]]\nname = \"a\"\nagent_id = \"a\"\n", base()).is_err());
}

#[test]
fn rejects_conflicting_definitions() {
    let car = "[[cars]]\nteam = 0\ntype = \"human\"\n";
    assert!(matches!(
        m(&format!("[cars]\n{car}")).unwrap_err(),
        ConfigError::Syntax { line: 2, .. }
    ));
    assert!(matches!(
        m(&format!("match = false\n[match]\n{car}")).unwrap_err(),
        ConfigError::Syntax { line: 2, .. }
    ));
    assert!(matches!(
        m("[a.b]\n[a]\nb = 1\n").unwrap_err(),
        ConfigError::Syntax { line: 3, .. }
    ));
}

#[test]
fn numbers_follow_the_toml_grammar() {
    let team = |v: &str| msg(&format!("[[cars]]\nteam = {v}\ntype = \"human\"\n"));
    for bad in [
        "_0_", "01", "0_", "+", "1__0", "inf", "nan", "1.", ".5", "0x1",
    ] {
        assert!(team(bad).starts_with("line 2"), "{bad}: {}", team(bad));
    }
    let ok = m("[[cars]]\nteam = +1\ntype = \"human\"\n[[cars]]\nteam = 0\ntype = \"human\"\nx = 1_0.5e1_0\n");
    assert!(ok.is_ok(), "{ok:?}");
}
