//! The Survey lens's pass in `lens run` (#1456; D299, D300, D302,
//! D313, D328):
//! when the config has a `survey` entry, one pass per run, before the
//! ordinary passes, through the lens's own BBP session.
//!
//! Two calls, each made only when owed, so a rerun posts only what is
//! missing (judged from BBP alone):
//! 1. **Intent lines.** The brief's lines with no Survey claim yet, asked
//!    of every listed provider cleared for the brief, local ones included,
//!    with no tools.
//! 2. **Base behaviour.** Only with a `baseline` and no base claim yet:
//!    asked of the listed CLI providers only, with read-only tools working
//!    in a detached worktree of `baseline`. A cloud provider reads only a
//!    filtered view (D138, D59), which that worktree is not, so the call
//!    goes to no cloud provider for now and, every CLI being cloud, is
//!    skipped and logged (D330).
//!
//! Every call is metered against the task. A ceiling ends the pass and is
//! returned, so the caller pauses the task. A reply that does not parse, or
//! a call no provider took, is logged and posts nothing: the next run asks
//! again. A refused post ends the run.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use orch_core::AgentId;
use orch_lens::call::{ask_raw, Ctx, Models, Raw, RawEnd};
use orch_lens::class::DataClass;
use orch_lens::config::{Survey, Tools};
use orch_lens::context::raw_prefix;
use orch_lens::meter::Stop;
use orch_lens::round::{Board, PostError};
use orch_lens::survey::{self, is_base, line_of, Line, Plan, Reply, Task};
use orch_lens::taint::Taints;
use orch_lens::{LensConfig, Post};
use rusty_bbp::{ArtId, MsgId, Ref};
use rusty_worktree::Repo;
use std::collections::BTreeSet;

use super::bbp::{Child, Rpc, Session};
use super::run::Metering;

/// The class of everything a Survey call is shown: the frozen brief and,
/// for the base call, the base tree (a cloud provider reads only the
/// filtered view, D138).
const CONTEXT: DataClass = DataClass::Internal;

/// What the pass reads and posts through: the lens's BBP session.
pub trait Seat {
    fn refresh(&mut self, config: &LensConfig) -> Result<(), String>;
    /// The current brief artifact and its text.
    fn brief(&mut self) -> Result<(ArtId, String), String>;
    /// The refs of every claim this lens posted.
    fn own_refs(&self) -> Vec<Ref>;
    fn post(&mut self, posts: &[Post]) -> Result<Vec<MsgId>, PostError>;
}

/// The Survey lens's session, with the role it speaks as.
pub struct Lens<R> {
    pub id: String,
    pub session: Session<R>,
}

impl<R: Rpc> Seat for Lens<R> {
    fn refresh(&mut self, config: &LensConfig) -> Result<(), String> {
        self.session.refresh(config)
    }

    fn brief(&mut self) -> Result<(ArtId, String), String> {
        let text = self.session.brief()?;
        let id = self.session.brief_id().ok_or("the task has no brief")?;
        Ok((id, text))
    }

    fn own_refs(&self) -> Vec<Ref> {
        self.session
            .claim_refs_by(&self.id)
            .into_iter()
            .cloned()
            .collect()
    }

    fn post(&mut self, posts: &[Post]) -> Result<Vec<MsgId>, PostError> {
        Board::post(&mut self.session, &self.id, posts)
    }
}

/// The base tree the base call reads, when the task has one.
pub enum Base<'a> {
    /// Greenfield: no base call.
    None,
    /// A `baseline` the pass can't read; the reason is logged.
    Unready(String),
    /// A `baseline` checked out for the call, with the models that work in
    /// it. `filtered` says whether the tree is the filtered view a cloud
    /// provider may read.
    Ready {
        commit: &'a str,
        filtered: bool,
        exists: &'a dyn Fn(&str) -> bool,
        models: &'a mut dyn Models,
    },
}

/// What the pass needs besides the seat and the base tree.
pub struct Surveying<'a> {
    pub config: &'a LensConfig,
    pub survey: &'a Survey,
    pub prompt: &'a str,
    pub rules: &'a str,
}

/// Where the pass records each post's taint.
pub struct Tainting<'a> {
    pub taints: &'a mut Taints,
    pub save: &'a mut dyn FnMut(&Taints) -> Result<(), String>,
}

/// Run the pass. `models` takes the intent-line call.
///
/// # Errors
///
/// A seat that can't be read, a refused post, or a meter or taint table
/// that can't be saved. A ceiling is `Ok(Some(stop))`.
pub fn pass(
    lens: &Surveying<'_>,
    seat: &mut dyn Seat,
    base: Base<'_>,
    mut metering: Metering<'_>,
    models: &mut dyn Models,
    tainting: &mut Tainting<'_>,
    log: &mut String,
) -> Result<Option<Stop>, String> {
    seat.refresh(lens.config)?;
    let (brief, text) = seat.brief()?;
    let lines = match survey::lines(&text) {
        Ok(l) => l,
        Err(e) => {
            let _ = writeln!(log, "survey: {e}; nothing posted");
            return Ok(None);
        }
    };
    for d in &lines.doubled {
        let _ = writeln!(
            log,
            "survey: intent line {d:?} appears twice; surveyed once"
        );
    }
    let own = seat.own_refs();
    let covered: BTreeSet<String> = own.iter().filter_map(line_of).map(str::to_owned).collect();
    let owed: Vec<Line> = lines
        .lines
        .into_iter()
        .filter(|l| !covered.contains(&l.hash()))
        .collect();
    let prefix = raw_prefix(&text, lens.rules, lens.prompt);
    let brief_only = lens.survey.brief_providers(&lens.config.providers);
    for p in lens
        .survey
        .providers
        .iter()
        .filter(|p| !brief_only.contains(p))
    {
        let _ = writeln!(
            log,
            "survey: {p} skipped for the intent-line call: it can't run tool-less"
        );
    }
    if !owed.is_empty() {
        let body = lines_body(&owed);
        let call = Call {
            providers: &brief_only,
            tools: Tools::None,
            prefix: &prefix,
            body: &body,
            count: owed.len(),
        };
        let stop = ask(
            lens,
            call,
            &mut metering,
            models,
            log,
            |reply| {
                let reply = Reply {
                    lines: reply.lines,
                    base: vec![],
                };
                let none = BTreeSet::new();
                survey::plan(
                    &reply,
                    task(brief, &owed, &none, false, lens.survey),
                    &|_| false,
                )
            },
            seat,
            tainting,
        )?;
        if stop.is_some() {
            return Ok(stop);
        }
    }
    if own.iter().any(is_base) {
        return Ok(None);
    }
    base_call(lens, seat, base, brief, &prefix, metering, tainting, log)
}

#[allow(clippy::too_many_arguments)]
fn base_call(
    lens: &Surveying<'_>,
    seat: &mut dyn Seat,
    base: Base<'_>,
    brief: ArtId,
    prefix: &str,
    mut metering: Metering<'_>,
    tainting: &mut Tainting<'_>,
    log: &mut String,
) -> Result<Option<Stop>, String> {
    let (commit, filtered, exists, models) = match base {
        Base::None => return Ok(None),
        Base::Unready(why) => {
            let _ = writeln!(log, "survey: base call skipped: {why}");
            return Ok(None);
        }
        Base::Ready {
            commit,
            filtered,
            exists,
            models,
        } => (commit, filtered, exists, models),
    };
    let tools = base_providers(lens, filtered);
    if tools.is_empty() {
        let _ = writeln!(log, "survey: base call skipped: {}", held_reason(filtered));
        return Ok(None);
    }
    let body = base_body(commit, lens.survey.max_claims);
    let call = Call {
        providers: &tools,
        tools: Tools::ReadOnly,
        prefix,
        body: &body,
        count: 0,
    };
    ask(
        lens,
        call,
        &mut metering,
        models,
        log,
        |reply| {
            let reply = Reply {
                lines: vec![],
                base: reply.base,
            };
            let none = BTreeSet::new();
            survey::plan(&reply, task(brief, &[], &none, true, lens.survey), exists)
        },
        seat,
        tainting,
    )
}

/// The listed providers that may take the base call: the CLI ones (read-only
/// tools), and of those only non-cloud ones unless the tree is the filtered
/// view (D138, D330).
pub fn base_providers(lens: &Surveying<'_>, filtered: bool) -> Vec<AgentId> {
    let providers = &lens.config.providers;
    lens.survey
        .tool_providers(providers)
        .into_iter()
        .filter(|p| filtered || providers.get(p).is_some_and(|q| !q.kind.is_cloud()))
        .collect()
}

/// Why [`base_providers`] is empty.
pub fn held_reason(filtered: bool) -> &'static str {
    if filtered {
        "no CLI provider is listed for read-only tools"
    } else {
        "held: the base tree is not the filtered view a cloud provider may read, \
         and no listed CLI provider is local (D330)"
    }
}

/// Owed lines only reach the plan, so nothing is covered there.
fn task<'a>(
    brief: ArtId,
    lines: &'a [Line],
    covered: &'a BTreeSet<String>,
    base_due: bool,
    s: &Survey,
) -> Task<'a> {
    Task {
        brief,
        lines,
        covered,
        base_due,
        max_claims: s.max_claims,
    }
}

/// One Survey call.
struct Call<'a> {
    providers: &'a [AgentId],
    tools: Tools,
    prefix: &'a str,
    body: &'a str,
    /// The lines the body numbers.
    count: usize,
}

/// Ask, parse, plan, post, taint. `Ok(Some(stop))` on a ceiling.
#[allow(clippy::too_many_arguments)]
fn ask(
    lens: &Surveying<'_>,
    call: Call<'_>,
    metering: &mut Metering<'_>,
    models: &mut dyn Models,
    log: &mut String,
    plan: impl FnOnce(Reply) -> Plan,
    seat: &mut dyn Seat,
    tainting: &mut Tainting<'_>,
) -> Result<Option<Stop>, String> {
    let raw = Raw {
        providers: call.providers,
        tools: call.tools,
        class: CONTEXT,
        prefix: call.prefix,
        body: call.body,
    };
    let ctx = Ctx {
        task: metering.task,
        providers: &lens.config.providers,
        meter: &mut *metering.meter,
        save: &mut *metering.save,
    };
    let called = ask_raw(&raw, ctx, models);
    for (p, why) in &called.passed {
        let _ = writeln!(log, "survey: passed over {p}: {why}");
    }
    if let Some(e) = called.unsaved {
        return Err(format!("survey: meter not saved: {e}"));
    }
    let (provider, text) = match called.end {
        RawEnd::Answered { provider, text, .. } => (provider, text),
        RawEnd::Stopped(stop) => return Ok(Some(stop)),
        RawEnd::Failed {
            provider, error, ..
        } => {
            let _ = writeln!(log, "survey: {provider} failed: {error:?}");
            return Ok(None);
        }
        RawEnd::Exhausted => {
            let _ = writeln!(log, "survey: no provider took the call");
            return Ok(None);
        }
        RawEnd::Unsaved(e) => return Err(format!("survey: meter not saved: {e}")),
    };
    let reply = match survey::parse(&text, call.count) {
        Ok(r) => r,
        Err(e) => {
            let _ = writeln!(log, "survey: {provider} reply refused: {e}");
            return Ok(None);
        }
    };
    let planned = plan(reply);
    for l in &planned.log {
        let _ = writeln!(log, "survey: {l}");
    }
    post(lens.config, seat, &planned.posts, tainting, log)?;
    Ok(None)
}

/// Post, then taint each landed post at the highest of its domains' class
/// and the context's, landed ones included when a later post fails.
fn post(
    config: &LensConfig,
    seat: &mut dyn Seat,
    posts: &[Post],
    tainting: &mut Tainting<'_>,
    log: &mut String,
) -> Result<(), String> {
    if posts.is_empty() {
        return Ok(());
    }
    let (landed, failed) = match seat.post(posts) {
        Ok(ids) => (ids, None),
        Err(e) => (e.posted.clone(), Some(e)),
    };
    for (id, p) in landed.iter().zip(posts) {
        tainting.taints.raise(*id, class_of(config, p));
    }
    (tainting.save)(tainting.taints)?;
    let _ = writeln!(log, "survey: posted {} claims", landed.len());
    match failed {
        None => Ok(()),
        Some(e) => Err(format!("survey: post refused: {}", e.error)),
    }
}

fn class_of(config: &LensConfig, p: &Post) -> DataClass {
    let domains: &[String] = match p {
        Post::Claim { body, .. } => &body.domains,
        Post::Evidence { .. } => &[],
    };
    domains
        .iter()
        .map(|d| config.domain_class(d))
        .chain(std::iter::once(CONTEXT))
        .max()
        .unwrap_or(CONTEXT)
}

/// The intent-line question: the owed lines, numbered from 1.
fn lines_body(owed: &[Line]) -> String {
    let mut out = String::from("# Intent lines to seed\n");
    for (i, l) in owed.iter().enumerate() {
        let _ = writeln!(out, "{}. {}", i + 1, l.id);
    }
    out.push_str(
        "\nState each numbered line as one behaviour a test can check: one item per line.\n\n",
    );
    out.push_str(&survey::protocol(false));
    out
}

/// The base-behaviour question.
fn base_body(commit: &str, max_claims: usize) -> String {
    format!(
        "# Base code\nYour working directory holds the base code at commit {commit}. Read it with \
your read-only tools and state up to {max_claims} observable behaviours of it that the intent \
does not already state, each citing the files you read it from. \"lines\" must be [].\n\n{}",
        survey::protocol(true)
    )
}

/// What `lens run` opens for the pass: the lens's session and prompt.
pub struct Kit {
    pub survey: Survey,
    pub prompt: String,
    pub seat: Lens<Child>,
}

impl Kit {
    /// Read the survey prompt (relative to `base`, the config's directory)
    /// and open the lens's session in run `run`.
    ///
    /// # Errors
    ///
    /// A message naming the piece that is missing.
    pub fn open(
        survey: &Survey,
        bbp: &Path,
        dir: &Path,
        task: &str,
        base: &Path,
        run: &str,
    ) -> Result<Self, String> {
        let path = base.join(&survey.prompt);
        let prompt = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let child = Child::spawn(bbp, dir, task, &survey.id)?;
        Ok(Self {
            survey: survey.clone(),
            prompt,
            seat: Lens {
                id: survey.id.clone(),
                session: Session::new(&survey.id, child, run),
            },
        })
    }
}

/// A detached worktree of `baseline` under `<state>/survey/base`, removed
/// on drop (D328).
pub struct BaseTree {
    repo: Repo,
    dir: PathBuf,
    pub commit: String,
}

impl BaseTree {
    /// Check `commit` (a full lowercase id present in `repo`) and check it
    /// out. Leftovers from an earlier run are removed first.
    ///
    /// # Errors
    ///
    /// Why the base can't be read; the caller logs it and skips the call.
    pub fn open(repo: &Path, state: &Path, commit: &str) -> Result<Self, String> {
        if commit.len() != 40
            || !commit
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(format!(
                "baseline {commit:?} is not a full lowercase commit id"
            ));
        }
        let repo = Repo::open(repo)?;
        if object_type(repo.root(), &format!("{commit}^{{commit}}")).as_deref() != Some("commit") {
            return Err(format!(
                "baseline {commit} is not in {}",
                repo.root().display()
            ));
        }
        let root = state.join("survey");
        std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        // git runs in the repo, so a relative state dir would land there.
        let root = root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", root.display()))?;
        let dir = repo.add_detached(&root.join("base"), commit)?;
        Ok(Self {
            repo,
            dir,
            commit: commit.to_owned(),
        })
    }

    /// The worktree, where the base call's tools work.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Is `path` a file (a blob) at the baseline?
    pub fn exists(&self, path: &str) -> bool {
        object_type(self.repo.root(), &format!("{}:{path}", self.commit)).as_deref() == Some("blob")
    }
}

impl Drop for BaseTree {
    fn drop(&mut self) {
        if let Err(e) = self.repo.remove(&self.dir) {
            eprintln!("rusty_orch: survey base worktree not removed: {e}");
        }
    }
}

/// `git cat-file -t <object>`, or `None` when git says no.
fn object_type(repo: &Path, object: &str) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["cat-file", "-t", object])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use orch_dispatch::ClassifiedError;
    use orch_lens::meter::Meter;
    use orch_lens::{Answer, Model, Question, Reply as Answered, Usage};
    use rusty_bbp::ClaimBody;

    use super::*;

    const CONFIG: &str = r#"{
      "providers": {
        "local": {"kind": "openai-http", "base_url": "http://127.0.0.1:8080/v1", "model": "m",
                  "context_tokens": 32768, "price": {"input": 0, "output": 0, "cached_input": 0}},
        "codex": {"kind": "codex-cli", "context_tokens": 200000,
                  "price": {"input": 0, "output": 0, "cached_input": 0}}
      },
      "domain_classes": {"real-data": "sensitive"},
      "ceilings": {"experiment_usd": 1, "task_usd": 1, "task_calls": 10},
      "lenses": [
        {"id": "adversary", "prompt": "p", "domains": ["*"],
         "may_post": {"evidence": ["counter"]},
         "models": {"routine": ["codex"], "contested": ["codex"]}}
      ],
      "survey": {"id": "survey", "prompt": "s", "providers": ["local", "codex"],
                 "max_claims": 2, "collect": ["list", "{path}"]}
    }"#;
    const INTENT: &str =
        "id: x\nalways:\n  - nothing moves until confirmed\nnever:\n  - lose the last copy\n";
    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn config() -> LensConfig {
        LensConfig::parse(CONFIG).expect("config")
    }

    #[derive(Default)]
    struct FakeSeat {
        intent: &'static str,
        own: Vec<Ref>,
        posted: Vec<Post>,
        refuse_after: Option<usize>,
    }

    impl Seat for FakeSeat {
        fn refresh(&mut self, _: &LensConfig) -> Result<(), String> {
            Ok(())
        }
        fn brief(&mut self) -> Result<(ArtId, String), String> {
            Ok((ArtId(4), self.intent.to_owned()))
        }
        fn own_refs(&self) -> Vec<Ref> {
            self.own.clone()
        }
        fn post(&mut self, posts: &[Post]) -> Result<Vec<MsgId>, PostError> {
            let take = self.refuse_after.unwrap_or(posts.len()).min(posts.len());
            self.posted.extend(posts[..take].iter().cloned());
            let ids = (0..take).map(|i| MsgId(100 + i as u64)).collect();
            match self.refuse_after {
                Some(_) => Err(PostError::refused(ids, "role forbidden")),
                None => Ok(ids),
            }
        }
    }

    /// Replies from a script; records who was asked, with which tools.
    #[derive(Default)]
    struct Script {
        replies: VecDeque<String>,
        asked: Vec<(AgentId, Tools, Question)>,
        current: Option<(AgentId, Tools)>,
    }

    impl Model for Script {
        fn ask(&mut self, q: &Question) -> Result<Answer, ClassifiedError> {
            let (id, tools) = self.current.expect("got first");
            self.asked.push((id, tools, q.clone()));
            let text = self.replies.pop_front().expect("scripted reply");
            Ok(Answer {
                reply: Answered::Raw(text),
                usage: Usage::default(),
            })
        }
    }

    impl Models for Script {
        fn get(&mut self, id: AgentId, tools: Tools) -> Option<&mut dyn Model> {
            self.current = Some((id, tools));
            Some(self)
        }
    }

    fn script(replies: &[&str]) -> Script {
        Script {
            replies: replies.iter().map(|r| (*r).to_owned()).collect(),
            ..Script::default()
        }
    }

    struct Out {
        result: Result<Option<Stop>, String>,
        log: String,
        taints: Taints,
        saved: usize,
    }

    fn go(seat: &mut FakeSeat, base: Base<'_>, models: &mut Script, task_calls: u32) -> Out {
        let cfg = config();
        let s = cfg.survey.clone().expect("survey");
        let lens = Surveying {
            config: &cfg,
            survey: &s,
            prompt: "survey prompt",
            rules: "rules",
        };
        let mut ceilings = cfg.ceilings;
        ceilings.task_calls = task_calls;
        let mut meter = Meter::new(ceilings, 0);
        let mut save = |_: &Meter| Ok(());
        let metering = Metering {
            task: "t",
            meter: &mut meter,
            save: &mut save,
        };
        let mut taints = Taints::default();
        let mut saved = 0;
        let mut save_taints = |_: &Taints| {
            saved += 1;
            Ok(())
        };
        let mut tainting = Tainting {
            taints: &mut taints,
            save: &mut save_taints,
        };
        let mut log = String::new();
        let result = pass(&lens, seat, base, metering, models, &mut tainting, &mut log);
        Out {
            result,
            log,
            taints,
            saved,
        }
    }

    fn item(n: usize, domain: &str) -> String {
        format!(
            r#"{{"line": {n}, "text": "behaviour {n}", "domain": "{domain}", "stakes": "high", "reversible": true}}"#
        )
    }

    fn lines_reply(items: &[String]) -> String {
        format!(r#"{{"lines": [{}], "base": []}}"#, items.join(","))
    }

    fn base_reply(files: &[&str]) -> String {
        let items: Vec<String> = files
            .iter()
            .map(|f| format!(r#"{{"text": "base {f}", "domain": "scan", "stakes": "low", "reversible": true, "files": ["{f}"]}}"#))
            .collect();
        format!(r#"{{"lines": [], "base": [{}]}}"#, items.join(","))
    }

    fn body(p: &Post) -> &ClaimBody {
        match p {
            Post::Claim { body, .. } => body,
            Post::Evidence { .. } => panic!("a claim"),
        }
    }

    fn id(s: &str) -> AgentId {
        AgentId::new(s).expect("id")
    }

    #[test]
    fn greenfield_seeds_one_claim_per_line_on_the_first_provider_without_tools() {
        let mut seat = FakeSeat {
            intent: INTENT,
            ..FakeSeat::default()
        };
        let mut models = script(&[&lines_reply(&[item(1, "safety"), item(2, "real-data")])]);
        let out = go(&mut seat, Base::None, &mut models, 10);
        assert_eq!(out.result, Ok(None), "{}", out.log);
        assert_eq!(seat.posted.len(), 2);
        assert_eq!(body(&seat.posted[0]).domains, ["tests", "safety"]);
        let (who, tools, q) = &models.asked[0];
        assert_eq!(
            (who, *tools),
            (&id("local"), Tools::None),
            "local may take it"
        );
        assert!(q.prefix.contains("survey prompt") && q.prefix.contains(INTENT));
        assert!(q
            .body
            .contains("1. nothing moves until confirmed\n2. lose the last copy"));
        assert_eq!(out.taints.of(MsgId(100)), Some(DataClass::Internal));
        assert_eq!(out.taints.of(MsgId(101)), Some(DataClass::Sensitive));
        assert_eq!(out.saved, 1);
        assert!(out.log.contains("posted 2 claims"), "{}", out.log);
        assert!(
            out.log
                .contains("codex skipped for the intent-line call: it can't run tool-less"),
            "{}",
            out.log
        );
        assert!(models.asked.iter().all(|(who, ..)| who != &id("codex")));
    }

    #[test]
    fn a_rerun_asks_only_for_lines_with_no_survey_claim() {
        let first = orch_lens::survey::lines(INTENT).expect("lines").lines[0].clone();
        let mut seat = FakeSeat {
            intent: INTENT,
            own: vec![Ref::Art {
                id: ArtId(4),
                fragment: Some(first.fragment()),
            }],
            ..FakeSeat::default()
        };
        let mut models = script(&[&lines_reply(&[item(1, "safety")])]);
        let out = go(&mut seat, Base::None, &mut models, 10);
        assert_eq!(out.result, Ok(None), "{}", out.log);
        let q = &models.asked[0].2;
        assert!(q.body.contains("1. lose the last copy"), "{}", q.body);
        assert!(!q.body.contains("nothing moves"));
        assert_eq!(seat.posted.len(), 1);
    }

    #[test]
    fn a_fully_seeded_greenfield_task_makes_no_call() {
        let lines = orch_lens::survey::lines(INTENT).expect("lines").lines;
        let own = lines
            .iter()
            .map(|l| Ref::Art {
                id: ArtId(4),
                fragment: Some(l.fragment()),
            })
            .collect();
        let mut seat = FakeSeat {
            intent: INTENT,
            own,
            ..FakeSeat::default()
        };
        let mut models = script(&[]);
        let out = go(&mut seat, Base::None, &mut models, 10);
        assert_eq!(out.result, Ok(None));
        assert!(models.asked.is_empty() && seat.posted.is_empty());
    }

    #[test]
    fn the_base_call_on_a_filtered_view_goes_to_cli_providers_with_tools_and_cites_blobs() {
        let mut seat = FakeSeat {
            intent: INTENT,
            ..FakeSeat::default()
        };
        let mut models = script(&[&lines_reply(&[item(1, "a"), item(2, "b")])]);
        let mut base_models = script(&[&base_reply(&["src/a.rs", "src/gone.rs"])]);
        let exists = |p: &str| p == "src/a.rs";
        let base = Base::Ready {
            commit: COMMIT,
            filtered: true,
            exists: &exists,
            models: &mut base_models,
        };
        let out = go(&mut seat, base, &mut models, 10);
        assert_eq!(out.result, Ok(None), "{}", out.log);
        let (who, tools, q) = &base_models.asked[0];
        assert_eq!((who, *tools), (&id("codex"), Tools::ReadOnly));
        assert!(q.body.contains(COMMIT) && q.body.contains("up to 2"));
        assert_eq!(seat.posted.len(), 3);
        assert_eq!(body(&seat.posted[2]).text, "base src/a.rs");
        assert!(
            out.log.contains("\"src/gone.rs\" is not at the baseline"),
            "{}",
            out.log
        );
    }

    #[test]
    fn no_cloud_provider_gets_the_base_call_on_an_unfiltered_tree() {
        let mut seat = FakeSeat {
            intent: INTENT,
            ..FakeSeat::default()
        };
        let mut models = script(&[&lines_reply(&[item(1, "a"), item(2, "b")])]);
        let mut base_models = script(&[&base_reply(&["src/a.rs"])]);
        let base = Base::Ready {
            commit: COMMIT,
            filtered: false,
            exists: &|_| true,
            models: &mut base_models,
        };
        let out = go(&mut seat, base, &mut models, 10);
        assert_eq!(out.result, Ok(None), "{}", out.log);
        assert!(base_models.asked.is_empty(), "{:?}", base_models.asked);
        assert_eq!(seat.posted.len(), 2, "intent-line claims still land");
        assert!(out.log.contains("base call skipped: held"), "{}", out.log);
    }

    #[test]
    fn only_local_cli_providers_may_read_an_unfiltered_tree() {
        let config = config();
        let survey = config.survey.as_ref().expect("survey");
        let lens = Surveying {
            config: &config,
            survey,
            prompt: "",
            rules: "",
        };
        assert!(base_providers(&lens, false).is_empty());
        assert_eq!(base_providers(&lens, true), vec![id("codex")]);
    }

    #[test]
    fn base_claims_are_owed_once() {
        let lines = orch_lens::survey::lines(INTENT).expect("lines").lines;
        let mut own: Vec<Ref> = lines
            .iter()
            .map(|l| Ref::Art {
                id: ArtId(4),
                fragment: Some(l.fragment()),
            })
            .collect();
        own.push(Ref::Art {
            id: ArtId(4),
            fragment: Some("base/src/a.rs".to_owned()),
        });
        let mut seat = FakeSeat {
            intent: INTENT,
            own,
            ..FakeSeat::default()
        };
        let mut models = script(&[]);
        let mut base_models = script(&[]);
        let base = Base::Ready {
            commit: COMMIT,
            filtered: true,
            exists: &|_| true,
            models: &mut base_models,
        };
        let out = go(&mut seat, base, &mut models, 10);
        assert_eq!(out.result, Ok(None));
        assert!(base_models.asked.is_empty());
    }

    #[test]
    fn an_unready_base_skips_only_the_base_call() {
        let mut seat = FakeSeat {
            intent: INTENT,
            ..FakeSeat::default()
        };
        let mut models = script(&[&lines_reply(&[item(1, "a")])]);
        let base = Base::Unready("baseline \"x\" is not a full lowercase commit id".to_owned());
        let out = go(&mut seat, base, &mut models, 10);
        assert_eq!(out.result, Ok(None));
        assert_eq!(seat.posted.len(), 1);
        assert!(
            out.log.contains("base call skipped: baseline"),
            "{}",
            out.log
        );
        assert!(out.log.contains("line 2: missing"), "{}", out.log);
    }

    #[test]
    fn a_refused_reply_or_a_bad_intent_posts_nothing() {
        let mut seat = FakeSeat {
            intent: INTENT,
            ..FakeSeat::default()
        };
        let mut models = script(&[r#"{"lines": [], "base": [], "extra": 1}"#]);
        let out = go(&mut seat, Base::None, &mut models, 10);
        assert_eq!(out.result, Ok(None));
        assert!(seat.posted.is_empty());
        assert!(out.log.contains("reply refused"), "{}", out.log);

        let mut seat = FakeSeat {
            intent: "always:\n  not a list item\n",
            ..FakeSeat::default()
        };
        let mut models = script(&[]);
        let out = go(&mut seat, Base::None, &mut models, 10);
        assert_eq!(out.result, Ok(None));
        assert!(models.asked.is_empty());
        assert!(out.log.contains("nothing posted"), "{}", out.log);
    }

    #[test]
    fn a_task_ceiling_stops_the_pass() {
        let mut seat = FakeSeat {
            intent: INTENT,
            ..FakeSeat::default()
        };
        let mut models = script(&[]);
        let out = go(&mut seat, Base::None, &mut models, 0);
        assert!(matches!(out.result, Ok(Some(_))), "{:?}", out.result);
        assert!(models.asked.is_empty());
    }

    #[test]
    fn a_refused_post_ends_the_run_with_landed_posts_tainted() {
        let mut seat = FakeSeat {
            intent: INTENT,
            refuse_after: Some(1),
            ..FakeSeat::default()
        };
        let mut models = script(&[&lines_reply(&[item(1, "a"), item(2, "b")])]);
        let out = go(&mut seat, Base::None, &mut models, 10);
        assert!(out.result.is_err_and(|e| e.contains("role forbidden")));
        assert_eq!(out.taints.of(MsgId(100)), Some(DataClass::Internal));
        assert_eq!(out.saved, 1);
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[test]
    fn the_base_tree_is_a_detached_worktree_removed_on_drop() {
        let root = std::env::temp_dir().join(format!("orch_survey_base_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("src")).expect("mkdir");
        git(&repo, &["init", "-q"]);
        // Windows runners check text out with CRLF; the bytes are the point.
        git(&repo, &["config", "core.autocrlf", "false"]);
        std::fs::write(repo.join("src/a.rs"), "fn a() {}\n").expect("write");
        git(&repo, &["add", "."]);
        git(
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
        let commit = git(&repo, &["rev-parse", "HEAD"]);
        std::fs::write(repo.join("src/a.rs"), "uncommitted\n").expect("dirty");
        let state = root.join("state");
        let dir = {
            let tree = BaseTree::open(&repo, &state, &commit).expect("open");
            assert_eq!(
                std::fs::read_to_string(tree.dir().join("src/a.rs")).expect("read"),
                "fn a() {}\n",
                "the commit, not the dirty checkout"
            );
            assert!(tree.exists("src/a.rs"));
            assert!(!tree.exists("src"), "a directory is not a file");
            assert!(!tree.exists("src/none.rs"));
            tree.dir().to_path_buf()
        };
        assert!(!dir.exists(), "removed on drop");
        // A relative state dir is the runner's, not the repo's. Unix only: a
        // Windows temp dir and the runner's dir can sit on different drives.
        if cfg!(unix) {
            let cwd = std::env::current_dir().expect("cwd");
            let up: PathBuf = cwd.components().skip(1).map(|_| "..").collect();
            let relative = up.join(state.strip_prefix("/").expect("absolute temp dir"));
            // A repo deeper than the runner's dir, so `..`s from it don't
            // collapse to the same place.
            let deep = root.join("1/2/3/4/5/6/7/8/9/10/11/12/repo");
            std::fs::create_dir_all(&deep).expect("mkdir");
            git(&deep, &["clone", "-q", repo.to_str().expect("utf-8"), "."]);
            {
                let tree = BaseTree::open(&deep, &relative, &commit).expect("relative state");
                assert!(tree.dir().starts_with(state.canonicalize().expect("canon")));
            }
        }
        for (bad, why) in [
            ("abc", "not a full lowercase commit id"),
            (&commit.to_uppercase()[..], "not a full lowercase commit id"),
            (COMMIT, "is not in"),
        ] {
            let e = BaseTree::open(&repo, &state, bad).err().expect("refused");
            assert!(e.contains(why), "{why:?} not in {e:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
