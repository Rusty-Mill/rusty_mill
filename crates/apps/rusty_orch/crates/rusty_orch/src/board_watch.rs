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
//! A card is started only when it is in `ready`, unclaimed, carries the
//! approval tag [`APPROVED`], carries none of [`HOLDS`], and every
//! dependency is Done.

use std::collections::HashSet;
use std::process::{Child, Command, Stdio};

use orch_cli::BOARD_TOKEN_ENV;
use rusty_json::Value;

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
    /// The cards of the project's Ready column.
    fn ready(&mut self) -> Result<Vec<Summary>, String>;
    /// Whether every dependency of `card` is Done.
    fn deps_done(&mut self, card: u64) -> Result<bool, String>;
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
    let mut ready = board.ready()?;
    ready.sort_by_key(|c| c.number);
    let numbers: HashSet<u64> = ready.iter().map(|c| c.number).collect();
    seen.retain(|n| numbers.contains(n));
    let mut events = Vec::new();
    for card in ready
        .iter()
        .filter(|c| c.startable() && !seen.contains(&c.number))
    {
        match board.deps_done(card.number) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                events.push(Event::Failed(card.number, e));
                continue;
            }
        }
        if dry_run {
            events.push(Event::Would(card.number));
            continue;
        }
        seen.insert(card.number);
        match launcher.start(card.number) {
            Ok(()) => events.push(Event::Started(card.number)),
            Err(e) => events.push(Event::Failed(card.number, e)),
        }
        break;
    }
    Ok(events)
}

/// Runs `program args... ` with the card number in `RUSTY_BOARD_CARD`. The
/// board token is removed from its environment.
pub struct CommandLauncher {
    pub program: Vec<String>,
    child: Option<Child>,
}

impl CommandLauncher {
    pub fn new(program: Vec<String>) -> Self {
        Self {
            program,
            child: None,
        }
    }
}

impl Launcher for CommandLauncher {
    fn busy(&mut self) -> bool {
        match self.child.as_mut().map(Child::try_wait) {
            Some(Ok(None)) => true,
            _ => {
                self.child = None;
                false
            }
        }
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
        self.child = Some(child);
        Ok(())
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

pub(crate) fn summary(card: &Value) -> Option<Summary> {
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
    fn ready(&mut self) -> Result<Vec<Summary>, String> {
        let mut args = Value::object();
        args.insert("project", self.project.as_str())
            .insert("column", "ready")
            .insert("tag", APPROVED);
        let reply = self.call("board_list", &args)?;
        let cards = reply
            .get("cards")
            .and_then(Value::as_array)
            .ok_or("board_list: no cards in the reply")?;
        cards
            .iter()
            .map(|c| summary(c).ok_or_else(|| "board_list: unreadable card".to_owned()))
            .collect()
    }

    fn deps_done(&mut self, card: u64) -> Result<bool, String> {
        let mut args = Value::object();
        args.insert("id", card.to_string());
        let reply = self.call("card_get", &args)?;
        let deps = reply
            .get("card")
            .and_then(|c| c.get("deps"))
            .and_then(Value::as_array)
            .ok_or("card_get: no deps in the reply")?;
        for dep in deps {
            let id = dep.as_str().ok_or("card_get: unreadable dep")?;
            let mut args = Value::object();
            args.insert("id", id);
            let reply = self.call("card_get", &args)?;
            let column = reply
                .get("card")
                .and_then(|c| c.get("column"))
                .and_then(Value::as_str);
            if column != Some("done") {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        cards: Vec<Summary>,
        deps_ok: bool,
    }

    impl Board for Fake {
        fn ready(&mut self) -> Result<Vec<Summary>, String> {
            Ok(self.cards.clone())
        }
        fn deps_done(&mut self, _: u64) -> Result<bool, String> {
            Ok(self.deps_ok)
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
            &mut Fake { cards, deps_ok },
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
        let board = &mut Fake {
            cards: vec![card(7, &[APPROVED])],
            deps_ok: true,
        };
        let events = poll(board, &mut spy, &mut HashSet::new(), false).unwrap();
        assert_eq!(events, [Event::Busy]);
        assert!(spy.started.is_empty());
    }

    #[test]
    fn a_card_is_not_started_twice_while_still_listed_unclaimed() {
        let mut spy = Spy::default();
        let mut seen = HashSet::new();
        let board = &mut Fake {
            cards: vec![card(7, &[APPROVED])],
            deps_ok: true,
        };
        poll(board, &mut spy, &mut seen, false).unwrap();
        poll(board, &mut spy, &mut seen, false).unwrap();
        assert_eq!(spy.started, [7]);
    }

    #[test]
    fn dry_run_starts_nothing_and_names_every_candidate() {
        let mut spy = Spy::default();
        let board = &mut Fake {
            cards: vec![card(3, &[APPROVED]), card(4, &[APPROVED])],
            deps_ok: true,
        };
        let events = poll(board, &mut spy, &mut HashSet::new(), true).unwrap();
        assert_eq!(events, [Event::Would(3), Event::Would(4)]);
        assert!(spy.started.is_empty());
    }

    #[test]
    fn the_launcher_drops_the_board_token_and_passes_the_card() {
        std::env::set_var(BOARD_TOKEN_ENV, "secret");
        let out = std::env::temp_dir().join(format!("bw-{}", std::process::id()));
        let script = format!(
            "printf '%s|%s' \"$RUSTY_BOARD_CARD\" \"${BOARD_TOKEN_ENV}\" > {}",
            out.display()
        );
        let mut l = CommandLauncher::new(vec!["sh".into(), "-c".into(), script]);
        l.start(42).unwrap();
        while l.busy() {}
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "42|");
        let _ = std::fs::remove_file(out);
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
}
