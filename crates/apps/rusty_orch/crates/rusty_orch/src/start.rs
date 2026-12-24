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

pub const USAGE: &str = "usage: rusty_orch builder start --card <n> --board <http://host:port> --project <name> [--token-file <path>] --dry-run\n\nRead Ready card <n> and print the plan for its run as one JSON line: the BBP task (`card-<n>`), the brief\nmade from the card's text and the claim to post. Refuses when the project is paused or archived, when the board answers for a different card, or for a card that is not Ready, is claimed, lacks the\n`design-approved` tag, carries `needs-nano`, `gate:owner`, `parked` or `blocked`, or has a dependency not Done\n(#1892). Writes nothing. Only --dry-run is built: opening the task and the paid run wait for Nano's go.";

/// What `builder start` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub card: u64,
    pub board: String,
    pub project: String,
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
    let (mut card, mut board, mut project, mut token_file, mut dry_run) =
        (None, None, None, None, false);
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
            "--project" => project = Some(v),
            "--token-file" => token_file = Some(PathBuf::from(v)),
            other => return Err(usage(format!("unknown argument {other}"))),
        }
    }
    Ok(Options {
        card: card.ok_or_else(|| usage("--card is required".into()))?,
        board: board.ok_or_else(|| usage("--board is required".into()))?,
        project: project.ok_or_else(|| usage("--project is required".into()))?,
        token_file,
        dry_run,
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
        project: o.project.clone(),
        token_file: o.token_file.clone(),
    };
    let reader = HttpBoard {
        url: o.board.clone(),
        project: o.project.clone(),
        token_file: o.token_file.clone(),
    };
    let get = |n: u64| {
        let mut args = Value::object();
        args.insert("id", n.to_string());
        reader.call("card_get", &args)
    };
    Ok(format!(
        "{}\n",
        prepare(&mut board, &get, &o.project, o.card)?.json()
    ))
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
        assert_eq!((o.card, o.dry_run, o.project.as_str()), (12, true, "p"));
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

    #[test]
    fn only_dry_run_is_built() {
        let o = Options {
            card: 1,
            board: "http://x".into(),
            project: "p".into(),
            token_file: None,
            dry_run: false,
        };
        assert!(run(&o).unwrap_err().contains("only --dry-run"));
    }
}
