//! `rusty_orch lens intent` (#1456, D301, D312):
//! ask the configured Intent lens once which claims and domains a draft
//! intent revision affects, and print the `bbp human … intent` line for
//! Nano to run or edit. Posts nothing to BBP, the inbox or the board.
//!
//! The lens reads the task through its own BBP role (the current brief and
//! every claim, tainted as `lens run` saw them). Its call is metered against
//! the task on the experiment's meter, and goes only to providers cleared
//! for the highest class among the claims shown.

use std::path::{Path, PathBuf};

use orch_lens::call::{ask_raw, Ctx, Models, Raw, RawCalled, RawEnd};
use orch_lens::card::Card;
use orch_lens::class::DataClass;
use orch_lens::config::{Intent, Tools};
use orch_lens::context::raw_prefix;
use orch_lens::intent::{body, command, parse, Shown};
use orch_lens::meter::Meter;
use orch_lens::LensConfig;
use orch_store::Store;

use super::assertions;
use super::bbp::{run_id, Child, Session};
use super::check::DEFAULT_ASSERTIONS;
use super::registry::Registry;
use crate::args::ArgsError;

pub const USAGE: &str = "usage: rusty_orch lens intent <config.json> --bbp <bbp binary> --dir <bbp dir> --task <task>\n           --draft <file> --state <orch state dir> --experiment <name> [--rules <file>]\n           [--assertions <file>] [--repo <dir>]\n\nAsk the config's Intent lens once which claims and domains the draft brief at --draft\naffects, and print the `bbp human ... intent` line to run or edit (#1456). Posts nothing.\nThe lens reads the task as its own BBP role; the call is metered against the task.";

/// What to ask.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub config: PathBuf,
    pub bbp: PathBuf,
    pub dir: PathBuf,
    pub task: String,
    pub draft: PathBuf,
    pub state: PathBuf,
    pub experiment: String,
    pub rules: Option<PathBuf>,
    pub assertions: PathBuf,
    pub repo: PathBuf,
}

/// Parse `intent <config> --bbp … --dir … --task … --draft … --state … --experiment …`.
pub fn options(argv: impl IntoIterator<Item = String>, cwd: PathBuf) -> Result<Options, ArgsError> {
    let mut args = argv.into_iter();
    if args.next().as_deref() != Some("intent") {
        return Err(ArgsError::Help);
    }
    const FLAGS: [&str; 9] = [
        "--bbp",
        "--dir",
        "--task",
        "--draft",
        "--state",
        "--experiment",
        "--rules",
        "--assertions",
        "--repo",
    ];
    let mut config = None;
    let mut flags = std::collections::BTreeMap::new();
    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            return Err(ArgsError::Help);
        }
        if let Some(flag) = FLAGS.iter().find(|f| **f == arg) {
            let value = args
                .next()
                .filter(|v| !v.is_empty() && !v.starts_with('-'))
                .ok_or_else(|| ArgsError::Usage(format!("{arg} needs a value")))?;
            if flags.insert(*flag, value).is_some() {
                return Err(ArgsError::Usage(format!("duplicate {arg}")));
            }
            continue;
        }
        if arg.starts_with('-') || config.is_some() {
            return Err(ArgsError::Usage(format!("unexpected argument {arg:?}")));
        }
        config = Some(PathBuf::from(arg));
    }
    let mut take = |f: &str| flags.remove(f);
    let required =
        |v: Option<String>, f: &str| v.ok_or_else(|| ArgsError::Usage(format!("{f} is required")));
    Ok(Options {
        config: config.ok_or_else(|| ArgsError::Usage("a lens config is required".into()))?,
        bbp: required(take("--bbp"), "--bbp")?.into(),
        dir: required(take("--dir"), "--dir")?.into(),
        task: required(take("--task"), "--task")?,
        draft: required(take("--draft"), "--draft")?.into(),
        state: required(take("--state"), "--state")?.into(),
        experiment: required(take("--experiment"), "--experiment")?,
        rules: take("--rules").map(PathBuf::from),
        assertions: take("--assertions")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_ASSERTIONS)),
        repo: take("--repo").map(PathBuf::from).unwrap_or(cwd),
    })
}

/// Read the task, ask the lens, print the line.
pub fn run(o: &Options) -> Result<String, String> {
    let text = read(&o.config)?;
    let config = LensConfig::parse(&text).map_err(|e| format!("{}: {e}", o.config.display()))?;
    let lens = config
        .intent
        .clone()
        .ok_or("lens intent needs an \"intent\" entry in the lens config")?;
    let base = o.config.parent().unwrap_or(Path::new("."));
    let prompt = read(&base.join(&lens.prompt))?;
    let draft = read(&o.draft)?;
    let rules = o
        .rules
        .as_deref()
        .map(read)
        .transpose()?
        .unwrap_or_default();
    let board = super::run::board(&o.dir, &o.task)?;
    let mut store = Store::open(&o.state).map_err(|e| e.to_string())?;
    let taints = store
        .load_taints(&board)
        .map_err(|e| format!("taint table: {e}"))?;
    // Lenses since removed or renamed still count as lenses, so a post of
    // theirs with no taint entry reads as sensitive (D139).
    let history = super::run::lens_history(&super::run::load_state(&store, &board)?);
    let child = Child::spawn(&o.bbp, &o.dir, &o.task, &lens.id)?;
    let mut seat = Session::new(&lens.id, child, &run_id()?).follow_every_domain();
    seat.taint(&taints, &history);
    seat.refresh(&config)?;
    let current = seat.brief()?;
    let cards = seat.cards(&config);
    let grants = assertions::load(&o.assertions).unwrap_or_else(|e| {
        eprintln!("rusty_orch: assertions ignored: {e}");
        assertions::Grants::none()
    });
    let mut registry = Registry::build(&config, &o.repo, &grants)?;
    let mut meter = match store.load_meter(&o.experiment).map_err(|e| e.to_string())? {
        Some(snap) => Meter::restore(config.ceilings, &snap),
        None => Meter::new(config.ceilings, 0),
    };
    let mut save = |m: &Meter| {
        store
            .save_meter(&o.experiment, &m.snapshot())
            .map_err(|e| e.to_string())
    };
    let ctx = Ctx {
        task: &o.task,
        providers: &config.providers,
        meter: &mut meter,
        save: &mut save,
    };
    let asked = Asked {
        lens: &lens,
        current: &current,
        draft: &draft,
        rules: &rules,
        prompt: &prompt,
        cards: &cards,
    };
    suggest(&asked, ctx, &mut registry, o)
}

/// What the call is about.
pub struct Asked<'a> {
    pub lens: &'a Intent,
    pub current: &'a str,
    pub draft: &'a str,
    pub rules: &'a str,
    pub prompt: &'a str,
    pub cards: &'a [Card],
}

/// Ask once and render the printed line, with what was passed over or
/// dropped as `#` lines before it.
///
/// # Errors
///
/// When no provider answered, a ceiling stopped the call, the meter could
/// not be saved, or the reply was refused.
pub fn suggest(
    asked: &Asked<'_>,
    ctx: Ctx<'_>,
    models: &mut dyn Models,
    o: &Options,
) -> Result<String, String> {
    let shown: Vec<Shown> = asked
        .cards
        .iter()
        .map(|c| Shown {
            id: c.id,
            text: c.text.clone(),
            domains: c.domains.clone(),
        })
        .collect();
    let class = asked
        .cards
        .iter()
        .map(|c| c.class)
        .max()
        .unwrap_or(DataClass::Internal)
        .max(DataClass::Internal);
    let prefix = raw_prefix(asked.current, asked.rules, asked.prompt);
    let question = body(asked.current, asked.draft, &shown);
    let raw = Raw {
        providers: &asked.lens.providers,
        tools: Tools::None,
        class,
        prefix: &prefix,
        body: &question,
    };
    let RawCalled {
        passed,
        end,
        unsaved,
    } = ask_raw(&raw, ctx, models);
    let mut out = String::new();
    for (p, why) in &passed {
        out.push_str(&format!("# passed over {p}: {why}\n"));
    }
    if let Some(e) = unsaved {
        return Err(format!("{out}meter not saved: {e}"));
    }
    let (provider, text) = match end {
        RawEnd::Answered { provider, text, .. } => (provider, text),
        RawEnd::Failed {
            provider, error, ..
        } => return Err(format!("{out}{provider} failed: {error:?}")),
        RawEnd::Stopped(stop) => return Err(format!("{out}stopped: {stop}")),
        RawEnd::Exhausted => return Err(format!("{out}no provider took the call")),
        RawEnd::Unsaved(e) => return Err(format!("{out}meter not saved: {e}")),
    };
    let s = parse(&text, &shown).map_err(|e| format!("{out}{provider} reply refused: {e}"))?;
    for d in &s.dropped {
        out.push_str(&format!("# dropped: {d}\n"));
    }
    out.push_str(&command(
        &o.dir.to_string_lossy(),
        &o.task,
        &o.draft.to_string_lossy(),
        &s,
    ));
    Ok(out)
}

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("cannot read {}: {e}", p.display()))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use orch_core::AgentId;
    use orch_dispatch::ClassifiedError;
    use orch_lens::{Answer, Model, Question, Reply, Usage};
    use rusty_bbp::{ClaimStatus, MsgId, PrincipalId, Stakes};

    use super::*;

    const CONFIG: &str = r#"{
      "providers": {
        "local": {"kind": "openai-http", "base_url": "http://127.0.0.1:8080/v1", "model": "m",
                  "context_tokens": 32768, "price": {"input": 0, "output": 0, "cached_input": 0}},
        "codex": {"kind": "codex-cli", "context_tokens": 200000,
                  "price": {"input": 0, "output": 0, "cached_input": 0}},
        "claude": {"kind": "claude-cli", "context_tokens": 200000,
                   "price": {"input": 0, "output": 0, "cached_input": 0}}
      },
      "ceilings": {"experiment_usd": 1, "task_usd": 1, "task_calls": 10},
      "lenses": [
        {"id": "adversary", "prompt": "p", "domains": ["*"],
         "may_post": {"evidence": ["counter"]},
         "models": {"routine": ["codex"], "contested": ["codex"]}}
      ],
      "intent": {"id": "intent", "prompt": "i", "providers": ["claude", "local"]}
    }"#;

    #[derive(Default)]
    struct Script {
        replies: VecDeque<String>,
        asked: Vec<(AgentId, Question)>,
        current: Option<AgentId>,
    }

    impl Model for Script {
        fn ask(&mut self, q: &Question) -> Result<Answer, ClassifiedError> {
            self.asked.push((self.current.expect("got"), q.clone()));
            Ok(Answer {
                reply: Reply::Raw(self.replies.pop_front().expect("scripted")),
                usage: Usage::default(),
            })
        }
    }

    impl Models for Script {
        fn get(&mut self, id: AgentId, _: Tools) -> Option<&mut dyn Model> {
            self.current = Some(id);
            Some(self)
        }
    }

    fn card(id: u64, domain: &str, class: DataClass) -> Card {
        Card {
            id: MsgId(id),
            author: PrincipalId("operator".to_owned()),
            text: format!("claim {id}"),
            domains: vec![domain.to_owned()],
            status: ClaimStatus::Accepted,
            score: 8,
            accept_at: 8,
            epoch: 0,
            stakes: Stakes::Low,
            reversible: true,
            answers: None,
            deps: vec![],
            spent: 0,
            budget: 8,
            evidence: vec![],
            candidates: vec![],
            current: None,
            built: false,
            exhausted: false,
            class,
        }
    }

    fn opts() -> Options {
        options(
            "intent c.json --bbp b --dir /srv/bbp --task dedup --draft v2.md --state s --experiment e"
                .split(' ')
                .map(str::to_owned),
            PathBuf::from("/cwd"),
        )
        .expect("options")
    }

    fn go(cards: &[Card], replies: &[&str], task_calls: u32) -> (Result<String, String>, Script) {
        let config = LensConfig::parse(CONFIG).expect("config");
        let lens = config.intent.clone().expect("intent");
        let mut models = Script {
            replies: replies.iter().map(|r| (*r).to_owned()).collect(),
            ..Script::default()
        };
        let mut ceilings = config.ceilings;
        ceilings.task_calls = task_calls;
        let mut meter = Meter::new(ceilings, 0);
        let mut save = |_: &Meter| Ok(());
        let ctx = Ctx {
            task: "dedup",
            providers: &config.providers,
            meter: &mut meter,
            save: &mut save,
        };
        let asked = Asked {
            lens: &lens,
            current: "always: a",
            draft: "always: b",
            rules: "rules",
            prompt: "intent prompt",
            cards,
        };
        let out = suggest(&asked, ctx, &mut models, &opts());
        (out, models)
    }

    #[test]
    fn it_prints_the_hosts_intent_line_and_posts_nothing() {
        let cards = [
            card(4, "storage", DataClass::Internal),
            card(9, "scan", DataClass::Internal),
        ];
        let (out, models) = go(
            &cards,
            &[r#"{"claims": [4, 12], "domains": ["storage"]}"#],
            10,
        );
        assert_eq!(
            out.unwrap(),
            "# dropped: claim 12 was not shown\nbbp human --dir /srv/bbp --task dedup intent v2.md claims=msg:4 domains=storage\n"
        );
        let (who, q) = &models.asked[0];
        assert_eq!(who.as_str(), "claude");
        assert!(q.prefix.contains("intent prompt"));
        assert!(
            q.body.contains("# Draft revision\nalways: b") && q.body.contains("9 [scan] claim 9")
        );
    }

    #[test]
    fn a_sensitive_claim_keeps_the_call_off_providers_not_cleared() {
        let cards = [card(4, "real-data", DataClass::Sensitive)];
        let (out, models) = go(&cards, &[r#"{"claims": [4], "domains": []}"#], 10);
        let out = out.unwrap();
        assert!(out.starts_with("# passed over claude"), "{out}");
        assert_eq!(models.asked[0].0.as_str(), "local");
    }

    #[test]
    fn failures_print_no_line() {
        let cards = [card(4, "storage", DataClass::Internal)];
        let (out, _) = go(&cards, &["not json", "also not"], 10);
        assert!(out.is_err_and(|e| e.contains("reply refused")));
        let (out, models) = go(&cards, &[], 0);
        assert!(out.is_err_and(|e| e.contains("stopped")));
        assert!(models.asked.is_empty());
    }

    #[test]
    fn options_need_the_draft_and_take_defaults() {
        let o = opts();
        assert_eq!(o.draft, PathBuf::from("v2.md"));
        assert_eq!(o.repo, PathBuf::from("/cwd"));
        assert_eq!(o.assertions, PathBuf::from(DEFAULT_ASSERTIONS));
        let missing = options(
            "intent c.json --bbp b --dir d --task t --state s --experiment e"
                .split(' ')
                .map(str::to_owned),
            PathBuf::new(),
        );
        assert!(matches!(missing, Err(ArgsError::Usage(m)) if m.contains("--draft")));
        let help = options(["intent".to_owned(), "-h".to_owned()], PathBuf::new());
        assert!(matches!(help, Err(ArgsError::Help)));
    }
}
