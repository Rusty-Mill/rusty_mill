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
}
