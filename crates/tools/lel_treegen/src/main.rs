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

/// Creates `dir` and writes every file into it, with best-effort rollback.
///
/// `dir` must not exist. This is not atomic: `dir` is visible before every
/// file is written. If a write fails, the files this call created and then
/// `dir` itself are removed so the same path can be retried, and any removal
/// that fails is reported. Nothing that was there before is touched
/// (`remove_dir` refuses a non-empty dir).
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

    /// A scratch parent this test run created exclusively; dropping it removes
    /// only that parent, never a path some other process made.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir();
            for n in 0u32.. {
                let dir = base.join(format!("lel-treegen-{name}-{}-{n}", std::process::id()));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(dir),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => panic!("create {}: {e}", dir.display()),
                }
            }
            unreachable!("u32 scratch names exhausted")
        }

        /// An absent child path to publish into.
        fn child(&self) -> PathBuf {
            self.0.join("manifest")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Err(e) = fs::remove_dir_all(&self.0) {
                eprintln!("could not remove {}: {e}", self.0.display());
            }
        }
    }

    #[test]
    fn publish_writes_every_file() {
        let scratch = Scratch::new("ok");
        let dir = scratch.child();
        publish(&dir, &[("a", b"1"), ("b", b"2")]).expect("publish");
        assert_eq!(fs::read(dir.join("b")).expect("read"), b"2");
    }

    /// A failed second write is rolled back, so the same path can be retried.
    #[test]
    fn failed_publish_is_rolled_back() {
        let scratch = Scratch::new("fail");
        let dir = scratch.child();
        assert!(publish(&dir, &[("a", b"1"), ("a", b"2")]).is_err());
        assert!(!dir.exists());
        publish(&dir, &[("a", b"1")]).expect("retry");
    }

    #[test]
    fn publish_never_touches_an_existing_dir() {
        let scratch = Scratch::new("exists");
        let dir = scratch.child();
        fs::create_dir(&dir).expect("mkdir");
        fs::write(dir.join("keep"), b"caller").expect("write");
        assert!(publish(&dir, &[("keep", b"new")]).is_err());
        assert_eq!(fs::read(dir.join("keep")).expect("read"), b"caller");
    }
}
