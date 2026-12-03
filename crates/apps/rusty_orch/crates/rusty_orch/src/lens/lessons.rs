//! `rusty_orch lessons` (#599 §3, D58, D81, D286-D289): write each new
//! lesson of one BBP claims task to remind-me.
//!
//! The shell around [`orch_lens::lesson`]: every claim's history comes from
//! `bbp claims` and `bbp why --claim` (the host stays the only BBP reader,
//! D220), each done action mark's reference is resolved in `--repo-path`
//! and searched for a revert, and each lesson is saved to orch-store's
//! `lesson_written` table pending *before* it is sent, so a crash never
//! sends it twice. A row still pending on a later run is looked up in
//! remind-me, never resent blind; if it cannot be found it is reported
//! `unsure` and stays pending.
//!
//! All child processes run before the store is opened, so none inherits
//! its lock.

use std::path::{Path, PathBuf};
use std::time::Duration;

use orch_cli::{CommandRunner, StdCommand};
use orch_lens::lesson::{self, Change, Claim, Commit, Fired, Lesson, Rule, Sent, Step, Written};
use orch_lens::LensConfig;
use orch_store::Store;
use rusty_bbp::MsgId;
use rusty_serde::{Serialize, Value};

use super::remind_me::{self, HttpMemories, Memories, SendError, Token};
use crate::args::ArgsError;

pub const USAGE: &str = "usage: rusty_orch lessons --bbp <bbp binary> --dir <bbp dir> --task <task>\n           --state <orch state dir> --config <lens config> --repo-path <git repo>\n           [--remind-me <url>]\n\nWrite each new lesson of one BBP claims task to remind-me as a `learning`: a candidate\ndropped by the drop line with executed counter evidence, a candidate dropped by a human\n`choose`, and an accepted claim whose merge (its done action mark's reference, resolved in\n--repo-path) was reverted within 14 days. Each lesson is written once; prints one JSON line\nper lesson found and exits 1 when any is unsure, unsent or failed. --remind-me falls back\nto env REMIND_ME_URL and must be http:// to a loopback host; the API key is read only from env REMIND_ME_TOKEN.";

/// What to write.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub bbp: PathBuf,
    pub dir: PathBuf,
    pub task: String,
    pub state: PathBuf,
    pub config: PathBuf,
    pub repo: PathBuf,
    pub remind_me: Option<String>,
}

/// Parse `lessons --bbp … --dir … --task … --state … --config …
/// --repo-path … [--remind-me …]`.
pub fn options(argv: impl IntoIterator<Item = String>) -> Result<Options, ArgsError> {
    let mut args = argv.into_iter();
    if args.next().as_deref() != Some("lessons") {
        return Err(ArgsError::Help);
    }
    let mut slots: [(&str, Option<String>); 7] = [
        ("--bbp", None),
        ("--dir", None),
        ("--task", None),
        ("--state", None),
        ("--config", None),
        ("--repo-path", None),
        ("--remind-me", None),
    ];
    while let Some(arg) = args.next() {
        if matches!(arg.as_str(), "-h" | "--help") {
            return Err(ArgsError::Help);
        }
        let slot = slots
            .iter_mut()
            .find(|(f, _)| *f == arg)
            .map(|(_, v)| v)
            .ok_or_else(|| ArgsError::Usage(format!("unexpected argument {arg:?}")))?;
        if slot.is_some() {
            return Err(ArgsError::Usage(format!("duplicate {arg}")));
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or_else(|| ArgsError::Usage(format!("{arg} needs a value")))?;
        *slot = Some(value);
    }
    let [bbp, dir, task, state, config, repo, remind_me] = slots;
    let required = |(f, v): (&str, Option<String>)| {
        v.ok_or_else(|| ArgsError::Usage(format!("{f} is required")))
    };
    Ok(Options {
        bbp: required(bbp)?.into(),
        dir: required(dir)?.into(),
        task: required(task)?,
        state: required(state)?.into(),
        config: required(config)?.into(),
        repo: required(repo)?.into(),
        remind_me: remind_me.1,
    })
}

/// Reach remind-me from `--remind-me` or env, then [`run_with`] the real
/// `bbp` and `git`.
pub fn run(o: &Options) -> Result<String, String> {
    let url = o
        .remind_me
        .clone()
        .or_else(|| std::env::var(remind_me::URL_ENV).ok())
        .filter(|u| !u.is_empty())
        .ok_or_else(|| format!("--remind-me or env {} is required", remind_me::URL_ENV))?;
    let token = std::env::var(remind_me::TOKEN_ENV)
        .ok()
        .filter(|t| !t.is_empty())
        .map(Token);
    let mut memories = HttpMemories::new(&url, token)?;
    run_with(o, &StdCommand, &mut memories)
}

/// Find the task's lessons, then write each new one. An error (exit 1)
/// when any lesson is unsure, unsent or failed, carrying every line.
pub fn run_with(
    o: &Options,
    cmd: &dyn CommandRunner,
    memories: &mut dyn Memories,
) -> Result<String, String> {
    let text = std::fs::read_to_string(&o.config)
        .map_err(|e| format!("cannot read {}: {e}", o.config.display()))?;
    let config = LensConfig::parse(&text).map_err(|e| format!("{}: {e}", o.config.display()))?;
    let board = super::run::board(&o.dir, &o.task)?;
    let instance = lesson::instance(&board);
    let mut lines = Vec::new();
    let mut found = Vec::new();
    for id in claim_ids(cmd, &o.bbp, &o.dir, &o.task)? {
        let json = super::record::why_with(cmd, &o.bbp, &o.dir, &o.task, MsgId(id), None)?;
        let claim = claim(id, &json).map_err(|e| format!("bbp why --claim {id}: {e}"))?;
        let key = |t| lesson::key(&o.task, &instance, id, t);
        let fired = fire(cmd, &o.repo, &claim, &key, &mut lines)?;
        found.extend(fired.into_iter().map(|f| (claim.clone(), f)));
    }
    let mut store = Store::open(&o.state).map_err(|e| e.to_string())?;
    let taints = store.load_taints(&board).map_err(|e| e.to_string())?;
    let mut unresolved = 0;
    for (c, f) in &found {
        let class = lesson::class(&c.domains, &config, taints.of(MsgId(c.id)));
        let l = lesson::lesson(&o.task, &instance, c, f, class);
        let outcome = write(&mut store, &board, &l, memories);
        unresolved += usize::from(outcome.unresolved());
        lines.push(Line::of(&l.key, outcome));
    }
    let out = render(&lines)?;
    if unresolved > 0 {
        return Err(format!(
            "{out}{unresolved} lesson(s) unsure, unsent or failed"
        ));
    }
    Ok(out)
}

/// What became of one lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Sent now, under this memory id.
    Written(String),
    /// Written on an earlier run.
    Already(String),
    /// A pending row's lesson was found in remind-me and recorded.
    Found(String),
    /// A pending row's lesson is not in remind-me; it stays pending and is
    /// never resent.
    Unsure,
    /// The request provably never left; the next run sends it again.
    Unsent(String),
    Failed(String),
}

impl Outcome {
    /// Needs attention: the command exits 1.
    fn unresolved(&self) -> bool {
        matches!(self, Self::Unsure | Self::Unsent(_) | Self::Failed(_))
    }
}

/// Write `l` once: saved pending before any request byte (nothing is sent
/// if that fails), then sent, then saved written. A send that provably
/// never left is saved unsent and sent again next run; a pending row from
/// an earlier run is looked up, never resent.
pub fn write(store: &mut Store, board: &str, l: &Lesson, m: &mut dyn Memories) -> Outcome {
    let saved = match store.lesson(board, l.claim, l.trigger) {
        Ok(saved) => saved,
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    match saved.map(|w| w.sent) {
        Some(Sent::Written(id)) => Outcome::Already(id),
        Some(Sent::Pending) => match m.find(&l.key) {
            Ok(Some(id)) => mark(
                store,
                board,
                l,
                Sent::Written(id.clone()),
                Outcome::Found(id),
            ),
            Ok(None) => Outcome::Unsure,
            Err(e) => Outcome::Failed(e),
        },
        None | Some(Sent::Unsent) => send(store, board, l, m),
    }
}

fn send(store: &mut Store, board: &str, l: &Lesson, m: &mut dyn Memories) -> Outcome {
    if let Err(e) = store.save_lesson(board, &row(l, Sent::Pending)) {
        return Outcome::Failed(format!("not sent: {e}"));
    }
    match m.add(l) {
        Ok(id) => mark(
            store,
            board,
            l,
            Sent::Written(id.clone()),
            Outcome::Written(id),
        ),
        Err(SendError::Unsent(e)) => mark(store, board, l, Sent::Unsent, Outcome::Unsent(e)),
        Err(e @ SendError::Unknown(_)) => Outcome::Failed(e.to_string()),
    }
}

fn row(l: &Lesson, sent: Sent) -> Written {
    Written {
        claim: l.claim,
        trigger: l.trigger,
        rev: l.rev,
        sent,
    }
}

/// Save `l`'s row as `sent`, reporting `done`. A failed save leaves the row
/// pending, which is safe: it is looked up next run.
fn mark(store: &mut Store, board: &str, l: &Lesson, sent: Sent, done: Outcome) -> Outcome {
    match store.save_lesson(board, &row(l, sent)) {
        Ok(()) => done,
        Err(e) => Outcome::Failed(format!("{done:?} but its row stays pending: {e}")),
    }
}

/// One report line.
#[derive(Debug, Serialize)]
struct Line {
    key: String,
    outcome: &'static str,
    #[rusty_serde(skip_serializing_if = "Option::is_none")]
    memory_id: Option<String>,
    #[rusty_serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl Line {
    fn of(key: &str, o: Outcome) -> Self {
        let (outcome, memory_id, detail) = match o {
            Outcome::Written(id) => ("written", Some(id), None),
            Outcome::Already(id) => ("already", Some(id), None),
            Outcome::Found(id) => ("found", Some(id), None),
            Outcome::Unsure => ("unsure", None, None),
            Outcome::Unsent(e) => ("unsent", None, Some(e)),
            Outcome::Failed(e) => ("failed", None, Some(e)),
        };
        Self {
            key: key.to_owned(),
            outcome,
            memory_id,
            detail,
        }
    }

    fn skipped(key: String, detail: String) -> Self {
        Self {
            key,
            outcome: "skipped",
            memory_id: None,
            detail: Some(detail),
        }
    }
}

fn render(lines: &[Line]) -> Result<String, String> {
    let mut out = String::new();
    for l in lines {
        out.push_str(&rusty_serde::json::to_string(l).map_err(|e| e.to_string())?);
        out.push('\n');
    }
    Ok(out)
}

/// The triggers that fired on `c`. A merge whose reference does not
/// resolve is skipped and reported in `lines`.
fn fire(
    cmd: &dyn CommandRunner,
    repo: &Path,
    c: &Claim,
    key: &dyn Fn(lesson::Trigger) -> String,
    lines: &mut Vec<Line>,
) -> Result<Vec<Fired>, String> {
    let mut fired: Vec<Fired> = [lesson::drop_line(c), lesson::choose(c)]
        .into_iter()
        .flatten()
        .collect();
    for m in lesson::merges(c) {
        let Some(merged) = commit(cmd, repo, &m.reference)? else {
            let why = format!("reference {:?} does not resolve to a commit", m.reference);
            lines.push(Line::skipped(key(lesson::Trigger::Revert), why));
            continue;
        };
        let reverted = revert_of(cmd, repo, &merged.sha)?;
        if let Some(f) = reverted.and_then(|r| lesson::revert(&m, &merged, &r)) {
            fired.push(f);
            break;
        }
    }
    Ok(fired)
}

/// How long one `bbp claims` or `git` call may run.
const DEADLINE: Duration = Duration::from_secs(60);

/// `task`'s claim ids, from `bbp claims`.
pub(super) fn claim_ids(
    cmd: &dyn CommandRunner,
    bbp: &Path,
    dir: &Path,
    task: &str,
) -> Result<Vec<u64>, String> {
    let argv = [
        bbp.to_string_lossy().into_owned(),
        "claims".to_owned(),
        "--dir".to_owned(),
        dir.to_string_lossy().into_owned(),
        "--task".to_owned(),
        task.to_owned(),
    ];
    let out = output(cmd, &argv, "bbp claims")?;
    let v: Value = rusty_serde::json::from_str(&out).map_err(|e| format!("bbp claims: {e}"))?;
    let views = v.as_seq().ok_or("bbp claims: not an array")?;
    views
        .iter()
        .map(|c| id(&c["id"]).ok_or_else(|| "bbp claims: a claim has no id".to_owned()))
        .collect()
}

/// `reference`'s commit in `repo`, with its committer time; `None` when it
/// does not resolve (D286). A reference that looks like an option is
/// never passed to git.
fn commit(cmd: &dyn CommandRunner, repo: &Path, reference: &str) -> Result<Option<Commit>, String> {
    if reference.is_empty() || reference.starts_with('-') {
        return Ok(None);
    }
    let spec = format!("{reference}^{{commit}}");
    let resolved = git(cmd, repo, &["rev-parse", "--verify", "--quiet", &spec])?;
    let Some(sha) = resolved.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let time = git(cmd, repo, &["log", "-1", "--format=%ct", &sha])?
        .ok_or_else(|| format!("git log {sha} failed"))?;
    let time = time
        .parse()
        .map_err(|e| format!("git log {sha}: bad time {time:?}: {e}"))?;
    Ok(Some(Commit { sha, time }))
}

/// The earliest true revert of `merged`: a commit whose message carries
/// git's revert marker for it as a whole line ([`lesson::reverts`]) and
/// that descends from it. `git log --grep` only narrows the candidates: a
/// message that merely mentions the phrase is not a revert.
fn revert_of(cmd: &dyn CommandRunner, repo: &Path, merged: &str) -> Result<Option<Commit>, String> {
    let grep = format!("--grep=This reverts commit {merged}");
    let out = git(
        cmd,
        repo,
        &["log", "--fixed-strings", &grep, "--format=%H %ct"],
    )?
    .ok_or_else(|| format!("git log --grep {merged} failed"))?;
    // Newest first: the earliest revert is the last true one.
    for line in out.lines().rev() {
        let (sha, time) = line
            .split_once(' ')
            .ok_or_else(|| format!("git log: bad line {line:?}"))?;
        let body = git(cmd, repo, &["log", "-1", "--format=%B", sha])?
            .ok_or_else(|| format!("git log {sha} failed"))?;
        if !lesson::reverts(&body, merged) {
            continue;
        }
        let ancestry = ["merge-base", "--is-ancestor", merged, sha];
        if git(cmd, repo, &ancestry)?.is_none() {
            continue;
        }
        let time = time
            .parse()
            .map_err(|e| format!("git log: bad time {time:?}: {e}"))?;
        return Ok(Some(Commit {
            sha: sha.to_owned(),
            time,
        }));
    }
    Ok(None)
}

/// `git -C repo args…`'s trimmed stdout; `None` when git exits non-zero.
fn git(cmd: &dyn CommandRunner, repo: &Path, args: &[&str]) -> Result<Option<String>, String> {
    let mut argv = vec![
        "git".to_owned(),
        "-C".to_owned(),
        repo.to_string_lossy().into_owned(),
    ];
    argv.extend(args.iter().map(|a| (*a).to_owned()));
    let out = cmd
        .run_in(None, &argv, &[], DEADLINE, &[])
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if out.status != 0 {
        return Ok(None);
    }
    let text = String::from_utf8(out.stdout).map_err(|e| format!("git: {e}"))?;
    Ok(Some(text.trim().to_owned()))
}

fn output(cmd: &dyn CommandRunner, argv: &[String], what: &str) -> Result<String, String> {
    let out = cmd
        .run_in(None, argv, &[], DEADLINE, &[])
        .map_err(|e| format!("{what}: {e}"))?;
    if out.status != 0 {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{what}: {}", err.trim()));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("{what}: {e}"))
}

/// The [`Claim`] lessons read from `bbp why --claim` JSON.
///
/// # Errors
///
/// A message naming the first field that isn't what the history writes.
pub fn claim(claim_id: u64, json: &str) -> Result<Claim, String> {
    let v: Value = rusty_serde::json::from_str(json).map_err(|e| e.to_string())?;
    let body = &v["body"];
    let text = body["text"].as_str().ok_or("body has no text")?.to_owned();
    let answers = match body.get("answers") {
        None | Some(Value::Null) => None,
        Some(q) => Some(id(q).ok_or("body has an unreadable answers")?),
    };
    let domains = body["domains"]
        .as_seq()
        .ok_or("body has no domains")?
        .iter()
        .map(|d| d.as_str().map(str::to_owned).ok_or("a domain is not text"))
        .collect::<Result<_, _>>()?;
    let steps = v["steps"]
        .as_seq()
        .ok_or("no steps")?
        .iter()
        .map(step)
        .collect::<Result<_, _>>()?;
    Ok(Claim {
        id: claim_id,
        text,
        answers,
        domains,
        steps,
    })
}

fn step(v: &Value) -> Result<Step, String> {
    Ok(Step {
        rev: v["rev"].as_u64().ok_or("a step has no rev")?,
        epoch: v["epoch"]
            .as_u64()
            .and_then(|e| u32::try_from(e).ok())
            .ok_or("a step has no epoch")?,
        dropped: v["status"].as_str().ok_or("a step has no status")? == "Dropped",
        change: change(&v["change"])?,
    })
}

fn change(v: &Value) -> Result<Change, String> {
    if let Some(e) = v.get("Evidence") {
        return Ok(Change::Evidence {
            msg: id(&e["msg"]).ok_or("evidence has no msg")?,
            executed_counter: e["kind"].as_str() == Some("Executed")
                && e["direction"].as_str() == Some("Counter"),
            scoring: e["scoring"].as_bool().ok_or("evidence has no scoring")?,
        });
    }
    if let Some(s) = v.get("Status") {
        let woke = match s.get("woke") {
            None => Vec::new(),
            Some(w) => w
                .as_seq()
                .ok_or("woke is not a list")?
                .iter()
                .map(|m| id(m).ok_or("woke has an unreadable id"))
                .collect::<Result<_, _>>()?,
        };
        return Ok(Change::Status {
            rule: rule(&s["rule"])?,
            woke,
        });
    }
    if let Some(a) = v.get("Acting") {
        return Ok(Change::Acting {
            mark: a["mark"].as_u64().ok_or("acting has no mark")?,
            reference: a["reference"]
                .as_str()
                .ok_or("acting has no reference")?
                .to_owned(),
        });
    }
    if let Some(r) = v.get("ActionResult") {
        let mark = r["mark"].as_u64().ok_or("action result has no mark")?;
        return Ok(match r["outcome"].as_str() {
            Some("Done") => Change::Done { mark },
            Some(_) => Change::Other,
            None => return Err("action result has no outcome".to_owned()),
        });
    }
    Ok(Change::Other)
}

fn rule(v: &Value) -> Result<Rule, String> {
    if v.get("DropLine").is_some() {
        return Ok(Rule::DropLine);
    }
    if let Some(c) = v.get("Choose") {
        let question = id(&c["question"]).ok_or("choose has no question")?;
        return Ok(Rule::Choose { question });
    }
    Ok(Rule::Other)
}

/// A message id, as a number or `msg:N`.
fn id(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.strip_prefix("msg:")?.parse().ok())
}

#[cfg(test)]
mod tests;
