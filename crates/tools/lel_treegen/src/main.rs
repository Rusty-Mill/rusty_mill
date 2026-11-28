//! `lel-treegen plan`: writes the manifest of a seeded tree (no tree bytes yet).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lel_treegen::{Profile, manifest, plan::plan};

#[derive(Parser)]
#[command(
    name = "lel-treegen",
    about = "Seeded synthetic dedup test tree (LEL #1319)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Plan the tree and write `manifest.jsonl` and `manifest.sha256` into a new directory.
    Plan {
        #[arg(long)]
        seed: u64,
        /// 1.0 is the 500 GB tree; 0.1 the 50 GB slice.
        #[arg(long)]
        scale: f64,
        /// A `lel-drive-stats/2` JSON file; the built-in default profile otherwise.
        #[arg(long)]
        profile: Option<PathBuf>,
        /// Harness-only directory to create; it must not exist yet.
        #[arg(long)]
        manifest: PathBuf,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lel-treegen: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let Command::Plan {
        seed,
        scale,
        profile,
        manifest: dir,
    } = cli.command;
    let profile = match profile {
        Some(path) => Profile::from_stats(&fs::read_to_string(&path)?)?,
        None => Profile::default(),
    };
    let tree = plan(seed, scale, &profile)?;
    let bytes = manifest::render(&tree)?;
    let digest = manifest::digest(&bytes);
    let sum = format!("{digest}  manifest.jsonl\n");
    publish(
        &dir,
        &[
            ("manifest.jsonl", bytes.as_slice()),
            ("manifest.sha256", sum.as_bytes()),
        ],
    )?;
    println!(
        "{} entries, {} groups, {} bytes; manifest sha256 {digest}",
        tree.entries().len(),
        tree.groups().len(),
        tree.bytes()
    );
    Ok(())
}

/// Creates `dir` and writes every file into it, or leaves nothing behind.
///
/// `dir` must not exist. If a write fails, the files this call created and
/// then `dir` itself are removed, so the same path can be retried; nothing
/// that was there before is touched (`remove_dir` refuses a non-empty dir).
fn publish(dir: &Path, files: &[(&str, &[u8])]) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let mut created: Vec<PathBuf> = Vec::new();
    for (name, bytes) in files {
        let path = dir.join(name);
        if let Err(e) = write_new(&path, bytes, &mut created) {
            discard(dir, &created);
            return Err(e);
        }
    }
    Ok(())
}

/// Removes what [`publish`] created; reports, never hides, a failed removal.
fn discard(dir: &Path, created: &[PathBuf]) {
    for path in created {
        if let Err(e) = fs::remove_file(path) {
            eprintln!("lel-treegen: could not remove {}: {e}", path.display());
        }
    }
    if let Err(e) = fs::remove_dir(dir) {
        eprintln!("lel-treegen: could not remove {}: {e}", dir.display());
    }
}

/// Creates `path`, refusing to overwrite an existing file, and records it in
/// `created` as soon as it exists.
fn write_new(
    path: &Path,
    bytes: &[u8],
    created: &mut Vec<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("create {}: {e}", path.display()))?;
    created.push(path.to_path_buf());
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lel-treegen-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn publish_writes_every_file() {
        let dir = scratch("ok");
        publish(&dir, &[("a", b"1"), ("b", b"2")]).expect("publish");
        assert_eq!(fs::read(dir.join("b")).expect("read"), b"2");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// A failed second write leaves no directory, so the same path can be retried.
    #[test]
    fn failed_publish_leaves_nothing() {
        let dir = scratch("fail");
        assert!(publish(&dir, &[("a", b"1"), ("a", b"2")]).is_err());
        assert!(!dir.exists());
        publish(&dir, &[("a", b"1")]).expect("retry");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn publish_never_touches_an_existing_dir() {
        let dir = scratch("exists");
        fs::create_dir(&dir).expect("mkdir");
        fs::write(dir.join("keep"), b"caller").expect("write");
        assert!(publish(&dir, &[("keep", b"new")]).is_err());
        assert_eq!(fs::read(dir.join("keep")).expect("read"), b"caller");
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
