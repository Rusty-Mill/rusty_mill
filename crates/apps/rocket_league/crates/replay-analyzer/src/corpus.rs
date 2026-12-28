//! The one presence check for corpus-gated tests.
//!
//! The replay corpus lives in the private repo `baileyrd/rocket_league_private`
//! and is checked out (or symlinked) under `rleval/assets/corpus`. A checkout
//! without it, or with a partial Git LFS pull, must show explicit skips: never
//! a failure, and never a gate that passes on a handful of replays.

use std::path::{Path, PathBuf};

/// A corpus gate runs only when at least this many real replays are present.
pub const MIN_CORPUS_REPLAYS: usize = 8;

/// Whether `path` is a real replay: absent files and un-fetched Git LFS pointers
/// (a checkout without `git lfs pull`) both count as not present.
pub fn is_real_replay(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 24];
    let n = f.read(&mut head).unwrap_or(0);
    n > 0 && !head[..n].starts_with(b"version https://git-")
}

/// Real `.replay` files directly in `dir`, sorted by path. Empty if `dir` is absent.
pub fn real_replays(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "replay") && is_real_replay(p))
        .collect();
    found.sort();
    found
}

/// Decide whether a corpus gate runs. `Ok(count)` when at least
/// [`MIN_CORPUS_REPLAYS`] real replays are in `dir`; otherwise `Err(reason)`.
pub fn gate(dir: &Path) -> Result<usize, String> {
    let n = real_replays(dir).len();
    if n >= MIN_CORPUS_REPLAYS {
        Ok(n)
    } else {
        Err(format!(
            "{n} real replays in {} (need {MIN_CORPUS_REPLAYS}); check out baileyrd/rocket_league_private and `git lfs pull`",
            dir.display()
        ))
    }
}

/// [`gate`] for a test: prints `skip <name>: <reason>` and returns false when the gate is closed.
pub fn should_run(name: &str, dir: &Path) -> bool {
    match gate(dir) {
        Ok(_) => true,
        Err(why) => {
            eprintln!("skip {name}: {why}");
            false
        }
    }
}

/// Select the replays a fixture-driven gate will compare: the fixture ids (sorted)
/// whose `<id>.replay` is a real file directly in `dir` (ids are matched literally
/// against the directory's file stems, never joined as paths), truncated to `limit` only AFTER
/// that filter, so missing or LFS-pointer entries never eat the budget.
///
/// `Ok` only when at least [`MIN_CORPUS_REPLAYS`] ids were selected; unrelated
/// `.replay` files in `dir` do not count. `Err(reason)` otherwise.
pub fn select_fixture_replays<I, S>(
    dir: &Path,
    fixture_ids: I,
    limit: Option<usize>,
) -> Result<Vec<(String, PathBuf)>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut ids: Vec<String> = fixture_ids
        .into_iter()
        .map(|s| s.as_ref().to_owned())
        .collect();
    ids.sort();
    ids.dedup();
    let fixture_total = ids.len();
    // Intersect the literal ids with the stems of `.replay` files directly in
    // `dir`; a fixture id is never joined onto `dir` as a path, so ids such as
    // `../x`, absolute paths or ones with separators cannot match anything.
    let direct: std::collections::BTreeSet<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "replay"))
        .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned()))
        .collect();
    let mut found: Vec<(String, PathBuf)> = ids
        .into_iter()
        .filter(|id| direct.contains(id))
        .filter_map(|id| {
            let path = dir.join(format!("{id}.replay"));
            is_real_replay(&path).then_some((id, path))
        })
        .collect();
    if let Some(n) = limit {
        found.truncate(n);
    }
    if found.len() >= MIN_CORPUS_REPLAYS {
        Ok(found)
    } else {
        Err(format!(
            "{} fixture-matching real replays in {} ({fixture_total} fixture ids; need {MIN_CORPUS_REPLAYS}); check out baileyrd/rocket_league_private and `git lfs pull`",
            found.len(),
            dir.display()
        ))
    }
}

/// [`select_fixture_replays`] for a test: prints `skip <name>: <reason>` and returns `None` when the gate is closed.
pub fn select_or_skip<I, S>(
    name: &str,
    dir: &Path,
    fixture_ids: I,
    limit: Option<usize>,
) -> Option<Vec<(String, PathBuf)>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    match select_fixture_replays(dir, fixture_ids, limit) {
        Ok(v) => Some(v),
        Err(why) => {
            eprintln!("skip {name}: {why}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir_with(tag: &str, real: usize, pointers: usize) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rl-corpus-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..real {
            std::fs::write(
                d.join(format!("r{i}.replay")),
                b"\x00\x01dummy replay bytes",
            )
            .unwrap();
        }
        for i in 0..pointers {
            std::fs::write(
                d.join(format!("p{i}.replay")),
                b"version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n",
            )
            .unwrap();
        }
        d
    }

    #[test]
    fn missing_dir_skips() {
        let d = std::env::temp_dir().join("rl-corpus-does-not-exist");
        assert!(gate(&d).is_err());
        assert!(!should_run("t", &d));
    }

    #[test]
    fn zero_seven_eight_many() {
        for (n, runs) in [(0, false), (7, false), (8, true), (40, true)] {
            let d = dir_with(&format!("n{n}"), n, 0);
            assert_eq!(gate(&d).is_ok(), runs, "{n} replays");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn lfs_pointers_do_not_count() {
        let d = dir_with("lfs", 7, 20);
        let why = gate(&d).unwrap_err();
        assert!(why.contains("7 real replays"), "{why}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn non_replay_files_do_not_count() {
        let d = dir_with("other", 7, 0);
        std::fs::write(d.join("notes.json"), b"{}").unwrap();
        assert!(gate(&d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("id{i:02}")).collect()
    }

    fn fixture_dir(
        tag: &str,
        real_ids: &[String],
        pointer_ids: &[String],
        unrelated: usize,
    ) -> PathBuf {
        let d = dir_with(tag, unrelated, 0);
        for id in real_ids {
            std::fs::write(d.join(format!("{id}.replay")), b"\x00real").unwrap();
        }
        for id in pointer_ids {
            std::fs::write(
                d.join(format!("{id}.replay")),
                b"version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n",
            )
            .unwrap();
        }
        d
    }

    #[test]
    fn select_zero_seven_eight_matching() {
        let all = ids(20);
        for (n, ok) in [(0, false), (7, false), (8, true), (20, true)] {
            let d = fixture_dir(&format!("sel{n}"), &all[..n], &[], 0);
            assert_eq!(
                select_fixture_replays(&d, &all, Some(16)).is_ok(),
                ok,
                "{n}"
            );
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn unrelated_replays_do_not_meet_the_floor() {
        // Eight real .replay files, none named by the fixture: the old
        // directory-wide count passed; the fixture-matching floor must not.
        let all = ids(20);
        let d = fixture_dir("unrel", &all[..1], &[], 8);
        assert!(gate(&d).is_ok(), "directory-wide count is satisfied");
        let why = select_fixture_replays(&d, &all, Some(16)).unwrap_err();
        assert!(why.contains("1 fixture-matching"), "{why}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn mismatched_ids_do_not_count() {
        let all = ids(20);
        let other: Vec<String> = (0..20).map(|i| format!("other{i:02}")).collect();
        let d = fixture_dir("mism", &other, &[], 0);
        assert!(select_fixture_replays(&d, &all, Some(16)).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn lfs_pointers_do_not_count_toward_selection() {
        let all = ids(20);
        let d = fixture_dir("selfs", &all[..7], &all[7..20], 0);
        let why = select_fixture_replays(&d, &all, Some(16)).unwrap_err();
        assert!(why.contains("7 fixture-matching"), "{why}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn holes_before_the_limit_are_filled_from_later_ids() {
        // The first 12 sorted ids are missing; real replays are ids 12..20 only.
        // Truncating before filtering would see zero; selecting first finds 8.
        let all = ids(20);
        let d = fixture_dir("holes", &all[12..], &all[..0], 0);
        let got = select_fixture_replays(&d, &all, Some(16)).unwrap();
        assert_eq!(got.len(), 8);
        assert_eq!(got[0].0, "id12");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn limit_applies_after_selection_and_ids_sorted() {
        let mut all = ids(30);
        all.reverse();
        let d = fixture_dir("lim", &all, &[], 0);
        let got = select_fixture_replays(&d, &all, Some(10)).unwrap();
        assert_eq!(got.len(), 10);
        assert_eq!(got[0].0, "id00");
        assert_eq!(got[9].0, "id09");
        let unlimited = select_fixture_replays(&d, &all, None).unwrap();
        assert_eq!(unlimited.len(), 30);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A corpus dir nested in a scratch parent that also holds real replays, so
    /// escaping ids would find files outside `dir`.
    fn nested(tag: &str, inside: &[String]) -> (PathBuf, PathBuf) {
        let parent =
            std::env::temp_dir().join(format!("rl-corpus-esc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        let d = parent.join("corpus");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(parent.join("x.replay"), b"\x00outside").unwrap();
        std::fs::write(d.join("sub").join("deep.replay"), b"\x00nested").unwrap();
        for id in inside {
            std::fs::write(d.join(format!("{id}.replay")), b"\x00real").unwrap();
        }
        (parent, d)
    }

    #[test]
    fn traversal_ids_never_escape_dir() {
        let all = ids(7);
        let (parent, d) = nested("trav", &all);
        let abs = parent.join("x").to_string_lossy().into_owned();
        let mut with_bad = all.clone();
        with_bad.extend([
            "../x".to_owned(),
            abs,
            "sub/deep".to_owned(),
            "sub\\deep".to_owned(),
            "./id00".to_owned(),
            "..".to_owned(),
            String::new(),
        ]);
        // 7 real + 7 escaping ids: still under the floor of 8.
        let why = select_fixture_replays(&d, &with_bad, None).unwrap_err();
        assert!(why.contains("7 fixture-matching"), "{why}");
        // With an eighth genuine id the result holds only direct files.
        std::fs::write(d.join("id07.replay"), b"\x00real").unwrap();
        with_bad.push("id07".to_owned());
        let got = select_fixture_replays(&d, &with_bad, None).unwrap();
        assert_eq!(got.len(), 8);
        for (id, path) in &got {
            assert_eq!(path.parent().unwrap(), d, "{id}");
        }
        let _ = std::fs::remove_dir_all(&parent);
    }
}
