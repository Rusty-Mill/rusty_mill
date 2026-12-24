//! The board watcher (#1892): finds approved Ready cards and starts one
//! orchestrator run for each, one at a time.
//!
//! Keyless and policy-free in the style of the re-run supervisor (D399,
//! D400). It only *reads* the board, with a token it loads for the poll and
//! drops after. The command it starts (`rusty_orch builder start --card N`,
//! D-pending) is the orchestrator: it claims the card, holds every key and
//! decides. The watcher never writes to the board and never starts a run
//! itself, so a card it cannot prove approved is never started (fail
//! closed).
//!
//! A card is started only when its project takes work (not paused or
//! archived) and the card, re-read just before the launch, is in `ready`,
//! unclaimed, carries the approval tag [`APPROVED`], carries none of
//! [`HOLDS`], and has every dependency Done. The board has no fenced
//! check-and-claim for a reader, so the last gap (a claim between that read
//! and the command's own) is closed by the orchestrator's atomic claim:
//! COMMAND must refuse a card that is no longer startable.
//!
//! Restarts. [`State`] keeps one watcher per state directory (an exclusive
//! lock), records every card it starts (a card is never started twice; delete
//! its line to retry) and the running command's pid, so a restarted watcher
//! waits for a command its predecessor started. A record that cannot prove
//! the command exited keeps the watcher blocked. Live launches are Linux only
//! (`/proc`); [`LIVE`] says so and the binary refuses elsewhere.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use orch_cli::BOARD_TOKEN_ENV;
use rusty_json::Value;

/// Whether this platform can prove a restarted watcher's predecessor exited.
pub const LIVE: bool = cfg!(target_os = "linux");

/// The tag that records Nano's go on a card.
pub const APPROVED: &str = "design-approved";
/// Tags that hold a card back whatever else it carries.
pub const HOLDS: &[&str] = &["needs-nano", "gate:owner", "parked", "blocked"];

/// What the board lists about a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The card's UUID.
    pub id: String,
    pub number: u64,
    pub project: String,
    /// The card's revision.
    pub rev: u64,
    pub column: String,
    pub claimed: bool,
    pub tags: Vec<String>,
    /// The UUIDs of the cards it depends on.
    pub deps: Vec<String>,
}

impl Summary {
    /// Whether the card's own fields allow a start; dependencies are checked
    /// separately, only for cards that pass this.
    pub fn startable(&self) -> bool {
        self.column == "ready"
            && !self.claimed
            && self.tags.iter().any(|t| t == APPROVED)
            && !self.tags.iter().any(|t| HOLDS.contains(&t.as_str()))
    }
}

/// Read side of the board.
pub trait Board {
    /// Whether the project takes work: not paused or archived.
    fn project_open(&mut self) -> Result<bool, String>;
    /// Every approved card of the project's Ready column, all pages.
    fn ready(&mut self) -> Result<Vec<Summary>, String>;
    /// `card` read afresh, with whether every dependency is Done.
    fn fresh(&mut self, card: u64) -> Result<(Summary, bool), String>;
}

/// Starts runs, at most one at a time.
pub trait Launcher {
    /// Whether the last started run is still going.
    fn busy(&mut self) -> bool;
    /// Start a run for `card`.
    fn start(&mut self, card: u64) -> Result<(), String>;
}

/// What one poll did, for one JSON line each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Started(u64),
    /// Would have started (`--dry-run`).
    Would(u64),
    Failed(u64, String),
    /// A run is still going; nothing is started.
    Busy,
}

/// One poll. Starts at most one card, the lowest number first, and never one
/// in `seen` (cards this process already started, until the board shows them
/// claimed or moved on).
pub fn poll(
    board: &mut dyn Board,
    launcher: &mut dyn Launcher,
    seen: &mut HashSet<u64>,
    dry_run: bool,
) -> Result<Vec<Event>, String> {
    if !dry_run && launcher.busy() {
        return Ok(vec![Event::Busy]);
    }
    if !board.project_open()? {
        return Ok(Vec::new());
    }
    let mut ready = board.ready()?;
    ready.sort_by_key(|c| c.number);
    let mut events = Vec::new();
    for card in ready
        .iter()
        .filter(|c| c.startable() && !seen.contains(&c.number))
    {
        match board.fresh(card.number) {
            Ok((now, true)) if now.startable() => {}
            Ok(_) => continue,
            Err(e) => {
                events.push(Event::Failed(card.number, e));
                continue;
            }
        }
        if dry_run {
            events.push(Event::Would(card.number));
            continue;
        }
        match launcher.start(card.number) {
            Ok(()) => {
                seen.insert(card.number);
                events.push(Event::Started(card.number));
                break;
            }
            Err(e) => {
                events.push(Event::Failed(card.number, e));
                // A command that did start must not be followed by another.
                if launcher.busy() {
                    seen.insert(card.number);
                    break;
                }
            }
        }
    }
    Ok(events)
}

/// The watcher's state directory: one watcher at a time, the cards it has
/// started, and the pid of the command it started last.
#[derive(Debug)]
pub struct State {
    dir: PathBuf,
    _lock: File,
}

impl State {
    /// Take the directory's lock.
    ///
    /// # Errors
    ///
    /// When the directory cannot be made or another watcher holds the lock.
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("state {}: {e}", dir.display()))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))
            .map_err(|e| format!("state lock: {e}"))?;
        lock.try_lock()
            .map_err(|_| format!("another watcher holds {}", dir.display()))?;
        Ok(Self {
            dir: dir.to_owned(),
            _lock: lock,
        })
    }

    /// The cards already started.
    ///
    /// # Errors
    ///
    /// When the history cannot be read or holds a line that is not a card
    /// number: a history that may hide a started card must not be trusted.
    pub fn started(&self) -> Result<HashSet<u64>, String> {
        let text = match std::fs::read_to_string(self.dir.join("started")) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashSet::new()),
            Err(e) => return Err(format!("state: started: {e}")),
        };
        text.lines()
            .map(|l| {
                l.trim()
                    .parse()
                    .map_err(|_| format!("state: started: bad line {l:?}"))
            })
            .collect()
    }

    /// Before a spawn: durably mark a command as possibly running. From
    /// here a crash, a failed write or an unreadable identity all leave the
    /// watcher blocked. No spawn happens when this fails.
    fn begin(&self, card: u64) -> Result<(), String> {
        std::fs::write(self.dir.join("pid"), format!("pending {card}"))
            .map_err(|e| format!("state: {e}"))
    }

    /// The spawn failed, so nothing runs: lift the mark. If that fails the
    /// watcher stays blocked.
    fn abort(&self) -> Result<(), String> {
        std::fs::remove_file(self.dir.join("pid")).map_err(|e| format!("state: {e}"))
    }

    /// After a spawn: record the card as started, then replace the mark by
    /// the command's identity. The mark stays until both are durable, so a
    /// failure or crash in between leaves the watcher blocked, never able to
    /// launch the card again.
    fn commit(&self, card: u64, id: Option<String>) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("state: {e}");
        let id = id.ok_or("state: cannot read the command's identity; watcher stays blocked")?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("started"))
            .map_err(fail)?;
        writeln!(f, "{card}").map_err(fail)?;
        f.sync_all().map_err(fail)?;
        std::fs::write(self.dir.join("pid"), id).map_err(fail)
    }

    /// Whether the command last recorded may still be running. Only a
    /// confirmed exit, or a pid now owned by another process (start time or
    /// boot id differs), frees the watcher; a `pending` mark, an unreadable
    /// or malformed record, and any error short of "no such process" block.
    fn alive(&self) -> bool {
        match std::fs::read_to_string(self.dir.join("pid")) {
            Ok(recorded) => check(&recorded, proc_exists, identity) != Check::Gone,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    }
}

/// What a recorded identity says about its process now.
#[derive(Debug, PartialEq, Eq)]
enum Check {
    Same,
    Gone,
    Unknown,
}

/// A strict `pid start boot-id`: a non-zero pid, a start time, and the boot
/// id as a canonical lowercase UUID (8-4-4-4-12 hex digits).
fn parse(recorded: &str) -> Option<u32> {
    let mut it = recorded.split(' ');
    let pid = it.next()?.parse::<u32>().ok().filter(|p| *p > 0)?;
    it.next()?.parse::<u64>().ok()?;
    let boot = it.next()?;
    let groups: Vec<&str> = boot.split('-').collect();
    let shape = [8, 4, 4, 4, 12];
    let ok = groups.len() == 5
        && groups.iter().zip(shape).all(|(g, n)| {
            g.len() == n
                && g.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        });
    (ok && it.next().is_none()).then_some(pid)
}

/// `Ok(true)` when `/proc/<pid>` exists, `Ok(false)` only on "not found".
fn proc_exists(pid: u32) -> std::io::Result<bool> {
    match std::fs::metadata(format!("/proc/{pid}")) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Probes are injected so every outcome is testable offline.
fn check(
    recorded: &str,
    exists: impl Fn(u32) -> std::io::Result<bool>,
    ident: impl Fn(u32) -> Option<String>,
) -> Check {
    let Some(pid) = parse(recorded) else {
        return Check::Unknown;
    };
    match exists(pid) {
        Ok(false) => return Check::Gone,
        Err(_) => return Check::Unknown,
        Ok(true) => {}
    }
    match ident(pid) {
        Some(now) if parse(&now).is_none() => Check::Unknown,
        Some(now) if now == recorded => Check::Same,
        Some(_) => Check::Gone,
        // Unreadable now: an exit only if the process is provably gone.
        None => match exists(pid) {
            Ok(false) => Check::Gone,
            _ => Check::Unknown,
        },
    }
}

/// `pid`, its start time (clock ticks since boot) and the boot id, or `None`
/// when either cannot be read.
fn identity(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name is in parentheses and may hold spaces: count from its end.
    let start = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?;
    start.parse::<u64>().ok()?;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let id = format!("{pid} {start} {}", boot.trim());
    parse(&id).map(|_| id)
}

/// Runs `program args... ` with the card number in `RUSTY_BOARD_CARD`. The
/// board token is removed from its environment.
pub struct CommandLauncher {
    pub program: Vec<String>,
    state: State,
    child: Option<Child>,
}

impl CommandLauncher {
    pub fn new(program: Vec<String>, state: State) -> Self {
        Self {
            program,
            state,
            child: None,
        }
    }
}

impl Launcher for CommandLauncher {
    fn busy(&mut self) -> bool {
        match self.child.as_mut().map(Child::try_wait) {
            Some(Ok(None) | Err(_)) => return true,
            Some(Ok(Some(_))) => self.child = None,
            None => {}
        }
        self.state.alive()
    }

    fn start(&mut self, card: u64) -> Result<(), String> {
        if !LIVE {
            return Err("live launches are Linux only".into());
        }
        if self.busy() {
            return Err("a command may still be running; not starting another".into());
        }
        let (exe, args) = self.program.split_first().ok_or("no command")?;
        self.state.begin(card)?;
        let child = match Command::new(exe)
            .args(args)
            .env("RUSTY_BOARD_CARD", card.to_string())
            .env_remove(BOARD_TOKEN_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                // Nothing runs; if the mark cannot be lifted the watcher stays blocked.
                let lifted = self.state.abort();
                return Err(format!(
                    "{exe}: {e}{}",
                    lifted.err().map_or(String::new(), |l| format!(" ({l})"))
                ));
            }
        };
        let id = child.id();
        self.child = Some(child);
        self.state.commit(card, identity(id))
    }
}

/// The board over Millboard's HTTP API. The token is read from `token_file`
/// for each call and not kept.
pub struct HttpBoard {
    pub url: String,
    pub project: String,
    pub token_file: Option<std::path::PathBuf>,
}

impl HttpBoard {
    pub(crate) fn call(&self, op: &str, args: &Value) -> Result<Value, String> {
        let token = match &self.token_file {
            Some(f) => Some(crate::millboard::Token(
                std::fs::read_to_string(f)
                    .map_err(|e| format!("token file {}: {e}", f.display()))?
                    .trim()
                    .to_owned(),
            )),
            None => None,
        };
        crate::millboard::HttpMillboard::new(crate::millboard::BoardAccess {
            url: self.url.clone(),
            token,
            actor: None,
            role: None,
        })?
        .call(op, args)
    }
}

/// The strings of a JSON list, or `None` when it is not a list of strings.
fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    v?.as_array()?
        .iter()
        .map(|t| t.as_str().map(str::to_owned))
        .collect()
}

/// A card as the board states it. Strict: a missing or mistyped field is
/// `None`, never a default. `claim` must be present, and only `null` means
/// unclaimed.
pub(crate) fn summary(card: &Value) -> Option<Summary> {
    let text = |k: &str| card.get(k)?.as_str().map(str::to_owned);
    Some(Summary {
        id: text("id")?,
        number: card.get("number")?.as_u64()?,
        project: text("project")?,
        rev: card.get("rev")?.as_u64()?,
        column: text("column")?,
        claimed: !card.get("claim")?.is_null(),
        tags: strings(card.get("tags"))?,
        deps: strings(card.get("deps"))?,
    })
}

impl Board for HttpBoard {
    fn project_open(&mut self) -> Result<bool, String> {
        let reply = self.call("board_projects", &Value::object())?;
        project_open(&reply, &self.project)
    }

    fn ready(&mut self) -> Result<Vec<Summary>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut args = Value::object();
            args.insert("project", self.project.as_str())
                .insert("column", "ready")
                .insert("tag", APPROVED)
                .insert("view", "full")
                .insert("limit", 500u64);
            if let Some(c) = &cursor {
                args.insert("cursor", c.as_str());
            }
            let reply = self.call("board_list", &args)?;
            let cards = reply
                .get("cards")
                .and_then(Value::as_array)
                .ok_or("board_list: no cards in the reply")?;
            for c in cards {
                out.push(summary(c).ok_or("board_list: unreadable card")?);
            }
            match reply.get("next_cursor").and_then(Value::as_str) {
                Some(next) => cursor = Some(next.to_owned()),
                None => return Ok(out),
            }
        }
    }

    fn fresh(&mut self, card: u64) -> Result<(Summary, bool), String> {
        fresh(card, &mut |id| {
            let mut args = Value::object();
            args.insert("id", id);
            self.call("card_get", &args)
        })
    }
}

/// Whether `project` takes work, from a `board_projects` reply. The project
/// must be listed, and `status` (only the projects that are not active) must
/// be an object whose entry for it, if any, is a known status. An absent
/// entry for a listed project is an active one; anything else unreadable is
/// an error, never a default.
fn project_open(reply: &Value, project: &str) -> Result<bool, String> {
    let known = reply
        .get("projects")
        .and_then(Value::as_object)
        .ok_or("board_projects: no projects in the reply")?;
    if known.get(project).is_none() {
        return Err(format!("board_projects: unknown project {project:?}"));
    }
    let status = reply
        .get("status")
        .and_then(Value::as_object)
        .ok_or("board_projects: no status in the reply")?;
    match status.get(project) {
        None => Ok(true),
        Some(s) => match s.as_str() {
            Some("experiment") => Ok(true),
            Some("paused" | "archived") => Ok(false),
            _ => Err(format!("board_projects: unreadable status for {project:?}")),
        },
    }
}

/// `card` read afresh through `get` (`card_get` by id or number), with
/// whether every dependency is Done. Each answer must be for the card asked
/// for: a dependency reply that names another card is an error, not a Done.
fn fresh(
    card: u64,
    get: &mut dyn FnMut(&str) -> Result<Value, String>,
) -> Result<(Summary, bool), String> {
    let reply = get(&card.to_string())?;
    let now = reply
        .get("card")
        .and_then(summary)
        .ok_or("card_get: unreadable card")?;
    if now.number != card {
        return Err(format!(
            "asked for card #{card}, card_get answered for #{}",
            now.number
        ));
    }
    let mut all_done = true;
    for dep in &now.deps {
        let reply = get(dep)?;
        let dep_card = reply
            .get("card")
            .ok_or("card_get: no card in the dependency reply")?;
        if dep_card.get("id").and_then(Value::as_str) != Some(dep.as_str()) {
            return Err(format!(
                "card_get: asked for dependency {dep}, got another card"
            ));
        }
        match dep_card.get("column").and_then(Value::as_str) {
            Some("done") => {}
            Some(_) => all_done = false,
            None => return Err(format!("card_get: dependency {dep} has no column")),
        }
    }
    Ok((now, all_done))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        cards: Vec<Summary>,
        deps_ok: bool,
        open: bool,
        /// What `fresh` returns instead of the listed card: the board moved on.
        changed: Option<Summary>,
    }

    impl Fake {
        fn new(cards: Vec<Summary>, deps_ok: bool) -> Self {
            Self {
                cards,
                deps_ok,
                open: true,
                changed: None,
            }
        }
    }

    impl Board for Fake {
        fn project_open(&mut self) -> Result<bool, String> {
            Ok(self.open)
        }
        fn ready(&mut self) -> Result<Vec<Summary>, String> {
            Ok(self.cards.clone())
        }
        fn fresh(&mut self, card: u64) -> Result<(Summary, bool), String> {
            let now = match &self.changed {
                Some(c) => c.clone(),
                None => self
                    .cards
                    .iter()
                    .find(|c| c.number == card)
                    .cloned()
                    .unwrap(),
            };
            Ok((now, self.deps_ok))
        }
    }

    #[derive(Default)]
    struct Spy {
        started: Vec<u64>,
        busy: bool,
    }

    impl Launcher for Spy {
        fn busy(&mut self) -> bool {
            self.busy
        }
        fn start(&mut self, card: u64) -> Result<(), String> {
            self.started.push(card);
            Ok(())
        }
    }

    fn card(number: u64, tags: &[&str]) -> Summary {
        Summary {
            id: format!("id-{number}"),
            number,
            project: "p".into(),
            rev: 1,
            column: "ready".into(),
            claimed: false,
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            deps: Vec::new(),
        }
    }

    fn run(cards: Vec<Summary>, deps_ok: bool) -> Vec<u64> {
        let mut spy = Spy::default();
        poll(
            &mut Fake::new(cards, deps_ok),
            &mut spy,
            &mut HashSet::new(),
            false,
        )
        .unwrap();
        spy.started
    }

    #[test]
    fn one_approved_ready_card_starts_exactly_one_run() {
        assert_eq!(run(vec![card(7, &[APPROVED])], true), [7]);
    }

    #[test]
    fn only_one_of_several_starts_lowest_first() {
        let cards = vec![card(9, &[APPROVED]), card(3, &[APPROVED])];
        assert_eq!(run(cards, true), [3]);
    }

    #[test]
    fn a_card_without_the_go_is_not_started() {
        assert!(run(vec![card(7, &["let-em-loose"])], true).is_empty());
    }

    #[test]
    fn held_cards_are_not_started() {
        for hold in HOLDS {
            assert!(
                run(vec![card(7, &[APPROVED, hold])], true).is_empty(),
                "{hold}"
            );
        }
    }

    #[test]
    fn claimed_or_not_ready_cards_are_not_started() {
        let mut claimed = card(7, &[APPROVED]);
        claimed.claimed = true;
        let mut building = card(8, &[APPROVED]);
        building.column = "building".into();
        assert!(run(vec![claimed, building], true).is_empty());
    }

    #[test]
    fn open_dependencies_hold_a_card() {
        assert!(run(vec![card(7, &[APPROVED])], false).is_empty());
    }

    #[test]
    fn a_running_run_blocks_any_start() {
        let mut spy = Spy {
            busy: true,
            ..Spy::default()
        };
        let board = &mut Fake::new(vec![card(7, &[APPROVED])], true);
        let events = poll(board, &mut spy, &mut HashSet::new(), false).unwrap();
        assert_eq!(events, [Event::Busy]);
        assert!(spy.started.is_empty());
    }

    #[test]
    fn a_card_is_not_started_twice_while_still_listed_unclaimed() {
        let mut spy = Spy::default();
        let mut seen = HashSet::new();
        let board = &mut Fake::new(vec![card(7, &[APPROVED])], true);
        poll(board, &mut spy, &mut seen, false).unwrap();
        poll(board, &mut spy, &mut seen, false).unwrap();
        assert_eq!(spy.started, [7]);
    }

    #[test]
    fn dry_run_starts_nothing_and_names_every_candidate() {
        let mut spy = Spy::default();
        let board = &mut Fake::new(vec![card(3, &[APPROVED]), card(4, &[APPROVED])], true);
        let events = poll(board, &mut spy, &mut HashSet::new(), true).unwrap();
        assert_eq!(events, [Event::Would(3), Event::Would(4)]);
        assert!(spy.started.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_launcher_drops_the_board_token_and_passes_the_card() {
        std::env::set_var(BOARD_TOKEN_ENV, "secret");
        let out = std::env::temp_dir().join(format!("bw-{}", std::process::id()));
        let script = format!(
            "printf '%s|%s' \"$RUSTY_BOARD_CARD\" \"${BOARD_TOKEN_ENV}\" > {}",
            out.display()
        );
        let dir = std::env::temp_dir().join(format!("bw-state-{}", std::process::id()));
        let mut l = CommandLauncher::new(
            vec!["sh".into(), "-c".into(), script],
            State::open(&dir).unwrap(),
        );
        l.start(42).unwrap();
        while l.busy() {}
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "42|");
        assert_eq!(l.state.started().unwrap(), HashSet::from([42]));
        let _ = std::fs::remove_file(out);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_card_that_changed_after_the_listing_is_not_started() {
        let mut board = Fake::new(vec![card(7, &[APPROVED])], true);
        let mut claimed = card(7, &[APPROVED]);
        claimed.claimed = true;
        let mut held = card(7, &[APPROVED, "needs-nano"]);
        let mut moved = card(7, &[APPROVED]);
        moved.column = "blocked".into();
        held.claimed = false;
        for now in [claimed, held, moved, card(7, &[])] {
            board.changed = Some(now);
            let mut spy = Spy::default();
            poll(&mut board, &mut spy, &mut HashSet::new(), false).unwrap();
            assert!(spy.started.is_empty());
        }
    }

    #[test]
    fn a_paused_or_archived_project_starts_nothing() {
        let mut board = Fake::new(vec![card(7, &[APPROVED])], true);
        board.open = false;
        let mut spy = Spy::default();
        poll(&mut board, &mut spy, &mut HashSet::new(), false).unwrap();
        assert!(spy.started.is_empty());
    }

    struct FailOnce(bool, Vec<u64>);

    impl Launcher for FailOnce {
        fn busy(&mut self) -> bool {
            false
        }
        fn start(&mut self, card: u64) -> Result<(), String> {
            if !std::mem::replace(&mut self.0, true) {
                return Err("no spawn".into());
            }
            self.1.push(card);
            Ok(())
        }
    }

    #[test]
    fn a_failed_spawn_is_retried_on_the_next_poll() {
        let mut board = Fake::new(vec![card(7, &[APPROVED])], true);
        let mut launcher = FailOnce(false, Vec::new());
        let mut seen = HashSet::new();
        poll(&mut board, &mut launcher, &mut seen, false).unwrap();
        assert!(seen.is_empty());
        poll(&mut board, &mut launcher, &mut seen, false).unwrap();
        assert_eq!(launcher.1, [7]);
    }

    #[test]
    fn a_second_watcher_on_one_state_directory_is_refused() {
        let dir = std::env::temp_dir().join(format!("bw-lock-{}", std::process::id()));
        let first = State::open(&dir).unwrap();
        assert!(State::open(&dir).unwrap_err().contains("another watcher"));
        drop(first);
        // A command forked by another test holds a copy of the lock until it
        // execs (close-on-exec), so the release may take a moment.
        let freed = (0..100).any(|_| {
            State::open(&dir).is_ok() || {
                std::thread::sleep(std::time::Duration::from_millis(10));
                false
            }
        });
        assert!(freed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_restarted_watcher_waits_for_a_command_its_predecessor_started() {
        let dir = std::env::temp_dir().join(format!("bw-restart-{}", std::process::id()));
        let first = State::open(&dir).unwrap();
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        first.begin(5).unwrap();
        first.commit(5, identity(child.id())).unwrap();
        drop(first);
        let mut second = CommandLauncher::new(vec!["true".into()], State::open(&dir).unwrap());
        assert!(second.busy());
        assert_eq!(second.state.started().unwrap(), HashSet::from([5]));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!second.busy());
        // A recycled pid (same number, other start time) is not the command.
        let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
        let (num, rest) = pid.split_once(' ').unwrap();
        let (_, boot) = rest.split_once(' ').unwrap();
        std::fs::write(dir.join("pid"), format!("{num} 1 {boot}")).unwrap();
        assert!(!second.busy());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn summaries_read_the_board_list_shape() {
        let full = |claim: &str, tags: &str| {
            Value::parse(&format!(
                r#"{{"id":"u5","number":5,"project":"p","rev":3,"column":"ready","claim":{claim},"tags":{tags},"deps":["u1"]}}"#
            ))
            .unwrap()
        };
        let s = summary(&full("null", r#"["design-approved"]"#)).unwrap();
        assert!(s.startable());
        assert_eq!((s.id.as_str(), s.rev, s.project.as_str()), ("u5", 3, "p"));
        assert_eq!(s.deps, ["u1"]);
        assert!(summary(&full(r#""x""#, "[]")).unwrap().claimed);
        // Malformed tags are unreadable, not shorter.
        assert!(summary(&full("null", r#"["design-approved", 7]"#)).is_none());
        // A missing field is unreadable, never a default.
        for gone in ["id", "project", "rev", "claim", "tags", "deps", "column"] {
            let mut v = full("null", r#"["design-approved"]"#);
            let m = v.as_object_mut().unwrap();
            let keep: Vec<_> = m
                .iter()
                .filter(|(k, _)| k.as_str() != gone)
                .map(|(k, x)| (k.clone(), x.clone()))
                .collect();
            let mut o = Value::object();
            for (k, x) in keep {
                o.insert(k.as_str(), x);
            }
            assert!(summary(&o).is_none(), "{gone} missing");
        }
    }

    fn reply(json: &str) -> Value {
        Value::parse(json).unwrap()
    }

    fn card_reply(id: &str, number: u64, column: &str, deps: &str) -> String {
        format!(
            r#"{{"card":{{"id":"{id}","number":{number},"project":"p","rev":1,"column":"{column}","claim":null,"tags":["design-approved"],"deps":{deps}}}}}"#
        )
    }

    /// `fresh` over canned replies by requested id.
    fn run_fresh(card: u64, answers: &[(&str, String)]) -> Result<(Summary, bool), String> {
        fresh(card, &mut |id| {
            answers
                .iter()
                .find(|(k, _)| *k == id)
                .map(|(_, v)| reply(v))
                .ok_or_else(|| format!("no answer for {id}"))
        })
    }

    #[test]
    fn fresh_checks_each_dependency_is_the_one_asked_for() {
        let own = card_reply("u7", 7, "ready", r#"["d1","d2"]"#);
        let done = |id: &str| card_reply(id, 1, "done", "[]");
        let ok = [("7", own.clone()), ("d1", done("d1")), ("d2", done("d2"))];
        assert!(run_fresh(7, &ok).unwrap().1);
        // An unfinished dependency is not Done.
        let open = [
            ("7", own.clone()),
            ("d1", done("d1")),
            ("d2", card_reply("d2", 2, "building", "[]")),
        ];
        assert!(!run_fresh(7, &open).unwrap().1);
        // The unfinished one asked for, answered with another card that is Done.
        let swapped = [
            ("7", own.clone()),
            ("d1", done("d1")),
            ("d2", done("other")),
        ];
        assert!(run_fresh(7, &swapped)
            .unwrap_err()
            .contains("got another card"));
        // A dependency reply with no column or no card is an error.
        let nocol = [
            ("7", own.clone()),
            ("d1", done("d1")),
            ("d2", r#"{"card":{"id":"d2"}}"#.into()),
        ];
        assert!(run_fresh(7, &nocol).unwrap_err().contains("no column"));
        let nocard = [("7", own.clone()), ("d1", done("d1")), ("d2", "{}".into())];
        assert!(run_fresh(7, &nocard).is_err());
        // The board answers for another card number.
        let other = [("7", card_reply("u8", 8, "ready", "[]"))];
        assert!(run_fresh(7, &other)
            .unwrap_err()
            .contains("answered for #8"));
        // Malformed tags on the card itself.
        let bad = own.replace(r#"["design-approved"]"#, r#"["design-approved",1]"#);
        assert!(run_fresh(7, &[("7", bad)])
            .unwrap_err()
            .contains("unreadable card"));
    }

    #[test]
    fn project_status_is_read_strictly() {
        let r = |status: &str| reply(&format!(r#"{{"projects":{{"p":{{}}}},"status":{status}}}"#));
        // Control: a listed project with no status entry is active.
        assert!(project_open(&r("{}"), "p").unwrap());
        assert!(project_open(&r(r#"{"p":"experiment"}"#), "p").unwrap());
        assert!(!project_open(&r(r#"{"p":"paused"}"#), "p").unwrap());
        assert!(!project_open(&r(r#"{"p":"archived"}"#), "p").unwrap());
        // Unknown value, wrong type, wrong envelope, unknown project.
        assert!(project_open(&r(r#"{"p":"sleepy"}"#), "p").is_err());
        assert!(project_open(&r(r#"{"p":3}"#), "p").is_err());
        assert!(project_open(&r("[]"), "p").is_err());
        assert!(project_open(&reply(r#"{"projects":{"p":{}}}"#), "p").is_err());
        assert!(project_open(&reply(r#"{"status":{}}"#), "p").is_err());
        assert!(project_open(&r("{}"), "other").is_err());
    }

    const ID: &str = "42 777 8f0c1d2e-0000-4000-8000-123456789abc";

    fn live(_: u32) -> std::io::Result<bool> {
        Ok(true)
    }

    fn denied(_: u32) -> std::io::Result<bool> {
        Err(std::io::ErrorKind::PermissionDenied.into())
    }

    fn gone(_: u32) -> std::io::Result<bool> {
        Ok(false)
    }

    #[test]
    fn only_a_proven_exit_or_another_process_frees_the_watcher() {
        let same = |_: u32| Some(ID.to_owned());
        assert_eq!(check(ID, live, same), Check::Same);
        assert_eq!(check(ID, gone, same), Check::Gone);
        // The pid now belongs to another process: other start time, other boot.
        let reused = |_: u32| Some("42 888 8f0c1d2e-0000-4000-8000-123456789abc".to_owned());
        assert_eq!(check(ID, live, reused), Check::Gone);
        // Any error but "no such process" is not an exit.
        assert_eq!(check(ID, denied, same), Check::Unknown);
        // Identity unreadable while the process is there, or errors on re-probe.
        assert_eq!(check(ID, live, |_| None), Check::Unknown);
        let flaky = std::cell::Cell::new(0);
        let then_denied = |_: u32| {
            flaky.set(flaky.get() + 1);
            if flaky.get() == 1 {
                Ok(true)
            } else {
                Err(std::io::ErrorKind::PermissionDenied.into())
            }
        };
        assert_eq!(check(ID, then_denied, |_| None), Check::Unknown);
    }

    #[test]
    fn identity_parsing_is_strict() {
        for bad in [
            "",
            "garbage",
            "42 777",
            "x 777 abc",
            "42 y abc",
            "42 777 not hex!",
            "42 777 abc extra",
            "42  777 abc",
            "42 777 ",
            "-1 777 abc",
            "42 -5 abc",
            "pending 42",
            "unknown 42",
        ] {
            assert_eq!(
                check(bad, live, |_| Some(bad.to_owned())),
                Check::Unknown,
                "{bad:?}"
            );
        }
        assert_eq!(parse(ID), Some(42));
    }

    #[test]
    fn a_pending_mark_blocks_until_the_spawn_is_known() {
        let dir = std::env::temp_dir().join(format!("bw-pending-{}", std::process::id()));
        let state = State::open(&dir).unwrap();
        assert!(!state.alive(), "nothing recorded: nothing running");
        state.begin(9).unwrap();
        assert!(state.alive(), "a crash after begin leaves it blocked");
        state.abort().unwrap();
        assert!(!state.alive(), "a failed spawn lifts the mark");
        // The identity cannot be read after a spawn: the mark stays, the card is not recorded.
        state.begin(9).unwrap();
        assert!(state.commit(9, None).is_err());
        assert!(state.alive());
        assert!(state.started().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_state_that_cannot_be_written_stops_the_launch_before_the_spawn() {
        let dir = std::env::temp_dir().join(format!("bw-nowrite-{}", std::process::id()));
        let state = State::open(&dir).unwrap();
        // A directory where the mark belongs: the first write fails.
        std::fs::create_dir(dir.join("pid")).unwrap();
        let out = dir.join("ran");
        let script = format!("touch {}", out.display());
        let mut l = CommandLauncher::new(vec!["sh".into(), "-c".into(), script], state);
        assert!(l.start(3).is_err());
        assert!(!out.exists(), "nothing was spawned");
        assert!(l.busy(), "an unreadable record blocks");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_spawn_leaves_no_mark() {
        let dir = std::env::temp_dir().join(format!("bw-nospawn-{}", std::process::id()));
        let mut l = CommandLauncher::new(
            vec!["/nonexistent/bw-command".into()],
            State::open(&dir).unwrap(),
        );
        assert!(l.start(3).is_err());
        assert!(!l.busy());
        assert!(l.state.started().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_history_append_keeps_the_fence_and_the_card_never_relaunches() {
        let dir = std::env::temp_dir().join(format!("bw-append-{}", std::process::id()));
        let state = State::open(&dir).unwrap();
        // A directory where the history belongs: the append fails.
        std::fs::create_dir(dir.join("started")).unwrap();
        state.begin(4).unwrap();
        assert!(state.commit(4, Some(ID.to_owned())).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("pid")).unwrap(),
            "pending 4"
        );
        assert!(state.alive(), "still fenced: the identity was not released");
        assert!(
            state.started().is_err(),
            "an unreadable history is not trusted"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_malformed_history_is_refused() {
        let dir = std::env::temp_dir().join(format!("bw-history-{}", std::process::id()));
        let state = State::open(&dir).unwrap();
        for bad in ["7\nx\n", "7 8\n", "-1\n"] {
            std::fs::write(dir.join("started"), bad).unwrap();
            assert!(state.started().is_err(), "{bad:?}");
        }
        std::fs::write(dir.join("started"), "7\n8\n").unwrap();
        assert_eq!(state.started().unwrap(), HashSet::from([7, 8]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn start_refuses_over_a_pending_fence_and_leaves_it_alone() {
        let dir = std::env::temp_dir().join(format!("bw-fence-{}", std::process::id()));
        let state = State::open(&dir).unwrap();
        state.begin(9).unwrap();
        let mut l = CommandLauncher::new(vec!["true".into()], state);
        if LIVE {
            assert!(l.start(5).unwrap_err().contains("may still be running"));
        }
        assert_eq!(
            std::fs::read_to_string(dir.join("pid")).unwrap(),
            "pending 9"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
