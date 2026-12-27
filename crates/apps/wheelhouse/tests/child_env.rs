//! Only the board client may inherit the board token (rusty_term pack D460):
//! every other process wheelhouse starts must have it removed. rusty_term
//! checks its own spawns; this checks this crate's.

use std::path::Path;

/// Files that start a process which is meant to keep the token, and how many.
const KEEPS_TOKEN: [(&str, usize); 2] = [
    // The board client, the token's one reader.
    ("lel/feed.rs", 1),
    // Another wheelhouse window, which reads the board itself.
    ("source.rs", 1),
];

/// Checks every `.rs` file under `dir`, returning how many it found that
/// start a process.
fn check(root: &Path, dir: &Path) -> usize {
    let mut spawning = 0;
    for entry in std::fs::read_dir(dir).expect("source folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            spawning += check(root, &path);
            continue;
        }
        let name = path
            .strip_prefix(root)
            .expect("under src")
            .to_string_lossy()
            .replace('\\', "/");
        // Test code starts its own helpers.
        if !name.ends_with(".rs") || name.ends_with("/tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("source file");
        let code = text.replace("\r\n", "\n");
        let code = code
            .split("\n#[cfg(test)]\nmod ")
            .next()
            .unwrap_or_default();
        let spawns = code.matches("Command::new(").count();
        let scrubbed = code.matches("child_env::scrub(").count();
        let keeps = KEEPS_TOKEN
            .iter()
            .find(|(file, _)| *file == name)
            .map_or(0, |(_, n)| *n);
        assert_eq!(
            spawns,
            scrubbed + keeps,
            "{name}: a process starts without child_env::scrub; scrub it, or list it in KEEPS_TOKEN"
        );
        spawning += usize::from(spawns > 0);
    }
    spawning
}

#[test]
fn only_the_board_client_and_wheelhouse_itself_keep_the_token() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // The two that keep it and the Portfolio CLI: a scan that found nothing
    // would pass vacuously.
    assert!(check(&src, &src) >= 3);
}
