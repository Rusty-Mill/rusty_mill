//! `rusty_orch builder start --card N` (#1892 slice 2): the board watcher's
//! command. It reads a Ready card, checks it is still startable (the watcher
//! is keyless and only a hint; orch decides), and plans the BBP task and
//! claim the card becomes: task `card-<n>`, the brief from the card's text,
//! one `claim` post. Without `--dry-run` it then does it (slice 3, Nano's go
//! 2026-12-28): [`begin`] claims the card on the board (`card_take`, atomic,
//! Ready to Building), opens the BBP task, posts the claim and, on any
//! failure after the card is taken, notes it and releases the card. `run`
//! then hands the claim to `builder run`, which is the paid part. Restarts:
//! `bbp open` refuses an existing `card-<n>` task, so a second start fails
//! closed and a card is never given two claims.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use rusty_json::Value;

use crate::args::ArgsError;
use crate::board_watch::{summary, Board, HttpBoard};
use crate::builder;

pub const USAGE: &str = "usage: rusty_orch builder start --card <n> --board <http://host:port> --project <name> [--token-file <path>] --dry-run\n       rusty_orch builder start <config.json> --card <n> --board <url> --project <name> [--token-file <path>]\n           --roster <roster.json> --profiles <profiles.json> <builder run flags, except --task and --claim>\n\nRead Ready card <n>, check it is still startable and plan its run. Refuses when the project is paused or\narchived, when the board answers for a different card, or for a card that is not Ready, is claimed, lacks the\n`design-approved` tag, carries `needs-nano`, `gate:owner`, `parked` or `blocked`, or has a dependency not Done\n(#1892).\n\nWith --dry-run it prints the plan as one JSON line (the BBP task `card-<n>`, the brief made from the card's text\nand the claim to post) and writes nothing. Without it: take the card on the board (atomic claim, Ready to\nBuilding), open BBP task `card-<n>` with --roster and --profiles, post the claim, then run `builder run` on it\nwith the remaining flags (see `builder run --help`): that makes real model calls. If anything fails after the\ncard was taken, it comments on the card and releases it. The board token is read from --token-file and is not\npassed to bbp.";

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
    let (mut card, mut board, mut project, mut token_file, mut dry_run) =
        (None, None, None, None, false);
    let (mut roster, mut profiles) = (None, None);
    // Everything else is `builder run`'s: its config path and flags.
    let mut rest = Vec::new();
    while let Some(a) = it.next() {
        if a == "-h" || a == "--help" {
            return Err(ArgsError::Help);
        }
        if a == "--dry-run" {
            dry_run = true;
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
            _ => rest.extend([a, v]),
        }
    }
    let card = card.ok_or_else(|| usage("--card is required".into()))?;
    let live = match dry_run {
        true => match rest.first() {
            Some(extra) => return Err(usage(format!("unknown argument {extra}"))),
            None => None,
        },
        false => {
            let need = |v: Option<PathBuf>, f: &str| {
                v.ok_or_else(|| usage(format!("{f} is required without --dry-run")))
            };
            let argv = ["run".to_owned()].into_iter().chain(rest).chain([
                "--task".to_owned(),
                format!("card-{card}"),
                "--claim".to_owned(),
                "0".to_owned(),
            ]);
            Some(Live {
                roster: need(roster, "--roster")?,
                profiles: need(profiles, "--profiles")?,
                builder: builder::options(argv)?,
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
    fn json(&self) -> String {
        let mut v = Value::object();
        v.insert("task", self.task.as_str())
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

/// What `card_take` did, as far as `start` can prove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Take {
    Taken,
    /// The card was read again and is still Ready and unclaimed: nothing was
    /// acquired.
    NotTaken(String),
    /// The write's outcome is unknown (a lost reply, say) and the card is no
    /// longer Ready and unclaimed: it may be held by this start.
    Unknown(String),
}

/// The board writes `start` makes, as the orchestrator's credential.
pub trait Claims {
    /// Claim the card and move it Ready to Building (`card_take`).
    fn take(&mut self, card: u64) -> Take;
    /// The card as the board states it now (`card_get`).
    fn read(&mut self, card: u64) -> Result<Value, String>;
    /// Move the held card back to Ready; the board needs the claim for it.
    fn requeue(&mut self, card: u64) -> Result<(), String>;
    /// Give the claim back (`card_release`).
    fn release(&mut self, card: u64) -> Result<(), String>;
    /// Leave a note on the card.
    fn note(&mut self, card: u64, text: &str) -> Result<(), String>;
}

/// How opening a card's BBP task went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    Opened,
    Exists,
}

/// The BBP task a card becomes.
pub trait Bbp {
    /// Open task `plan.task` with the plan's brief and assign the roles.
    /// [`Open::Exists`] when the task already exists: another start owns it.
    fn open(&mut self, plan: &Plan) -> Result<Open, String>;
    /// Post the plan's claim; its message id.
    fn post_claim(&mut self, plan: &Plan) -> Result<u64, String>;
}

/// Note a failed start on the card, put it back in Ready and release it, so
/// it can start again once the cause is gone. Each step is reported; none
/// stops the next.
fn abandon(claims: &mut dyn Claims, card: u64, why: &str) -> String {
    let ok = |r: Result<(), String>| r.map_or_else(|e| e, |()| "ok".into());
    let noted = ok(claims.note(card, &format!("Orch could not start this card: {why}")));
    let requeued = ok(claims.requeue(card));
    let released = ok(claims.release(card));
    format!("{why} (note: {noted}; back to Ready: {requeued}; release: {released})")
}

/// Whether the card, read again after the take, is still the one `plan` was
/// made from: same project, still approved and free of holds, and the same
/// text. The take cannot be conditional on this (it takes no revision), so
/// it is checked once the claim is held.
fn fence(plan: &Plan, project: &str, card: &Value) -> Result<(), String> {
    let s = crate::board_watch::summary(card).ok_or("the card is unreadable after the take")?;
    let text = CardText::read(card).ok_or("the card has no title or number after the take")?;
    let approved = s.tags.iter().any(|t| t == crate::board_watch::APPROVED);
    let held = s
        .tags
        .iter()
        .any(|t| crate::board_watch::HOLDS.contains(&t.as_str()));
    match (
        s.project == project,
        approved,
        held,
        self::plan(&text) == *plan,
    ) {
        (true, true, false, true) => Ok(()),
        _ => {
            Err("the card changed after it was read (project, approval, hold tags or text)".into())
        }
    }
}

/// Take the card, check it is still what `plan` was made from, open its task
/// and post its claim. Any failure once the card is held is noted on it and
/// the card put back in Ready and released. A take whose outcome is unknown
/// is left alone: the card may be held, and only a person can tell.
///
/// # Errors
///
/// The step that failed, with what the cleanup did.
pub fn begin(
    plan: &Plan,
    project: &str,
    card: u64,
    claims: &mut dyn Claims,
    bbp: &mut dyn Bbp,
) -> Result<u64, String> {
    match claims.take(card) {
        Take::Taken => {}
        Take::NotTaken(why) => return Err(why),
        Take::Unknown(why) => {
            return Err(format!(
                "card_take's outcome is unknown ({why}); card #{card} may be held: check the board, nothing was cleaned up"
            ))
        }
    }
    let opened = claims
        .read(card)
        .and_then(|c| fence(plan, project, &c))
        .and_then(|()| bbp.open(plan));
    let made = match opened {
        // Another start made the task first and owns the card: leave both.
        Ok(Open::Exists) => {
            let why = format!(
                "task {} already exists: another start owns this card",
                plan.task
            );
            let _ = claims.note(card, &format!("Orch did not start this card: {why}."));
            return Err(why);
        }
        Ok(Open::Opened) => bbp.post_claim(plan),
        Err(e) => Err(e),
    };
    match made {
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
        Err(why) => Err(abandon(claims, card, &why)),
    }
}

/// `builder run`'s result for a started card. A failure before any session
/// was stored means the builder never launched, so the card is abandoned like
/// any failed start; with a session, or when that cannot be checked, the
/// launch may be live and the card is left claimed with a note.
fn after_run(
    result: Result<String, String>,
    session_stored: Result<bool, String>,
    card: u64,
    claims: &mut dyn Claims,
) -> Result<String, String> {
    let Err(why) = result else {
        return result;
    };
    match session_stored {
        Ok(false) => Err(abandon(claims, card, &why)),
        other => {
            let seen = other.map_or_else(
                |e| format!("not checked: {e}"),
                |_| "a session exists".into(),
            );
            let _ = claims.note(
                card,
                &format!("builder run failed ({seen}); the card is left claimed: {why}"),
            );
            Err(why)
        }
    }
}

/// `card_take`, `card_release` and `card_comment` over Millboard's HTTP API.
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
}

impl Claims for HttpClaims {
    fn take(&mut self, card: u64) -> Take {
        let failed = match self.call("card_take", card, &[]) {
            Ok(reply) => {
                let got = reply
                    .get("card")
                    .and_then(|c| c.get("number"))
                    .and_then(Value::as_u64);
                if got == Some(card) {
                    return Take::Taken;
                }
                format!("card_take did not give card #{card}")
            }
            Err(e) => e,
        };
        // Whatever went wrong, only the card itself says whether it was taken.
        let free = self.read(card).ok().and_then(|c| {
            let s = crate::board_watch::summary(&c)?;
            (s.column == "ready" && !s.claimed).then_some(())
        });
        match free {
            Some(()) => Take::NotTaken(failed),
            None => Take::Unknown(failed),
        }
    }

    fn read(&mut self, card: u64) -> Result<Value, String> {
        let reply = self.call("card_get", card, &[])?;
        reply
            .get("card")
            .cloned()
            .ok_or_else(|| "card_get: no card in the reply".into())
    }

    fn requeue(&mut self, card: u64) -> Result<(), String> {
        self.call("card_move", card, &[("to", "ready")]).map(drop)
    }

    fn release(&mut self, card: u64) -> Result<(), String> {
        self.call("card_release", card, &[]).map(drop)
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
        std::fs::write(&brief, &plan.brief)
            .map_err(|e| format!("brief {}: {e}", brief.display()))?;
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
        let opened = self.run(c).and_then(|out| match out.contains("ejected") {
            true => Err(format!("bbp open was refused: {}", out.trim())),
            false => Ok(out),
        });
        if let Err(why) = opened {
            // A task that can be read already exists, whatever else went wrong.
            let mut probe = self.command();
            probe
                .args(["card", "--dir"])
                .arg(&self.dir)
                .args(["--task", &plan.task]);
            return match self.run(probe) {
                Ok(_) => Ok(Open::Exists),
                Err(_) => Err(why),
            };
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

/// Run `builder start`.
///
/// # Errors
///
/// As [`prepare`] and [`begin`]; past the dry run, as `builder run`.
pub fn run(o: &Options) -> Result<String, String> {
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
    let claim = begin(&plan, &o.project, o.card, &mut claims, &mut bbp)?;
    let mut opts = b.clone();
    opts.task = plan.task.clone();
    opts.claim = rusty_bbp::MsgId(claim);
    let result = builder::run(&opts);
    let stored = || {
        builder::sessions(&builder::SessionsOptions {
            config: b.config.clone(),
            dir: b.dir.clone(),
            task: plan.task.clone(),
            state: b.state.clone(),
            claim: Some(opts.claim),
        })
        .map(|rows| !rows.trim().is_empty())
    };
    let stored = if result.is_err() { stored() } else { Ok(true) };
    after_run(result, stored, o.card, &mut claims)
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
        /// What `read` returns after the take.
        card: Value,
        fail_requeue: bool,
    }
    impl Claims for FakeClaims<'_> {
        fn take(&mut self, card: u64) -> Take {
            self.log.borrow_mut().0.push(format!("take {card}"));
            self.take.clone()
        }
        fn read(&mut self, card: u64) -> Result<Value, String> {
            self.log.borrow_mut().0.push(format!("read {card}"));
            Ok(self.card.get("card").cloned().unwrap())
        }
        fn requeue(&mut self, card: u64) -> Result<(), String> {
            self.log.borrow_mut().0.push(format!("requeue {card}"));
            match self.fail_requeue {
                true => Err("move refused".into()),
                false => Ok(()),
            }
        }
        fn release(&mut self, card: u64) -> Result<(), String> {
            self.log.borrow_mut().0.push(format!("release {card}"));
            Ok(())
        }
        fn note(&mut self, card: u64, text: &str) -> Result<(), String> {
            self.log.borrow_mut().0.push(format!("note {card}: {text}"));
            Ok(())
        }
    }

    struct FakeBbp<'a> {
        log: &'a std::cell::RefCell<Log>,
        fail_open: bool,
        fail_post: bool,
        exists: bool,
    }
    impl Bbp for FakeBbp<'_> {
        fn open(&mut self, plan: &Plan) -> Result<Open, String> {
            self.log.borrow_mut().0.push(format!("open {}", plan.task));
            match (self.exists, self.fail_open) {
                (true, _) => Ok(Open::Exists),
                (_, true) => Err("task exists".into()),
                _ => Ok(Open::Opened),
            }
        }
        fn post_claim(&mut self, plan: &Plan) -> Result<u64, String> {
            self.log.borrow_mut().0.push(format!("post {}", plan.task));
            match self.fail_post {
                true => Err("claim refused".into()),
                false => Ok(41),
            }
        }
    }

    struct Setup {
        take: Take,
        /// The card as read after the take.
        after: Option<Value>,
        fail_open: bool,
        fail_post: bool,
        exists: bool,
    }

    impl Default for Setup {
        fn default() -> Self {
            Self {
                take: Take::Taken,
                after: None,
                fail_open: false,
                fail_post: false,
                exists: false,
            }
        }
    }

    fn begun(setup: Setup) -> (Result<u64, String>, Vec<String>) {
        let log = std::cell::RefCell::new(Log::default());
        let ready = card(7, "ready", "null", &OK);
        let plan = go(ready.clone()).unwrap();
        let after = setup
            .after
            .unwrap_or_else(|| card(7, "building", r#""me""#, &OK));
        let r = begin(
            &plan,
            "p",
            7,
            &mut FakeClaims {
                log: &log,
                take: setup.take,
                card: after,
                fail_requeue: false,
            },
            &mut FakeBbp {
                log: &log,
                fail_open: setup.fail_open,
                fail_post: setup.fail_post,
                exists: setup.exists,
            },
        );
        (r, log.into_inner().0)
    }

    #[test]
    fn begin_takes_checks_opens_then_posts() {
        let (r, log) = begun(Setup::default());
        assert_eq!(r, Ok(41));
        assert_eq!(
            &log[..4],
            ["take 7", "read 7", "open card-7", "post card-7"]
        );
        assert!(log[4].starts_with("note 7: Orch opened task card-7 and posted claim 41"));
        assert_eq!(log.len(), 5);
    }

    #[test]
    fn a_refused_take_touches_nothing_else() {
        let (r, log) = begun(Setup {
            take: Take::NotTaken("already claimed".into()),
            ..Setup::default()
        });
        assert!(r.unwrap_err().contains("already claimed"));
        assert_eq!(log, ["take 7"]);
    }

    #[test]
    fn an_unknown_take_is_left_alone_and_said_so() {
        let (r, log) = begun(Setup {
            take: Take::Unknown("timed out".into()),
            ..Setup::default()
        });
        let e = r.unwrap_err();
        assert!(e.contains("unknown") && e.contains("may be held") && e.contains("timed out"));
        assert_eq!(log, ["take 7"]);
    }

    #[test]
    fn a_failure_after_the_take_notes_requeues_then_releases() {
        for (fail_open, fail_post, why) in
            [(true, false, "task exists"), (false, true, "claim refused")]
        {
            let (r, log) = begun(Setup {
                fail_open,
                fail_post,
                ..Setup::default()
            });
            assert!(r.unwrap_err().contains(why));
            assert_eq!(log.first().map(String::as_str), Some("take 7"));
            let n = log.len();
            assert!(log[n - 3].starts_with("note 7: Orch could not start this card"));
            assert_eq!(&log[n - 2..], ["requeue 7", "release 7"]);
            // A failed open never posts.
            assert_eq!(log.iter().any(|l| l.starts_with("post")), !fail_open);
        }
    }

    #[test]
    fn an_existing_task_leaves_the_card_with_its_owner() {
        let (r, log) = begun(Setup {
            exists: true,
            ..Setup::default()
        });
        assert!(r.unwrap_err().contains("another start owns this card"));
        // Noted, but neither moved back nor released: that would strand the other start.
        assert!(!log.iter().any(|l| l.starts_with("requeue")
            || l.starts_with("release")
            || l.starts_with("post")));
        assert!(log
            .last()
            .unwrap()
            .starts_with("note 7: Orch did not start this card"));
    }

    #[test]
    fn a_card_that_changed_after_the_read_is_abandoned_before_bbp() {
        let ok = ["design-approved"];
        let edited = {
            let mut c = card(7, "building", r#""me""#, &ok);
            c.get_mut("card")
                .unwrap()
                .insert("body", "a different brief");
            c
        };
        for changed in [
            card(7, "building", r#""me""#, &[]),
            card(7, "building", r#""me""#, &["design-approved", "needs-nano"]),
            card(7, "building", r#""me""#, &["design-approved", "blocked"]),
            edited,
            Value::parse(
                &card(7, "building", r#""me""#, &ok)
                    .to_json_string()
                    .replace(r#""project":"p""#, r#""project":"q""#),
            )
            .unwrap(),
        ] {
            let (r, log) = begun(Setup {
                after: Some(changed),
                ..Setup::default()
            });
            assert!(r.unwrap_err().contains("changed after it was read"));
            assert!(!log
                .iter()
                .any(|l| l.starts_with("open") || l.starts_with("post")));
            assert_eq!(&log[log.len() - 2..], ["requeue 7", "release 7"]);
        }
    }

    fn after(
        result: Result<String, String>,
        stored: Result<bool, String>,
    ) -> (Result<String, String>, Vec<String>) {
        let log = std::cell::RefCell::new(Log::default());
        let mut claims = FakeClaims {
            log: &log,
            take: Take::Taken,
            card: card(7, "building", "null", &OK),
            fail_requeue: false,
        };
        let r = after_run(result, stored, 7, &mut claims);
        (r, log.into_inner().0)
    }

    #[test]
    fn a_run_that_never_stored_a_session_is_abandoned() {
        let (r, log) = after(Err("bad config".into()), Ok(false));
        assert!(r.unwrap_err().contains("bad config"));
        assert_eq!(&log[log.len() - 2..], ["requeue 7", "release 7"]);
        // A run that went on, or whose sessions could not be read, stays claimed.
        for stored in [Ok(true), Err("store locked".to_owned())] {
            let (r, log) = after(Err("died".into()), stored);
            assert_eq!(r, Err("died".into()));
            assert_eq!(log.len(), 1);
            assert!(log[0].contains("left claimed"));
        }
        let (r, log) = after(Ok("row".into()), Ok(true));
        assert_eq!((r, log.len()), (Ok("row".into()), 0));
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
        ];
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
        // Extra flags with --dry-run are refused.
        assert!(matches!(
            with(&["--dry-run", "--bbp", "x"]),
            Err(ArgsError::Usage(_))
        ));
    }
}
