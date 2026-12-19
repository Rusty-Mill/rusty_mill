//! Differential test against `boxcars` (dev-dependency oracle, never shipped):
//! for every committed sample, the content tables and every network frame
//! (new, updated and deleted actors, attribute by attribute) must equal what
//! boxcars decodes (P2's acceptance check in `rleval/docs/replay-parser-scope.md`).
//!
//! The model types mirror boxcars' names and field order on purpose, so the
//! comparison is of their `Debug` text: any difference in a value, a variant
//! or the order of updates fails with the first differing frame.
#![allow(clippy::panic)]

use std::path::PathBuf;

use boxcars::ParserBuilder;

const SAMPLES: &[&str] = &[
    "../../rleval/assets/replays/42f2.replay",
    "../../rleval/assets/replays/419a.replay",
    "../rb_replay_ingest/fixtures/subtr-actor-sample.replay",
];

fn read(sample: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(sample);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn every_sample_decodes_every_frame_like_boxcars() {
    for sample in SAMPLES {
        let data = read(sample);
        let replay = rl_replay::parse(&data).unwrap_or_else(|e| panic!("{sample}: {e}"));
        let ours = replay
            .decode()
            .unwrap_or_else(|e| panic!("{sample}: decode: {e}"));
        let oracle = ParserBuilder::new(&data)
            .always_check_crc()
            .must_parse_network_data()
            .parse()
            .unwrap_or_else(|e| panic!("{sample}: boxcars: {e}"));
        let theirs = oracle
            .network_frames
            .as_ref()
            .unwrap_or_else(|| panic!("{sample}: boxcars decoded no network frames"))
            .frames
            .as_slice();

        let t = &ours.tables;
        assert_eq!(t.levels, oracle.levels, "{sample} levels");
        assert_eq!(t.packages, oracle.packages, "{sample} packages");
        assert_eq!(t.objects, oracle.objects, "{sample} objects");
        assert_eq!(t.names, oracle.names, "{sample} names");
        for (what, a, b) in [
            ("keyframes", dbg(&t.keyframes), dbg(&oracle.keyframes)),
            ("debug_info", dbg(&t.debug_info), dbg(&oracle.debug_info)),
            ("tick_marks", dbg(&t.tick_marks), dbg(&oracle.tick_marks)),
            (
                "class_indices",
                dbg(&t.class_indices),
                dbg(&oracle.class_indices),
            ),
            ("net_cache", dbg(&t.net_cache), dbg(&oracle.net_cache)),
        ] {
            assert_eq!(a, b, "{sample} {what}");
        }

        assert!(!theirs.is_empty(), "{sample}: no frames");
        assert_eq!(ours.frames.len(), theirs.len(), "{sample} frame count");
        for (i, (a, b)) in ours.frames.iter().zip(theirs).enumerate() {
            assert_eq!(dbg(a), dbg(b), "{sample} frame {i}");
        }
    }
}

fn dbg<T: std::fmt::Debug + ?Sized>(v: &T) -> String {
    format!("{v:?}")
}
