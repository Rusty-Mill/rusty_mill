//! The lens configuration, kept in Factory: providers, data classes,
//! ceilings and lenses. Parsed and checked in one place, so a bad config is
//! refused at load with the field named, before any call.

use std::collections::{BTreeMap, BTreeSet};

use orch_core::AgentId;
use rusty_json::{Map, Value};

use crate::ask::Gap;
use crate::breaker::{Breaker, Mode};
use crate::builder::Builders;
use crate::class::DataClass;
use crate::meter::{Ceilings, Price};
use crate::post::DirectionKey;

/// One micro-dollar per dollar, for ceilings given in dollars.
const USD: u64 = 1_000_000;

/// How a provider is reached. CLI providers are cloud models; the HTTP
/// adapter only ever connects to loopback or private addresses, so it is
/// local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    ClaudeCli,
    CodexCli,
    OpenAiHttp,
}

impl ProviderKind {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "claude-cli" => Some(Self::ClaudeCli),
            "codex-cli" => Some(Self::CodexCli),
            "openai-http" => Some(Self::OpenAiHttp),
            _ => None,
        }
    }

    /// True for providers whose model runs off the LAN.
    pub fn is_cloud(self) -> bool {
        !matches!(self, Self::OpenAiHttp)
    }

    /// Only CLI providers can run a lens's read-only tools.
    pub fn has_tools(self) -> bool {
        self.is_cloud()
    }

    /// Whether the kind's adapter can enforce a tool-less call. Codex has
    /// no tool-less mode: its read-only sandbox reads the whole filesystem
    /// (D329).
    pub fn tool_less(self) -> bool {
        !matches!(self, Self::CodexCli)
    }
}

/// One configured provider.
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub kind: ProviderKind,
    pub max_class: DataClass,
    pub context_tokens: u32,
    pub price: Price,
    /// The adapter's own fields (model, base_url, ...), for the shell.
    pub settings: Map,
}

/// A lens's tool access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tools {
    None,
    ReadOnly,
}

/// One lens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lens {
    /// Also its BBP role id and principal.
    pub id: String,
    pub prompt: String,
    /// `*` means every domain.
    pub domains: Vec<String>,
    pub evidence: BTreeSet<DirectionKey>,
    pub claims: bool,
    pub routine: Vec<AgentId>,
    pub contested: Vec<AgentId>,
    /// Proposers for questions, in order, and the rebel's provider.
    pub proposers: Vec<AgentId>,
    pub rebel: Option<AgentId>,
    /// Blind proposals per question: the ordinary proposers plus the rebel
    /// ([`DEFAULT_PROPOSAL_SLOTS`] unless configured).
    pub proposal_slots: usize,
    /// Revisions of a dropped design before one fresh proposal round, when
    /// every candidate of a question dropped ([`DEFAULT_REVISION_ROUNDS`]
    /// unless configured; #1849).
    pub revision_rounds: u8,
    pub tools: Tools,
    pub diversity_group: Option<String>,
    /// The gaps the board may ask this lens to close (lel:596:gap-routing).
    pub gaps: BTreeSet<Gap>,
}

/// Proposal slots per question when a lens does not set `proposal_slots`:
/// three ordinary proposers and the rebel (#1850, D1147).
pub const DEFAULT_PROPOSAL_SLOTS: usize = 4;
/// Revision rounds per question when a lens does not set `revision_rounds`
/// (1320-followup §3, D1147).
pub const DEFAULT_REVISION_ROUNDS: u8 = 2;
/// The most revision rounds a lens may configure.
const REVISION_MAX: u8 = 5;
/// The fewest and most slots a lens may configure.
const SLOTS_RANGE: std::ops::RangeInclusive<usize> = 3..=8;

impl Lens {
    /// Ordinary (non-rebel) proposal slots: one slot is the rebel's.
    pub fn ordinary_slots(&self) -> usize {
        self.proposal_slots - 1
    }

    /// Does this lens follow `domain`?
    pub fn follows(&self, domain: &str) -> bool {
        self.domains.iter().any(|d| d == "*" || d == domain)
    }
}

/// The #708 alien lens (D75, D99): a shadow lens that hunts defects and
/// posts nothing, so it has no domains and no `may_post`. Its calls use
/// read-only tools (design §3), so each provider must be a CLI one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alien {
    /// Its BBP role id and principal; no ordinary lens may share it.
    pub id: String,
    pub prompt: String,
    /// In fallback order.
    pub providers: Vec<AgentId>,
}

/// The #1456 Survey lens (D299, D300, D302): one pass per task, outside the
/// scheduler, that seeds one claim per intent line and, with a `baseline`,
/// up to `max_claims` base-behaviour claims. Its id is its own BBP role.
/// The intent-line call reads only the brief, so any provider may take it;
/// the base-behaviour call uses read-only tools, so only the CLI providers
/// in `providers` take that one (Nano, 2026-11-30, narrowing D299).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Survey {
    pub id: String,
    pub prompt: String,
    /// In fallback order.
    pub providers: Vec<AgentId>,
    /// Most base-behaviour claims one pass keeps (intent-line claims are
    /// not capped).
    pub max_claims: usize,
    /// The test-listing argv the seed-task seal runs (D305); exactly one
    /// argument holds [`Survey::PATH`].
    pub collect: Vec<String>,
}

impl Survey {
    /// Replaced in `collect` by one test file, or by `tests/frozen`.
    pub const PATH: &'static str = "{path}";
    /// `max_claims` when the key is absent (D300).
    pub const MAX_CLAIMS: usize = 10;
    /// The largest `max_claims` a config may set.
    pub const MAX_CLAIMS_CAP: usize = 50;

    /// The providers that may take the brief-only intent-line call, which
    /// must be tool-less: those whose adapter enforces it, in fallback
    /// order (D329).
    pub fn brief_providers(&self, providers: &BTreeMap<AgentId, Provider>) -> Vec<AgentId> {
        self.providers
            .iter()
            .filter(|p| providers.get(*p).is_some_and(|q| q.kind.tool_less()))
            .copied()
            .collect()
    }

    /// The providers that may take the base-behaviour call, which uses
    /// read-only tools: the CLI ones, in fallback order.
    pub fn tool_providers(&self, providers: &BTreeMap<AgentId, Provider>) -> Vec<AgentId> {
        self.providers
            .iter()
            .filter(|p| providers.get(*p).is_some_and(|q| q.kind.has_tools()))
            .copied()
            .collect()
    }

    /// `collect` with [`Survey::PATH`] replaced by `path`.
    pub fn collect_argv(&self, path: &str) -> Vec<String> {
        self.collect
            .iter()
            .map(|a| a.replace(Self::PATH, path))
            .collect()
    }
}

/// The #1456 Intent lens (D301, D312): one call
/// that suggests which claims and domains an intent revision affects, for
/// `lens intent` to print. It posts nothing and uses no tools, so any
/// provider kind may take it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intent {
    /// Its BBP role id, which it reads the task through.
    pub id: String,
    pub prompt: String,
    /// In fallback order.
    pub providers: Vec<AgentId>,
}

/// The whole configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct LensConfig {
    pub providers: BTreeMap<AgentId, Provider>,
    pub domain_classes: BTreeMap<String, DataClass>,
    pub ceilings: Ceilings,
    /// The cost breaker; its defaults when the key is absent.
    pub breaker: Breaker,
    /// Builder session limits (#600); their defaults when the key is absent.
    pub builders: Builders,
    pub lenses: Vec<Lens>,
    /// The alien lens, when configured; `lens run --alien` needs it.
    pub alien: Option<Alien>,
    /// The Survey lens, when configured; `lens run` then runs its pass on
    /// every task (D299).
    pub survey: Option<Survey>,
    /// The Intent lens, when configured; `lens intent` needs it.
    pub intent: Option<Intent>,
    /// #723: compose each lens prompt per claim from the Factory catalog
    /// beside this config and the target repo's `DOMAIN.md`. Off when absent.
    pub compose: bool,
}

impl LensConfig {
    /// Parse and check the JSON config.
    pub fn parse(text: &str) -> Result<Self, String> {
        let v = Value::parse(text).map_err(|e| format!("config is not JSON: {e}"))?;
        let top = obj(&v, "config")?;
        only(
            top,
            &[
                "providers",
                "domain_classes",
                "ceilings",
                "breaker",
                "builders",
                "lenses",
                "alien",
                "survey",
                "intent",
                "compose",
            ],
            "config",
        )?;
        let providers = providers(field(top, "providers")?)?;
        let domain_classes = domain_classes(top.get("domain_classes"))?;
        let ceilings = ceilings(field(top, "ceilings")?)?;
        let breaker = top.get("breaker").map_or(Ok(Breaker::default()), breaker)?;
        let builders = top
            .get("builders")
            .map_or(Ok(Builders::default()), builders)?;
        let lenses = arr(field(top, "lenses")?, "lenses")?
            .iter()
            .enumerate()
            .map(|(i, l)| lens(l, &providers).map_err(|e| format!("lenses[{i}].{e}")))
            .collect::<Result<Vec<_>, _>>()?;
        check_unique_lenses(&lenses)?;
        check_one_proposer(&lenses)?;
        check_diversity(&lenses)?;
        let alien = match top.get("alien") {
            None => None,
            Some(a) => Some(alien(a, &providers, &lenses).map_err(|e| format!("alien.{e}"))?),
        };
        let survey = match top.get("survey") {
            None => None,
            Some(v) => Some(
                survey(v, &providers, &lenses, alien.as_ref())
                    .map_err(|e| format!("survey.{e}"))?,
            ),
        };
        let taken: Vec<&str> = alien
            .iter()
            .map(|a| a.id.as_str())
            .chain(survey.iter().map(|s| s.id.as_str()))
            .collect();
        let intent = match top.get("intent") {
            None => None,
            Some(v) => {
                Some(intent(v, &providers, &lenses, &taken).map_err(|e| format!("intent.{e}"))?)
            }
        };
        let compose = match top.get("compose") {
            None => false,
            Some(c) => c.as_bool().ok_or("compose: true or false")?,
        };
        Ok(Self {
            providers,
            domain_classes,
            ceilings,
            breaker,
            builders,
            lenses,
            alien,
            survey,
            intent,
            compose,
        })
    }

    /// A domain's class: configured, else `internal`.
    pub fn domain_class(&self, domain: &str) -> DataClass {
        self.domain_classes
            .get(domain)
            .copied()
            .unwrap_or(DataClass::Internal)
    }

    /// The lens with this id.
    pub fn lens(&self, id: &str) -> Option<&Lens> {
        self.lenses.iter().find(|l| l.id == id)
    }
}

fn providers(v: &Value) -> Result<BTreeMap<AgentId, Provider>, String> {
    let m = obj(v, "providers")?;
    if m.is_empty() {
        return Err("providers: at least one required".to_owned());
    }
    m.iter()
        .map(|(id, p)| {
            let at = format!("providers.{id}");
            let id = AgentId::new(id).map_err(|e| format!("{at}: {e}"))?;
            Ok((id, provider(p).map_err(|e| format!("{at}.{e}"))?))
        })
        .collect()
}

fn provider(v: &Value) -> Result<Provider, String> {
    let m = obj(v, "provider")?;
    let kind_word = string(m, "kind")?;
    let kind = ProviderKind::parse(kind_word).ok_or_else(|| {
        format!("kind: {kind_word:?} is not claude-cli, codex-cli or openai-http")
    })?;
    let max_class = match m.get("max_class") {
        None if kind.is_cloud() => DataClass::Internal,
        None => DataClass::Sensitive,
        Some(c) => class(c).map_err(|e| format!("max_class: {e}"))?,
    };
    if kind.is_cloud() && max_class == DataClass::Sensitive {
        return Err("max_class: a cloud provider cannot be cleared for sensitive".to_owned());
    }
    let context_tokens = u32::try_from(uint(m, "context_tokens")?)
        .ok()
        .filter(|n| *n > 0)
        .ok_or("context_tokens: 1 to 4294967295 required")?;
    let price = price(
        m.get("price")
            .ok_or("price: required (0 rates are allowed)")?,
    )
    .map_err(|e| format!("price.{e}"))?;
    // No adapter bounds a call's cost before it is made (agentic CLI
    // turns, unbounded chat-template tokens), so v0 admits only flat-rate
    // and local providers. The meter stays for a bounded paid adapter.
    if !price.is_free() {
        return Err(
            "price: v0 admits only zero rates; no adapter bounds a call's cost before it is made"
                .to_owned(),
        );
    }
    let mut settings = m.clone();
    for k in ["kind", "max_class", "context_tokens", "price"] {
        settings.remove(k);
    }
    Ok(Provider {
        kind,
        max_class,
        context_tokens,
        price,
        settings,
    })
}

fn price(v: &Value) -> Result<Price, String> {
    let m = obj(v, "price")?;
    only(m, &["input", "output", "cached_input"], "price")?;
    Ok(Price {
        input: uint(m, "input")?,
        output: uint(m, "output")?,
        cached_input: uint(m, "cached_input")?,
    })
}

fn domain_classes(v: Option<&Value>) -> Result<BTreeMap<String, DataClass>, String> {
    let Some(v) = v else {
        return Ok(BTreeMap::new());
    };
    obj(v, "domain_classes")?
        .iter()
        .map(|(d, c)| {
            Ok((
                d.clone(),
                class(c).map_err(|e| format!("domain_classes.{d}: {e}"))?,
            ))
        })
        .collect()
}

fn ceilings(v: &Value) -> Result<Ceilings, String> {
    let m = obj(v, "ceilings")?;
    only(m, &["experiment_usd", "task_usd", "task_calls"], "ceilings")?;
    let usd = |k: &str| {
        uint(m, k)
            .map_err(|e| format!("ceilings.{e}"))?
            .checked_mul(USD)
            .ok_or_else(|| format!("ceilings.{k}: too large"))
    };
    Ok(Ceilings {
        experiment: usd("experiment_usd")?,
        task: usd("task_usd")?,
        task_calls: u32::try_from(uint(m, "task_calls").map_err(|e| format!("ceilings.{e}"))?)
            .map_err(|_| "ceilings.task_calls: too large".to_owned())?,
    })
}

/// `breaker {window_calls, window_usd, min_score_move, mode}`, each
/// optional, defaults from [`Breaker::default`].
fn breaker(v: &Value) -> Result<Breaker, String> {
    let m = obj(v, "breaker")?;
    only(
        m,
        &["window_calls", "window_usd", "min_score_move", "mode"],
        "breaker",
    )?;
    let d = Breaker::default();
    let num = |k: &str, default: u64| match m.get(k) {
        None => Ok(default),
        Some(_) => uint(m, k)
            .and_then(|n| {
                if n == 0 {
                    Err(format!("{k}: must be above 0"))
                } else {
                    Ok(n)
                }
            })
            .map_err(|e| format!("breaker.{e}")),
    };
    let window_calls = u32::try_from(num("window_calls", u64::from(d.window_calls))?)
        .map_err(|_| "breaker.window_calls: too large".to_owned())?;
    let window_spend = num("window_usd", d.window_spend / USD)?
        .checked_mul(USD)
        .ok_or_else(|| "breaker.window_usd: too large".to_owned())?;
    let mode = match m.get("mode").map(|v| v.as_str()) {
        None => d.mode,
        Some(Some("observe")) => Mode::Observe,
        Some(Some("enforce")) => Mode::Enforce,
        Some(_) => return Err("breaker.mode: \"observe\" or \"enforce\" required".to_owned()),
    };
    Ok(Breaker {
        window_calls,
        window_spend,
        min_score_move: num("min_score_move", d.min_score_move)?,
        mode,
    })
}

fn builders(v: &Value) -> Result<Builders, String> {
    let m = obj(v, "builders")?;
    only(
        m,
        &[
            "builders_per_claim",
            "max_live_builders",
            "builder_wall_secs",
        ],
        "builders",
    )?;
    let d = Builders::default();
    let num = |k: &str, default: u64| match m.get(k) {
        None => Ok(default),
        Some(_) => uint(m, k)
            .and_then(|n| match n {
                0 => Err(format!("{k}: must be above 0")),
                n => Ok(n),
            })
            .map_err(|e| format!("builders.{e}")),
    };
    let count = |k: &str, default: u32| {
        u32::try_from(num(k, u64::from(default))?).map_err(|_| format!("builders.{k}: too large"))
    };
    Ok(Builders {
        per_claim: count("builders_per_claim", d.per_claim)?,
        max_live: count("max_live_builders", d.max_live)?,
        wall_secs: num("builder_wall_secs", d.wall_secs)?,
    })
}

const LENS_KEYS: &[&str] = &[
    "id",
    "prompt",
    "domains",
    "may_post",
    "models",
    "proposers",
    "rebel",
    "proposal_slots",
    "revision_rounds",
    "tools",
    "diversity_group",
    "gaps",
];

fn lens(v: &Value, providers: &BTreeMap<AgentId, Provider>) -> Result<Lens, String> {
    let m = obj(v, "lens")?;
    only(m, LENS_KEYS, "lens")?;
    let id = string(m, "id")?;
    AgentId::new(id).map_err(|e| format!("id: {e}"))?;
    let domains = strings(m, "domains")?;
    if domains.is_empty() {
        return Err("domains: at least one required (\"*\" for all)".to_owned());
    }
    let (evidence, claims) = may_post(field(m, "may_post")?)?;
    let models = obj(field(m, "models")?, "models")?;
    only(models, &["routine", "contested"], "models")?;
    let named = |list: &Map, k: &str, at: &str| -> Result<Vec<AgentId>, String> {
        let ids = ids(list, k).map_err(|e| format!("{at}{e}"))?;
        match ids.iter().find(|id| !providers.contains_key(*id)) {
            Some(missing) => Err(format!("{at}{k}: provider {missing} is not configured")),
            None => Ok(ids),
        }
    };
    let routine = named(models, "routine", "models.")?;
    let contested = named(models, "contested", "models.")?;
    if routine.is_empty() || contested.is_empty() {
        return Err("models: routine and contested each need a provider".to_owned());
    }
    let proposers = named(m, "proposers", "")?;
    let rebel = match m.get("rebel") {
        None => None,
        Some(r) => Some(provider_id(r, providers).map_err(|e| format!("rebel: {e}"))?),
    };
    let proposal_slots = match m.get("proposal_slots") {
        None => DEFAULT_PROPOSAL_SLOTS,
        Some(_) => usize::try_from(uint(m, "proposal_slots")?)
            .ok()
            .filter(|n| SLOTS_RANGE.contains(n))
            .ok_or_else(|| {
                format!(
                    "proposal_slots: {} to {} required",
                    SLOTS_RANGE.start(),
                    SLOTS_RANGE.end()
                )
            })?,
    };
    let revision_rounds = match m.get("revision_rounds") {
        None => DEFAULT_REVISION_ROUNDS,
        Some(_) => u8::try_from(uint(m, "revision_rounds")?)
            .ok()
            .filter(|n| *n <= REVISION_MAX)
            .ok_or_else(|| format!("revision_rounds: 0 to {REVISION_MAX} required"))?,
    };
    check_proposers(&proposers, rebel, claims, proposal_slots - 1)?;
    let tools = match m.get("tools").map(|t| t.as_str()) {
        None | Some(Some("none")) => Tools::None,
        Some(Some("read-only")) => Tools::ReadOnly,
        _ => return Err("tools: none or read-only".to_owned()),
    };
    if tools == Tools::ReadOnly {
        let all = routine
            .iter()
            .chain(&contested)
            .chain(&proposers)
            .chain(rebel.as_ref());
        if let Some(p) = all.into_iter().find(|p| !providers[*p].kind.has_tools()) {
            return Err(format!(
                "tools: read-only needs a CLI provider, and {p} is not one"
            ));
        }
    }
    let diversity_group = match m.get("diversity_group") {
        None => None,
        Some(g) => Some(
            g.as_str()
                .ok_or("diversity_group: string required")?
                .to_owned(),
        ),
    };
    let gaps = strings(m, "gaps")?
        .iter()
        .map(|w| Gap::parse(w).ok_or_else(|| format!("gaps: {w:?} is not a gap")))
        .collect::<Result<BTreeSet<Gap>, String>>()?;
    if !gaps.is_empty() && evidence.is_empty() {
        return Err(
            "gaps: an ask is answered with evidence, and this lens may post none".to_owned(),
        );
    }
    Ok(Lens {
        id: id.to_owned(),
        prompt: string(m, "prompt")?.to_owned(),
        domains,
        evidence,
        claims,
        routine,
        contested,
        proposers,
        rebel,
        proposal_slots,
        revision_rounds,
        tools,
        diversity_group,
        gaps,
    })
}

fn alien(
    v: &Value,
    providers: &BTreeMap<AgentId, Provider>,
    lenses: &[Lens],
) -> Result<Alien, String> {
    let m = obj(v, "alien")?;
    only(m, &["id", "prompt", "providers"], "alien")?;
    let id = string(m, "id")?;
    AgentId::new(id).map_err(|e| format!("id: {e}"))?;
    if lenses.iter().any(|l| l.id == id) {
        return Err(format!("id: {id:?} is already a lens"));
    }
    let list = ids(m, "providers")?;
    if list.is_empty() {
        return Err("providers: at least one required".to_owned());
    }
    for p in &list {
        let Some(provider) = providers.get(p) else {
            return Err(format!("providers: provider {p} is not configured"));
        };
        if !provider.kind.has_tools() {
            return Err(format!(
                "providers: the alien lens uses read-only tools, and {p} is not a CLI provider"
            ));
        }
    }
    Ok(Alien {
        id: id.to_owned(),
        prompt: string(m, "prompt")?.to_owned(),
        providers: list,
    })
}

fn survey(
    v: &Value,
    providers: &BTreeMap<AgentId, Provider>,
    lenses: &[Lens],
    alien: Option<&Alien>,
) -> Result<Survey, String> {
    let m = obj(v, "survey")?;
    only(
        m,
        &["id", "prompt", "providers", "max_claims", "collect"],
        "survey",
    )?;
    let id = string(m, "id")?;
    AgentId::new(id).map_err(|e| format!("id: {e}"))?;
    if lenses.iter().any(|l| l.id == id) || alien.is_some_and(|a| a.id == id) {
        return Err(format!("id: {id:?} is already a lens"));
    }
    let list = ids(m, "providers")?;
    if list.is_empty() {
        return Err("providers: at least one required".to_owned());
    }
    if let Some(p) = list.iter().find(|p| !providers.contains_key(*p)) {
        return Err(format!("providers: provider {p} is not configured"));
    }
    let max_claims = match m.get("max_claims") {
        None => Survey::MAX_CLAIMS,
        Some(_) => usize::try_from(uint(m, "max_claims")?)
            .ok()
            .filter(|n| (1..=Survey::MAX_CLAIMS_CAP).contains(n))
            .ok_or_else(|| format!("max_claims: 1 to {} required", Survey::MAX_CLAIMS_CAP))?,
    };
    let s = Survey {
        id: id.to_owned(),
        prompt: string(m, "prompt")?.to_owned(),
        providers: list,
        max_claims,
        collect: collect(m)?,
    };
    match s.brief_providers(providers).is_empty() {
        true => Err("providers: none can make the tool-less intent-line call".to_owned()),
        false => Ok(s),
    }
}

fn intent(
    v: &Value,
    providers: &BTreeMap<AgentId, Provider>,
    lenses: &[Lens],
    taken: &[&str],
) -> Result<Intent, String> {
    let m = obj(v, "intent")?;
    only(m, &["id", "prompt", "providers"], "intent")?;
    let id = string(m, "id")?;
    AgentId::new(id).map_err(|e| format!("id: {e}"))?;
    if lenses.iter().any(|l| l.id == id) || taken.contains(&id) {
        return Err(format!("id: {id:?} is already a lens"));
    }
    let list = ids(m, "providers")?;
    if list.is_empty() {
        return Err("providers: at least one required".to_owned());
    }
    if let Some(p) = list.iter().find(|p| !providers.contains_key(*p)) {
        return Err(format!("providers: provider {p} is not configured"));
    }
    let prompt = string(m, "prompt")?.to_owned();
    let no_tool_less = list
        .iter()
        .find(|p| providers.get(*p).is_some_and(|q| !q.kind.tool_less()));
    if let Some(p) = no_tool_less {
        return Err(format!("providers: {p} can't run tool-less"));
    }
    Ok(Intent {
        id: id.to_owned(),
        prompt,
        providers: list,
    })
}

/// A non-empty argv of non-empty strings with exactly one `{path}` argument.
fn collect(m: &Map) -> Result<Vec<String>, String> {
    let argv = strings(m, "collect")?;
    if argv.is_empty() {
        return Err("collect: the listing argv is required".to_owned());
    }
    if argv.iter().any(|a| a.trim().is_empty()) {
        return Err("collect: empty argument".to_owned());
    }
    match argv.iter().filter(|a| a.contains(Survey::PATH)).count() {
        1 => Ok(argv),
        n => Err(format!(
            "collect: exactly one argument must hold {}, {n} do",
            Survey::PATH
        )),
    }
}

fn may_post(v: &Value) -> Result<(BTreeSet<DirectionKey>, bool), String> {
    let m = obj(v, "may_post")?;
    only(m, &["evidence", "claim"], "may_post")?;
    let evidence = strings(m, "evidence")
        .map_err(|e| format!("may_post.{e}"))?
        .iter()
        .map(|d| match d.as_str() {
            "support" => Ok(DirectionKey::Support),
            "counter" => Ok(DirectionKey::Counter),
            other => Err(format!(
                "may_post.evidence: {other:?} is not support or counter"
            )),
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    let claims = match m.get("claim") {
        None => false,
        Some(c) => c.as_bool().ok_or("may_post.claim: true or false")?,
    };
    if evidence.is_empty() && !claims {
        return Err("may_post: the lens may post nothing".to_owned());
    }
    Ok((evidence, claims))
}

/// `ordinary` distinct proposers and a rebel that is none of them; only a
/// lens that may post claims proposes.
fn check_proposers(
    proposers: &[AgentId],
    rebel: Option<AgentId>,
    claims: bool,
    ordinary: usize,
) -> Result<(), String> {
    if proposers.is_empty() && rebel.is_none() {
        return Ok(());
    }
    if !claims {
        return Err("proposers: only a lens that may post claims proposes".to_owned());
    }
    let first: BTreeSet<_> = proposers.iter().take(ordinary).collect();
    if first.len() < ordinary {
        return Err(format!(
            "proposers: at least {ordinary} different providers required (or lower proposal_slots)"
        ));
    }
    match rebel {
        None => Err("rebel: required beside proposers".to_owned()),
        Some(r) if first.contains(&r) => Err(format!(
            "rebel: {r} is already one of the first {ordinary} proposers"
        )),
        Some(_) => Ok(()),
    }
}

fn check_unique_lenses(lenses: &[Lens]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    match lenses.iter().find(|l| !seen.insert(l.id.as_str())) {
        Some(dup) => Err(format!("lenses: id {:?} appears twice", dup.id)),
        None => Ok(()),
    }
}

/// Proposal state is kept per question, so at most one lens proposes.
fn check_one_proposer(lenses: &[Lens]) -> Result<(), String> {
    let mut proposing = lenses
        .iter()
        .filter(|l| !l.proposers.is_empty() || l.rebel.is_some());
    match (proposing.next(), proposing.next()) {
        (Some(a), Some(b)) => Err(format!(
            "lenses: only one lens may propose, and both {:?} and {:?} do",
            a.id, b.id
        )),
        _ => Ok(()),
    }
}

/// Lenses in one group must lead with different providers.
fn check_diversity(lenses: &[Lens]) -> Result<(), String> {
    let mut first: BTreeMap<(&str, AgentId), &str> = BTreeMap::new();
    for l in lenses {
        let (Some(group), Some(lead)) = (&l.diversity_group, l.routine.first()) else {
            continue;
        };
        if let Some(other) = first.insert((group.as_str(), *lead), &l.id) {
            return Err(format!(
                "lenses: {other:?} and {:?} share diversity_group {group:?} and both lead with {lead}",
                l.id
            ));
        }
    }
    Ok(())
}

fn provider_id(v: &Value, providers: &BTreeMap<AgentId, Provider>) -> Result<AgentId, String> {
    let s = v.as_str().ok_or("provider id required")?;
    let id = AgentId::new(s).map_err(|e| e.to_string())?;
    if providers.contains_key(&id) {
        Ok(id)
    } else {
        Err(format!("provider {id} is not configured"))
    }
}

fn class(v: &Value) -> Result<DataClass, String> {
    v.as_str()
        .and_then(DataClass::parse)
        .ok_or_else(|| "public, internal or sensitive required".to_owned())
}

fn obj<'a>(v: &'a Value, what: &str) -> Result<&'a Map, String> {
    v.as_object()
        .ok_or_else(|| format!("{what}: object required"))
}

fn arr<'a>(v: &'a Value, what: &str) -> Result<&'a Vec<Value>, String> {
    v.as_array()
        .ok_or_else(|| format!("{what}: array required"))
}

fn field<'a>(m: &'a Map, k: &str) -> Result<&'a Value, String> {
    m.get(k).ok_or_else(|| format!("{k}: required"))
}

fn only(m: &Map, keys: &[&str], what: &str) -> Result<(), String> {
    match m.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("{what}: unknown field {k:?}")),
        None => Ok(()),
    }
}

fn string<'a>(m: &'a Map, k: &str) -> Result<&'a str, String> {
    m.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{k}: non-empty string required"))
}

fn uint(m: &Map, k: &str) -> Result<u64, String> {
    m.get(k)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{k}: whole number required"))
}

fn strings(m: &Map, k: &str) -> Result<Vec<String>, String> {
    match m.get(k) {
        None => Ok(vec![]),
        Some(v) => arr(v, k)?
            .iter()
            .map(|s| {
                s.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{k}: strings required"))
            })
            .collect(),
    }
}

fn ids(m: &Map, k: &str) -> Result<Vec<AgentId>, String> {
    strings(m, k)?
        .iter()
        .map(|s| AgentId::new(s).map_err(|e| format!("{k}: {e}")))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The starter config of the design (rev 3), with #598's classes,
    /// prices and ceilings.
    pub(crate) const STARTER: &str = r#"{
      "providers": {
        "claude": {"kind": "claude-cli", "model": "opus", "context_tokens": 200000,
                   "price": {"input": 0, "output": 0, "cached_input": 0}},
        "codex": {"kind": "codex-cli", "context_tokens": 200000,
                  "price": {"input": 0, "output": 0, "cached_input": 0}},
        "local": {"kind": "openai-http", "base_url": "http://baileyai:8080/v1",
                  "model": "Qwen3.6-35B-A3B", "context_tokens": 32768,
                  "price": {"input": 0, "output": 0, "cached_input": 0}},
        "local-high": {"kind": "openai-http", "base_url": "http://baileyai:8080/v1",
                  "model": "gpt-oss-120b", "context_tokens": 32768,
                  "price": {"input": 0, "output": 0, "cached_input": 0}}
      },
      "domain_classes": {"real-data": "sensitive"},
      "ceilings": {"experiment_usd": 200, "task_usd": 25, "task_calls": 400},
      "lenses": [
        {"id": "architect", "prompt": "lenses/architect.md", "domains": ["*"],
         "may_post": {"claim": true},
         "proposers": ["claude", "local"], "rebel": "codex", "proposal_slots": 3,
         "models": {"routine": ["claude", "local", "codex"], "contested": ["claude", "local-high"]}},
        {"id": "research", "prompt": "lenses/research.md", "domains": ["*"],
         "may_post": {"evidence": ["support", "counter"], "claim": true}, "tools": "read-only",
         "models": {"routine": ["claude", "codex"], "contested": ["claude"]}},
        {"id": "adversary", "prompt": "lenses/adversary.md", "domains": ["*"],
         "may_post": {"evidence": ["counter", "support"]}, "diversity_group": "attack",
         "models": {"routine": ["codex", "local"], "contested": ["claude", "local-high"]}},
        {"id": "operator", "prompt": "lenses/operator.md", "domains": ["*"],
         "may_post": {"evidence": ["counter", "support"]}, "diversity_group": "attack",
         "models": {"routine": ["local", "codex"], "contested": ["local-high", "claude"]}}
      ]
    }"#;

    #[test]
    fn the_starter_config_loads() {
        let c = LensConfig::parse(STARTER).expect("loads");
        assert_eq!(c.lenses.len(), 4);
        let local = &c.providers[&AgentId::new("local").expect("id")];
        assert_eq!(local.max_class, DataClass::Sensitive);
        assert_eq!(
            local.settings.get("model").and_then(Value::as_str),
            Some("Qwen3.6-35B-A3B")
        );
        let claude = &c.providers[&AgentId::new("claude").expect("id")];
        assert_eq!(claude.max_class, DataClass::Internal);
        assert_eq!(c.ceilings.task, 25 * USD);
        assert_eq!(c.domain_class("real-data"), DataClass::Sensitive);
        assert_eq!(c.domain_class("dedup"), DataClass::Internal);
        let arch = c.lens("architect").expect("architect");
        assert_eq!(arch.rebel, AgentId::new("codex").ok());
        assert!(arch.follows("anything"));
    }

    #[test]
    fn compose_is_off_unless_set_true() {
        assert!(!LensConfig::parse(STARTER).expect("loads").compose);
        let with = |v: &str| {
            STARTER.replacen(
                r#""lenses": ["#,
                &format!("\"compose\": {v},\n\"lenses\": ["),
                1,
            )
        };
        assert!(LensConfig::parse(&with("true")).expect("loads").compose);
        assert!(!LensConfig::parse(&with("false")).expect("loads").compose);
        let e = LensConfig::parse(&with("\"yes\"")).expect_err("refused");
        assert_eq!(e, "compose: true or false");
    }

    #[test]
    fn the_breaker_defaults_to_observe_and_reads_its_fields() {
        let c = LensConfig::parse(STARTER).expect("loads");
        assert_eq!(c.breaker, Breaker::default());
        let text = STARTER.replacen(
            r#""lenses": ["#,
            r#""breaker": {"window_calls": 20, "window_usd": 2, "mode": "enforce"},
      "lenses": ["#,
            1,
        );
        let b = LensConfig::parse(&text).expect("loads").breaker;
        assert_eq!(
            (b.window_calls, b.window_spend, b.min_score_move, b.mode),
            (20, 2 * USD, 4, Mode::Enforce)
        );
        let bad = |breaker: &str, expected: &str| {
            let text = STARTER.replacen(r#""lenses": ["#, &format!("{breaker},\n\"lenses\": ["), 1);
            let e = LensConfig::parse(&text).expect_err(expected);
            assert!(e.contains(expected), "{expected:?} not in {e:?}");
        };
        bad(r#""breaker": {"mode": "loud"}"#, "breaker.mode");
        bad(
            r#""breaker": {"window_calls": 0}"#,
            "breaker.window_calls: must be above 0",
        );
        bad(
            r#""breaker": {"windows": 3}"#,
            "breaker: unknown field \"windows\"",
        );
    }

    #[test]
    fn builders_default_and_read_their_fields() {
        let c = LensConfig::parse(STARTER).expect("loads");
        assert_eq!(c.builders, Builders::default());
        let text = STARTER.replacen(
            r#""lenses": ["#,
            r#""builders": {"builders_per_claim": 2, "builder_wall_secs": 600},
      "lenses": ["#,
            1,
        );
        let b = LensConfig::parse(&text).expect("loads").builders;
        assert_eq!((b.per_claim, b.max_live, b.wall_secs), (2, 3, 600));
        let bad = |builders: &str, expected: &str| {
            let text =
                STARTER.replacen(r#""lenses": ["#, &format!("{builders},\n\"lenses\": ["), 1);
            let e = LensConfig::parse(&text).expect_err(expected);
            assert!(e.contains(expected), "{expected:?} not in {e:?}");
        };
        bad(
            r#""builders": {"max_live_builders": 0}"#,
            "builders.max_live_builders: must be above 0",
        );
        bad(
            r#""builders": {"builders_per_claim": 4294967296}"#,
            "builders.builders_per_claim: too large",
        );
        bad(
            r#""builders": {"builders_per_claim": "two"}"#,
            "builders.builders_per_claim: whole number required",
        );
        bad(
            r#""builders": {"per_claim": 1}"#,
            "builders: unknown field \"per_claim\"",
        );
    }

    fn refused(from: &str, to: &str, expected: &str) {
        let text = STARTER.replacen(from, to, 1);
        assert_ne!(text, STARTER, "fixture edit {from:?} did not apply");
        let e = LensConfig::parse(&text).expect_err(expected);
        assert!(e.contains(expected), "{expected:?} not in {e:?}");
    }

    #[test]
    fn provider_refusals_name_the_field() {
        refused(
            r#""kind": "codex-cli""#,
            r#""kind": "gemini-cli""#,
            "providers.codex.kind",
        );
        refused(
            r#""kind": "codex-cli","#,
            r#""kind": "codex-cli", "max_class": "sensitive","#,
            "providers.codex.max_class: a cloud provider cannot be cleared for sensitive",
        );
        refused(
            r#", "context_tokens": 200000,
                  "price": {"input": 0, "output": 0, "cached_input": 0}}"#,
            r#", "context_tokens": 200000}"#,
            "providers.codex.price: required",
        );
        refused(
            r#""context_tokens": 200000,
                  "price": {"input": 0, "output": 0, "cached_input": 0}}"#,
            r#""context_tokens": 200000,
                  "price": {"input": 0, "output": 1, "cached_input": 0}}"#,
            "providers.codex.price: v0 admits only zero rates",
        );
        refused(
            r#""claude": {"kind""#,
            r#""Claude": {"kind""#,
            "providers.Claude",
        );
    }

    #[test]
    fn a_second_proposing_lens_is_refused() {
        // The starter Architect again under another id, following every
        // domain: its proposal jobs would collide with the first one's.
        refused(
            r#"{"id": "research","#,
            r#"{"id": "architect-2", "prompt": "lenses/architect.md", "domains": ["*"],
         "may_post": {"claim": true},
         "proposers": ["claude", "local"], "rebel": "codex", "proposal_slots": 3,
         "models": {"routine": ["claude", "local", "codex"], "contested": ["claude"]}},
        {"id": "research","#,
            "lenses: only one lens may propose, and both \"architect\" and \"architect-2\" do",
        );
    }

    #[test]
    fn proposal_slots_default_to_four_and_need_that_many_proposers() {
        let three = STARTER
            .replace(
                r#""proposers": ["claude", "local"]"#,
                r#""proposers": ["claude", "local", "local-high"]"#,
            )
            .replace(r#", "proposal_slots": 3"#, "");
        let c = LensConfig::parse(&three).expect("loads");
        assert_eq!(c.lens("architect").expect("architect").proposal_slots, 4);
        let e = LensConfig::parse(&STARTER.replace(r#", "proposal_slots": 3"#, ""))
            .expect_err("refused");
        assert!(
            e.contains("lenses[0].proposers: at least 3 different providers"),
            "{e}"
        );
        let dup = three.replace(
            r#"["claude", "local", "local-high"]"#,
            r#"["claude", "local", "claude"]"#,
        );
        let e = LensConfig::parse(&dup).expect_err("refused");
        assert!(e.contains("at least 3 different providers"), "{e}");
        let low = STARTER.replace(r#""proposal_slots": 3"#, r#""proposal_slots": 2"#);
        let e = LensConfig::parse(&low).expect_err("refused");
        assert!(e.contains("proposal_slots: 3 to 8 required"), "{e}");
    }

    #[test]
    fn lens_refusals_name_the_field() {
        refused(
            r#""routine": ["codex", "local"]"#,
            r#""routine": ["codex", "gemini"]"#,
            "lenses[2].models.routine: provider gemini is not configured",
        );
        refused(
            r#""rebel": "codex""#,
            r#""rebel": "local""#,
            "lenses[0].rebel: local is already one of the first 2 proposers",
        );
        refused(
            r#""rebel": "codex""#,
            r#""rebel": "nobody""#,
            "lenses[0].rebel: provider nobody is not configured",
        );
        refused(
            r#""proposers": ["claude", "local"]"#,
            r#""proposers": ["claude", "claude"]"#,
            "lenses[0].proposers: at least 2 different providers",
        );
        refused(
            r#""routine": ["claude", "codex"], "contested": ["claude"]"#,
            r#""routine": ["claude", "local"], "contested": ["claude"]"#,
            "lenses[1].tools: read-only needs a CLI provider, and local is not one",
        );
        refused(
            r#""routine": ["local", "codex"]"#,
            r#""routine": ["codex", "local"]"#,
            "share diversity_group \"attack\" and both lead with codex",
        );
        refused(
            r#""id": "operator""#,
            r#""id": "adversary""#,
            "appears twice",
        );
        refused(
            r#""may_post": {"evidence": ["counter", "support"]}, "diversity_group""#,
            r#""may_post": {"evidence": ["maybe"]}, "diversity_group""#,
            "is not support or counter",
        );
        refused(
            r#""task_calls": 400"#,
            r#""task_cals": 400"#,
            "unknown field \"task_cals\"",
        );
    }

    #[test]
    fn gaps_are_optional_words_on_an_evidence_lens() {
        let c = LensConfig::parse(STARTER).expect("loads");
        assert!(
            c.lenses.iter().all(|l| l.gaps.is_empty()),
            "empty by default"
        );
        let text = STARTER.replacen(
            r#""id": "operator","#,
            r#""id": "operator", "gaps": ["no_source", "contested", "no_source"],"#,
            1,
        );
        let c = LensConfig::parse(&text).expect("loads");
        let op = c.lens("operator").expect("operator");
        assert_eq!(op.gaps, [Gap::Contested, Gap::NoSource].into());
        refused(
            r#""id": "operator","#,
            r#""id": "operator", "gaps": ["no_proof"],"#,
            "gaps: \"no_proof\" is not a gap",
        );
        refused(
            r#""id": "operator","#,
            r#""id": "operator", "gaps": "contested","#,
            "gaps",
        );
        refused(
            r#""id": "architect","#,
            r#""id": "architect", "gaps": ["contested"],"#,
            "lenses[0].gaps: an ask is answered with evidence",
        );
    }

    /// STARTER with an alien lens added.
    fn with_alien(alien: &str) -> String {
        let at = STARTER.rfind(']').expect("lenses end");
        format!("{}],\n  \"alien\": {alien}\n}}", &STARTER[..at])
    }

    #[test]
    fn the_alien_lens_is_optional_and_checked() {
        assert_eq!(LensConfig::parse(STARTER).expect("loads").alien, None);
        let good =
            r#"{"id": "alien", "prompt": "lenses/alien.md", "providers": ["codex", "claude"]}"#;
        let c = LensConfig::parse(&with_alien(good)).expect("loads");
        let a = c.alien.expect("alien");
        assert_eq!(a.id, "alien");
        assert_eq!(a.prompt, "lenses/alien.md");
        let ids: Vec<&str> = a.providers.iter().map(AgentId::as_str).collect();
        assert_eq!(ids, ["codex", "claude"]);
        for (alien, expected) in [
            (
                r#"{"id": "adversary", "prompt": "p", "providers": ["codex"]}"#,
                "alien.id: \"adversary\" is already a lens",
            ),
            (
                r#"{"id": "alien", "prompt": "p", "providers": []}"#,
                "alien.providers: at least one required",
            ),
            (
                r#"{"id": "alien", "prompt": "p", "providers": ["gemini"]}"#,
                "alien.providers: provider gemini is not configured",
            ),
            (
                r#"{"id": "alien", "prompt": "p", "providers": ["local"]}"#,
                "local is not a CLI provider",
            ),
            (
                r#"{"id": "alien", "providers": ["codex"]}"#,
                "alien.prompt: non-empty string required",
            ),
            (
                r#"{"id": "alien", "prompt": "p", "providers": ["codex"], "domains": ["*"]}"#,
                "alien: unknown field \"domains\"",
            ),
        ] {
            let e = LensConfig::parse(&with_alien(alien)).expect_err(expected);
            assert!(e.contains(expected), "{expected:?} not in {e:?}");
        }
    }

    /// STARTER with a Survey lens added.
    fn with_survey(survey: &str) -> String {
        let at = STARTER.rfind(']').expect("lenses end");
        format!("{}],\n  \"survey\": {survey}\n}}", &STARTER[..at])
    }

    const COLLECT: &str = r#""collect": ["tools/list-tests", "{path}"]"#;

    #[test]
    fn the_survey_lens_is_optional_and_defaults_its_cap() {
        assert_eq!(LensConfig::parse(STARTER).expect("loads").survey, None);
        let good = format!(
            r#"{{"id": "survey", "prompt": "lenses/survey.md", "providers": ["local", "codex", "claude"], {COLLECT}}}"#
        );
        let c = LensConfig::parse(&with_survey(&good)).expect("loads");
        let s = c.survey.clone().expect("survey");
        assert_eq!(s.id, "survey");
        assert_eq!(s.prompt, "lenses/survey.md");
        assert_eq!(s.max_claims, Survey::MAX_CLAIMS);
        let ids: Vec<&str> = s.providers.iter().map(AgentId::as_str).collect();
        assert_eq!(ids, ["local", "codex", "claude"]);
        let tools: Vec<AgentId> = s.tool_providers(&c.providers);
        let tools: Vec<&str> = tools.iter().map(AgentId::as_str).collect();
        assert_eq!(tools, ["codex", "claude"], "local models take no tool call");
        let brief: Vec<AgentId> = s.brief_providers(&c.providers);
        let brief: Vec<&str> = brief.iter().map(AgentId::as_str).collect();
        assert_eq!(brief, ["local", "claude"], "codex has no tool-less mode");
        assert_eq!(
            s.collect_argv("tests/frozen/a.rs"),
            ["tools/list-tests", "tests/frozen/a.rs"]
        );
    }

    #[test]
    fn max_claims_is_bounded() {
        for (n, ok) in [
            (1, true),
            (Survey::MAX_CLAIMS_CAP, true),
            (0, false),
            (51, false),
        ] {
            let v = format!(
                r#"{{"id": "survey", "prompt": "p", "providers": ["claude"], "max_claims": {n}, {COLLECT}}}"#
            );
            let got = LensConfig::parse(&with_survey(&v));
            match ok {
                true => assert_eq!(got.expect("loads").survey.expect("survey").max_claims, n),
                false => assert!(got
                    .expect_err("refused")
                    .contains("survey.max_claims: 1 to 50")),
            }
        }
    }

    #[test]
    fn survey_refusals_name_the_field() {
        for (survey, expected) in [
            (
                format!(r#"{{"id": "research", "prompt": "p", "providers": ["codex"], {COLLECT}}}"#),
                "survey.id: \"research\" is already a lens",
            ),
            (
                format!(r#"{{"id": "survey", "prompt": "p", "providers": [], {COLLECT}}}"#),
                "survey.providers: at least one required",
            ),
            (
                format!(r#"{{"id": "survey", "prompt": "p", "providers": ["gemini"], {COLLECT}}}"#),
                "survey.providers: provider gemini is not configured",
            ),
            (
                format!(r#"{{"id": "survey", "providers": ["codex"], {COLLECT}}}"#),
                "survey.prompt: non-empty string required",
            ),
            (
                format!(r#"{{"id": "survey", "prompt": "p", "providers": ["codex"], "max_claims": "x", {COLLECT}}}"#),
                "survey.max_claims: whole number required",
            ),
            (
                r#"{"id": "survey", "prompt": "p", "providers": ["codex"]}"#.to_owned(),
                "survey.collect: the listing argv is required",
            ),
            (
                r#"{"id": "survey", "prompt": "p", "providers": ["codex"], "collect": ["ls"]}"#.to_owned(),
                "survey.collect: exactly one argument must hold {path}, 0 do",
            ),
            (
                r#"{"id": "survey", "prompt": "p", "providers": ["codex"], "collect": ["{path}", "{path}"]}"#.to_owned(),
                "2 do",
            ),
            (
                r#"{"id": "survey", "prompt": "p", "providers": ["codex"], "collect": ["", "{path}"]}"#.to_owned(),
                "survey.collect: empty argument",
            ),
            (
                format!(r#"{{"id": "survey", "prompt": "p", "providers": ["codex"], {COLLECT}}}"#),
                "survey.providers: none can make the tool-less intent-line call",
            ),
            (
                format!(r#"{{"id": "survey", "prompt": "p", "providers": ["codex"], "domains": ["*"], {COLLECT}}}"#),
                "survey: unknown field \"domains\"",
            ),
        ] {
            let e = LensConfig::parse(&with_survey(&survey)).expect_err(expected);
            assert!(e.contains(expected), "{expected:?} not in {e:?}");
        }
    }

    #[test]
    fn the_survey_id_may_not_be_the_alien_id() {
        let at = STARTER.rfind(']').expect("lenses end");
        let text = format!(
            "{}],\n\"alien\": {{\"id\": \"seer\", \"prompt\": \"a\", \"providers\": [\"codex\"]}},\n\"survey\": {{\"id\": \"seer\", \"prompt\": \"s\", \"providers\": [\"codex\"], {COLLECT}}}\n}}",
            &STARTER[..at]
        );
        let e = LensConfig::parse(&text).expect_err("clash");
        assert!(e.contains("survey.id: \"seer\" is already a lens"), "{e}");
    }

    /// STARTER with an Intent lens and the given extra top-level entries.
    fn with_intent(intent: &str, extra: &str) -> String {
        let at = STARTER.rfind(']').expect("lenses end");
        format!("{}],\n{extra}\"intent\": {intent}\n}}", &STARTER[..at])
    }

    #[test]
    fn the_intent_lens_is_optional_and_checked() {
        assert_eq!(LensConfig::parse(STARTER).expect("loads").intent, None);
        let good =
            r#"{"id": "intent", "prompt": "lenses/intent.md", "providers": ["local", "claude"]}"#;
        let i = LensConfig::parse(&with_intent(good, ""))
            .expect("loads")
            .intent
            .expect("intent");
        assert_eq!(
            (i.id.as_str(), i.prompt.as_str()),
            ("intent", "lenses/intent.md")
        );
        let ids: Vec<&str> = i.providers.iter().map(AgentId::as_str).collect();
        assert_eq!(ids, ["local", "claude"], "any kind that can run tool-less");
        let survey = format!(
            r#""survey": {{"id": "seer", "prompt": "s", "providers": ["local"], {COLLECT}}},"#
        );
        for (intent, extra, expected) in [
            (
                r#"{"id": "research", "prompt": "p", "providers": ["codex"]}"#,
                "",
                "intent.id: \"research\" is already a lens",
            ),
            (
                r#"{"id": "seer", "prompt": "p", "providers": ["codex"]}"#,
                survey.as_str(),
                "intent.id: \"seer\" is already a lens",
            ),
            (
                r#"{"id": "seer", "prompt": "p", "providers": ["codex"]}"#,
                r#""alien": {"id": "seer", "prompt": "a", "providers": ["codex"]},"#,
                "intent.id: \"seer\" is already a lens",
            ),
            (
                r#"{"id": "intent", "prompt": "p", "providers": []}"#,
                "",
                "intent.providers: at least one required",
            ),
            (
                r#"{"id": "intent", "prompt": "p", "providers": ["gemini"]}"#,
                "",
                "provider gemini is not configured",
            ),
            (
                r#"{"id": "intent", "providers": ["codex"]}"#,
                "",
                "intent.prompt: non-empty string required",
            ),
            (
                r#"{"id": "intent", "prompt": "p", "providers": ["codex"], "tools": "read-only"}"#,
                "",
                "intent: unknown field \"tools\"",
            ),
            (
                r#"{"id": "intent", "prompt": "p", "providers": ["local", "codex"]}"#,
                "",
                "intent.providers: codex can't run tool-less",
            ),
        ] {
            let e = LensConfig::parse(&with_intent(intent, extra)).expect_err(expected);
            assert!(e.contains(expected), "{expected:?} not in {e:?}");
        }
    }
}
