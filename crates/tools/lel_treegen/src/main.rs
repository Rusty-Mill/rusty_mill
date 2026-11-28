//! `lel-treegen`: plan, write, extend and verify the seeded synthetic tree.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lel_treegen::delta::plan_delta;
use lel_treegen::plan::{Plan, plan};
use lel_treegen::{Profile, fsio, manifest};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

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
    /// Plan the tree: create DIR with `manifest.jsonl`, `manifest.sha256` and `profile.json`.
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
    /// Materialise the planned tree into a new directory OUT.
    Write {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Add the seeded delta (50 GB x scale) to a written tree; records `delta.jsonl` in DIR.
    Delta {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Re-read the tree (and the delta, if recorded) and check every entry.
    Verify {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        out: PathBuf,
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

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Plan {
            seed,
            scale,
            profile,
            manifest,
        } => cmd_plan(seed, scale, profile.as_deref(), &manifest),
        Command::Write { manifest, out } => cmd_write(&manifest, &out),
        Command::Delta { manifest, out } => cmd_delta(&manifest, &out),
        Command::Verify { manifest, out } => cmd_verify(&manifest, &out),
    }
}

fn cmd_plan(seed: u64, scale: f64, profile: Option<&Path>, dir: &Path) -> Result<()> {
    let profile = match profile {
        Some(path) => Profile::from_stats(&fs::read_to_string(path)?)?,
        None => Profile::default(),
    };
    let tree = plan(seed, scale, &profile)?;
    let bytes = manifest::render(&tree)?;
    let digest = manifest::digest(&bytes);
    let sum = format!("{digest}  manifest.jsonl\n");
    let profile_json = serde_json::to_vec(&profile)?;
    publish(
        dir,
        &[
            ("manifest.jsonl", bytes.as_slice()),
            ("manifest.sha256", sum.as_bytes()),
            ("profile.json", profile_json.as_slice()),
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

fn cmd_write(dir: &Path, out: &Path) -> Result<()> {
    let base = load(dir, "manifest")?;
    guard_apart(dir, out)?;
    fs::create_dir(out).map_err(|e| format!("create {}: {e}", out.display()))?;
    fsio::write_entries(out, &base.entries())?;
    println!(
        "wrote {} entries, {} bytes",
        base.entries().len(),
        base.bytes()
    );
    Ok(())
}

fn cmd_delta(dir: &Path, out: &Path) -> Result<()> {
    guard_apart(dir, out)?;
    let base = load(dir, "manifest")?;
    let profile: Profile = serde_json::from_slice(&fs::read(dir.join("profile.json"))?)?;
    let delta = plan_delta(&base, &profile)?;
    let base_digest = manifest::digest(&fs::read(dir.join("manifest.jsonl"))?);
    let bytes = manifest::render_delta(&delta, &base_digest)?;
    let digest = manifest::digest(&bytes);
    let sum = format!("{digest}  delta.jsonl\n");
    publish_into(
        dir,
        &[
            ("delta.jsonl", bytes.as_slice()),
            ("delta.sha256", sum.as_bytes()),
        ],
    )?;
    fsio::write_entries(out, &delta.entries())?;
    println!(
        "added {} entries, {} bytes; delta sha256 {digest}",
        delta.entries().len(),
        delta.bytes()
    );
    Ok(())
}

fn cmd_verify(dir: &Path, out: &Path) -> Result<()> {
    guard_apart(dir, out)?;
    let mut entries = load(dir, "manifest")?.entries().to_vec();
    if dir.join("delta.jsonl").exists() {
        entries.extend_from_slice(load(dir, "delta")?.entries());
    }
    let problems = fsio::verify(out, &entries);
    for p in problems.iter().take(20) {
        eprintln!("{p}");
    }
    if !problems.is_empty() {
        return Err(format!(
            "{} of {} entries do not match",
            problems.len(),
            entries.len()
        )
        .into());
    }
    println!("all {} entries match", entries.len());
    Ok(())
}

/// Reads `<name>.jsonl`, checks it against `<name>.sha256` and parses it.
fn load(dir: &Path, name: &str) -> Result<Plan> {
    let bytes = fs::read(dir.join(format!("{name}.jsonl")))?;
    let recorded = fs::read_to_string(dir.join(format!("{name}.sha256")))?;
    let want = recorded.split_whitespace().next().unwrap_or_default();
    if manifest::digest(&bytes) != want {
        return Err(format!("{name}.jsonl does not match {name}.sha256").into());
    }
    Ok(manifest::parse(&bytes)?)
}

/// The manifest is the answer key: it must never sit inside the tree, nor the tree inside it.
/// `out` may not exist yet; then its parent is resolved instead.
fn guard_apart(dir: &Path, out: &Path) -> Result<()> {
    let resolve = |p: &Path| -> std::io::Result<PathBuf> {
        if p.exists() {
            return fs::canonicalize(p);
        }
        let parent = p
            .parent()
            .filter(|q| !q.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Ok(fs::canonicalize(parent)?.join(p.file_name().unwrap_or_default()))
    };
    let (d, o) = (fs::canonicalize(dir)?, resolve(out)?);
    if d.starts_with(&o) || o.starts_with(&d) {
        return Err("the manifest directory and the tree must be apart".into());
    }
    Ok(())
}

/// Creates `dir` and writes every file into it, with best-effort rollback.
///
/// `dir` must not exist. This is not atomic: `dir` is visible before every
/// file is written. If a write fails, the files this call created and then
/// `dir` itself are removed so the same path can be retried, and any removal
/// that fails is reported. Nothing that was there before is touched
/// (`remove_dir` refuses a non-empty dir).
fn publish(dir: &Path, files: &[(&str, &[u8])]) -> Result<()> {
    fs::create_dir(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    publish_into(dir, files).inspect_err(|_| remove_dir(dir))
}

/// Writes every file into the existing `dir`, refusing to overwrite any; if a
/// write fails, removes the files this call created and nothing else.
fn publish_into(dir: &Path, files: &[(&str, &[u8])]) -> Result<()> {
    let mut created: Vec<PathBuf> = Vec::new();
    for (name, bytes) in files {
        if let Err(e) = write_new(&dir.join(name), bytes, &mut created) {
            created.iter().for_each(|p| report(p, fs::remove_file(p)));
            return Err(e);
        }
    }
    Ok(())
}

fn remove_dir(dir: &Path) {
    report(dir, fs::remove_dir(dir));
}

/// Reports, never hides, a failed cleanup step.
fn report(path: &Path, result: std::io::Result<()>) {
    if let Err(e) = result {
        eprintln!("lel-treegen: could not remove {}: {e}", path.display());
    }
}

/// Creates `path`, refusing to overwrite an existing file, and records it in
/// `created` as soon as it exists.
fn write_new(path: &Path, bytes: &[u8], created: &mut Vec<PathBuf>) -> Result<()> {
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
