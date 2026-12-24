//! P3 differential: the production `rl_replay` adapter and the `boxcars` oracle
//! must build the same neutral `DecodedReplay` for every committed sample, apart
//! from the decoder's own identity string.
#![allow(clippy::panic)]

#[path = "support/boxcars_adapter.rs"]
mod boxcars_adapter;

use boxcars_adapter::BoxcarsParser;
use replay_analyzer::decode::rl_replay_adapter::RlReplayParser;
use replay_analyzer::decode::ReplayParser;
use std::path::PathBuf;

const SAMPLES: &[&str] = &[
    "../../rleval/assets/replays/42f2.replay",
    "../../rleval/assets/replays/419a.replay",
    "../rb_replay_ingest/fixtures/subtr-actor-sample.replay",
];

#[test]
fn rl_replay_adapter_equals_boxcars_oracle() {
    for sample in SAMPLES {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(sample);
        compare(&path);
    }
}

/// Game-machine corpus run: `RL_CORPUS_DIR=<dir> cargo test --release -p
/// replay-analyzer --test differential_boxcars -- corpus --nocapture`. A no-op
/// when the variable is unset (real replays never enter the repo).
#[test]
fn corpus_equals_boxcars_oracle() {
    let Some(dir) = std::env::var_os("RL_CORPUS_DIR") else {
        return;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read corpus dir: {e}"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "replay"))
        .collect();
    files.sort();
    for (i, path) in files.iter().enumerate() {
        compare(path);
        println!("ok {}/{} {}", i + 1, files.len(), path.display());
    }
    println!("corpus clean: {} replays", files.len());
}

fn compare(path: &std::path::Path) {
    let sample = path.display().to_string();
    let sample = sample.as_str();
    {
        let data = std::fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let ours = RlReplayParser::new()
            .parse(&data)
            .unwrap_or_else(|e| panic!("{sample}: rl_replay: {e}"));
        let mut theirs = BoxcarsParser::new()
            .parse(&data)
            .unwrap_or_else(|e| panic!("{sample}: boxcars: {e}"));
        theirs.meta.parser_version = ours.meta.parser_version.clone();
        assert_eq!(ours.meta, theirs.meta, "{sample}: meta");
        assert_eq!(ours.frames.len(), theirs.frames.len(), "{sample}: frames");
        for (i, (a, b)) in ours.frames.iter().zip(&theirs.frames).enumerate() {
            assert_eq!(a, b, "{sample}: frame {i}");
        }
    }
}
