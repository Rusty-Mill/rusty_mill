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

/// How an `RL_CORPUS_DIR` run is classified.
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    /// An expected-id manifest (`ballchasing_stats.json`) was found and every
    /// member matched; `digest` identifies the manifest's sorted id list.
    Qualified { expected: usize, digest: String },
    /// No manifest: the replays only show parser agreement. Never a qualification.
    SmokeOnly,
}

#[derive(Debug)]
struct Plan {
    mode: Mode,
    files: Vec<PathBuf>,
}

/// Stable identity of an id list: FNV-1a 64 over the sorted ids, one per line.
fn manifest_digest(ids: &BTreeSet<String>) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for id in ids {
        for b in id.bytes().chain(std::iter::once(b'\n')) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// Decide what an `RL_CORPUS_DIR` run is. `pin` is the reviewed manifest digest
/// (`RL_CORPUS_MANIFEST_DIGEST`); when set, a manifest with another digest is
/// refused. Every refusal is a list of problems, never a skip.
fn plan(dir: &Path, pin: Option<&str>) -> Result<Plan, Vec<String>> {
    let expected = expected_ids(dir).map_err(|e| vec![e])?;
    let inv = inventory(dir, expected.as_ref())?;
    let mode = match expected {
        Some(ids) => {
            let digest = manifest_digest(&ids);
            if let Some(want) = pin {
                if want != digest {
                    return Err(vec![format!(
                        "manifest digest {digest} does not match the pinned {want}"
                    )]);
                }
            }
            Mode::Qualified {
                expected: ids.len(),
                digest,
            }
        }
        None => Mode::SmokeOnly,
    };
    Ok(Plan {
        mode,
        files: inv.files,
    })
}

/// Game-machine corpus run: `RL_CORPUS_DIR=<dir> [RL_CORPUS_MANIFEST_DIGEST=<d>]
/// cargo test --release -p replay-analyzer --test differential_boxcars --
/// corpus --nocapture`. Unset `RL_CORPUS_DIR` is a normal skip (it prints so).
/// When set, the run is one of two things and says which:
/// - qualification: the directory has `ballchasing_stats.json` (the expected-id
///   manifest), every expected id is a real replay, the floor is met, and, when
///   `RL_CORPUS_MANIFEST_DIGEST` is set, the manifest matches that pinned
///   digest. Only this prints `corpus qualified`.
/// - smoke only: no manifest. Parser agreement on whatever valid replays are
///   there; it prints that it is NOT a qualification and never says "clean".
///
/// A refusal (unreadable or partial inventory, LFS placeholder, missing
/// expected id, digest mismatch) panics with `corpus qualification refused`.
#[test]
fn corpus_equals_boxcars_oracle() {
    let Some(dir) = std::env::var_os("RL_CORPUS_DIR") else {
        eprintln!("skip corpus_equals_boxcars_oracle: RL_CORPUS_DIR is not set");
        return;
    };
    let dir = PathBuf::from(dir);
    let pin = std::env::var("RL_CORPUS_MANIFEST_DIGEST").ok();
    let plan = plan(&dir, pin.as_deref())
        .unwrap_or_else(|p| panic!("corpus qualification refused:\n  {}", p.join("\n  ")));
    match &plan.mode {
        Mode::Qualified { expected, digest } => println!(
            "corpus inventory: dir={} replays={} expected_ids={expected} manifest_digest={digest}",
            dir.display(),
            plan.files.len()
        ),
        Mode::SmokeOnly => println!(
            "SMOKE ONLY: no ballchasing_stats.json in {}; {} replays, parser agreement only. NOT a corpus qualification.",
            dir.display(),
            plan.files.len()
        ),
    }
    for (i, path) in plan.files.iter().enumerate() {
        compare(path);
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        println!(
            "ok {}/{} {} ({bytes} bytes)",
            i + 1,
            plan.files.len(),
            path.display()
        );
    }
    match plan.mode {
        Mode::Qualified { expected, .. } => println!(
            "corpus qualified: {} of {expected} expected replays compared",
            plan.files.len()
        ),
        Mode::SmokeOnly => println!(
            "smoke only: {} replays agree; not a qualification",
            plan.files.len()
        ),
    }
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

    fn manifest(d: &Path, ids: &[String]) {
        let replays: serde_json::Map<String, serde_json::Value> = ids
            .iter()
            .map(|i| (i.clone(), serde_json::Value::Null))
            .collect();
        let v = serde_json::json!({ "replays": replays });
        std::fs::write(d.join("ballchasing_stats.json"), v.to_string()).unwrap();
    }

    #[test]
    fn absent_manifest_is_smoke_only_never_qualified() {
        let d = dir("smoke");
        ids(8).iter().for_each(|i| real(&d, i));
        let p = plan(&d, None).unwrap();
        assert_eq!(p.mode, Mode::SmokeOnly);
        // A pin cannot turn a manifest-less run into a qualification.
        let p = plan(&d, Some("0000000000000000")).unwrap();
        assert_eq!(p.mode, Mode::SmokeOnly);
    }

    #[test]
    fn manifest_present_qualifies_with_digest() {
        let d = dir("qual");
        ids(8).iter().for_each(|i| real(&d, i));
        manifest(&d, &ids(8));
        let want = manifest_digest(&ids(8).into_iter().collect());
        let p = plan(&d, Some(&want)).unwrap();
        assert_eq!(
            p.mode,
            Mode::Qualified {
                expected: 8,
                digest: want
            }
        );
    }

    #[test]
    fn mismatched_pinned_inventory_is_refused() {
        let d = dir("pin");
        ids(8).iter().for_each(|i| real(&d, i));
        manifest(&d, &ids(8));
        // Same files, but the reviewed pin is for a different id list.
        let other = manifest_digest(&ids(9).into_iter().collect());
        let p = plan(&d, Some(&other)).unwrap_err();
        assert!(
            p.iter().any(|m| m.contains("does not match the pinned")),
            "{p:?}"
        );
    }

    #[test]
    fn digest_is_order_independent_and_member_sensitive() {
        let a: BTreeSet<String> = ["b", "a"].map(String::from).into();
        let b: BTreeSet<String> = ["a", "b"].map(String::from).into();
        let c: BTreeSet<String> = ["a", "c"].map(String::from).into();
        assert_eq!(manifest_digest(&a), manifest_digest(&b));
        assert_ne!(manifest_digest(&a), manifest_digest(&c));
    }
}
