//! `rusty_orch builder start --card N` (#1892 slice 2): the board watcher's
//! command. It reads a Ready card, checks it is still startable (the watcher
//! is keyless and only a hint; orch decides), and plans the BBP task and
//! claim the card becomes: task `card-<n>`, the brief from the card's text,
//! one `claim` post. With `--live` (and `RUSTY_ORCH_LIVE_START=1`; the default
//! is a dry run) it then does it: [`begin`] takes exactly that card on the board
//! (`card_take` with `if_rev`: one write checks revision, project, approval,
//! holds, dependencies and the project's state, and refuses a card anyone holds),
//! opens the BBP task and posts the claim. Only a failure that proves nothing
//! began is undone, with `card_untake` at the acquisition revision; once a task
//! may exist the card stays claimed with a note. `run` then hands the claim to
//! `builder run`, which is the paid part. Restarts: `bbp open` refuses an
//! existing `card-<n>` task, so a second start fails closed.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use rusty_json::Value;

use crate::args::ArgsError;
use crate::board_watch::{summary, Board, HttpBoard};
use crate::builder;

pub const USAGE: &str = "usage: rusty_orch builder start --card <n> --board <http://host:port> --project <name> [--token-file <path>] [--dry-run]\n       rusty_orch builder start <config.json> --card <n> --board <url> --project <name> [--token-file <path>] --live\n           --expect-id <id> --expect-rev <n> --expect-brief-sha256 <hex> --roster <roster.json> --profiles <profiles.json> <builder run flags, except --task and --claim>\n\nRead Ready card <n>, check it is still startable and plan its run. Refuses when the project is paused or\narchived, when the board answers for a different card, or for a card that is not Ready, is claimed, lacks the\n`design-approved` tag, carries `needs-nano`, `gate:owner`, `parked` or `blocked`, or has a dependency not Done\n(#1892).\n\nBy default (or with --dry-run) it prints the plan as one JSON line (the BBP task `card-<n>`, the card's board `id`, its revision `rev`, `brief_sha256`, the brief made from the card's text\nand the claim to post) and writes nothing. With --live, which needs the dry run's `id`, `rev` and `brief_sha256` as --expect-id, --expect-rev and --expect-brief-sha256 (a card edited since is refused before anything is taken), and RUSTY_ORCH_LIVE_START=1 in the environment: take that exact card on the\nboard (exclusive, at the revision read, Ready to Building), open BBP task `card-<n>` with --roster and --profiles, post the claim, then\nrun `builder run` on it with the remaining flags (see `builder run --help`): that makes real model calls. A failure that proves nothing\nbegan returns the card to Ready; otherwise it is left claimed with a note. The board token is read from --token-file and is not\npassed to bbp.";

/// What `builder start` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub card: u64,
    pub board: String,
    pub project: String,
    pub token_file: Option<PathBuf>,
    /// `None` with `--dry-run`; else what the live start needs.
    pub live: Option<Live>,
}

/// What a start past the dry run needs beyond the board flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    pub roster: PathBuf,
    pub profiles: PathBuf,
    /// `builder run`'s options; its `task` and `claim` are placeholders until
    /// [`begin`] has made the claim.
    pub builder: builder::Options,
    /// The plan the operator reviewed in the dry run; a different one is refused before the take.
    pub expect: Expect,
}

/// The identity, revision and brief digest of the dry-run plan a live start must still match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expect {
    /// The card's board identity (its UUID): the same number and revision at another identity is refused.
    pub id: String,
    pub rev: u64,
    pub brief_sha256: String,
}

impl Options {
    pub fn dry_run(&self) -> bool {
        self.live.is_none()
    }
}

/// Parse `start --card … --board … [--token-file …] [--dry-run]`.
///
/// # Errors
///
/// [`ArgsError::Help`] for `-h`, else a usage error naming the problem.
pub fn options(argv: impl IntoIterator<Item = String>) -> Result<Options, ArgsError> {
    let usage = |m: String| ArgsError::Usage(m);
    let mut it = argv.into_iter();
    match it.next().as_deref() {
        Some("start") => {}
        _ => return Err(ArgsError::Help),
    }
    let (mut card, mut board, mut project, mut token_file) = (None, None, None, None);
    let (mut dry_run, mut live_flag) = (false, false);
    let (mut roster, mut profiles) = (None, None);
    let (mut expect_rev, mut expect_brief, mut expect_id) = (None, None, None);
    // Everything else is `builder run`'s: its config path and flags.
    let mut rest = Vec::new();
    while let Some(a) = it.next() {
        if a == "-h" || a == "--help" {
            return Err(ArgsError::Help);
        }
        if a == "--dry-run" || a == "--live" {
            (dry_run, live_flag) = (dry_run || a == "--dry-run", live_flag || a == "--live");
            continue;
        }
        if !a.starts_with('-') {
            rest.push(a);
            continue;
        }
        let v = it
            .next()
            .ok_or_else(|| usage(format!("{a} needs a value")))?;
        match a.as_str() {
            "--card" => {
                let n = v.trim_start_matches('#').parse::<u64>();
                card = Some(n.map_err(|_| usage(format!("--card {v:?} is not a number")))?);
            }
            "--board" => board = Some(v),
            "--project" => project = Some(v),
            "--token-file" => token_file = Some(PathBuf::from(v)),
            "--roster" => roster = Some(PathBuf::from(v)),
            "--profiles" => profiles = Some(PathBuf::from(v)),
            "--expect-rev" => {
                let n = v.parse::<u64>();
                expect_rev =
                    Some(n.map_err(|_| usage(format!("--expect-rev {v:?} is not a number")))?);
            }
            "--expect-brief-sha256" => expect_brief = Some(v),
            "--expect-id" => expect_id = Some(v),
            _ => rest.extend([a, v]),
        }
    }
    let card = card.ok_or_else(|| usage("--card is required".into()))?;
    if dry_run && live_flag {
        return Err(usage("--dry-run and --live exclude each other".into()));
    }
    let live = match !live_flag {
        true => match rest.first() {
            Some(extra) => return Err(usage(format!("unknown argument {extra}"))),
            None if expect_rev.is_some() || expect_brief.is_some() || expect_id.is_some() => {
                return Err(usage(
                    "--expect-id, --expect-rev and --expect-brief-sha256 are for --live".into(),
                ))
            }
            None => None,
        },
        false => {
            let need = |v: Option<PathBuf>, f: &str| {
                v.ok_or_else(|| usage(format!("{f} is required with --live")))
            };
            let argv = ["run".to_owned()].into_iter().chain(rest).chain([
                "--task".to_owned(),
                format!("card-{card}"),
                "--claim".to_owned(),
                "0".to_owned(),
            ]);
            let (roster, profiles) = (need(roster, "--roster")?, need(profiles, "--profiles")?);
            let builder = builder::options(argv)?;
            let brief_sha256 = expect_brief
                .ok_or_else(|| usage("--expect-brief-sha256 is required with --live".into()))?;
            if brief_sha256.len() != 64
                || !brief_sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(usage(
                    "--expect-brief-sha256 must be 64 lowercase hex digits".into(),
                ));
            }
            let rev =
                expect_rev.ok_or_else(|| usage("--expect-rev is required with --live".into()))?;
            let id = expect_id
                .filter(|v| !v.is_empty() && !v.contains(char::is_whitespace))
                .ok_or_else(|| {
                    usage(
                        "--expect-id is required with --live (the card's id from the dry run)"
                            .into(),
                    )
                })?;
            Some(Live {
                roster,
                profiles,
                builder,
                expect: Expect {
                    id,
                    rev,
                    brief_sha256,
                },
            })
        }
    };
    Ok(Options {
        card,
        board: board.ok_or_else(|| usage("--board is required".into()))?,
        project: project.ok_or_else(|| usage("--project is required".into()))?,
        token_file,
        live,
    })
}

/// The card's text, as `card_get` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardText {
    /// The card's id and revision as read: what the take is fenced on.
    pub id: String,
    pub rev: u64,
    pub number: u64,
    pub project: String,
    pub title: String,
    pub sections: Vec<(&'static str, String)>,
}

impl CardText {
    fn read(card: &Value) -> Option<Self> {
        let field = |k: &str| card.get(k)?.as_str().map(|s| s.trim().to_owned());
        let sections = [
            ("Summary", "summary"),
            ("Why", "why"),
            ("Body", "body"),
            ("Scope", "scope"),
            ("Acceptance", "acceptance"),
            ("Prompt", "prompt"),
        ]
        .into_iter()
        .filter_map(|(h, k)| field(k).filter(|s| !s.is_empty()).map(|s| (h, s)))
        .collect();
        Some(Self {
            id: field("id")?,
            rev: card.get("rev")?.as_u64()?,
            number: card.get("number")?.as_u64()?,
            project: field("project")?,
            title: field("title")?,
            sections,
        })
    }
}

/// What the card becomes in BBP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The card's id and revision the plan was read at; the take names both.
    pub id: String,
    pub rev: u64,
    pub project: String,
    /// The BBP task id; the card number makes it unique, so a restart's
    /// `bbp open` refuses it rather than making a second claim.
    pub task: String,
    /// The brief artifact: the card's text.
    pub brief: String,
    /// The claim's text.
    pub claim: String,
}

/// The plan for `card`; pure.
pub fn plan(card: &CardText) -> Plan {
    let mut brief = format!("# Card #{}: {}\n", card.number, card.title);
    for (heading, text) in &card.sections {
        brief.push_str(&format!("\n## {heading}\n\n{text}\n"));
    }
    Plan {
        id: card.id.clone(),
        rev: card.rev,
        project: card.project.clone(),
        task: format!("card-{}", card.number),
        brief,
        claim: format!(
            "Card #{}: {}. Build it in this repo as the brief says, with a test for each \
             acceptance item.",
            card.number, card.title
        ),
    }
}

impl Plan {
    /// The brief's sha256, which a live start is bound to (`--expect-brief-sha256`).
    pub fn brief_sha256(&self) -> String {
        rusty_bbp::Sha256::of(self.brief.as_bytes()).hex()
    }

    fn json(&self) -> String {
        let mut v = Value::object();
        v.insert("task", self.task.as_str())
            .insert("id", self.id.as_str())
            .insert("rev", self.rev)
            .insert("brief_sha256", self.brief_sha256())
            .insert("brief", self.brief.as_str())
            .insert("claim", self.claim.as_str());
        v.to_json_string()
    }
}

/// Read, check and plan one card; the board is only read. Missing or
/// contradictory evidence refuses: a closed project, a reply for another
/// card, a card that is not startable now, or a dependency not Done.
///
/// # Errors
///
/// A board failure, an unreadable card, or a card that may not start.
pub fn prepare(
    board: &mut dyn Board,
    get: &dyn Fn(u64) -> Result<Value, String>,
    project: &str,
    number: u64,
) -> Result<Plan, String> {
    if !board.project_open()? {
        return Err("the project is paused or archived".into());
    }
    // The card is read before and after the fresh check; both reads and the
    // check must show one card, or the plan could rest on stale evidence.
    let first = get(number)?;
    let (now, deps_done) = board.fresh(number)?;
    if now.number != number {
        return Err(format!(
            "asked for card #{number}, the board answered for #{}",
            now.number
        ));
    }
    if !now.startable() {
        return Err(format!(
            "card #{number} is not startable: it must be ready, unclaimed, tagged design-approved and free of \
             needs-nano, gate:owner, parked and blocked"
        ));
    }
    if !deps_done {
        return Err(format!("card #{number} has a dependency that is not Done"));
    }
    if get(number)? != first {
        return Err(format!("card #{number} changed while it was being read"));
    }
    let card = first.get("card").ok_or("card_get: no card in the reply")?;
    if summary(card).as_ref() != Some(&now) {
        return Err(format!("card #{number} read twice with different evidence"));
    }
    let text = CardText::read(card).ok_or("card_get: the card has no title or number")?;
    if text.number != number {
        return Err(format!(
            "asked for card #{number}, card_get answered for #{}",
            text.number
        ));
    }
    if text.project != project {
        return Err(format!(
            "card #{number} is in project {:?}, not {project:?}",
            text.project
        ));
    }
    Ok(plan(&text))
}

/// Refuses a plan other than the one reviewed in the dry run: a card edited since (new revision or brief)
/// is not started. Pure and read-only; `run` calls it before the take, so a mismatch writes nothing.
///
/// # Errors
///
/// A different revision or brief than the reviewed one.
pub fn matches_review(plan: &Plan, expect: &Expect) -> Result<(), String> {
    if plan.id != expect.id {
        return Err(format!(
            "card is a different board record than the dry run's: id {:?} now, reviewed {:?} (nothing was taken)",
            plan.id, expect.id
        ));
    }
    if plan.rev != expect.rev {
        return Err(format!(
            "card changed since the dry run: revision {} now, reviewed {} (nothing was taken)",
            plan.rev, expect.rev
        ));
    }
    if plan.brief_sha256() != expect.brief_sha256 {
        return Err("the card's brief changed since the dry run (nothing was taken)".into());
    }
    Ok(())
}

/// What `card_take` did, as far as `start` can prove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Take {
    /// Taken exclusively; the acquisition revision (what an undo is fenced on).
    Taken(u64),
    /// The card was read again at the planned revision, Ready and unclaimed:
    /// nothing was acquired.
    NotTaken(String),
    /// The write's outcome is unknown (a lost reply, say) and the card is no
    /// longer Ready and unclaimed: it may be held by this start.
    Unknown(String),
}

/// The board writes `start` makes, as the orchestrator's credential.
pub trait Claims {
    /// Take exactly the planned card, exclusively, at the planned revision
    /// (`card_take` with `if_rev`).
    fn take(&mut self, plan: &Plan, card: u64) -> Take;
    /// The card as the board states it now (`card_get`).
    fn read(&mut self, card: u64) -> Result<Value, String>;
    /// Undo the take (`card_untake`): back to Ready, only while the card is
    /// still at the acquisition revision `rev` and this credential holds it.
    fn untake(&mut self, plan: &Plan, card: u64, rev: u64) -> Result<(), String>;
    /// Leave a note on the card.
    fn note(&mut self, card: u64, text: &str) -> Result<(), String>;
}

/// How opening a card's BBP task went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    Opened,
    /// The task is readable: another start owns it.
    Exists,
    /// Nothing was opened: the failure came before the task existed.
    Failed(String),
}

/// The BBP task a card becomes.
pub trait Bbp {
    /// Open task `plan.task` with the plan's brief and assign the roles.
    /// [`Open::Exists`] when the task already exists: another start owns it;
    /// [`Open::Failed`] only when nothing was opened. An `Err` is ambiguous: the
    /// task may exist.
    fn open(&mut self, plan: &Plan) -> Result<Open, String>;
    /// Post the plan's claim; its message id.
    fn post_claim(&mut self, plan: &Plan) -> Result<u64, String>;
}

/// A start proven not to have begun: undo the take at its acquisition revision
/// first (a note would move the revision), then say so on the card. When the
/// undo cannot be shown to have worked, the card is left claimed and the note
/// says so: nothing unfenced is tried.
fn abandon(claims: &mut dyn Claims, plan: &Plan, card: u64, rev: u64, why: &str) -> String {
    match claims.untake(plan, card, rev) {
        Ok(()) => {
            let _ = claims.note(
                card,
                &format!("Orch could not start this card ({why}); it is back in Ready."),
            );
            format!("{why} (card #{card} is back in Ready)")
        }
        Err(e) => {
            let _ = claims.note(
                card,
                &format!("Orch could not start this card ({why}) and could not return it to Ready ({e}); it is left claimed."),
            );
            format!("{why} (card #{card} could not be returned to Ready: {e}; it is left claimed)")
        }
    }
}

/// Leave the card claimed, with a note, for a start whose outcome is unclear.
fn stop(claims: &mut dyn Claims, card: u64, why: &str) -> String {
    let _ = claims.note(
        card,
        &format!("Orch stopped this start ({why}). The card is left claimed; nothing was undone."),
    );
    format!("{why}; card #{card} is left claimed and nothing was undone")
}

/// Take the card exclusively at the revision `plan` was read at (the board
/// checks revision, project, approval, holds, dependencies and the project's
/// state in the same write), open its task and post its claim. Only a failure
/// that proves nothing began (the take's own refusal, or `bbp open` failing
/// before the task existed) is undone, and only at the acquisition revision.
/// Anything after the task exists, or an unknown take, leaves the card claimed
/// for a person: no claim is released that may be active.
///
/// # Errors
///
/// The step that failed, with what was and was not done.
pub fn begin(
    plan: &Plan,
    card: u64,
    claims: &mut dyn Claims,
    bbp: &mut dyn Bbp,
) -> Result<u64, String> {
    let rev = match claims.take(plan, card) {
        Take::Taken(rev) => rev,
        Take::NotTaken(why) => return Err(why),
        Take::Unknown(why) => {
            return Err(format!(
                "card_take's outcome is unknown ({why}); card #{card} may be held: check the board, nothing was cleaned up"
            ))
        }
    };
    match bbp.open(plan) {
        // Another start made the task first and owns the card: leave both.
        Ok(Open::Exists) => {
            let why = format!(
                "task {} already exists: another start owns this card",
                plan.task
            );
            let _ = claims.note(card, &format!("Orch did not start this card: {why}."));
            Err(why)
        }
        Ok(Open::Failed(why)) => Err(abandon(claims, plan, card, rev, &why)),
        Err(why) => Err(stop(claims, card, &format!("the task may exist: {why}"))),
        Ok(Open::Opened) => match bbp.post_claim(plan) {
            Ok(id) => {
                // A lost note is not a reason to stop.
                let _ = claims.note(
                    card,
                    &format!(
                        "Orch opened task {} and posted claim {id}; starting the builder.",
                        plan.task
                    ),
                );
                Ok(id)
            }
            Err(why) => Err(stop(
                claims,
                card,
                &format!("the task is open and a claim may have been issued: {why}"),
            )),
        },
    }
}

/// `builder run`'s result for a started card. The task and claim exist by
/// now, so a failure never returns the card to Ready: it stays claimed, with a
/// note, for `builder rerun` or a person.
fn after_run(
    result: Result<String, String>,
    card: u64,
    claims: &mut dyn Claims,
) -> Result<String, String> {
    let Err(why) = result else {
        return result;
    };
    let _ = claims.note(
        card,
        &format!("builder run failed; the card is left claimed with its task and claim: {why}"),
    );
    Err(why)
}

/// `card_take` and `card_untake` (fenced) and `card_comment` over Millboard's HTTP API.
struct HttpClaims {
    board: crate::millboard::HttpMillboard,
}

impl HttpClaims {
    fn call(&self, op: &str, card: u64, extra: &[(&str, &str)]) -> Result<Value, String> {
        let mut args = Value::object();
        args.insert("id", card.to_string());
        for (k, v) in extra {
            args.insert(*k, *v);
        }
        self.board.call(op, &args)
    }

    /// The card now, as a summary.
    fn state(&mut self, card: u64) -> Option<crate::board_watch::Summary> {
        crate::board_watch::summary(&self.read(card).ok()?)
    }
}

fn strings(v: &[&str]) -> Value {
    let mut a = Value::array();
    v.iter().for_each(|s| {
        a.push(*s);
    });
    a
}

/// The acquisition revision, when `reply` is the planned card, taken and claimed.
fn taken(reply: &Value, plan: &Plan, card: u64) -> Option<u64> {
    let s = reply.get("card").and_then(crate::board_watch::summary)?;
    (s.number == card && s.id == plan.id && s.column == "building" && s.claimed && s.rev > plan.rev)
        .then_some(s.rev)
}

/// Whether the card, read again after a take that did not clearly succeed, is
/// exactly as planned: Ready, unclaimed, at the planned revision.
fn untouched(now: Option<&crate::board_watch::Summary>, plan: &Plan) -> bool {
    now.is_some_and(|s| s.id == plan.id && s.column == "ready" && !s.claimed && s.rev == plan.rev)
}

/// Whether `now` shows the planned card back in Ready and unclaimed.
fn returned(now: Option<&crate::board_watch::Summary>, plan: &Plan) -> bool {
    now.is_some_and(|s| s.id == plan.id && s.column == "ready" && !s.claimed)
}

impl Claims for HttpClaims {
    fn take(&mut self, plan: &Plan, card: u64) -> Take {
        let mut args = Value::object();
        args.insert("id", plan.id.as_str())
            .insert("project", plan.project.as_str())
            .insert("if_rev", plan.rev)
            .insert("require_tags", strings(&[crate::board_watch::APPROVED]))
            .insert("forbid_tags", strings(crate::board_watch::HOLDS));
        let failed = match self.board.call("card_take", &args) {
            Ok(reply) => match taken(&reply, plan, card) {
                Some(rev) => return Take::Taken(rev),
                None => format!("card_take did not give card #{card} as taken"),
            },
            Err(e) => e,
        };
        // Whatever went wrong, only the card itself says whether it was taken.
        match untouched(self.state(card).as_ref(), plan) {
            true => Take::NotTaken(failed),
            false => Take::Unknown(failed),
        }
    }

    fn read(&mut self, card: u64) -> Result<Value, String> {
        let reply = self.call("card_get", card, &[])?;
        reply
            .get("card")
            .cloned()
            .ok_or_else(|| "card_get: no card in the reply".into())
    }

    fn untake(&mut self, plan: &Plan, card: u64, rev: u64) -> Result<(), String> {
        let mut args = Value::object();
        args.insert("id", plan.id.as_str()).insert("if_rev", rev);
        let failed = match self.board.call("card_untake", &args) {
            Ok(reply)
                if returned(
                    reply
                        .get("card")
                        .and_then(crate::board_watch::summary)
                        .as_ref(),
                    plan,
                ) =>
            {
                return Ok(())
            }
            Ok(_) => format!("card_untake did not return card #{card} to Ready"),
            Err(e) => e,
        };
        // An ambiguous reply is settled by the card, never by a second write.
        match returned(self.state(card).as_ref(), plan) {
            true => Ok(()),
            false => Err(failed),
        }
    }

    fn note(&mut self, card: u64, text: &str) -> Result<(), String> {
        self.call("card_comment", card, &[("text", text)]).map(drop)
    }
}

/// `bbp` run as a child process, as the toy run does (`1318-toy-run.sh`
/// step 5). The board's token is not passed on.
struct BbpCli {
    bbp: PathBuf,
    dir: PathBuf,
    repo: PathBuf,
    scratch: PathBuf,
    roster: PathBuf,
    profiles: PathBuf,
}

impl BbpCli {
    fn command(&self) -> Command {
        let mut c = Command::new(&self.bbp);
        c.env_remove(orch_cli::BOARD_TOKEN_ENV).stdin(Stdio::null());
        c
    }

    fn run(&self, mut c: Command) -> Result<String, String> {
        let out = c.output().map_err(|e| format!("bbp: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        match out.status.success() {
            true => Ok(text),
            false => Err(format!(
                "bbp {:?}: {}",
                c.get_args().next().unwrap_or_default(),
                String::from_utf8_lossy(&out.stderr).trim()
            )),
        }
    }
}

impl Bbp for BbpCli {
    fn open(&mut self, plan: &Plan) -> Result<Open, String> {
        let brief = self.scratch.join(format!("{}.brief.md", plan.task));
        if let Err(e) = std::fs::write(&brief, &plan.brief) {
            return Ok(Open::Failed(format!("brief {}: {e}", brief.display())));
        }
        let mut c = self.command();
        c.args(["open", "--mode", "claims", "--dir"])
            .arg(&self.dir)
            .args(["--task", &plan.task, "--repo"])
            .arg(&self.repo)
            .arg("--brief")
            .arg(&brief)
            .arg("--roster")
            .arg(&self.roster)
            .arg("--profiles")
            .arg(&self.profiles);
        // `bbp` never starting is the one failure that proves no task was made.
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = match c.spawn() {
            Ok(child) => child,
            Err(e) => return Ok(Open::Failed(format!("bbp did not start: {e}"))),
        };
        // Past the spawn, a failed wait or read proves nothing about the task.
        let out = child
            .wait_with_output()
            .map_err(|e| format!("bbp open started but its result is unknown: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        let opened = match (out.status.success(), text.contains("ejected")) {
            (true, false) => Ok(()),
            (true, true) => Err(format!("bbp open was refused: {}", text.trim())),
            (false, _) => Err(format!("bbp open: {stderr}")),
        };
        if let Err(why) = opened {
            let mut probe = self.command();
            probe
                .args(["card", "--dir"])
                .arg(&self.dir)
                .args(["--task", &plan.task]);
            return open_failed(why, self.run(probe));
        }
        for (role, vendor) in [("claude-builder", "claude"), ("architect", "fixture")] {
            let mut c = self.command();
            c.args(["assign", "--dir"]).arg(&self.dir).args([
                "--task",
                &plan.task,
                "--role",
                role,
                "--principal",
                role,
                "--vendor",
                vendor,
            ]);
            let assigned = self.run(c)?;
            if let Some(why) = rejected(&assigned) {
                return Err(format!("bbp assign {role} was refused: {why}"));
            }
        }
        Ok(Open::Opened)
    }

    fn post_claim(&mut self, plan: &Plan) -> Result<u64, String> {
        let mut c = self.command();
        c.args(["card", "--dir"])
            .arg(&self.dir)
            .args(["--task", &plan.task]);
        let card = Value::parse(&self.run(c)?).map_err(|e| format!("bbp card: {e}"))?;
        let brief = card
            .get("brief")
            .and_then(Value::as_u64)
            .ok_or("bbp card: no brief id")?;
        let mut c = self.command();
        c.arg("mcp")
            .env("BBP_DIR", &self.dir)
            .env("BBP_TASK", &plan.task)
            .env("BBP_PRINCIPAL", "architect")
            .env("BBP_SESSION", "yes")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("bbp mcp: {e}"))?;
        let mut stdin = child.stdin.take().ok_or("bbp mcp: no stdin")?;
        std::io::Write::write_all(&mut stdin, claim_request(plan, brief).as_bytes())
            .map_err(|e| format!("bbp mcp: {e}"))?;
        drop(stdin);
        let out = child
            .wait_with_output()
            .map_err(|e| format!("bbp mcp: {e}"))?;
        posted(&String::from_utf8_lossy(&out.stdout))
    }
}

/// What a failed `bbp open` means, given the `bbp card` probe made afterwards: a task
/// that can be read exists (another start owns it); a probe that fails proves nothing
/// (an unreadable log fails it too), so the outcome stays ambiguous.
fn open_failed(why: String, probe: Result<String, String>) -> Result<Open, String> {
    match probe {
        Ok(_) => Ok(Open::Exists),
        Err(e) => Err(format!(
            "{why}; whether the task exists could not be checked: {e}"
        )),
    }
}

/// Why `bbp` refused, when its output says so: it exits successfully for a
/// serialized `Rejected` response, so the output has to be read.
fn rejected(output: &str) -> Option<String> {
    output
        .contains("Rejected")
        .then(|| output.trim().to_owned())
}

/// The JSON-RPC lines that post `plan`'s claim on `brief`, as the toy run
/// does: initialize, initialized, then the `post` call (id 2).
fn claim_request(plan: &Plan, brief: u64) -> String {
    let strings = |v: &[String]| {
        let mut a = Value::array();
        v.iter().for_each(|s| {
            a.push(s.as_str());
        });
        a
    };
    let mut args = Value::object();
    args.insert("op", format!("{}-claim", plan.task))
        .insert("kind", "claim")
        .insert("text", plan.claim.as_str())
        .insert("domains", strings(&["card".to_owned()]))
        .insert("stakes", "low")
        .insert("reversible", true)
        .insert("deps", Value::array())
        .insert("refs", strings(&[format!("art:{brief}")]));
    let mut params = Value::object();
    params.insert("name", "post").insert("arguments", args);
    let mut call = Value::object();
    call.insert("jsonrpc", "2.0")
        .insert("id", 2u64)
        .insert("method", "tools/call")
        .insert("params", params);
    format!(
        "{}\n{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"orch-start","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        call.to_json_string()
    )
}

/// The claim's message id from `bbp mcp`'s output: the `Posted` field of the
/// reply with id 2. Anything else is a refusal.
fn posted(output: &str) -> Result<u64, String> {
    for line in output.lines() {
        let Ok(v) = Value::parse(line) else { continue };
        if v.get("id").and_then(Value::as_u64) != Some(2) {
            continue;
        }
        let text = v
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(|c| c.get_index(0))
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str)
            .ok_or("bbp mcp: the post reply has no text")?;
        return Value::parse(text)
            .ok()
            .and_then(|t| t.get("Posted").and_then(Value::as_u64))
            .ok_or_else(|| format!("the claim was refused: {text}"));
    }
    Err("bbp mcp: no reply to the claim".into())
}

/// The environment variable that must be `1` for a live start: execution stays off
/// until the operator turns it on for that process.
pub const LIVE_ENV: &str = "RUSTY_ORCH_LIVE_START";

/// Refuse a live start unless [`LIVE_ENV`] is `1`.
fn live_enabled(value: Option<&str>) -> Result<(), String> {
    match value {
        Some("1") => Ok(()),
        _ => Err(format!(
            "a live start is disabled: set {LIVE_ENV}=1 for it (it makes paid model calls and needs the owner's go)"
        )),
    }
}

/// Run `builder start`.
///
/// # Errors
///
/// As [`prepare`] and [`begin`]; past the dry run, as `builder run`.
pub fn run(o: &Options) -> Result<String, String> {
    if o.live.is_some() {
        live_enabled(std::env::var(LIVE_ENV).ok().as_deref())?;
    }
    let board = || HttpBoard {
        url: o.board.clone(),
        project: o.project.clone(),
        token_file: o.token_file.clone(),
    };
    let reader = board();
    let read = |n: u64| {
        let mut args = Value::object();
        args.insert("id", n.to_string());
        reader.call("card_get", &args)
    };
    let plan = prepare(&mut board(), &read, &o.project, o.card)?;
    let Some(live) = &o.live else {
        return Ok(format!("{}\n", plan.json()));
    };
    let token = match &o.token_file {
        Some(f) => Some(crate::millboard::Token(
            std::fs::read_to_string(f)
                .map_err(|e| format!("token file {}: {e}", f.display()))?
                .trim()
                .to_owned(),
        )),
        None => None,
    };
    let mut claims = HttpClaims {
        board: crate::millboard::HttpMillboard::new(crate::millboard::BoardAccess {
            url: o.board.clone(),
            token,
            actor: None,
            role: None,
        })?,
    };
    matches_review(&plan, &live.expect)?;
    // What a start needs on disk is checked before the card is taken.
    for f in [&live.roster, &live.profiles] {
        std::fs::metadata(f).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    let b = &live.builder;
    let scratch = b.state.join("start");
    std::fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let mut bbp = BbpCli {
        bbp: b.bbp.clone(),
        dir: b.dir.clone(),
        repo: b.repo.clone(),
        scratch,
        roster: live.roster.clone(),
        profiles: live.profiles.clone(),
    };
    let claim = begin(&plan, o.card, &mut claims, &mut bbp)?;
    let mut opts = b.clone();
    opts.task = plan.task.clone();
    opts.claim = rusty_bbp::MsgId(claim);
    after_run(builder::run(&opts), o.card, &mut claims)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board_watch::Summary;

    /// A fake board answering from one card's JSON.
    struct Fake {
        open: bool,
        deps: bool,
        card: Value,
    }
    /// `get` answers: the first read, then every later one.
    struct Reads(std::cell::Cell<u32>, Value, Value);
    impl Reads {
        fn get(&self, _: u64) -> Result<Value, String> {
            let n = self.0.get();
            self.0.set(n + 1);
            Ok(if n == 0 {
                self.1.clone()
            } else {
                self.2.clone()
            })
        }
    }
    impl Board for Fake {
        fn project_open(&mut self) -> Result<bool, String> {
            Ok(self.open)
        }
        fn ready(&mut self) -> Result<Vec<Summary>, String> {
            Ok(vec![])
        }
        fn fresh(&mut self, _: u64) -> Result<(Summary, bool), String> {
            Ok((
                summary(self.card.get("card").unwrap()).ok_or("unreadable")?,
                self.deps,
            ))
        }
    }

    fn card(number: u64, column: &str, claim: &str, tags: &[&str]) -> Value {
        let json = format!(
            r#"{{"card":{{"number":{number},"project":"p","title":"Do it","column":"{column}",
            "claim":{claim},"tags":{tags:?},"id":"u{number}","rev":1,"deps":[],"summary":"S","body":"B","acceptance":"A","scope":"","prompt":""}}}}"#
        );
        Value::parse(&json).expect("fixture json")
    }

    fn run_with(open: bool, deps: bool, c: Value) -> Result<Plan, String> {
        let get = c.clone();
        let mut b = Fake {
            open,
            deps,
            card: c,
        };
        prepare(&mut b, &move |_| Ok(get.clone()), "p", 7)
    }

    fn go(c: Value) -> Result<Plan, String> {
        run_with(true, true, c)
    }

    const OK: [&str; 1] = ["design-approved"];

    #[test]
    fn options_need_card_board_and_project() {
        let a = |s: &[&str]| options(s.iter().map(|s| (*s).to_owned()));
        assert!(matches!(
            a(&["start", "--board", "http://x", "--project", "p"]),
            Err(ArgsError::Usage(_))
        ));
        assert!(matches!(
            a(&["start", "--card", "7", "--board", "http://x"]),
            Err(ArgsError::Usage(_))
        ));
        assert!(matches!(
            a(&["start", "--card", "x", "--board", "b", "--project", "p"]),
            Err(ArgsError::Usage(_))
        ));
        let o = a(&[
            "start",
            "--card",
            "#12",
            "--board",
            "http://x",
            "--project",
            "p",
            "--dry-run",
        ])
        .unwrap();
        assert_eq!((o.card, o.dry_run(), o.project.as_str()), (12, true, "p"));
    }

    fn reviewed(p: &Plan) -> Expect {
        Expect {
            id: p.id.clone(),
            rev: p.rev,
            brief_sha256: p.brief_sha256(),
        }
    }

    #[test]
    fn the_dry_run_plan_names_the_revision_and_brief_digest() {
        let p = go(card(7, "ready", "null", &OK)).unwrap();
        let json = p.json();
        assert!(json.contains("\"id\":\"u7\""), "{json}");
        assert!(json.contains("\"rev\":1"), "{json}");
        assert!(
            json.contains(&format!("\"brief_sha256\":\"{}\"", p.brief_sha256())),
            "{json}"
        );
    }

    /// Same number, revision and brief, but another board record (a deleted and recreated card).
    #[test]
    fn the_same_number_revision_and_brief_at_another_board_identity_is_refused() {
        let p = go(card(7, "ready", "null", &OK)).unwrap();
        let other = Plan {
            id: "someone-else".into(),
            ..p.clone()
        };
        let e = matches_review(&other, &reviewed(&p)).unwrap_err();
        assert!(
            e.contains("different board record") && e.contains("nothing was taken"),
            "{e}"
        );
    }

    #[test]
    fn an_unchanged_card_matches_its_review() {
        let p = go(card(7, "ready", "null", &OK)).unwrap();
        assert_eq!(matches_review(&p, &reviewed(&p)), Ok(()));
    }

    /// N to N+1: same number, Ready, approval and deps; only the revision and text moved on while RUN waited.
    #[test]
    fn a_scope_edit_during_the_wait_is_refused_before_any_take_or_write() {
        let before = go(card(7, "ready", "null", &OK)).unwrap();
        let review = reviewed(&before);
        let edited = card(7, "ready", "null", &OK);
        let edited = Value::parse(
            &edited
                .to_json_string()
                .replace("\"rev\":1", "\"rev\":2")
                .replace(
                    "\"acceptance\":\"A\"",
                    "\"acceptance\":\"A, and also drop the table\"",
                ),
        )
        .unwrap();
        let after = go(edited).expect("the card is still startable: only the plan moved");
        let e = matches_review(&after, &review).unwrap_err();
        assert!(
            e.contains("revision 2 now, reviewed 1") && e.contains("nothing was taken"),
            "{e}"
        );
        // The same revision with a changed brief is refused too.
        let same_rev = Plan {
            brief: format!("{}\nand more", after.brief),
            ..before.clone()
        };
        assert!(matches_review(&same_rev, &review)
            .unwrap_err()
            .contains("brief changed"));
    }

    #[test]
    fn approved_ready_card_becomes_task_and_claim() {
        let p = go(card(7, "ready", "null", &OK)).unwrap();
        assert_eq!(p.task, "card-7");
        assert!(p.brief.starts_with("# Card #7: Do it\n"));
        assert!(p.brief.contains("## Acceptance\n\nA\n") && !p.brief.contains("## Scope"));
        assert!(p.claim.starts_with("Card #7: Do it."));
    }

    #[test]
    fn refuses_a_card_that_may_not_start() {
        for c in [
            card(7, "building", "null", &OK),
            card(7, "ready", r#""someone""#, &OK),
            card(7, "ready", "null", &[]),
            card(7, "ready", "null", &["design-approved", "needs-nano"]),
            card(7, "ready", "null", &["design-approved", "gate:owner"]),
            card(7, "ready", "null", &["design-approved", "parked"]),
            card(7, "ready", "null", &["design-approved", "blocked"]),
        ] {
            assert!(go(c).unwrap_err().contains("not startable"));
        }
    }

    #[test]
    fn refuses_missing_or_contradictory_evidence() {
        let ready = || card(7, "ready", "null", &OK);
        assert!(run_with(true, false, ready())
            .unwrap_err()
            .contains("dependency"));
        assert!(run_with(false, true, ready())
            .unwrap_err()
            .contains("paused or archived"));
        // The board answers for another card.
        assert!(go(card(8, "ready", "null", &OK))
            .unwrap_err()
            .contains("answered for #8"));
        // The text read answers for another project.
        let other = Value::parse(r#"{"card":{"number":7,"id":"u7","rev":1,"deps":[],"project":"q","title":"T","column":"ready","claim":null,"tags":["design-approved"]}}"#).unwrap();
        assert!(go(other).unwrap_err().contains("not \"p\""));
        // Identical replies that omit `claim` prove nothing.
        let bare = Value::parse(
            r#"{"card":{"number":7,"project":"p","title":"T","column":"ready","tags":["design-approved"]}}"#,
        )
        .unwrap();
        assert!(go(bare).is_err());
        // A card with no tags list is unreadable, not startable.
        let bare = Value::parse(r#"{"card":{"number":7,"column":"ready"}}"#).unwrap();
        assert!(go(bare).is_err());
    }

    #[test]
    fn refuses_a_card_that_changes_between_reads() {
        let ready = card(7, "ready", "null", &OK);
        let mut variants = vec![
            card(7, "ready", r#""someone""#, &OK),
            card(7, "ready", "null", &["design-approved", "blocked"]),
            card(7, "building", "null", &OK),
        ];
        // Same eligibility fields, but the card's text changed.
        let mut edited = ready.clone();
        edited.get_mut("card").unwrap().insert("body", "changed");
        variants.push(edited);
        for later in variants {
            let reads = Reads(Default::default(), ready.clone(), later);
            let mut b = Fake {
                open: true,
                deps: true,
                card: ready.clone(),
            };
            let r = prepare(&mut b, &|n| reads.get(n), "p", 7);
            assert!(r.unwrap_err().contains("changed while"));
        }
        // The first read differs from the board's fresh answer.
        let reads = Reads(
            Default::default(),
            card(7, "ready", r#""x""#, &OK),
            card(7, "ready", r#""x""#, &OK),
        );
        let mut b = Fake {
            open: true,
            deps: true,
            card: ready,
        };
        assert!(prepare(&mut b, &|n| reads.get(n), "p", 7)
            .unwrap_err()
            .contains("different evidence"));
    }

    #[test]
    fn refuses_a_middle_read_that_differs_in_identity_revision_or_deps() {
        let outer = card(7, "ready", "null", &OK);
        let with = |key: &str, value: &str| {
            let mut json = outer.to_json_string();
            let was = match key {
                "id" => r#""id":"u7""#,
                "rev" => r#""rev":1"#,
                _ => r#""deps":[]"#,
            };
            assert!(json.contains(was), "{key}");
            json = json.replacen(was, value, 1);
            Value::parse(&json).unwrap()
        };
        for middle in [
            with("id", r#""id":"u99""#),
            with("rev", r#""rev":2"#),
            with("deps", r#""deps":["d1"]"#),
        ] {
            // The outer reads agree with each other; only the fresh read differs.
            let mut b = Fake {
                open: true,
                deps: true,
                card: middle,
            };
            let get = outer.clone();
            let r = prepare(&mut b, &move |_| Ok(get.clone()), "p", 7);
            assert!(r.unwrap_err().contains("different evidence"));
        }
        // Malformed tags in the middle read are unreadable, not shorter.
        let bad = Value::parse(
            &outer
                .to_json_string()
                .replace(r#"["design-approved"]"#, r#"["design-approved",1]"#),
        )
        .unwrap();
        let mut b = Fake {
            open: true,
            deps: true,
            card: bad,
        };
        let get = outer.clone();
        assert!(prepare(&mut b, &move |_| Ok(get.clone()), "p", 7).is_err());
    }

    #[derive(Default)]
    struct Log(Vec<String>);

    struct FakeClaims<'a> {
        log: &'a std::cell::RefCell<Log>,
        take: Take,
        /// Whether `untake` is refused.
        fail_untake: bool,
    }
    impl Claims for FakeClaims<'_> {
        fn take(&mut self, plan: &Plan, card: u64) -> Take {
            self.log
                .borrow_mut()
                .0
                .push(format!("take {card} {} rev {}", plan.id, plan.rev));
            self.take.clone()
        }
        fn read(&mut self, card: u64) -> Result<Value, String> {
            self.log.borrow_mut().0.push(format!("read {card}"));
            Err("not used".into())
        }
        fn untake(&mut self, _: &Plan, card: u64, rev: u64) -> Result<(), String> {
            self.log
                .borrow_mut()
                .0
                .push(format!("untake {card} rev {rev}"));
            match self.fail_untake {
                true => Err("stale".into()),
                false => Ok(()),
            }
        }
        fn note(&mut self, card: u64, text: &str) -> Result<(), String> {
            self.log.borrow_mut().0.push(format!("note {card}: {text}"));
            Ok(())
        }
    }

    /// What the fake `bbp` does.
    #[derive(Clone, Copy, PartialEq)]
    enum Bbps {
        Fine,
        Exists,
        /// `open` fails before any task exists.
        Unopened,
        /// `open` fails with the task possibly made.
        OpenAmbiguous,
        PostFails,
    }

    struct FakeBbp<'a> {
        log: &'a std::cell::RefCell<Log>,
        how: Bbps,
    }
    impl Bbp for FakeBbp<'_> {
        fn open(&mut self, plan: &Plan) -> Result<Open, String> {
            self.log.borrow_mut().0.push(format!("open {}", plan.task));
            match self.how {
                Bbps::Exists => Ok(Open::Exists),
                Bbps::Unopened => Ok(Open::Failed("bbp open: no such roster".into())),
                Bbps::OpenAmbiguous => Err("assign refused".into()),
                _ => Ok(Open::Opened),
            }
        }
        fn post_claim(&mut self, plan: &Plan) -> Result<u64, String> {
            self.log.borrow_mut().0.push(format!("post {}", plan.task));
            match self.how {
                Bbps::PostFails => Err("claim refused".into()),
                _ => Ok(41),
            }
        }
    }

    fn begun(take: Take, how: Bbps, fail_untake: bool) -> (Result<u64, String>, Vec<String>) {
        let log = std::cell::RefCell::new(Log::default());
        let plan = go(card(7, "ready", "null", &OK)).unwrap();
        let r = begin(
            &plan,
            7,
            &mut FakeClaims {
                log: &log,
                take,
                fail_untake,
            },
            &mut FakeBbp { log: &log, how },
        );
        (r, log.into_inner().0)
    }

    #[test]
    fn begin_takes_the_exact_card_then_opens_then_posts() {
        let (r, log) = begun(Take::Taken(2), Bbps::Fine, false);
        assert_eq!(r, Ok(41));
        assert_eq!(&log[..3], ["take 7 u7 rev 1", "open card-7", "post card-7"]);
        assert!(log[3].starts_with("note 7: Orch opened task card-7 and posted claim 41"));
        assert_eq!(log.len(), 4);
    }

    #[test]
    fn a_refused_take_touches_nothing_else() {
        let (r, log) = begun(Take::NotTaken("stale rev".into()), Bbps::Fine, false);
        assert!(r.unwrap_err().contains("stale rev"));
        assert_eq!(log, ["take 7 u7 rev 1"]);
    }

    #[test]
    fn an_unknown_take_is_left_alone_and_said_so() {
        let (r, log) = begun(Take::Unknown("timed out".into()), Bbps::Fine, false);
        let e = r.unwrap_err();
        assert!(e.contains("unknown") && e.contains("may be held") && e.contains("timed out"));
        assert_eq!(log, ["take 7 u7 rev 1"]);
    }

    #[test]
    fn a_proven_unstarted_failure_untakes_at_the_acquisition_rev_then_notes() {
        let (r, log) = begun(Take::Taken(2), Bbps::Unopened, false);
        assert!(r.unwrap_err().contains("back in Ready"));
        assert_eq!(
            &log[1..],
            ["open card-7", "untake 7 rev 2", log[3].as_str()]
        );
        assert!(log[3].starts_with("note 7: Orch could not start this card"));
        assert!(!log.iter().any(|l| l.starts_with("post")));
    }

    #[test]
    fn a_failed_untake_leaves_the_card_claimed_and_says_so() {
        let (r, log) = begun(Take::Taken(2), Bbps::Unopened, true);
        assert!(r.unwrap_err().contains("left claimed"));
        assert!(log.last().unwrap().contains("could not return it to Ready"));
    }

    #[test]
    fn an_ambiguous_task_or_claim_is_never_undone() {
        for how in [Bbps::OpenAmbiguous, Bbps::PostFails] {
            let (r, log) = begun(Take::Taken(2), how, false);
            let e = r.unwrap_err();
            assert!(
                e.contains("left claimed") && e.contains("nothing was undone"),
                "{e}"
            );
            assert!(!log.iter().any(|l| l.starts_with("untake")));
            assert_eq!(
                log.iter().any(|l| l.starts_with("post")),
                how == Bbps::PostFails
            );
        }
    }

    #[test]
    fn an_existing_task_leaves_the_card_with_its_owner() {
        let (r, log) = begun(Take::Taken(2), Bbps::Exists, false);
        assert!(r.unwrap_err().contains("another start owns this card"));
        assert!(!log
            .iter()
            .any(|l| l.starts_with("untake") || l.starts_with("post")));
        assert!(log
            .last()
            .unwrap()
            .starts_with("note 7: Orch did not start this card"));
    }

    fn after(result: Result<String, String>) -> (Result<String, String>, Vec<String>) {
        let log = std::cell::RefCell::new(Log::default());
        let mut claims = FakeClaims {
            log: &log,
            take: Take::Taken(2),
            fail_untake: false,
        };
        let r = after_run(result, 7, &mut claims);
        (r, log.into_inner().0)
    }

    #[test]
    fn a_failed_run_never_returns_the_card_to_ready() {
        let (r, log) = after(Err("bad config".into()));
        assert_eq!(r, Err("bad config".into()));
        assert_eq!(log.len(), 1);
        assert!(log[0].contains("left claimed"));
        let (r, log) = after(Ok("row".into()));
        assert_eq!((r, log.len()), (Ok("row".into()), 0));
    }

    fn summary_of(column: &str, claim: &str, rev: u64) -> Value {
        let mut c = card(7, column, claim, &OK);
        c.get_mut("card").unwrap().insert("rev", rev);
        c
    }

    #[test]
    fn only_the_planned_card_taken_and_claimed_counts_as_taken() {
        let plan = go(card(7, "ready", "null", &OK)).unwrap();
        assert_eq!(
            taken(&summary_of("building", r#""me""#, 2), &plan, 7),
            Some(2)
        );
        // Wrong card, not claimed, not entered, or no new revision: not taken.
        assert_eq!(taken(&summary_of("building", r#""me""#, 2), &plan, 8), None);
        assert_eq!(taken(&summary_of("building", "null", 2), &plan, 7), None);
        assert_eq!(taken(&summary_of("ready", r#""me""#, 2), &plan, 7), None);
        assert_eq!(taken(&summary_of("building", r#""me""#, 1), &plan, 7), None);
        assert_eq!(taken(&Value::parse("{}").unwrap(), &plan, 7), None);
    }

    #[test]
    fn an_ambiguous_take_is_unstarted_only_when_the_card_is_exactly_as_planned() {
        let plan = go(card(7, "ready", "null", &OK)).unwrap();
        let s = |v: Value| crate::board_watch::summary(v.get("card").unwrap());
        assert!(untouched(s(summary_of("ready", "null", 1)).as_ref(), &plan));
        // Committed (timeout after commit), held by a rival, or edited since: unknown.
        assert!(!untouched(
            s(summary_of("building", r#""me""#, 2)).as_ref(),
            &plan
        ));
        assert!(!untouched(
            s(summary_of("ready", "null", 2)).as_ref(),
            &plan
        ));
        assert!(!untouched(None, &plan));
        // A failed undo is settled by the card: back in Ready counts, still held does not.
        assert!(returned(s(summary_of("ready", "null", 3)).as_ref(), &plan));
        assert!(!returned(
            s(summary_of("building", r#""me""#, 2)).as_ref(),
            &plan
        ));
        assert!(!returned(None, &plan));
    }

    #[test]
    fn a_live_start_is_off_unless_the_environment_says_one() {
        assert!(live_enabled(None).is_err());
        assert!(live_enabled(Some("yes")).is_err());
        assert!(live_enabled(Some("1")).is_ok());
    }

    #[test]
    fn a_failed_open_is_ambiguous_unless_the_task_is_seen() {
        assert_eq!(open_failed("x".into(), Ok("{}".into())), Ok(Open::Exists));
        let e = open_failed("bbp open: boom".into(), Err("unreadable log".into())).unwrap_err();
        assert!(e.contains("boom") && e.contains("could not be checked"));
    }

    #[test]
    fn a_rejected_bbp_response_is_refused() {
        assert!(rejected("\"Ok\"").is_none());
        assert!(rejected(r#"{"Rejected":"UnknownRole"}"#)
            .unwrap()
            .contains("UnknownRole"));
    }

    #[test]
    fn the_claim_request_names_the_card_and_the_brief() {
        let plan = go(card(7, "ready", "null", &OK)).unwrap();
        let request = claim_request(&plan, 5);
        let lines: Vec<&str> = request.lines().collect();
        assert_eq!(lines.len(), 3);
        let call = Value::parse(lines[2]).unwrap();
        let a = call.pointer("/params/arguments").unwrap();
        assert_eq!(a.get("op").and_then(Value::as_str), Some("card-7-claim"));
        assert_eq!(a.get("kind").and_then(Value::as_str), Some("claim"));
        assert!(a
            .get("text")
            .and_then(Value::as_str)
            .unwrap()
            .starts_with("Card #7: Do it."));
        assert_eq!(a.pointer("/refs/0").and_then(Value::as_str), Some("art:5"));
    }

    #[test]
    fn posted_reads_only_the_reply_with_id_two() {
        let ok = r#"{"jsonrpc":"2.0","id":1,"result":{}}
{"jsonrpc":"2.0","id":2,"result":{"content":[{"text":"{\"Posted\":17}"}]}}"#;
        assert_eq!(posted(ok), Ok(17));
        let refused =
            r#"{"jsonrpc":"2.0","id":2,"result":{"content":[{"text":"{\"Rejected\":\"no\"}"}]}}"#;
        assert!(posted(refused).unwrap_err().contains("refused"));
        assert!(posted(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).is_err());
        assert!(posted("").is_err());
    }

    #[test]
    fn a_live_start_needs_roster_profiles_and_builder_flags() {
        let a = |s: &[&str]| options(s.iter().map(|s| (*s).to_owned()));
        let base = [
            "start",
            "--card",
            "7",
            "--board",
            "http://x",
            "--project",
            "p",
            "--live",
        ];
        let hex = "a".repeat(64);
        let with = |extra: &[&str]| a(&[&base[..], extra].concat());
        assert!(matches!(with(&[]), Err(ArgsError::Usage(m)) if m.contains("--roster")));
        assert!(
            matches!(with(&["--roster", "r.json"]), Err(ArgsError::Usage(m)) if m.contains("--profiles"))
        );
        // The builder flags are checked by `builder run`'s own parser.
        let e = with(&["--roster", "r", "--profiles", "p", "cfg.json"]);
        assert!(
            matches!(e, Err(ArgsError::Usage(m)) if m.contains("--bbp") || m.contains("is required"))
        );
        // The reviewed revision and brief digest are required, and checked for form.
        let all = |extra: &[&str]| {
            let mut v = vec![
                "--roster",
                "r",
                "--profiles",
                "p",
                "cfg.json",
                "--bbp",
                "b",
                "--dir",
                "d",
                "--state",
                "s",
                "--repo",
                "r",
                "--base",
                "b",
                "--cgroup-parent",
                "c",
                "--slots",
                "s",
                "--mux-ctl",
                "m",
                "--mux-socket",
                "k",
                "--jail",
                "j",
                "--gateway",
                "127.0.0.1:1",
                "--token-key",
                "k",
                "--token-kid",
                "k",
                "--lens-policy",
                "l",
            ];
            v.extend_from_slice(extra);
            with(&v)
        };
        let need = |e: Result<Options, ArgsError>, flag: &str| {
            let got = format!("{e:?}");
            assert!(
                matches!(e, Err(ArgsError::Usage(m)) if m.contains(flag)),
                "{flag}: {got}"
            );
        };
        let full = [
            "--expect-id",
            "u7",
            "--expect-rev",
            "3",
            "--expect-brief-sha256",
            &hex,
        ];
        let ok = all(&full).unwrap();
        assert_eq!(
            ok.live.unwrap().expect,
            Expect {
                id: "u7".into(),
                rev: 3,
                brief_sha256: hex.clone()
            }
        );
        need(
            all(&["--expect-id", "u7", "--expect-rev", "3"]),
            "--expect-brief-sha256",
        );
        need(
            all(&["--expect-id", "u7", "--expect-brief-sha256", &hex]),
            "--expect-rev",
        );
        need(
            all(&["--expect-rev", "3", "--expect-brief-sha256", &hex]),
            "--expect-id",
        );
        need(
            all(&[
                "--expect-id",
                "a b",
                "--expect-rev",
                "3",
                "--expect-brief-sha256",
                &hex,
            ]),
            "--expect-id",
        );
        need(
            all(&[
                "--expect-id",
                "u7",
                "--expect-rev",
                "x",
                "--expect-brief-sha256",
                &hex,
            ]),
            "not a number",
        );
        need(
            all(&[
                "--expect-id",
                "u7",
                "--expect-rev",
                "3",
                "--expect-brief-sha256",
                "ABC",
            ]),
            "64 lowercase hex",
        );
        need(
            all(&[
                "--expect-id",
                "u7",
                "--expect-rev",
                "3",
                "--expect-brief-sha256",
                &"A".repeat(64),
            ]),
            "64 lowercase hex",
        );
        // Without --live it is a dry run, and extra flags are refused.
        let dry = |extra: &[&str]| a(&[&base[..7], extra].concat());
        assert!(dry(&[]).unwrap().dry_run());
        assert!(matches!(dry(&["--bbp", "x"]), Err(ArgsError::Usage(_))));
        need(dry(&["--expect-rev", "3"]), "for --live");
        need(dry(&["--expect-id", "u7"]), "for --live");
        // The two modes exclude each other.
        assert!(matches!(
            with(&["--dry-run"]),
            Err(ArgsError::Usage(m)) if m.contains("exclude")
        ));
    }
}
