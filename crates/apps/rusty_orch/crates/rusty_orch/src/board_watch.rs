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
    pub number: u64,
    pub column: String,
    pub claimed: bool,
    pub tags: Vec<String>,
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
    pub fn started(&self) -> HashSet<u64> {
        std::fs::read_to_string(self.dir.join("started"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    }

    fn record(&self, card: u64, pid: u32) -> Result<(), String> {
        self.record_with(card, pid, identity(pid))
    }

    /// An identity that cannot be read is recorded as `unknown`, which
    /// blocks every later launch until an operator clears the `pid` file:
    /// a command that may still run is never forgotten.
    fn record_with(&self, card: u64, pid: u32, id: Option<String>) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("state: {e}");
        // The pid first: a crash between the two files still blocks a second run.
        let line = id.unwrap_or_else(|| format!("unknown {pid}"));
        std::fs::write(self.dir.join("pid"), line).map_err(fail)?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("started"))
            .map_err(fail)?;
        writeln!(f, "{card}").map_err(fail)
    }

    /// Whether the command last recorded may still be running. Only a
    /// confirmed exit, or a pid that now belongs to another process (start
    /// time or boot id differs), frees the watcher; an unreadable or
    /// malformed record, or an identity that cannot be read, blocks.
    fn alive(&self) -> bool {
        match std::fs::read_to_string(self.dir.join("pid")) {
            Ok(recorded) => !matches!(check(&recorded), Check::Gone),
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

fn check(recorded: &str) -> Check {
    let Some(pid) = recorded
        .split_whitespace()
        .next()
        .and_then(|p| p.parse::<u32>().ok())
    else {
        return Check::Unknown;
    };
    if recorded.split_whitespace().count() != 3 {
        return Check::Unknown;
    }
    match std::fs::metadata(format!("/proc/{pid}")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Check::Gone,
        Err(_) => Check::Unknown,
        Ok(_) => match identity(pid) {
            Some(now) if now == recorded => Check::Same,
            Some(_) => Check::Gone,
            // Gone between the two reads, or unreadable: only the first is an exit.
            None if std::fs::metadata(format!("/proc/{pid}")).is_err() => Check::Gone,
            None => Check::Unknown,
        },
    }
}

/// `pid`, its start time (clock ticks since boot) and the boot id, or `None`
/// when either cannot be read.
fn identity(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name is in parentheses and may hold spaces: count from its end.
    let start = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("{pid} {start} {}", boot.trim()))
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
            Some(Ok(None)) => return true,
            Some(_) => self.child = None,
            None => {}
        }
        self.state.alive()
    }

    fn start(&mut self, card: u64) -> Result<(), String> {
        let (exe, args) = self.program.split_first().ok_or("no command")?;
        let child = Command::new(exe)
            .args(args)
            .env("RUSTY_BOARD_CARD", card.to_string())
            .env_remove(BOARD_TOKEN_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| format!("{exe}: {e}"))?;
        let recorded = self.state.record(card, child.id());
        self.child = Some(child);
        recorded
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
    fn call(&self, op: &str, args: &Value) -> Result<Value, String> {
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

fn summary(card: &Value) -> Option<Summary> {
    Some(Summary {
        number: card.get("number")?.as_u64()?,
        column: card.get("column")?.as_str()?.to_owned(),
        claimed: card.get("claim").is_some_and(|c| !c.is_null()),
        tags: card
            .get("tags")?
            .as_array()?
            .iter()
            .filter_map(|t| t.as_str().map(str::to_owned))
            .collect(),
    })
}

impl Board for HttpBoard {
    fn project_open(&mut self) -> Result<bool, String> {
        let reply = self.call("board_projects", &Value::object())?;
        let status = reply
            .get("status")
            .and_then(|s| s.get(self.project.as_str()))
            .and_then(Value::as_str);
        // An absent entry is an active project.
        Ok(matches!(status, None | Some("active" | "experiment")))
    }

    fn ready(&mut self) -> Result<Vec<Summary>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut args = Value::object();
            args.insert("project", self.project.as_str())
                .insert("column", "ready")
                .insert("tag", APPROVED)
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
        let get = |this: &Self, id: &str| {
            let mut args = Value::object();
            args.insert("id", id);
            this.call("card_get", &args)
        };
        let reply = get(self, &card.to_string())?;
        let card = reply.get("card").ok_or("card_get: no card in the reply")?;
        let now = summary(card).ok_or("card_get: unreadable card")?;
        let deps = card
            .get("deps")
            .and_then(Value::as_array)
            .ok_or("card_get: no deps in the reply")?;
        for dep in deps {
            let id = dep.as_str().ok_or("card_get: unreadable dep")?;
            let reply = get(self, id)?;
            let column = reply
                .get("card")
                .and_then(|c| c.get("column"))
                .and_then(Value::as_str);
            if column != Some("done") {
                return Ok((now, false));
            }
        }
        Ok((now, true))
    }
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
            number,
            column: "ready".into(),
            claimed: false,
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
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

    #[cfg(unix)]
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
        assert_eq!(l.state.started(), HashSet::from([42]));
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
        assert!(State::open(&dir).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_restarted_watcher_waits_for_a_command_its_predecessor_started() {
        let dir = std::env::temp_dir().join(format!("bw-restart-{}", std::process::id()));
        let first = State::open(&dir).unwrap();
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        first.record(5, child.id()).unwrap();
        drop(first);
        let mut second = CommandLauncher::new(vec!["true".into()], State::open(&dir).unwrap());
        assert!(second.busy());
        assert_eq!(second.state.started(), HashSet::from([5]));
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
        let v = Value::parse(
            r#"{"number":5,"column":"ready","claim":null,"tags":["design-approved"]}"#,
        )
        .unwrap();
        assert!(summary(&v).unwrap().startable());
        let v = Value::parse(r#"{"number":5,"column":"ready","claim":"x","tags":[]}"#).unwrap();
        assert!(summary(&v).unwrap().claimed);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_unreadable_or_malformed_identity_keeps_the_watcher_blocked() {
        let dir = std::env::temp_dir().join(format!("bw-unknown-{}", std::process::id()));
        let state = State::open(&dir).unwrap();
        assert!(!state.alive(), "nothing recorded: nothing running");
        // No identity could be read at launch: recorded as unknown, blocks.
        state.record_with(9, 4_000_000, None).unwrap();
        assert!(state.alive());
        assert_eq!(state.started(), HashSet::from([9]));
        for junk in ["", "garbage", "12 34", "x 1 b"] {
            std::fs::write(dir.join("pid"), junk).unwrap();
            assert!(state.alive(), "{junk:?}");
        }
        // A confirmed exit (no such process) frees it.
        std::fs::write(dir.join("pid"), "4000000 1 boot").unwrap();
        assert!(!state.alive());
        let _ = std::fs::remove_dir_all(dir);
    }
}
