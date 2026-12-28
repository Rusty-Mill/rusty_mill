//! What a match file means for the simulated core: cars, bots to start, and what is refused.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use rb_rlbot_core::{MatchPlan, PlanError};
use rb_rlbot_match::{parse_bot, parse_match, ConfigError};

fn bot(id: &str, extra: &str) -> String {
    format!("[settings]\nname = \"n\"\nagent_id = \"{id}\"\nrun_command = \"x\"\n{extra}")
}

fn plan(match_toml: &str, bot_toml: impl Fn(&str) -> String) -> Result<MatchPlan, PlanError> {
    let config = parse_match(match_toml, Path::new("")).unwrap();
    MatchPlan::from_config(&config, |path: &Path| -> Result<_, ConfigError> {
        parse_bot(&bot_toml(&path.to_string_lossy()), Path::new(""))
    })
}

const TWO: &str = "[[cars]]\nteam = \"blue\"\ntype = \"rlbot\"\nconfig_file = \"a\"\n\
                   [[cars]]\nteam = \"orange\"\ntype = \"rlbot\"\nconfig_file = \"b\"\n";

#[test]
fn cars_become_players_in_file_order_and_each_bot_is_started_once() {
    let p = plan(TWO, |f| bot(&format!("t/{f}"), "")).unwrap();
    assert_eq!(p.players, [("t/a".into(), 0), ("t/b".into(), 1)]);
    assert_eq!(p.bots.len(), 2);
    assert!(p.auto_start);
}

#[test]
fn a_hivemind_on_two_cars_is_started_once() {
    let p = plan(TWO, |_| bot("t/hive", "hivemind = true\n")).unwrap();
    assert_eq!(p.players, [("t/hive".into(), 0), ("t/hive".into(), 1)]);
    assert_eq!(p.bots.len(), 1);
}

#[test]
fn one_agent_id_on_two_cars_without_a_hivemind_is_refused() {
    let e = plan(TWO, |_| bot("t/same", "")).unwrap_err();
    assert!(e.to_string().contains("not a hivemind"), "{e}");
}

#[test]
fn a_hivemind_id_shared_by_different_bot_files_is_refused() {
    let e = plan(TWO, |f| {
        bot(
            "t/hive",
            &format!("hivemind = true\nloadout_file = \"{f}\"\n"),
        )
    })
    .unwrap_err();
    assert!(
        e.to_string().contains("different bot configurations"),
        "{e}"
    );
}

#[test]
fn cars_the_simulated_core_cannot_play_and_scripts_are_refused_by_name() {
    let human = "[[cars]]\nteam = 0\ntype = \"human\"\n";
    let e = plan(human, |_| bot("t/a", "")).unwrap_err();
    assert!(e.to_string().contains("car 0"), "{e}");
    let script = format!("{TWO}[[scripts]]\nconfig_file = \"s.toml\"\n");
    let e = plan(&script, |f| bot(f, "")).unwrap_err();
    assert!(e.to_string().contains("s.toml"), "{e}");
}

#[test]
fn auto_start_agents_false_is_carried_so_nothing_is_launched() {
    let off = format!("[rlbot]\nauto_start_agents = false\n{TWO}");
    assert!(!plan(&off, |f| bot(f, "")).unwrap().auto_start);
}
