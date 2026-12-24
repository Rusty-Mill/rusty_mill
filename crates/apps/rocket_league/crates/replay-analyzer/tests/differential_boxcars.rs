//! P3 differential: the production `rl_replay` adapter and the `boxcars` oracle
//! must build the same neutral `DecodedReplay` for every committed sample, apart
//! from the decoder's own identity string. The three samples are a smoke check:
//! they do NOT qualify the production parser switch; that needs the explicit
//! `RL_CORPUS_DIR` run on the real corpus, which is owner-gated.
#![allow(clippy::panic)]

#[path = "support/boxcars_adapter.rs"]
mod boxcars_adapter;

use boxcars_adapter::BoxcarsParser;
use replay_analyzer::decode::rl_replay_adapter::RlReplayParser;
use replay_analyzer::decode::ReplayParser;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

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

/// An explicit corpus qualification needs at least this many real replays
/// compared; the same floor as the `replay_analyzer::corpus` gates (#2633 owns
/// the shared helper; this test cannot import it until that merges).
const MIN_CORPUS_REPLAYS: usize = 8;

/// What an explicit corpus run found, for output and provenance.
#[derive(Debug)]
struct Inventory {
    files: Vec<PathBuf>,
    expected: Option<usize>,
}

/// Inventory `dir` for an explicit qualification run. Fails closed: every
/// problem is collected, and any one of them means the corpus does not qualify.
/// Problems: unreadable directory or entry, an unreadable, empty or Git LFS
/// placeholder `.replay`, an expected id with no real file, and fewer than
/// [`MIN_CORPUS_REPLAYS`] replays matching the inventory.
fn inventory(dir: &Path, expected: Option<&BTreeSet<String>>) -> Result<Inventory, Vec<String>> {
    let rd = std::fs::read_dir(dir)
        .map_err(|e| vec![format!("cannot read corpus dir {}: {e}", dir.display())])?;
    let mut problems = Vec::new();
    let mut files = Vec::new();
    for entry in rd {
        let path = match entry {
            Ok(e) => e.path(),
            Err(e) => {
                problems.push(format!("cannot enumerate {}: {e}", dir.display()));
                continue;
            }
        };
        if !path.extension().is_some_and(|x| x == "replay") {
            continue;
        }
        let mut head = [0u8; 24];
        let read = std::fs::File::open(&path).and_then(|mut f| {
            use std::io::Read;
            f.read(&mut head)
        });
        match read {
            Err(e) => problems.push(format!("cannot read {}: {e}", path.display())),
            Ok(0) => problems.push(format!("empty replay {}", path.display())),
            Ok(n) if head[..n].starts_with(b"version https://git-") => problems.push(format!(
                "Git LFS placeholder, not a replay: {}",
                path.display()
            )),
            Ok(_) => files.push(path),
        }
    }
    files.sort();
    let stem = |p: &PathBuf| p.file_stem().map(|s| s.to_string_lossy().into_owned());
    let matching = match expected {
        Some(ids) => {
            let have: BTreeSet<String> = files.iter().filter_map(stem).collect();
            for id in ids.difference(&have) {
                problems.push(format!(
                    "expected replay {id}.replay is missing or not real"
                ));
            }
            ids.intersection(&have).count()
        }
        None => files.len(),
    };
    if matching < MIN_CORPUS_REPLAYS {
        problems.push(format!(
            "{matching} {}real replays in {} (need {MIN_CORPUS_REPLAYS})",
            if expected.is_some() {
                "expected-id "
            } else {
                ""
            },
            dir.display()
        ));
    }
    if problems.is_empty() {
        Ok(Inventory {
            files,
            expected: expected.map(BTreeSet::len),
        })
    } else {
        Err(problems)
    }
}

/// Expected ids from `<dir>/ballchasing_stats.json` when the corpus ships it.
/// A present but unparsable fixture is an error, never silently ignored.
fn expected_ids(dir: &Path) -> Result<Option<BTreeSet<String>>, String> {
    let fixture = dir.join("ballchasing_stats.json");
    if !fixture.exists() {
        return Ok(None);
    }
    let raw = std::fs::read(&fixture).map_err(|e| format!("read {}: {e}", fixture.display()))?;
    let v: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|e| format!("parse {}: {e}", fixture.display()))?;
    let replays = v
        .get("replays")
        .and_then(|r| r.as_object())
        .ok_or_else(|| format!("{} has no `replays` object", fixture.display()))?;
    Ok(Some(replays.keys().cloned().collect()))
}

/// Game-machine corpus run: `RL_CORPUS_DIR=<dir> cargo test --release -p
/// replay-analyzer --test differential_boxcars -- corpus --nocapture`. A no-op
/// when the variable is unset (real replays never enter the repo). When it is
/// set the run is an explicit qualification and fails closed: an empty,
/// partial or unreadable inventory, an LFS placeholder or a missing expected id
/// panics instead of reporting a clean corpus. The three committed samples do
/// not qualify the parser switch; only this run on the real corpus can.
#[test]
fn corpus_equals_boxcars_oracle() {
    let Some(dir) = std::env::var_os("RL_CORPUS_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let expected = expected_ids(&dir).unwrap_or_else(|e| panic!("corpus qualification: {e}"));
    let inv = inventory(&dir, expected.as_ref())
        .unwrap_or_else(|p| panic!("corpus does not qualify:\n  {}", p.join("\n  ")));
    println!(
        "corpus inventory: dir={} replays={} expected_ids={}",
        dir.display(),
        inv.files.len(),
        inv.expected
            .map_or("none (no ballchasing_stats.json)".into(), |n| n.to_string())
    );
    for (i, path) in inv.files.iter().enumerate() {
        compare(path);
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        println!(
            "ok {}/{} {} ({bytes} bytes)",
            i + 1,
            inv.files.len(),
            path.display()
        );
    }
    println!(
        "corpus clean: {} of {} replays compared",
        inv.files.len(),
        inv.files.len()
    );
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

#[cfg(test)]
mod inventory_tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rl-diff-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn real(d: &Path, id: &str) {
        std::fs::write(d.join(format!("{id}.replay")), b"\x00real").unwrap();
    }
    fn pointer(d: &Path, id: &str) {
        std::fs::write(
            d.join(format!("{id}.replay")),
            b"version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n",
        )
        .unwrap();
    }
    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("id{i:02}")).collect()
    }

    #[test]
    fn empty_dir_does_not_qualify() {
        let d = dir("empty");
        let p = inventory(&d, None).unwrap_err();
        assert!(p.iter().any(|m| m.contains("0 real replays")), "{p:?}");
    }

    #[test]
    fn partial_inventory_zero_seven_eight() {
        for (n, ok) in [(0, false), (7, false), (8, true), (12, true)] {
            let d = dir(&format!("n{n}"));
            ids(n).iter().for_each(|i| real(&d, i));
            let r = inventory(&d, None);
            assert_eq!(r.is_ok(), ok, "{n}: {r:?}");
            if let Ok(inv) = r {
                assert_eq!(inv.files.len(), n);
            }
        }
    }

    #[test]
    fn unreadable_dir_is_an_error() {
        let d = std::env::temp_dir().join("rl-diff-does-not-exist");
        let p = inventory(&d, None).unwrap_err();
        assert!(p[0].contains("cannot read corpus dir"), "{p:?}");
    }

    #[test]
    fn unreadable_entry_is_reported_not_dropped() {
        // A `.replay` that is a directory cannot be read as a file.
        let d = dir("unread");
        ids(8).iter().for_each(|i| real(&d, i));
        std::fs::create_dir(d.join("bad.replay")).unwrap();
        let p = inventory(&d, None).unwrap_err();
        assert!(
            p.iter()
                .any(|m| m.contains("cannot read") && m.contains("bad.replay")),
            "{p:?}"
        );
    }

    #[test]
    fn lfs_placeholder_and_empty_files_fail() {
        let d = dir("lfs");
        ids(8).iter().for_each(|i| real(&d, i));
        pointer(&d, "ptr");
        std::fs::write(d.join("zero.replay"), b"").unwrap();
        let p = inventory(&d, None).unwrap_err();
        assert!(
            p.iter()
                .any(|m| m.contains("LFS placeholder") && m.contains("ptr.replay")),
            "{p:?}"
        );
        assert!(p.iter().any(|m| m.contains("empty replay")), "{p:?}");
    }

    #[test]
    fn missing_expected_ids_fail_even_with_enough_files() {
        let all: BTreeSet<String> = ids(10).into_iter().collect();
        let d = dir("missing");
        ids(9).iter().for_each(|i| real(&d, i)); // id09 absent
        let p = inventory(&d, Some(&all)).unwrap_err();
        assert!(p.iter().any(|m| m.contains("id09.replay")), "{p:?}");
    }

    #[test]
    fn mismatched_ids_do_not_meet_the_floor() {
        let expected: BTreeSet<String> = ids(10).into_iter().collect();
        let d = dir("mism");
        (0..20).for_each(|i| real(&d, &format!("other{i:02}")));
        let p = inventory(&d, Some(&expected)).unwrap_err();
        assert!(
            p.iter().any(|m| m.contains("0 expected-id real replays")),
            "{p:?}"
        );
    }

    #[test]
    fn complete_inventory_reports_exact_counts() {
        let expected: BTreeSet<String> = ids(8).into_iter().collect();
        let d = dir("ok");
        ids(8).iter().for_each(|i| real(&d, i));
        real(&d, "extra");
        let inv = inventory(&d, Some(&expected)).unwrap();
        assert_eq!((inv.files.len(), inv.expected), (9, Some(8)));
    }

    #[test]
    fn unparsable_fixture_is_an_error() {
        let d = dir("badjson");
        std::fs::write(d.join("ballchasing_stats.json"), b"not json").unwrap();
        assert!(expected_ids(&d).is_err());
        std::fs::write(d.join("ballchasing_stats.json"), b"{}").unwrap();
        assert!(expected_ids(&d).is_err());
        assert_eq!(expected_ids(&dir("nofixture")).unwrap(), None);
    }
}
