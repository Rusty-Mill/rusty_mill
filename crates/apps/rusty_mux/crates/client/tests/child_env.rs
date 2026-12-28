//! Only the board client may inherit the board token (rusty_term pack D460),
//! and this crate starts no board client: every process it starts must have
//! the token removed.

use std::path::Path;

/// Checks every `.rs` file under `dir`, returning how many processes the
/// code outside tests starts.
fn check(dir: &Path) -> usize {
    let mut spawns = 0;
    for entry in std::fs::read_dir(dir).expect("source folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            spawns += check(&path);
            continue;
        }
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("source file");
        let text = text.replace("\r\n", "\n");
        // Test modules end their files and start their own helpers.
        let code = text.split("\nmod tests {").next().unwrap_or_default();
        let started = code.matches("Command::new(").count();
        let scrubbed = code.matches("child_env::scrub(").count();
        assert_eq!(
            started,
            scrubbed,
            "{}: a process starts without child_env::scrub",
            path.display()
        );
        spawns += started;
    }
    spawns
}

#[test]
fn no_process_started_here_keeps_the_board_token() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // autostart, `ssh -G`, the bridge's two, the forward and its watchdog:
    // a scan that found nothing would pass vacuously.
    assert!(check(&src) >= 6);
}
