//! `lel-treegen`: plan, write, extend and verify the seeded synthetic tree.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lel_treegen::delta::plan_delta;
use lel_treegen::fsio::{self, Existing};
use lel_treegen::plan::{Plan, plan};
use lel_treegen::{Profile, manifest, validate};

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
        /// Finish a write that stopped part way: OUT must exist, and entries
        /// already there are kept only if they match (a partial file never does;
        /// remove it first).
        #[arg(long)]
        resume: bool,
    },
    /// Add the seeded delta (50 GB x scale) to a written tree, then record
    /// `delta.jsonl` and `delta.sha256` in DIR once every entry is written.
    Delta {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Finish a delta that stopped part way (nothing was recorded in DIR):
        /// entries already in OUT are kept only if they match.
        #[arg(long)]
        resume: bool,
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
        Command::Write {
            manifest,
            out,
            resume,
        } => cmd_write(&manifest, &out, existing(resume)),
        Command::Delta {
            manifest,
            out,
            resume,
        } => cmd_delta(&manifest, &out, existing(resume)),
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

fn existing(resume: bool) -> Existing {
    if resume {
        Existing::KeepIfMatching
    } else {
        Existing::Refuse
    }
}

fn cmd_write(dir: &Path, out: &Path, existing: Existing) -> Result<()> {
    guard_apart(dir, out)?;
    let base = load_base(dir)?.plan;
    validate::entries(base.entries())?;
    if existing == Existing::Refuse {
        fs::create_dir(out).map_err(|e| format!("create {}: {e}", out.display()))?;
    }
    fsio::write_entries(out, base.entries(), existing)?;
    println!(
        "wrote {} entries, {} bytes",
        base.entries().len(),
        base.bytes()
    );
    Ok(())
}

fn cmd_delta(dir: &Path, out: &Path, existing: Existing) -> Result<()> {
    guard_apart(dir, out)?;
    let base = load_base(dir)?;
    for name in ["delta.jsonl", "delta.sha256"] {
        if fs::symlink_metadata(dir.join(name)).is_ok() {
            return Err(format!("{name} exists: the delta was already applied").into());
        }
    }
    let profile: Profile = serde_json::from_slice(&fs::read(dir.join("profile.json"))?)?;
    let delta = plan_delta(&base.plan, &profile)?;
    validate::entries(base.plan.entries().iter().chain(delta.entries()))?;
    let bytes = manifest::render_delta(&delta, &base.sha256)?;
    let digest = manifest::digest(&bytes);
    // The delta goes on top of the written base, so OUT must hold it first
    // (metadata only; `verify` does the byte check).
    let base_on_disk = fsio::present(out, base.plan.entries())?;
    if let Some(first) = base_on_disk.problems.first() {
        return Err(format!(
            "{} does not hold the written base ({} entries missing or different, first: {first}); \
             run `write` first",
            out.display(),
            base_on_disk.problems.len()
        )
        .into());
    }
    fsio::write_entries(out, delta.entries(), existing)?;
    // Recorded last: a delta is in DIR only once all of it is in the tree.
    let sum = format!("{digest}  delta.jsonl\n");
    publish_into(
        dir,
        &[
            ("delta.jsonl", bytes.as_slice()),
            ("delta.sha256", sum.as_bytes()),
        ],
    )?;
    println!(
        "added {} entries, {} bytes; delta sha256 {digest}",
        delta.entries().len(),
        delta.bytes()
    );
    Ok(())
}

fn cmd_verify(dir: &Path, out: &Path) -> Result<()> {
    guard_apart(dir, out)?;
    let base = load_base(dir)?;
    let mut entries = base.plan.entries().to_vec();
    if let Some(delta) = load_delta(dir, &base)? {
        entries.extend_from_slice(delta.entries());
    }
    validate::entries(&entries)?;
    let report = fsio::verify(out, &entries)?;
    for p in report.problems.iter().take(20) {
        eprintln!("{p}");
    }
    if !report.problems.is_empty() {
        return Err(format!(
            "{} problems across {} entries (missing, different or not in the manifest)",
            report.problems.len(),
            entries.len()
        )
        .into());
    }
    println!(
        "{} accessible entries verified and nothing unlisted found; {} opaque entries not \
         checked (inside unreadable directories)",
        entries.len() - report.opaque,
        report.opaque
    );
    Ok(())
}

/// A manifest read from DIR, checked against its sidecar.
struct Loaded {
    plan: Plan,
    /// The sha256 of the exact bytes parsed.
    sha256: String,
}

/// Reads `<name>.jsonl` once, checks those bytes against `<name>.sha256` and
/// parses them.
fn load(dir: &Path, name: &str) -> Result<(manifest::Parsed, String)> {
    let bytes = fs::read(dir.join(format!("{name}.jsonl")))?;
    let recorded = fs::read_to_string(dir.join(format!("{name}.sha256")))?;
    let want = recorded.split_whitespace().next().unwrap_or_default();
    let got = manifest::digest(&bytes);
    if got != want {
        return Err(format!("{name}.jsonl does not match {name}.sha256").into());
    }
    Ok((manifest::parse(&bytes)?, got))
}

/// The base manifest; refused if it is a delta.
fn load_base(dir: &Path) -> Result<Loaded> {
    let (parsed, sha256) = load(dir, "manifest")?;
    if parsed.delta_of.is_some() {
        return Err("manifest.jsonl is a delta manifest, not a base".into());
    }
    Ok(Loaded {
        plan: parsed.plan,
        sha256,
    })
}

/// The recorded delta, if any: it must name `base` by the digest of the bytes
/// just read, and share its seed, scale and profile.
fn load_delta(dir: &Path, base: &Loaded) -> Result<Option<Plan>> {
    let recorded =
        ["delta.jsonl", "delta.sha256"].map(|n| fs::symlink_metadata(dir.join(n)).is_ok());
    match recorded {
        [false, false] => return Ok(None),
        [true, true] => {}
        _ => return Err("only one of delta.jsonl and delta.sha256 exists".into()),
    }
    let (parsed, _) = load(dir, "delta")?;
    if parsed.delta_of.as_deref() != Some(base.sha256.as_str()) {
        return Err("delta.jsonl does not name this manifest.jsonl in delta_of".into());
    }
    let (d, b) = (&parsed.plan, &base.plan);
    if d.seed() != b.seed()
        || d.scale().to_bits() != b.scale().to_bits()
        || d.profile() != b.profile()
    {
        return Err("delta.jsonl has another seed, scale or profile than its base".into());
    }
    Ok(Some(parsed.plan))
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
    use lel_treegen::plan::Kind;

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
            #[cfg(unix)]
            for p in ["t/local/edge/lockeddir", "t/local/edge/locked.bin"] {
                use std::os::unix::fs::PermissionsExt as _;
                let path = self.0.join(p);
                if path.symlink_metadata().is_ok()
                    && let Err(e) = fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                {
                    eprintln!("could not unlock {}: {e}", path.display());
                }
            }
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

    /// Plans and writes a small tree; returns (manifest dir, tree dir).
    fn written(scratch: &Scratch) -> (PathBuf, PathBuf) {
        let (dir, out) = (scratch.0.join("m"), scratch.0.join("t"));
        cmd_plan(5, 0.00002, None, &dir).expect("plan");
        cmd_write(&dir, &out, Existing::Refuse).expect("write");
        (dir, out)
    }

    /// Replaces `<name>.jsonl` with `edit(text)` and re-signs its sidecar, so
    /// only the content checks can catch it.
    fn tamper(dir: &Path, name: &str, edit: impl Fn(&str) -> String) {
        let path = dir.join(format!("{name}.jsonl"));
        let text = edit(&fs::read_to_string(&path).expect("read"));
        fs::write(&path, &text).expect("write");
        let sum = format!("{}  {name}.jsonl\n", manifest::digest(text.as_bytes()));
        fs::write(dir.join(format!("{name}.sha256")), sum).expect("sign");
    }

    #[test]
    fn delta_round_trip_binds_to_its_base() {
        let scratch = Scratch::new("delta");
        let (dir, out) = written(&scratch);
        cmd_delta(&dir, &out, Existing::Refuse).expect("delta");
        cmd_verify(&dir, &out).expect("verify");
        let again = cmd_delta(&dir, &out, Existing::Refuse).expect_err("applied once");
        assert!(again.to_string().contains("already applied"), "{again}");

        let base = load_base(&dir).expect("base").sha256;
        tamper(&dir, "delta", |t| t.replacen(&base, &"0".repeat(64), 1));
        let err = cmd_verify(&dir, &out).expect_err("unbound delta");
        assert!(err.to_string().contains("delta_of"), "{err}");
    }

    /// A delta that stopped before it was recorded is finished with resume.
    #[test]
    fn interrupted_delta_resumes() {
        let scratch = Scratch::new("resume");
        let (dir, out) = written(&scratch);
        cmd_delta(&dir, &out, Existing::Refuse).expect("delta");
        for name in ["delta.jsonl", "delta.sha256"] {
            fs::remove_file(dir.join(name)).expect("simulate a stop before recording");
        }
        assert!(
            cmd_delta(&dir, &out, Existing::Refuse).is_err(),
            "no clobber"
        );
        cmd_delta(&dir, &out, Existing::KeepIfMatching).expect("resume");
        cmd_verify(&dir, &out).expect("verify");
    }

    #[test]
    fn hostile_manifest_paths_are_refused_before_writing() {
        let scratch = Scratch::new("hostile");
        let dir = scratch.0.join("m");
        cmd_plan(5, 0.00002, None, &dir).expect("plan");
        tamper(&dir, "manifest", |t| {
            t.replacen("\"path\":\"local/", "\"path\":\"../../", 1)
        });
        let out = scratch.0.join("t");
        let err = cmd_write(&dir, &out, Existing::Refuse).expect_err("refused");
        assert!(err.to_string().contains("is not under"), "{err}");
        assert!(!out.exists(), "nothing was created");
    }

    /// Every path under `dir`, not following links (a locked dir counts as one).
    fn count_paths(dir: &Path) -> usize {
        let Ok(listing) = fs::read_dir(dir) else {
            return 0;
        };
        listing
            .map(|item| {
                let item = item.expect("entry");
                let real_dir = item
                    .file_type()
                    .is_ok_and(|t| t.is_dir() && !t.is_symlink());
                1 + if real_dir {
                    count_paths(&item.path())
                } else {
                    0
                }
            })
            .sum()
    }

    #[test]
    fn delta_refuses_an_empty_or_incomplete_base() {
        let scratch = Scratch::new("nobase");
        let dir = scratch.0.join("m");
        cmd_plan(5, 0.00002, None, &dir).expect("plan");
        let out = scratch.0.join("t");
        fs::create_dir(&out).expect("empty tree dir");
        let err = cmd_delta(&dir, &out, Existing::Refuse).expect_err("empty base");
        assert!(
            err.to_string().contains("does not hold the written base"),
            "{err}"
        );
        assert_eq!(
            fs::read_dir(&out).expect("list").count(),
            0,
            "no delta files"
        );
        assert!(!dir.join("delta.jsonl").exists() && !dir.join("delta.sha256").exists());

        let scratch = Scratch::new("partbase");
        let (dir, out) = written(&scratch);
        let base = load_base(&dir).expect("base").plan;
        let victim = base
            .entries()
            .iter()
            .find(|e| e.kind == Kind::File && e.path.starts_with("local/d"))
            .expect("a random file");
        fs::remove_file(out.join(&victim.path)).expect("remove one base file");
        let before = count_paths(&out);
        let err = cmd_delta(&dir, &out, Existing::Refuse).expect_err("incomplete base");
        assert!(err.to_string().contains(&victim.path), "{err}");
        assert_eq!(count_paths(&out), before, "no delta files");
        assert!(!dir.join("delta.jsonl").exists());
    }
}
