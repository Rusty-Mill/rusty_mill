//! `rusty_orch lens seal` (#1456, D303, D304-D305,
//! D338, D343):
//! seal a seed task and write its seed commit.
//!
//! The shell around [`orch_lens::seal`]. It reads the Survey claims through
//! the Survey role's own session, asks `bbp why` whether each dropped claim
//! was the human's, and scans the stored candidates for each diff's owner.
//! In a scratch worktree of `baseline` it reads each diff's paths (the
//! index paths git changes when it applies the candidate's diffs in order,
//! rename sources included) and applies the plan's diffs. It then runs
//! `survey.collect` sandboxed (D96) on that tree and on `baseline`, and
//! writes `seed/<task>`. It stores nothing else and posts nothing.
//! Re-seed inheritance (D306) and the admission gate are later slices.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use orch_lens::config::Survey;
use orch_lens::frozen::Frozen;
use orch_lens::seal::{self, Cand, Claim, Diff, Listings, Seal, Sort, Standing};
use orch_lens::survey::{self as lines, is_base, line_of};
use orch_lens::LensConfig;
use rusty_bbp::{ArtId, ClaimStatus, ClaimView, MsgId, Ref, Sha256};
use rusty_sandbox::{Executor, Termination};
use rusty_serde::Value;
use rusty_worktree::{git_path, Repo};

use super::bbp::{profile_set, run_id, Child, Rpc, Session, Stored};
use super::probes::{cargo_spec, git_apply, NoNet, Toolchain};
use crate::args::ArgsError;

pub const USAGE: &str = "usage: rusty_orch lens seal --bbp <bbp binary> --dir <bbp dir> --task <seed task>\n           --config <lens config> --repo <git repo> --state <orch state dir>\n\nSeal a seed task (#1456): check that every intent line is covered, apply the accepted\ncandidates' diffs to the task's baseline, run survey.collect sandboxed on that tree, and\nwrite the branch seed/<task>. Prints {commit, digest, report} as one JSON line, or every\nfailure. The admission gate does not check seed commits yet.";

/// Where the seal's test listings are bound to files (D305).
pub const FROZEN: &str = "tests/frozen";

/// What to seal.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub bbp: PathBuf,
    pub dir: PathBuf,
    pub task: String,
    pub config: PathBuf,
    pub repo: PathBuf,
    pub state: PathBuf,
}

/// Parse `seal --bbp … --dir … --task … --config … --repo … --state …`.
///
/// # Errors
///
/// A missing, repeated or unknown flag, or a task name unfit for a branch.
pub fn options(argv: impl IntoIterator<Item = String>) -> Result<Options, ArgsError> {
    let mut args = argv.into_iter();
    if args.next().as_deref() != Some("seal") {
        return Err(ArgsError::Help);
    }
    let mut slots: [(&str, Option<String>); 6] = [
        ("--bbp", None),
        ("--dir", None),
        ("--task", None),
        ("--config", None),
        ("--repo", None),
        ("--state", None),
    ];
    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            return Err(ArgsError::Help);
        }
        let Some((_, slot)) = slots.iter_mut().find(|(f, _)| *f == arg) else {
            return Err(ArgsError::Usage(format!("unexpected argument {arg:?}")));
        };
        if slot.is_some() {
            return Err(ArgsError::Usage(format!("duplicate {arg}")));
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or_else(|| ArgsError::Usage(format!("{arg} needs a value")))?;
        *slot = Some(value);
    }
    let [bbp, dir, task, config, repo, state] =
        slots.map(|(f, v)| v.ok_or_else(|| ArgsError::Usage(format!("{f} is required"))));
    let task = task?;
    if !task_name(&task) {
        return Err(ArgsError::Usage(format!(
            "--task {task:?}: letters, digits, '.', '_' and '-' only, not starting with '.'"
        )));
    }
    Ok(Options {
        bbp: bbp?.into(),
        dir: dir?.into(),
        task,
        config: config?.into(),
        repo: repo?.into(),
        state: state?.into(),
    })
}

/// A task name that is safe as a path component and a branch name.
fn task_name(t: &str) -> bool {
    !t.is_empty()
        && !t.starts_with('.')
        && !t.ends_with(".lock")
        && !t.contains("..")
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Seal the task and print `{commit, digest, report}`.
///
/// # Errors
///
/// Anything unreadable, and every seal failure, one per line.
pub fn run(o: &Options) -> Result<String, String> {
    let text =
        std::fs::read_to_string(&o.config).map_err(|e| format!("{}: {e}", o.config.display()))?;
    let config = LensConfig::parse(&text).map_err(|e| format!("{}: {e}", o.config.display()))?;
    let sealed = recompute(o, &config, &o.task)?;
    let repo = Repo::open(&o.repo)?;
    let commit = seed_commit(&repo, &o.task, &sealed.tree, &sealed.seal.plan.baseline)?;
    Ok(format!("{}\n", report(&sealed.seal, &commit)))
}

/// A seal computed from the seed task's BBP log, and the tree it built.
#[derive(Debug)]
pub struct Sealed {
    pub seal: Seal,
    /// The seal tree's git tree id.
    pub tree: String,
}

/// Seal `o.task` from its BBP log, writing nothing: the seed commit's check
/// (`lens seal`) and admission's recompute
/// (D338). Scratch trees live under
/// `<state>/seal/<scratch>` and are removed after.
///
/// # Errors
///
/// Anything unreadable, and every seal failure, one per line.
pub fn recompute(o: &Options, config: &LensConfig, scratch: &str) -> Result<Sealed, String> {
    let survey = config
        .survey
        .clone()
        .ok_or("the lens config has no survey entry")?;
    let frozen = profile_set(&o.bbp, &o.dir, &o.task)?;
    let baseline = frozen
        .baseline
        .clone()
        .ok_or("the task's profile set has no baseline: a seed task needs one")?;
    let child = Child::spawn(&o.bbp, &o.dir, &o.task, &survey.id)?;
    let mut session = Session::new(&survey.id, child, &run_id()?).follow_every_domain();
    session.refresh(config)?;
    let brief = session.brief()?;
    let why = |c: MsgId| super::record::why(&o.bbp, &o.dir, &o.task, c, None);
    let board = read_board(&mut session, &survey.id, &why)?;
    let root = std::fs::canonicalize(&o.state)
        .map_err(|e| format!("{}: {e}", o.state.display()))?
        .join("seal");
    let sandbox = root.join(format!("{scratch}-sandbox"));
    let lister = Sandboxed {
        exec: NoNet::current(&sandbox)?,
        toolchain: Toolchain::detect()?,
        survey: &survey,
    };
    let sealing = Sealing {
        repo: &Repo::open(&o.repo)?,
        root: &root.join(scratch),
        baseline: &baseline,
        frozen: &frozen,
        brief: &brief,
    };
    let sealed = sealing.seal(&board, &lister);
    if sandbox.symlink_metadata().is_ok() {
        if let Err(e) = std::fs::remove_dir_all(&sandbox) {
            eprintln!("rusty_orch: removing {}: {e}", sandbox.display());
        }
    }
    sealed
}

/// A scratch name for one admission's recompute: unique to this process
/// and call, so concurrent builders on one task never share (or remove)
/// each other's trees, and with the task id hashed, since BBP does not
/// limit a task id to one path component (#2049 review).
fn admission_scratch(task: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let id = Sha256::of(task.as_bytes()).hex();
    format!("admit-{}-{}-{n}", &id[..16], std::process::id())
}

/// Does the admission gate apply (D344)? Only
/// with a `survey` entry configured, and only to a claim outside the
/// `tests` domain: seed work builds the tests themselves.
pub fn gated(config: &LensConfig, domains: &[String]) -> bool {
    config.survey.is_some() && !domains.iter().any(|d| d == "tests")
}

/// The design-builder admission gate (design §5,
/// D338 item 3): the real task's pinned
/// `baseline` must be a seed commit whose seed task still seals to that
/// commit's tree on that commit's parent, and the real task's current
/// `brief` must be the sealed intent. `o.task` is the real task; `base` is
/// the commit the builder will work on.
///
/// # Errors
///
/// `intent_unsealed: …` with the reason, or the recomputed seal's failures.
pub fn admission(o: &Options, config: &LensConfig, base: &str, brief: &str) -> Result<(), String> {
    let baseline = profile_set(&o.bbp, &o.dir, &o.task)?.baseline;
    let repo = Repo::open(&o.repo)?;
    let reseal = |task: &str| {
        let seed_task = Options {
            task: task.to_owned(),
            bbp: o.bbp.clone(),
            dir: o.dir.clone(),
            config: o.config.clone(),
            repo: o.repo.clone(),
            state: o.state.clone(),
        };
        recompute(&seed_task, config, &admission_scratch(&o.task))
    };
    let gate = Gate {
        task: &o.task,
        base,
        baseline: baseline.as_deref(),
        brief,
    };
    gate.admit(|c| seed_of(&repo, c), reseal)
}

/// What admission decides on, with its two reads (the seed commit and the
/// seed task's recompute) passed to [`Gate::admit`].
struct Gate<'a> {
    /// The real task.
    task: &'a str,
    /// The commit the builder will work on.
    base: &'a str,
    /// The real task's pinned baseline.
    baseline: Option<&'a str>,
    /// The real task's current brief.
    brief: &'a str,
}

impl Gate<'_> {
    fn admit(
        &self,
        seed_of: impl FnOnce(&str) -> Result<SeedCommit, String>,
        reseal: impl FnOnce(&str) -> Result<Sealed, String>,
    ) -> Result<(), String> {
        let unsealed = |why: String| format!("intent_unsealed: {why}");
        let baseline = self
            .baseline
            .ok_or_else(|| unsealed(format!("task {} pins no baseline", self.task)))?;
        if self.base != baseline {
            return Err(unsealed(format!(
                "the builder's base {} is not the task's pinned baseline {baseline}",
                self.base
            )));
        }
        let seed = seed_of(baseline)?;
        let task = seed
            .task
            .clone()
            .ok_or_else(|| unsealed(format!("baseline {baseline} has no Seed-Task trailer")))?;
        let sealed = reseal(&task).map_err(|e| {
            unsealed(format!(
                "seed task {task} does not seal (a closed seed task can't be read): {e}"
            ))
        })?;
        if seed.tree != sealed.tree || seed.parents != [sealed.seal.plan.baseline.clone()] {
            return Err(unsealed(format!(
                "baseline {baseline} is not the tree seed task {task} seals to on {}",
                sealed.seal.plan.baseline
            )));
        }
        intent_sealed(&sealed.seal, self.brief).map_err(unsealed)
    }
}

/// Is `brief` the sealed intent: the same text, or the same line keys in
/// the same order?
///
/// # Errors
///
/// Every added and removed line, by key; or a brief whose lines don't parse.
fn intent_sealed(seal: &Seal, brief: &str) -> Result<(), String> {
    if Sha256::of(brief.as_bytes()) == seal.brief {
        return Ok(());
    }
    let keys: Vec<String> = lines::lines(brief)?
        .lines
        .iter()
        .map(lines::Line::key)
        .collect();
    if keys == seal.plan.lines {
        return Ok(());
    }
    let now: BTreeSet<String> = keys.into_iter().collect();
    let then: BTreeSet<String> = seal.plan.lines.iter().cloned().collect();
    if now == then {
        return Err("the brief's lines are the sealed ones in another order".to_owned());
    }
    let list = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
        a.difference(b)
            .map(|k| format!("{k:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Err(format!(
        "the brief's lines differ from the sealed intent: added [{}]; removed [{}]",
        list(&now, &then),
        list(&then, &now)
    ))
}

/// A commit's tree, parents and `Seed-Task` trailer.
#[derive(Debug, PartialEq, Eq)]
struct SeedCommit {
    tree: String,
    parents: Vec<String>,
    task: Option<String>,
}

fn seed_of(repo: &Repo, commit: &str) -> Result<SeedCommit, String> {
    let root = repo.root().to_string_lossy().into_owned();
    let out = text(git(
        &[
            "-C",
            &root,
            "log",
            "-1",
            "--format=%T%n%P%n%(trailers:key=Seed-Task,valueonly)",
            commit,
        ],
        &[],
    )?)?;
    let mut rows = out.lines();
    let tree = rows.next().unwrap_or_default().to_owned();
    let parents = rows
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let tasks: Vec<&str> = rows.filter(|r| !r.trim().is_empty()).collect();
    let task = match tasks.as_slice() {
        [one] if task_name(one) => Some((*one).to_owned()),
        _ => None,
    };
    Ok(SeedCommit {
        tree,
        parents,
        task,
    })
}

/// Everything the git half of the seal works from.
struct Sealing<'a> {
    repo: &'a Repo,
    /// The scratch root for this task's trees, replaced if it exists.
    root: &'a Path,
    baseline: &'a str,
    frozen: &'a Frozen,
    brief: &'a str,
}

impl Sealing<'_> {
    /// Plan, build the seal tree and collect.
    fn seal(&self, board: &Board, lister: &dyn Lister) -> Result<Sealed, String> {
        let intent = lines::lines(self.brief)?.lines;
        let trees = Trees::open(self.repo, self.root, self.baseline)?;
        let claims = board.claims(&|base, diffs| trees.paths(base, diffs))?;
        let plan = seal::plan(&intent, &claims, &|p| self.frozen.protects(p)).map_err(failed)?;
        if plan.baseline != self.baseline {
            return Err(format!(
                "the accepted candidates are on {}, not the task's baseline {}",
                plan.baseline, self.baseline
            ));
        }
        for d in &plan.diffs {
            let text = board.texts.get(d).ok_or(format!("diff {d} was not read"))?;
            trees
                .seal
                .apply(text)
                .map_err(|e| format!("diff {d}: {e}"))?;
        }
        let tree = trees.seal.stage()?;
        let got = trees.listings(lister, self.frozen, &tree)?;
        let brief = Sha256::of(self.brief.as_bytes());
        let seal = seal::collect(plan, brief, got).map_err(failed)?;
        Ok(Sealed { seal, tree })
    }
}

/// Every seal failure, one per line.
fn failed(all: seal::Failures) -> String {
    let mut s = "seal failed:".to_owned();
    for f in all {
        s.push_str("\n- ");
        s.push_str(&f);
    }
    s
}

// ------------------------------------------------------------------ BBP

/// One Survey claim as BBP shows it, before any git work.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    id: MsgId,
    sort: Sort,
    standing: Standing,
    current: Option<ArtId>,
}

/// What the seal read from BBP.
#[derive(Debug, Default)]
struct Board {
    claims: Vec<Seen>,
    /// Every candidate read: its base and listed diffs.
    cands: BTreeMap<ArtId, (String, Vec<ArtId>)>,
    /// Every diff read, by id.
    texts: BTreeMap<ArtId, String>,
}

/// The Survey claims, each dropped one's cause, and every stored artifact
/// from 1 up to the highest current candidate of an accepted claim
/// (D343 items 1 and 2).
fn read_board<R: Rpc>(
    session: &mut Session<R>,
    survey: &str,
    why: &dyn Fn(MsgId) -> Result<String, String>,
) -> Result<Board, String> {
    let mut board = Board::default();
    for (id, refs, view) in session.claims_by(survey) {
        let view = view.ok_or(format!("claim {id} has no card"))?;
        board.claims.push(Seen {
            id,
            sort: sort_of(id, refs)?,
            standing: standing(view, why)?,
            current: view.current,
        });
    }
    let top = board
        .claims
        .iter()
        .filter(|c| c.standing == Standing::Accepted)
        .filter_map(|c| c.current)
        .max();
    for n in 1..=top.map_or(0, |a| a.0) {
        match session.stored(ArtId(n))? {
            Stored::Candidate { base, diffs } => {
                board.cands.insert(ArtId(n), (base, diffs));
            }
            Stored::Diff(text) => {
                board.texts.insert(ArtId(n), text);
            }
            Stored::Forbidden(reason) => return Err(format!("seal failed: {reason}")),
            Stored::Other | Stored::Missing => {}
        }
    }
    Ok(board)
}

/// What a Survey claim covers, from its refs: a `line/` fragment or a
/// `base/` one.
fn sort_of(id: MsgId, refs: &[Ref]) -> Result<Sort, String> {
    if let Some(h) = refs.iter().find_map(line_of) {
        return Ok(Sort::Line(h.to_owned()));
    }
    match refs.iter().any(is_base) {
        true => Ok(Sort::Base),
        false => Err(format!(
            "survey claim {id} cites no intent line or base file"
        )),
    }
}

/// A claim's standing; a dropped one asks `why` for its history.
fn standing(
    view: &ClaimView,
    why: &dyn Fn(MsgId) -> Result<String, String>,
) -> Result<Standing, String> {
    Ok(match view.status {
        ClaimStatus::Accepted => Standing::Accepted,
        ClaimStatus::Dropped => Standing::Dropped {
            by_nano: human_drop(&why(view.id)?)?,
        },
        other => Standing::Unsettled(other.name().to_owned()),
    })
}

/// Was the drop the human's? Only if the history's last status step has
/// rule `Human { accept: false }` and no evidence step follows it.
///
/// # Errors
///
/// A history that is not `bbp why --claim` JSON.
fn human_drop(history: &str) -> Result<bool, String> {
    let v: Value = rusty_serde::json::from_str(history).map_err(|e| format!("bbp why: {e}"))?;
    let Some(Value::Seq(steps)) = v.get("steps") else {
        return Err("bbp why: no steps".to_owned());
    };
    let change = |s: &Value, k: &str| s.get("change").and_then(|c| c.get(k)).cloned();
    let Some(last) = steps.iter().rposition(|s| change(s, "Status").is_some()) else {
        return Ok(false);
    };
    let rule = change(&steps[last], "Status").and_then(|s| s.get("rule").cloned());
    let human = rule
        .as_ref()
        .and_then(|r| r.get("Human"))
        .and_then(|h| h.get("accept"))
        .and_then(Value::as_bool)
        == Some(false);
    let later = steps[last + 1..]
        .iter()
        .any(|s| change(s, "Evidence").is_some());
    Ok(human && !later)
}

impl Board {
    /// The seal core's claims, each accepted one with its current candidate,
    /// every diff with its owner (the lowest candidate listing it) and
    /// paths.
    fn claims(&self, paths: &PathsOf<'_>) -> Result<Vec<Claim>, String> {
        let owners = owners(&self.cands);
        let mut out = Vec::with_capacity(self.claims.len());
        for c in &self.claims {
            let candidate = match (c.standing == Standing::Accepted, c.current) {
                (true, Some(a)) => Some(self.cand(a, &owners, paths)?),
                _ => None,
            };
            out.push(Claim {
                id: c.id,
                sort: c.sort.clone(),
                standing: c.standing.clone(),
                candidate,
            });
        }
        Ok(out)
    }

    fn cand(
        &self,
        id: ArtId,
        owners: &BTreeMap<ArtId, ArtId>,
        paths: &PathsOf<'_>,
    ) -> Result<Cand, String> {
        let (base, listed) = self
            .cands
            .get(&id)
            .ok_or(format!("candidate {id} was not read"))?;
        let texts = listed
            .iter()
            .map(|d| {
                self.texts
                    .get(d)
                    .map(String::as_str)
                    .ok_or(format!("diff {d} was not read"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let each = paths(base, &texts).map_err(|e| format!("candidate {id}: {e}"))?;
        let mut diffs = Vec::with_capacity(listed.len());
        for (d, paths) in listed.iter().zip(each) {
            diffs.push(Diff {
                id: *d,
                owner: *owners.get(d).ok_or(format!("diff {d} has no owner"))?,
                paths,
            });
        }
        Ok(Cand {
            id,
            base: base.clone(),
            diffs,
        })
    }
}

/// Each diff's owner: the lowest-id candidate that lists it.
fn owners(cands: &BTreeMap<ArtId, (String, Vec<ArtId>)>) -> BTreeMap<ArtId, ArtId> {
    let mut out = BTreeMap::new();
    for (c, (_, diffs)) in cands {
        for d in diffs {
            out.entry(*d).or_insert(*c);
        }
    }
    out
}

/// Each diff's paths, given a candidate's base and its diffs in order.
type PathsOf<'a> = dyn Fn(&str, &[&str]) -> Result<Vec<Vec<String>>, String> + 'a;

// ------------------------------------------------------------------ git

/// Run git with inherited `GIT_*` variables removed; its stdout.
fn git(args: &[&str], env: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(k);
        }
    }
    let out = cmd
        .args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git: {e}"))?;
    match out.status.success() {
        true => Ok(out.stdout),
        false => Err(format!(
            "git {}: {}",
            args.iter().find(|a| !a.starts_with('-')).unwrap_or(&""),
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

fn text(out: Vec<u8>) -> Result<String, String> {
    String::from_utf8(out)
        .map(|s| s.trim_end().to_owned())
        .map_err(|_| "git printed something that is not UTF-8".to_owned())
}

/// NUL-separated names, as `-z` prints them.
fn names(out: &[u8]) -> Result<Vec<String>, String> {
    std::str::from_utf8(out)
        .map_err(|_| "a path is not UTF-8".to_owned())
        .map(|s| {
            s.split('\0')
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect()
        })
}

/// One detached worktree, addressed through its admin dir (its `.git`
/// file is not trusted).
struct Tree<'a> {
    repo: &'a Repo,
    dir: PathBuf,
    admin: PathBuf,
}

impl Tree<'_> {
    fn git(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        self.git_env(args, &[])
    }

    /// Run in the tree, so git's prefix is always its top.
    fn git_env(&self, args: &[&str], env: &[(&str, &str)]) -> Result<Vec<u8>, String> {
        let admin = self.admin.to_string_lossy().into_owned();
        let work = git_path(&self.dir)?.to_string_lossy().into_owned();
        let mut all = vec!["-C", &work, "--git-dir", &admin, "--work-tree", &work];
        all.extend_from_slice(args);
        git(&all, env)
    }

    fn apply(&self, diff: &str) -> Result<(), String> {
        git_apply(self.repo, &self.dir, &[], diff).map(|_| ())
    }

    /// Stage everything, ignored files included, and give the tree id.
    fn stage(&self) -> Result<String, String> {
        self.git(&["add", "-A", "-f", "--", "."])?;
        text(self.git(&["write-tree"])?)
    }

    /// Everything `git status` sees, to prove a run changed nothing.
    fn status(&self) -> Result<Vec<u8>, String> {
        self.git(&[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored",
        ])
    }

    /// `(path, sha256)` of every protected file, from disk. A protected
    /// entry that is not a regular file (a symlink or submodule), or whose
    /// path leaves the tree on disk, is refused: its bytes are not the
    /// tree's own.
    fn hashes(&self, frozen: &Frozen, rev: &str) -> Result<Vec<(String, Sha256)>, String> {
        let top =
            std::fs::canonicalize(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let mut out = Vec::new();
        for entry in names(&self.git(&["ls-tree", "-r", "-z", rev])?)? {
            let (meta, p) = entry
                .split_once('\t')
                .ok_or(format!("ls-tree: {entry:?} is not an entry"))?;
            if !frozen.protects(p) {
                continue;
            }
            if !(meta.starts_with("100644 blob ") || meta.starts_with("100755 blob ")) {
                return Err(format!("seal failed: protected {p} is not a regular file"));
            }
            let at = std::fs::canonicalize(self.dir.join(p)).map_err(|e| format!("{p}: {e}"))?;
            if !at.starts_with(&top) || !at.symlink_metadata().is_ok_and(|m| m.is_file()) {
                return Err(format!(
                    "seal failed: protected {p} is not a file in the tree"
                ));
            }
            let bytes = std::fs::read(&at).map_err(|e| format!("{p}: {e}"))?;
            out.push((p.to_owned(), Sha256::of(&bytes)));
        }
        Ok(out)
    }
}

/// The seal tree and the baseline tree under `root`, with a scratch dir;
/// all removed when dropped.
struct Trees<'a> {
    seal: Tree<'a>,
    base: Tree<'a>,
    baseline: String,
    scratch: PathBuf,
    root: PathBuf,
}

impl<'a> Trees<'a> {
    fn open(repo: &'a Repo, root: &Path, baseline: &str) -> Result<Self, String> {
        if root.symlink_metadata().is_ok() {
            std::fs::remove_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        }
        let scratch = root.join("scratch");
        std::fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
        let add = |name: &str| -> Result<Tree<'a>, String> {
            let dir = repo.add_detached(&root.join(name), baseline)?;
            let admin = git_path(&repo.admin_dir(&dir)?)?;
            Ok(Tree { repo, dir, admin })
        };
        Ok(Self {
            seal: add("seal")?,
            base: add("base")?,
            baseline: baseline.to_owned(),
            scratch,
            root: root.to_path_buf(),
        })
    }

    /// Each diff's paths: what git changes in an index of `base` when it
    /// applies `diffs` in order, both sides of a rename included (`git
    /// apply` renames on `---`/`+++` lines alone, which `--numstat` would
    /// not name). The seal tree's own index and files are not touched.
    fn paths(&self, base: &str, diffs: &[&str]) -> Result<Vec<Vec<String>>, String> {
        let index = self.scratch.join("paths.index");
        let patch = self.scratch.join("paths.diff");
        let _ = std::fs::remove_file(&index);
        let idx = index.to_string_lossy().into_owned();
        let env = [("GIT_INDEX_FILE", idx.as_str())];
        let git = |args: &[&str]| self.seal.git_env(args, &env);
        git(&["read-tree", base])?;
        let mut before = text(git(&["write-tree"])?)?;
        let mut out = Vec::with_capacity(diffs.len());
        for d in diffs {
            std::fs::write(&patch, d).map_err(|e| format!("{}: {e}", patch.display()))?;
            git(&["apply", "--cached", &patch.to_string_lossy()])?;
            let after = text(git(&["write-tree"])?)?;
            out.push(names(&git(&[
                "diff-tree",
                "-r",
                "-z",
                "--no-renames",
                "--name-only",
                &before,
                &after,
            ])?)?);
            before = after;
        }
        Ok(out)
    }

    /// Every listing D305 asks for, with the trees proven unchanged by
    /// each run and the protected files hashed before and after.
    fn listings(
        &self,
        lister: &dyn Lister,
        frozen: &Frozen,
        tree: &str,
    ) -> Result<Listings, String> {
        let files = self.seal.hashes(frozen, tree)?;
        let (seal_status, base_status) = (self.seal.status()?, self.base.status()?);
        let at_seal =
            names(
                &self
                    .seal
                    .git(&["ls-tree", "-r", "-z", "--name-only", tree, "--", FROZEN])?,
            )?;
        let at_base: BTreeSet<String> = names(&self.seal.git(&[
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            &self.baseline,
            "--",
            FROZEN,
        ])?)?
        .into_iter()
        .collect();
        let changed = names(&self.seal.git(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            &self.baseline,
            tree,
            "--",
            FROZEN,
        ])?)?;
        let mut runs = 0;
        let mut list = |t: &Tree<'_>, before: &[u8], path: &str| -> Result<Vec<String>, String> {
            runs += 1;
            let out = lister.list(&t.dir, &self.scratch.join(format!("run-{runs}")), path)?;
            if t.status()? != before {
                return Err(format!("seal failed: collect on {path} changed the tree"));
            }
            seal::listing(&out).map_err(|e| format!("seal failed: collect on {path}: {e}"))
        };
        let mut got = Listings {
            changed,
            files,
            ..Listings::default()
        };
        for f in &at_seal {
            got.seal
                .insert(f.clone(), list(&self.seal, &seal_status, f)?);
        }
        // Every baseline file, including one the seal deletes, so a lost
        // pre-existing test fails closed in `seal::collect`.
        for f in &at_base {
            got.base
                .insert(f.clone(), list(&self.base, &base_status, f)?);
        }
        got.whole = list(&self.seal, &seal_status, FROZEN)?;
        if self.seal.hashes(frozen, tree)? != got.files {
            return Err("seal failed: a protected file changed during collect".to_owned());
        }
        Ok(got)
    }
}

impl Drop for Trees<'_> {
    fn drop(&mut self) {
        for t in [&self.seal, &self.base] {
            if let Err(e) = t.repo.remove(&t.dir) {
                eprintln!("rusty_orch: removing seal tree {}: {e}", t.dir.display());
            }
        }
        if let Err(e) = std::fs::remove_dir_all(&self.root) {
            eprintln!("rusty_orch: removing {}: {e}", self.root.display());
        }
    }
}

/// One `collect` run: its stdout.
trait Lister {
    /// List `path` (a test file, or [`FROZEN`]) in the tree `dir`, with
    /// `scratch` (new, outside the tree) for build output and temp files.
    fn list(&self, dir: &Path, scratch: &Path, path: &str) -> Result<String, String>;
}

/// `survey.collect` through the D96 sandbox: no network, D97 limits, the
/// tree as cwd, build output under `scratch`.
struct Sandboxed<'a, E> {
    exec: E,
    toolchain: Toolchain,
    survey: &'a Survey,
}

impl<E: Executor> Lister for Sandboxed<'_, E>
where
    E::Error: std::fmt::Display,
{
    fn list(&self, dir: &Path, scratch: &Path, path: &str) -> Result<String, String> {
        let tmp = scratch.join("tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let tmp = std::fs::canonicalize(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let spec = cargo_spec(&self.toolchain, dir, &tmp, &tmp.join("target"))?;
        let argv = self.survey.collect_argv(path);
        let (program, args) = argv.split_first().ok_or("survey.collect is empty")?;
        let program = match program.contains('/') && !program.starts_with('/') {
            true => dir.join(program).to_string_lossy().into_owned(),
            false => program.clone(),
        };
        let out = self
            .exec
            .exec(&spec, &program, args)
            .map_err(|e| format!("collect on {path}: sandbox: {e}"))?;
        if out.termination != Termination::Exited(0) {
            return Err(format!(
                "seal failed: collect on {path} ended {:?}: {}",
                out.termination,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        if out.stdout.len() >= rusty_sandbox::DEFAULT_CAPTURE_BYTES {
            return Err(format!(
                "seal failed: collect on {path} printed more than the capture holds"
            ));
        }
        String::from_utf8(out.stdout)
            .map_err(|_| format!("seal failed: collect on {path} printed non-UTF-8"))
    }
}

/// The seed commit: `tree` on `baseline` with a `Seed-Task` trailer, on a
/// new `seed/<task>`. An existing branch is reused only when it has the
/// same tree, parent and trailer; it is never moved.
fn seed_commit(repo: &Repo, task: &str, tree: &str, baseline: &str) -> Result<String, String> {
    let root = repo.root().to_string_lossy().into_owned();
    let at = |args: &[&str]| -> Result<Vec<u8>, String> {
        let mut all = vec!["-C", root.as_str()];
        all.extend_from_slice(args);
        git(&all, &[])
    };
    let branch = format!("refs/heads/seed/{task}");
    if let Ok(found) = at(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{branch}^{{commit}}"),
    ]) {
        let found = text(found)?;
        let shape = text(at(&[
            "log",
            "-1",
            "--format=%T %P%n%(trailers:key=Seed-Task,valueonly)",
            &found,
        ])?)?;
        return match shape == format!("{tree} {baseline}\n{task}") {
            true => Ok(found),
            false => Err(format!("seed/{task} exists at {found} with another tree, parent or task; it is never moved")),
        };
    }
    let date = text(at(&["log", "-1", "--format=%cI", baseline])?)?;
    let who = [
        ("GIT_AUTHOR_NAME", "rusty_orch seal"),
        ("GIT_AUTHOR_EMAIL", "seal@rusty-orch.invalid"),
        ("GIT_AUTHOR_DATE", date.as_str()),
        ("GIT_COMMITTER_NAME", "rusty_orch seal"),
        ("GIT_COMMITTER_EMAIL", "seal@rusty-orch.invalid"),
        ("GIT_COMMITTER_DATE", date.as_str()),
    ];
    let message = format!("seed: {task}\n\nSeed-Task: {task}\n");
    let commit = text(git(
        &[
            "-C",
            &root,
            "commit-tree",
            tree,
            "-p",
            baseline,
            "-m",
            &message,
        ],
        &who,
    )?)?;
    // The empty old value makes the update fail if the branch appeared meanwhile.
    at(&["update-ref", &branch, &commit, ""])?;
    Ok(commit)
}

// ------------------------------------------------------------------ report

/// `{commit, digest, report}` as one JSON line.
fn report(s: &Seal, commit: &str) -> String {
    let strs = |v: &[String]| Value::Seq(v.iter().map(|x| Value::from(x.as_str())).collect());
    let pairs = s
        .plan
        .picks
        .iter()
        .map(|(c, k)| Value::Seq(vec![Value::UInt(c.0), Value::UInt(k.0)]))
        .collect();
    let evidence = s
        .evidence
        .iter()
        .map(|e| {
            Value::Map(vec![
                ("claim".to_owned(), Value::UInt(e.claim.0)),
                ("file".to_owned(), Value::from(e.file.as_str())),
                ("id".to_owned(), Value::from(e.id.as_str())),
            ])
        })
        .collect();
    let body = Value::Map(vec![
        ("baseline".to_owned(), Value::from(s.plan.baseline.as_str())),
        ("brief".to_owned(), Value::from(s.brief.hex().as_str())),
        ("lines".to_owned(), strs(&s.plan.lines)),
        ("uncovered".to_owned(), strs(&s.plan.uncovered)),
        ("picks".to_owned(), Value::Seq(pairs)),
        (
            "diffs".to_owned(),
            Value::Seq(s.plan.diffs.iter().map(|d| Value::UInt(d.0)).collect()),
        ),
        ("files".to_owned(), Value::UInt(s.files.len() as u64)),
        ("tests".to_owned(), Value::UInt(s.full.len() as u64)),
        ("evidence".to_owned(), Value::Seq(evidence)),
    ]);
    Value::Map(vec![
        ("commit".to_owned(), Value::from(commit)),
        ("digest".to_owned(), Value::from(s.digest().hex().as_str())),
        ("report".to_owned(), body),
    ])
    .to_string()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use std::cell::Cell;

    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    const FLAGS: [&str; 13] = [
        "seal", "--bbp", "b", "--dir", "/d", "--task", "seed-1", "--config", "c.json", "--repo",
        "/r", "--state", "/s",
    ];

    /// #2049 review: two admissions never share a scratch dir, and a task
    /// id with path components stays one plain component.
    #[test]
    fn admission_scratch_is_unique_and_one_plain_component() {
        let (a, b) = (
            admission_scratch("x/../../builders"),
            admission_scratch("x/../../builders"),
        );
        assert_ne!(a, b);
        for s in [&a, &b] {
            assert!(task_name(s), "{s}");
            assert!(s.starts_with("admit-"), "{s}");
        }
    }
    #[test]
    fn options_need_every_flag_and_a_branch_safe_task() {
        let o = options(args(&FLAGS)).unwrap();
        assert_eq!(o.task, "seed-1");
        assert_eq!(o.repo, PathBuf::from("/r"));
        assert_eq!(options(args(&["seal", "--help"])), Err(ArgsError::Help));
        for (bad, want) in [
            (args(&FLAGS[..11]), "--state is required"),
            (
                [&FLAGS[..], &["--task", "x"]]
                    .concat()
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
                "duplicate --task",
            ),
            (args(&["seal", "--nope", "x"]), "unexpected argument"),
        ] {
            let Err(ArgsError::Usage(e)) = options(bad) else {
                panic!("{want}: not a usage error");
            };
            assert!(e.contains(want), "{want:?} not in {e:?}");
        }
        for task in ["a/b", ".x", "x..y", "x.lock", ""] {
            assert!(!task_name(task), "{task:?}");
        }
    }

    #[test]
    fn a_claims_sort_comes_from_its_refs() {
        let line = Ref::Art {
            id: ArtId(1),
            fragment: Some("line/abc".to_owned()),
        };
        let base = Ref::Art {
            id: ArtId(1),
            fragment: Some("base/src/a.rs".to_owned()),
        };
        assert_eq!(
            sort_of(MsgId(5), &[base.clone(), line]),
            Ok(Sort::Line("abc".to_owned()))
        );
        assert_eq!(sort_of(MsgId(5), &[base]), Ok(Sort::Base));
        let e = sort_of(MsgId(5), &[Ref::art(ArtId(1))]).unwrap_err();
        assert!(e.contains("cites no intent line"), "{e}");
    }

    fn history(steps: &str) -> String {
        format!(r#"{{"claim":4,"steps":[{{"rev":1,"change":"Posted","status":"Open"}},{steps}]}}"#)
    }

    const HUMAN: &str = r#"{"rev":3,"change":{"Status":{"from":"Open","rule":{"Human":{"accept":false}}}},"status":"Dropped"}"#;
    const EVIDENCE: &str =
        r#"{"rev":4,"change":{"Evidence":{"msg":9,"author":"red"}},"status":"Dropped"}"#;

    #[test]
    fn only_a_last_human_drop_with_no_later_evidence_is_the_humans() {
        assert_eq!(human_drop(&history(HUMAN)), Ok(true));
        assert_eq!(
            human_drop(&history(&format!("{EVIDENCE},{HUMAN}"))),
            Ok(true)
        );
        assert_eq!(
            human_drop(&history(&format!("{HUMAN},{EVIDENCE}"))),
            Ok(false)
        );
        let line = r#"{"rev":3,"change":{"Status":{"from":"Open","rule":{"DropLine":{"drop_at":-8,"counter_authors":2,"min_authors":2}}}},"status":"Dropped"}"#;
        assert_eq!(human_drop(&history(&format!("{HUMAN},{line}"))), Ok(false));
        let accept = HUMAN.replace("false", "true");
        assert_eq!(human_drop(&history(&accept)), Ok(false));
        assert_eq!(human_drop(&history(EVIDENCE)), Ok(false));
        assert!(human_drop("nope").is_err());
        assert!(human_drop(r#"{"claim":4}"#).is_err());
    }

    #[test]
    fn a_diffs_owner_is_the_lowest_candidate_listing_it() {
        let cands = BTreeMap::from([
            (ArtId(5), ("b".to_owned(), vec![ArtId(2), ArtId(4)])),
            (ArtId(3), ("b".to_owned(), vec![ArtId(2)])),
        ]);
        assert_eq!(
            owners(&cands),
            BTreeMap::from([(ArtId(2), ArtId(3)), (ArtId(4), ArtId(5))])
        );
    }

    // ---------------------------------------------------------- git

    const BRIEF: &str = "always:\n  - keeps every copy\n";
    const DIFF: &str = "diff --git a/tests/frozen/b.rs b/tests/frozen/b.rs\nnew file mode 100644\n--- /dev/null\n+++ b/tests/frozen/b.rs\n@@ -0,0 +1 @@\n+fn keeps_every_copy() {}\n";

    fn git_ok(dir: &Path, a: &[&str]) -> String {
        let mut all = vec!["-C", dir.to_str().unwrap()];
        all.extend_from_slice(a);
        text(git(&all, &[]).unwrap()).unwrap()
    }

    /// A repo whose baseline has `src/lib.rs` and no frozen tests.
    fn repo(name: &str) -> (PathBuf, String) {
        let root = std::env::temp_dir().join(format!("orch_seal_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        git_ok(&repo, &["init", "-q"]);
        std::fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
        git_ok(&repo, &["add", "."]);
        git_ok(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "base",
            ],
        );
        let head = git_ok(&repo, &["rev-parse", "HEAD"]);
        (root, head)
    }

    fn board(baseline: &str) -> Board {
        let line = lines::lines(BRIEF).unwrap().lines.remove(0);
        Board {
            claims: vec![Seen {
                id: MsgId(10),
                sort: Sort::Line(line.hash()),
                standing: Standing::Accepted,
                current: Some(ArtId(3)),
            }],
            cands: BTreeMap::from([(ArtId(3), (baseline.to_owned(), vec![ArtId(2)]))]),
            texts: BTreeMap::from([(ArtId(2), DIFF.to_owned())]),
        }
    }

    fn frozen(baseline: &str) -> Frozen {
        Frozen {
            baseline: Some(baseline.to_owned()),
            protected: vec!["tests/frozen/**".to_owned()],
            ..Frozen::default()
        }
    }

    /// Lists `fn` names: of one file, or of every file under the dir.
    struct Names {
        runs: Cell<usize>,
        dirty: bool,
    }

    impl Lister for Names {
        fn list(&self, dir: &Path, _scratch: &Path, path: &str) -> Result<String, String> {
            self.runs.set(self.runs.get() + 1);
            if self.dirty {
                std::fs::write(dir.join("junk"), "x").unwrap();
            }
            let at = dir.join(path);
            let files: Vec<PathBuf> = match at.is_dir() {
                true => std::fs::read_dir(&at)
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .collect(),
                false => vec![at],
            };
            let mut out = String::new();
            for f in files {
                for l in std::fs::read_to_string(f).unwrap().lines() {
                    if let Some(name) = l.strip_prefix("fn ").and_then(|r| r.split('(').next()) {
                        out.push_str(name);
                        out.push('\n');
                    }
                }
            }
            Ok(out)
        }
    }

    /// #2048 review: `git apply` renames on `---`/`+++` lines alone; the
    /// source is one of the diff's paths, and each diff applies on the last.
    #[test]
    fn paths_name_an_implicit_rename_source_and_follow_the_diff_order() {
        let (root, base) = repo("paths");
        let repo = Repo::open(&root.join("repo")).unwrap();
        let trees = Trees::open(&repo, &root.join("state/seal/p"), &base).unwrap();
        let rename = "diff --git a/tests/frozen/b.rs b/tests/frozen/c.rs\n--- a/tests/frozen/b.rs\n+++ b/tests/frozen/c.rs\n@@ -1 +1 @@\n-fn keeps_every_copy() {}\n+fn keeps_every_copy() { }\n";
        let got = trees.paths(&base, &[DIFF, rename]).unwrap();
        assert_eq!(got[0], ["tests/frozen/b.rs"]);
        assert_eq!(got[1], ["tests/frozen/b.rs", "tests/frozen/c.rs"]);
        assert!(
            trees.paths(&base, &[rename]).is_err(),
            "b.rs is not at the base"
        );
        assert_eq!(
            trees.seal.status().unwrap(),
            b"",
            "the seal tree is untouched"
        );
        drop(trees);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #2048 review: a protected symlink is never followed out of the tree.
    #[test]
    fn a_protected_symlink_is_refused() {
        let (root, base) = repo("link");
        let repo = Repo::open(&root.join("repo")).unwrap();
        let trees = Trees::open(&repo, &root.join("state/seal/l"), &base).unwrap();
        let outside = root.join("outside.rs");
        std::fs::write(&outside, "fn secret() {}\n").unwrap();
        let link = "diff --git a/tests/frozen/l.rs b/tests/frozen/l.rs\nnew file mode 120000\n--- /dev/null\n+++ b/tests/frozen/l.rs\n@@ -0,0 +1 @@\n+../../../../outside.rs\n\\ No newline at end of file\n";
        // Seed the Git tree mode directly: on Windows a worktree checkout
        // may represent symlinks as ordinary files (core.symlinks=false).
        git_apply(&repo, &trees.seal.dir, &["--cached"], link).unwrap();
        let tree = text(trees.seal.git(&["write-tree"]).unwrap()).unwrap();
        let entry = text(
            trees
                .seal
                .git(&["ls-tree", "-r", &tree, "--", "tests/frozen/l.rs"])
                .unwrap(),
        )
        .unwrap();
        assert!(entry.starts_with("120000 blob "), "{entry}");
        let e = trees.seal.hashes(&frozen(&base), &tree).unwrap_err();
        assert!(e.contains("not a regular file"), "{e}");
        drop(trees);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_covered_seed_task_seals_and_its_branch_is_reused_never_moved() {
        let (root, base) = repo("ok");
        let repo = Repo::open(&root.join("repo")).unwrap();
        let fz = frozen(&base);
        let sealing = Sealing {
            repo: &repo,
            root: &root.join("state/seal/seed-1"),
            baseline: &base,
            frozen: &fz,
            brief: BRIEF,
        };
        let names = Names {
            runs: Cell::new(0),
            dirty: false,
        };
        let Sealed { seal: sealed, tree } = sealing.seal(&board(&base), &names).unwrap();
        let commit = seed_commit(&repo, "seed-1", &tree, &base).unwrap();
        assert_eq!(
            names.runs.get(),
            2,
            "b.rs once (new at the seal) and the whole listing"
        );
        assert_eq!(sealed.plan.picks, [(MsgId(10), ArtId(3))]);
        assert_eq!(
            sealed.full,
            [(
                "tests/frozen/b.rs".to_owned(),
                "keeps_every_copy".to_owned()
            )]
        );
        assert_eq!(sealed.evidence.len(), 1);
        assert_eq!(sealed.files.len(), 1);
        let repo_dir = root.join("repo");
        assert_eq!(git_ok(&repo_dir, &["rev-parse", "seed/seed-1"]), commit);
        assert_eq!(
            git_ok(&repo_dir, &["rev-parse", &format!("{commit}^")]),
            base
        );
        assert_eq!(
            git_ok(
                &repo_dir,
                &[
                    "log",
                    "-1",
                    "--format=%(trailers:key=Seed-Task,valueonly)",
                    &commit
                ]
            ),
            "seed-1"
        );
        assert!(
            !root.join("state/seal/seed-1").exists(),
            "scratch trees removed"
        );
        let again = sealing.seal(&board(&base), &names).unwrap();
        assert_eq!(again.tree, tree, "the same log seals to the same tree");
        let again = seed_commit(&repo, "seed-1", &again.tree, &base).unwrap();
        assert_eq!(again, commit, "same tree, parent and task: reused");
        let line = report(&sealed, &commit);
        assert!(line.contains(&format!("\"commit\":\"{commit}\"")), "{line}");
        assert!(line.contains(&sealed.digest().hex()), "{line}");
        let other = git_ok(&repo_dir, &["rev-parse", &format!("{base}^{{tree}}")]);
        let e = seed_commit(&repo, "seed-1", &other, &base).unwrap_err();
        assert!(e.contains("never moved"), "{e}");
        assert_eq!(git_ok(&repo_dir, &["rev-parse", "seed/seed-1"]), commit);
        let _ = std::fs::remove_dir_all(&root);
    }

    const CONFIG: &str = r#"{
      "providers": {
        "local": {"kind": "openai-http", "base_url": "http://127.0.0.1:8080/v1", "model": "m",
                  "context_tokens": 32768, "price": {"input": 0, "output": 0, "cached_input": 0}}
      },
      "ceilings": {"experiment_usd": 1, "task_usd": 1, "task_calls": 10},
      "lenses": [
        {"id": "adversary", "prompt": "p", "domains": ["*"],
         "may_post": {"evidence": ["counter"]},
         "models": {"routine": ["local"], "contested": ["local"]}}
      ]SURVEY
    }"#;

    #[test]
    fn the_gate_holds_only_with_survey_and_outside_tests() {
        let with = LensConfig::parse(&CONFIG.replace(
            "SURVEY",
            r#", "survey": {"id": "survey", "prompt": "s", "providers": ["local"], "collect": ["list", "{path}"]}"#,
        ))
        .unwrap();
        let without = LensConfig::parse(&CONFIG.replace("SURVEY", "")).unwrap();
        let d = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(gated(&with, &d(&["dedup"])));
        assert!(!gated(&with, &d(&["dedup", "tests"])));
        assert!(!gated(&without, &d(&["dedup"])));
    }

    fn sealed_on(brief: &str) -> Seal {
        let (root, base) = repo(&format!("intent{}", brief.len()));
        let repo = Repo::open(&root.join("repo")).unwrap();
        let fz = frozen(&base);
        let sealing = Sealing {
            repo: &repo,
            root: &root.join("state/seal/s"),
            baseline: &base,
            frozen: &fz,
            brief,
        };
        let names = Names {
            runs: Cell::new(0),
            dirty: false,
        };
        let seal = sealing.seal(&board(&base), &names).unwrap().seal;
        let _ = std::fs::remove_dir_all(&root);
        seal
    }

    #[test]
    fn a_brief_is_sealed_by_its_text_or_its_lines_in_order() {
        let seal = sealed_on(BRIEF);
        assert_eq!(intent_sealed(&seal, BRIEF), Ok(()));
        assert_eq!(
            intent_sealed(&seal, &format!("# a comment\n{BRIEF}")),
            Ok(())
        );
        let e = intent_sealed(
            &seal,
            "always:\n  - keeps every copy\nnever:\n  - follows links\n",
        )
        .unwrap_err();
        assert!(
            e.contains("added [\"never/follows links\"]; removed []"),
            "{e}"
        );
        let e = intent_sealed(&seal, "always:\n  - keeps no copy\n").unwrap_err();
        assert!(
            e.contains("added [\"always/keeps no copy\"]; removed [\"always/keeps every copy\"]"),
            "{e}"
        );
    }

    fn gate<'a>(base: &'a str, baseline: Option<&'a str>, brief: &'a str) -> Gate<'a> {
        Gate {
            task: "real",
            base,
            baseline,
            brief,
        }
    }

    /// #2049 review: the whole gate, with its two reads stubbed by a real
    /// seed commit and a real recompute of the seed task.
    #[test]
    fn admission_admits_only_the_sealed_seed_commit_and_intent() {
        let (root, base) = repo("admit");
        let repo = Repo::open(&root.join("repo")).unwrap();
        let fz = frozen(&base);
        let sealing = Sealing {
            repo: &repo,
            root: &root.join("state/seal/admit"),
            baseline: &base,
            frozen: &fz,
            brief: BRIEF,
        };
        let names = Names {
            runs: Cell::new(0),
            dirty: false,
        };
        let reseal = |task: &str| {
            assert_eq!(task, "seed-a", "the trailer's task is resealed");
            sealing.seal(&board(&base), &names)
        };
        let tree = reseal("seed-a").unwrap().tree;
        let seed = seed_commit(&repo, "seed-a", &tree, &base).unwrap();
        let read = |c: &str| seed_of(&repo, c);
        assert_eq!(gate(&seed, Some(&seed), BRIEF).admit(read, reseal), Ok(()));
        let refused = |g: Gate<'_>, reseal_ok: bool, want: &str| {
            let e = match reseal_ok {
                true => g.admit(read, reseal),
                false => g.admit(read, |_| Err("no such task".to_owned())),
            }
            .unwrap_err();
            assert!(
                e.starts_with("intent_unsealed: ") && e.contains(want),
                "{want:?} not in {e}"
            );
        };
        refused(gate(&seed, None, BRIEF), true, "pins no baseline");
        refused(
            gate(&base, Some(&seed), BRIEF),
            true,
            "is not the task's pinned baseline",
        );
        refused(
            gate(&base, Some(&base), BRIEF),
            true,
            "has no Seed-Task trailer",
        );
        refused(gate(&seed, Some(&seed), BRIEF), false, "does not seal");
        let base_tree = git_ok(
            &root.join("repo"),
            &["rev-parse", &format!("{base}^{{tree}}")],
        );
        let wrong_tree = &seed_commit(&repo, "seed-a-tree", &base_tree, &base).unwrap();
        let wrong_parent = &seed_commit(&repo, "seed-a-parent", &tree, &seed).unwrap();
        for (commit, task) in [
            (&wrong_tree, "seed-a-tree"),
            (&wrong_parent, "seed-a-parent"),
        ] {
            let e = gate(commit, Some(commit), BRIEF)
                .admit(read, |t: &str| {
                    assert_eq!(t, task);
                    sealing.seal(&board(&base), &names)
                })
                .unwrap_err();
            assert!(e.contains("is not the tree seed task"), "{e}");
        }
        refused(
            gate(&seed, Some(&seed), "always:\n  - keeps no copy\n"),
            true,
            "differ from the sealed intent",
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_seed_commit_names_its_task_once() {
        let (root, base) = repo("seedof");
        let repo = Repo::open(&root.join("repo")).unwrap();
        let tree = git_ok(
            &root.join("repo"),
            &["rev-parse", &format!("{base}^{{tree}}")],
        );
        let commit = seed_commit(&repo, "seed-9", &tree, &base).unwrap();
        assert_eq!(
            seed_of(&repo, &commit).unwrap(),
            SeedCommit {
                tree: tree.clone(),
                parents: vec![base.clone()],
                task: Some("seed-9".to_owned())
            }
        );
        assert_eq!(seed_of(&repo, &base).unwrap().task, None, "no trailer");
        assert!(seed_of(&repo, "nope").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #2048 review: a deleted baseline test file is still listed at the
    /// baseline, so its tests can't vanish behind a replacement's new ones.
    #[test]
    fn a_seal_that_deletes_a_baseline_test_file_fails_closed() {
        let (root, _) = repo("deleted");
        let dir = root.join("repo");
        std::fs::create_dir_all(dir.join("tests/frozen")).unwrap();
        std::fs::write(dir.join("tests/frozen/a.rs"), "fn old() {}\n").unwrap();
        git_ok(&dir, &["add", "."]);
        git_ok(
            &dir,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "a",
            ],
        );
        let base = git_ok(&dir, &["rev-parse", "HEAD"]);
        let repo = Repo::open(&dir).unwrap();
        let fz = frozen(&base);
        let sealing = Sealing {
            repo: &repo,
            root: &root.join("state/seal/seed-3"),
            baseline: &base,
            frozen: &fz,
            brief: BRIEF,
        };
        let delete = "diff --git a/tests/frozen/a.rs b/tests/frozen/a.rs\ndeleted file mode 100644\n--- a/tests/frozen/a.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-fn old() {}\n";
        let mut b = board(&base);
        b.texts.insert(ArtId(2), format!("{delete}{DIFF}"));
        let names = Names {
            runs: Cell::new(0),
            dirty: false,
        };
        let e = sealing.seal(&b, &names).unwrap_err();
        assert!(
            e.contains("pre-existing test \"old\" in \"tests/frozen/a.rs\" is no longer listed"),
            "{e}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_collect_run_that_changes_the_tree_fails_the_seal() {
        let (root, base) = repo("dirty");
        let repo = Repo::open(&root.join("repo")).unwrap();
        let fz = frozen(&base);
        let sealing = Sealing {
            repo: &repo,
            root: &root.join("state/seal/seed-2"),
            baseline: &base,
            frozen: &fz,
            brief: BRIEF,
        };
        let names = Names {
            runs: Cell::new(0),
            dirty: true,
        };
        let e = sealing.seal(&board(&base), &names).unwrap_err();
        assert!(e.contains("changed the tree"), "{e}");
        assert!(git(
            &[
                "-C",
                root.join("repo").to_str().unwrap(),
                "rev-parse",
                "--verify",
                "--quiet",
                "seed/seed-2"
            ],
            &[]
        )
        .is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_uncovered_line_or_an_unprotected_diff_fails_with_every_reason() {
        let (root, base) = repo("plan");
        let repo = Repo::open(&root.join("repo")).unwrap();
        let fz = frozen(&base);
        let brief = "always:\n  - keeps every copy\nnever:\n  - follows links\n";
        let sealing = Sealing {
            repo: &repo,
            root: &root.join("state/seal/seed-3"),
            baseline: &base,
            frozen: &fz,
            brief,
        };
        let mut b = board(&base);
        b.texts
            .insert(ArtId(2), DIFF.replace("tests/frozen/b.rs", "src/b.rs"));
        let names = Names {
            runs: Cell::new(0),
            dirty: false,
        };
        let e = sealing.seal(&b, &names).unwrap_err();
        assert!(e.contains("\"follows links\" has no survey claim"), "{e}");
        assert!(e.contains("touches unprotected \"src/b.rs\""), "{e}");
        assert_eq!(names.runs.get(), 0, "nothing collected");
        let _ = std::fs::remove_dir_all(&root);
    }
}
