//! Attempts on the sample replays: a superset of the scoreboard shots, never fewer, and
//! the scoreboard version stays available from `extract`.

use replay_analyzer::{analyze::build_canonical, decode::rl_replay_adapter::RlReplayParser};
use replay_analyzer::{decode::ReplayParser, CanonicalMatch};
use replay_scoring::attempts::{attempts, xg_total, AttemptConfig};
use replay_scoring::{extract, Episode, ScoreConfig, XgModel};

fn canonical(name: &str) -> CanonicalMatch {
    let path = format!(
        "{}/../../rleval/assets/replays/{name}.replay",
        env!("CARGO_MANIFEST_DIR")
    );
    let data = std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    build_canonical(&RlReplayParser::new().parse(&data).expect("decode"), name)
}

fn shot_times(eps: &[Episode]) -> Vec<f32> {
    eps.iter()
        .filter(|e| matches!(e, Episode::Shot { .. }))
        .map(Episode::t)
        .collect()
}

#[test]
fn attempts_keep_every_scoreboard_shot_and_add_more() {
    let (cfg, xg, a) = (
        ScoreConfig::default(),
        XgModel::default(),
        AttemptConfig::default(),
    );
    for name in ["42f2", "419a"] {
        let m = canonical(name);
        let board = extract(&m, &cfg);
        let att = attempts(&m, &cfg, &xg, &a);
        let (b, t) = (shot_times(&board), shot_times(&att));
        assert!(
            b.iter().all(|x| t.contains(x)),
            "{name}: a scoreboard shot was lost"
        );
        assert!(
            t.len() > b.len(),
            "{name}: no extra attempts ({} vs {})",
            t.len(),
            b.len()
        );
        assert!(xg_total(&att) > xg_total(&board), "{name}: xG did not grow");
        println!(
            "{name}: shots {} attempts {} xg {:.2} -> {:.2}",
            b.len(),
            t.len(),
            xg_total(&board),
            xg_total(&att)
        );
    }
}

#[test]
fn a_stricter_config_never_has_more_attempts() {
    let (cfg, xg) = (ScoreConfig::default(), XgModel::default());
    let m = canonical("42f2");
    let strict = AttemptConfig {
        min_speed: 2500.0,
        ..AttemptConfig::default()
    };
    let n = |a: &AttemptConfig| attempts(&m, &cfg, &xg, a).len();
    assert!(n(&strict) <= n(&AttemptConfig::default()));
}
