//! `rusty_orch builder start --card N` (#1892 slice 2): the board watcher's
//! command. It reads a Ready card, checks it is still startable (the watcher
//! is keyless and only a hint; orch decides), and plans the BBP task and
//! claim the card becomes: task `card-<n>`, the brief from the card's text,
//! one `claim` post. Opening the task, claiming the card and the paid
//! builder run are later slices and need Nano's go (#1892, 1894), so a start
//! without `--dry-run` fails closed here.

use std::path::PathBuf;

use rusty_json::Value;

use crate::args::ArgsError;
use crate::board_watch::{summary, Board, HttpBoard};

pub const USAGE: &str = "usage: rusty_orch builder start --card <n> --board <http://host:port> [--token-file <path>] --dry-run\n\nRead Ready card <n> and print the plan for its run as one JSON line: the BBP task (`card-<n>`), the brief\nmade from the card's text and the claim to post. Refuses a card that is not Ready, is claimed, lacks the\n`design-approved` tag, carries `needs-nano`, `gate:owner`, `parked` or `blocked`, or has a dependency not Done\n(#1892). Writes nothing. Only --dry-run is built: opening the task and the paid run wait for Nano's go.";

/// What `builder start` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub card: u64,
    pub board: String,
    pub token_file: Option<PathBuf>,
    pub dry_run: bool,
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
    let (mut card, mut board, mut token_file, mut dry_run) = (None, None, None, false);
    while let Some(a) = it.next() {
        if a == "-h" || a == "--help" {
            return Err(ArgsError::Help);
        }
        if a == "--dry-run" {
            dry_run = true;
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
            "--token-file" => token_file = Some(PathBuf::from(v)),
            other => return Err(usage(format!("unknown argument {other}"))),
        }
    }
    Ok(Options {
        card: card.ok_or_else(|| usage("--card is required".into()))?,
        board: board.ok_or_else(|| usage("--board is required".into()))?,
        token_file,
        dry_run,
    })
}

/// The card's text, as `card_get` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardText {
    pub number: u64,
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

/// Fail unless `card` may start: the watcher's own rules, checked again here.
fn check(board: &mut dyn Board, card: &Value) -> Result<(), String> {
    let s = summary(card).ok_or("card_get: unreadable card")?;
    if !s.startable() {
        return Err(format!(
            "card #{} is not startable: it must be ready, unclaimed, tagged design-approved and free of \
             needs-nano, gate:owner, parked and blocked",
            s.number
        ));
    }
    match board.deps_done(s.number)? {
        true => Ok(()),
        false => Err(format!(
            "card #{} has a dependency that is not Done",
            s.number
        )),
    }
}

/// Read, check and plan one card; the board is only read.
///
/// # Errors
///
/// A board failure, an unreadable card, or a card that may not start.
pub fn prepare(
    board: &mut dyn Board,
    get: &dyn Fn(u64) -> Result<Value, String>,
    number: u64,
) -> Result<Plan, String> {
    let reply = get(number)?;
    let card = reply.get("card").ok_or("card_get: no card in the reply")?;
    check(board, card)?;
    let text = CardText::read(card).ok_or("card_get: the card has no title or number")?;
    Ok(plan(&text))
}

/// Run `builder start`: only `--dry-run` is built.
///
/// # Errors
///
/// As [`prepare`]; without `--dry-run`, always.
pub fn run(o: &Options) -> Result<String, String> {
    if !o.dry_run {
        return Err(
            "only --dry-run is built: opening the task and the run wait for Nano's go (#1892)"
                .into(),
        );
    }
    let mut board = HttpBoard {
        url: o.board.clone(),
        project: String::new(),
        token_file: o.token_file.clone(),
    };
    let reader = HttpBoard {
        url: o.board.clone(),
        project: String::new(),
        token_file: o.token_file.clone(),
    };
    let get = |n: u64| {
        let mut args = Value::object();
        args.insert("id", n.to_string());
        reader.call("card_get", &args)
    };
    Ok(format!("{}\n", prepare(&mut board, &get, o.card)?.json()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board_watch::Summary;

    struct Deps(bool);
    impl Board for Deps {
        fn ready(&mut self) -> Result<Vec<Summary>, String> {
            Ok(vec![])
        }
        fn deps_done(&mut self, _: u64) -> Result<bool, String> {
            Ok(self.0)
        }
    }

    fn card(column: &str, claim: &str, tags: &[&str]) -> Value {
        let json = format!(
            r#"{{"card":{{"number":7,"title":"Do it","column":"{column}","claim":{claim},
            "tags":{tags:?},"summary":"S","body":"B","acceptance":"A","scope":"","prompt":""}}}}"#
        );
        Value::parse(&json).expect("fixture json")
    }

    fn go(c: Value, deps: bool) -> Result<Plan, String> {
        prepare(&mut Deps(deps), &move |_| Ok(c.clone()), 7)
    }

    #[test]
    fn options_need_card_and_board() {
        let a = |s: &[&str]| options(s.iter().map(|s| (*s).to_owned()));
        assert!(matches!(
            a(&["start", "--board", "http://x"]),
            Err(ArgsError::Usage(_))
        ));
        assert!(matches!(
            a(&["start", "--card", "x", "--board", "b"]),
            Err(ArgsError::Usage(_))
        ));
        let o = a(&["start", "--card", "#12", "--board", "http://x", "--dry-run"]).unwrap();
        assert_eq!((o.card, o.dry_run), (12, true));
    }

    #[test]
    fn approved_ready_card_becomes_task_and_claim() {
        let p = go(card("ready", "null", &["design-approved"]), true).unwrap();
        assert_eq!(p.task, "card-7");
        assert!(p.brief.starts_with("# Card #7: Do it\n"));
        assert!(p.brief.contains("## Acceptance\n\nA\n") && !p.brief.contains("## Scope"));
        assert!(p.claim.starts_with("Card #7: Do it."));
    }

    #[test]
    fn refuses_a_card_that_may_not_start() {
        let ok = ["design-approved"];
        for c in [
            card("building", "null", &ok),
            card("ready", r#""someone""#, &ok),
            card("ready", "null", &[]),
            card("ready", "null", &["design-approved", "needs-nano"]),
            card("ready", "null", &["design-approved", "blocked"]),
        ] {
            assert!(go(c, true).unwrap_err().contains("not startable"));
        }
        let e = go(card("ready", "null", &ok), false).unwrap_err();
        assert!(e.contains("dependency"));
    }

    #[test]
    fn only_dry_run_is_built() {
        let o = Options {
            card: 1,
            board: "http://x".into(),
            token_file: None,
            dry_run: false,
        };
        assert!(run(&o).unwrap_err().contains("only --dry-run"));
    }
}
