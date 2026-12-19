//! The scheduler: which jobs to run now. Pure: board cards and the runner's
//! own memory in, jobs out. The rules are checks here, not prompt text:
//!
//! - **Blind first.** A lens's first job on a claim is blind. It gets an
//!   informed job only after its blind outcome is recorded (and, when the
//!   blind pass posted, after that post is on the card), and then only when
//!   someone else has added evidence since it last looked.
//! - **Look harder.** A blind pass that found no counter gets exactly one
//!   re-ask, on a different provider. Its answer stands.
//! - **Several candidates, one rebel.** A question gets blind proposals from
//!   the Architect's first two proposers and its rebel before any attack on
//!   its candidates. Attacks wait for both ordinary proposal slots to
//!   settle, for two candidates, and for the rebel's candidate (or two
//!   rebel failures; an empty rebel answer is a failure).
//! - **Single candidate.** While a question has fewer than two candidates,
//!   none of them gets a job: proposing goes on, support does not.
//! - **Build first.** A candidate is reviewed only once it has a
//!   `test_report` (`Card::built`), or once its builder gave up
//!   (`Card::exhausted`, from the builder session records): then it is reviewed on paper and the
//!   job says so ([`Job::on_paper`]). An unbuilt sibling never holds back a
//!   built one (1320-followup §1).
//! - **Fair attacks.** A candidate is attacked only while it has no more
//!   attack passes than its least-attacked open sibling.
//! - **One at a time.** At most one job per (lens, claim, slot) in flight.

use std::collections::{BTreeMap, BTreeSet};

use orch_core::AgentId;
use rusty_bbp::{ClaimStatus, MsgId, PrincipalId};

use crate::ask::Gap;
use crate::card::Card;
use crate::config::{Lens, LensConfig, Tools, DEFAULT_PROPOSAL_SLOTS};
use crate::context::Phase;
use crate::post::{Allowed, ClaimRule, EvidenceRule};
use crate::tier::route;

/// Claims carrying this domain are questions: proposers answer them.
pub const QUESTION_DOMAIN: &str = "question";
/// Appended to a look-harder re-ask.
pub const LOOK_HARDER: &str = "You found no counter evidence on your first pass. Look harder: check the failure paths, the limits and the assumptions. If there is still nothing, reply with no posts.";
/// Appended to the rebel proposer's question.
pub const REBEL: &str =
    "You are the rebel proposer: propose an approach that departs from the obvious prior art.";
/// A rebel that failed this often no longer holds attacks back.
pub const REBEL_TRIES: u32 = 2;

/// What a job is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    /// Evidence on a claim, blind or informed.
    Review,
    /// The one look-harder re-ask.
    LookHarder,
    /// A proposal for a question, from the `n`th proposer.
    Propose(u8),
    /// The rebel proposal for a question.
    Rebel,
    /// The board asks a lens to close a claim's gap (lel:596:ask-slot).
    /// Made only by [`crate::ask::asks`].
    Ask(Gap),
}

/// One job's identity, for the one-in-flight rule.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct JobKey {
    pub lens: String,
    pub claim: MsgId,
    pub slot: Slot,
}

/// One model call to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub key: JobKey,
    pub phase: Phase,
    /// Cleared providers in fallback order.
    pub providers: Vec<AgentId>,
    pub allowed: Allowed,
    /// Appended to the context ([`LOOK_HARDER`] or [`REBEL`]).
    pub suffix: Option<&'static str>,
    /// Foreign evidence on the card when the job was made.
    pub foreign_seen: usize,
    /// The claim's epoch when the job was made.
    pub epoch: u32,
    /// The lens's tool access, which picks the adapter variant.
    pub tools: Tools,
    /// The claim has no build: its builder attempts ran out, so this
    /// review is on paper and the context must say so.
    pub on_paper: bool,
}

/// A job the rules allow but no provider can take. For a proposal slot
/// this is permanent; the runner passes it to [`State::unservable`] so the
/// question can move on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub key: JobKey,
    pub reason: &'static str,
}

/// How a blind or look-harder pass went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    pub provider: AgentId,
    pub posted: usize,
    pub found_counter: bool,
}

/// What the runner remembers about one lens on one claim.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub blind: Option<Pass>,
    pub look_harder: Option<Pass>,
    /// Foreign evidence count at the lens's last look.
    pub foreign_seen: usize,
    /// The claim's epoch at that look. A later epoch starts over: blind
    /// first, as for a claim the lens has never seen.
    pub epoch: u32,
}

/// What the runner remembers about one question.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proposals {
    /// Providers that proposed a candidate, in order. A fallback never
    /// reuses one.
    pub used: Vec<AgentId>,
    /// Ordinary proposal slots that answered or failed for good.
    pub settled: BTreeSet<u8>,
    /// The provider each in-flight proposal slot runs on.
    pub running: BTreeMap<Slot, AgentId>,
    /// Providers that failed a slot; that slot does not ask them again.
    pub tried: BTreeMap<Slot, BTreeSet<AgentId>>,
    pub rebel_landed: bool,
    pub rebel_failures: u32,
    /// Ordinary slots owed a same-provider retry, with the provider. Not
    /// saved: a resume forgets it and may retry once more.
    pub retry: BTreeMap<Slot, AgentId>,
    /// Ordinary slots that already used their one retry.
    pub retried: BTreeSet<Slot>,
    /// Attack passes per candidate, in the candidate's epoch.
    pub attacks: BTreeMap<MsgId, Attacks>,
}

impl Proposals {
    /// Book the same-provider retry of ordinary `slot` on `provider`, if
    /// it has one left. False for the rebel and for a spent retry.
    fn owe_retry(&mut self, slot: Slot, provider: AgentId) -> bool {
        let Slot::Propose(_) = slot else {
            return false;
        };
        if self.retried.contains(&slot) {
            return false;
        }
        self.retried.insert(slot);
        self.retry.insert(slot, provider);
        true
    }
}

/// Attack passes on one candidate. Passes from an earlier epoch of the
/// candidate do not count: a reopened candidate re-earns settlement, so
/// its old passes must not hold its new review back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Attacks {
    pub epoch: u32,
    pub passes: u32,
}

/// The runner's memory for one task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub progress: BTreeMap<(String, MsgId), Progress>,
    pub questions: BTreeMap<MsgId, Proposals>,
    pub in_flight: BTreeSet<JobKey>,
}

/// The jobs to start now, and those the rules allow but nobody can serve.
pub fn schedule(config: &LensConfig, cards: &[Card], state: &State) -> (Vec<Job>, Vec<Skipped>) {
    schedule_with(config, cards, state, ordinary_slots(config))
}

/// [`schedule`] with the question's ordinary slot count given. A caller that
/// holds only one lens of the configuration passes the count of the whole one.
pub fn schedule_with(
    config: &LensConfig,
    cards: &[Card],
    state: &State,
    ordinary: usize,
) -> (Vec<Job>, Vec<Skipped>) {
    let by_id: BTreeMap<MsgId, &Card> = cards.iter().map(|c| (c.id, c)).collect();
    let mut jobs = Vec::new();
    let mut skipped = Vec::new();
    for card in cards.iter().filter(|c| c.status == ClaimStatus::Open) {
        for lens in config
            .lenses
            .iter()
            .filter(|l| card.domains.iter().any(|d| l.follows(d)))
        {
            let wanted = if is_question(card) {
                proposals(config, lens, card, state)
            } else {
                let cleared = route(config, lens, card);
                review(lens, card, &cleared, &by_id, state, ordinary)
                    .into_iter()
                    .collect()
            };
            for (slot, phase, providers, suffix) in wanted {
                let key = JobKey {
                    lens: lens.id.clone(),
                    claim: card.id,
                    slot,
                };
                if state.in_flight.contains(&key) {
                    continue;
                }
                if providers.is_empty() {
                    skipped.push(Skipped {
                        key,
                        reason: "no cleared provider",
                    });
                    continue;
                }
                jobs.push(Job {
                    allowed: allowed(lens, card, slot),
                    foreign_seen: foreign(card, &lens.id),
                    epoch: card.epoch,
                    tools: lens.tools,
                    on_paper: card.answers.is_some() && !card.built,
                    key,
                    phase,
                    providers,
                    suffix,
                });
            }
        }
    }
    (jobs, skipped)
}

type Wanted = (Slot, Phase, Vec<AgentId>, Option<&'static str>);

/// Ordinary proposal slots per question: the proposing lens's (at most one
/// lens proposes), else the default.
pub(crate) fn ordinary_slots(config: &LensConfig) -> usize {
    config
        .lenses
        .iter()
        .find(|l| !l.proposers.is_empty() || l.rebel.is_some())
        .map_or(DEFAULT_PROPOSAL_SLOTS - 1, Lens::ordinary_slots)
}

/// Is `card` a question for proposers?
pub fn is_question(card: &Card) -> bool {
    card.answers.is_none() && card.domains.iter().any(|d| d == QUESTION_DOMAIN)
}

fn cleared_for(config: &LensConfig, card: &Card, p: AgentId) -> bool {
    config
        .providers
        .get(&p)
        .is_some_and(|prov| crate::class::admit(card.class, prov.max_class))
}

/// Proposal jobs a lens owes a question: its first `proposal_slots - 1`
/// proposers and its rebel, each slot once (an ordinary slot also once more
/// after an empty or failed reply, on the same provider; #1850, D1147). Each job gets exactly one provider, so no two
/// proposals of a question ever share a model: none a provider that already
/// proposed a candidate, none a provider another slot is running on or was
/// just given. A slot that only waits on a running provider gets no job; a
/// slot no unused cleared provider can ever serve gets an empty provider
/// list, which [`schedule`] reports as [`Skipped`].
fn proposals(config: &LensConfig, lens: &Lens, question: &Card, state: &State) -> Vec<Wanted> {
    if !lens.claims || lens.proposers.is_empty() {
        return Vec::new();
    }
    let seen = state
        .questions
        .get(&question.id)
        .cloned()
        .unwrap_or_default();
    let mut slots: Vec<(Slot, AgentId, Option<&'static str>)> = (0u8..)
        .zip(lens.proposers.iter().take(lens.ordinary_slots()))
        .filter(|(n, _)| !seen.settled.contains(n))
        .map(|(n, want)| (Slot::Propose(n), *want, None))
        .collect();
    if let Some(rebel) = lens.rebel {
        if !seen.rebel_landed && seen.rebel_failures < REBEL_TRIES {
            slots.push((Slot::Rebel, rebel, Some(REBEL)));
        }
    }
    let mut taken: BTreeSet<AgentId> = seen.running.values().copied().collect();
    let none = BTreeSet::new();
    let mut wanted = Vec::new();
    for (slot, want, suffix) in slots {
        if seen.running.contains_key(&slot) {
            continue;
        }
        let retry = seen.retry.get(&slot).copied();
        let eligible: Vec<AgentId> = std::iter::once(want)
            .chain(lens.proposers.iter().copied())
            .chain(lens.rebel)
            .filter(|p| retry.is_none_or(|r| r == *p))
            .filter(|p| {
                !seen.used.contains(p)
                    && !seen.tried.get(&slot).unwrap_or(&none).contains(p)
                    && cleared_for(config, question, *p)
            })
            .collect();
        if eligible.is_empty() {
            wanted.push((slot, Phase::Blind, Vec::new(), suffix));
            continue;
        }
        let Some(pick) = eligible.into_iter().find(|p| !taken.contains(p)) else {
            continue;
        };
        taken.insert(pick);
        wanted.push((slot, Phase::Blind, vec![pick], suffix));
    }
    wanted
}

/// The one review job, if any, a lens owes a claim, over the claim's
/// cleared providers for its tier.
fn review(
    lens: &Lens,
    card: &Card,
    cleared: &[AgentId],
    by_id: &BTreeMap<MsgId, &Card>,
    state: &State,
    ordinary: usize,
) -> Option<Wanted> {
    if lens.evidence.is_empty() || !review_ready(card, by_id, state, ordinary) {
        return None;
    }
    let me = PrincipalId(lens.id.clone());
    let p = state
        .progress
        .get(&(lens.id.clone(), card.id))
        .filter(|p| p.epoch == card.epoch)
        .cloned()
        .unwrap_or_default();
    let Some(blind) = p.blind else {
        return Some((Slot::Review, Phase::Blind, cleared.to_vec(), None));
    };
    if let Some(others) = look_harder_owed(&p, blind, cleared) {
        return Some((Slot::LookHarder, Phase::Blind, others, Some(LOOK_HARDER)));
    }
    let posted = blind.posted + p.look_harder.map_or(0, |l| l.posted);
    if posted > 0 && !card.has_evidence_by(&me) {
        return None;
    }
    (foreign(card, &lens.id) > p.foreign_seen)
        .then(|| (Slot::Review, Phase::Informed, cleared.to_vec(), None))
}

/// The providers a look-harder re-ask may use, when one is owed: the blind
/// pass found no counter and nothing re-asked yet. With no other cleared
/// provider the re-ask is skipped, not repeated on the same model.
fn look_harder_owed(p: &Progress, blind: Pass, cleared: &[AgentId]) -> Option<Vec<AgentId>> {
    if blind.found_counter || p.look_harder.is_some() {
        return None;
    }
    let others: Vec<AgentId> = cleared
        .iter()
        .copied()
        .filter(|m| *m != blind.provider)
        .collect();
    (!others.is_empty()).then_some(others)
}

/// Has every review lens that follows `card` recorded its blind outcome in
/// the card's epoch, and its look-harder when one is owed? The alien
/// lens's trigger reads this (#708 §2). A review lens is one that may post
/// evidence; a card no review lens follows is not settled, since nobody
/// reviewed it.
pub fn reviews_settled(config: &LensConfig, card: &Card, state: &State) -> bool {
    let mut reviewers = config
        .lenses
        .iter()
        .filter(|l| !l.evidence.is_empty() && card.domains.iter().any(|d| l.follows(d)))
        .peekable();
    if reviewers.peek().is_none() {
        return false;
    }
    reviewers.all(|lens| {
        let Some(p) = state
            .progress
            .get(&(lens.id.clone(), card.id))
            .filter(|p| p.epoch == card.epoch)
        else {
            return false;
        };
        p.blind
            .is_some_and(|blind| look_harder_owed(p, blind, &route(config, lens, card)).is_none())
    })
}

/// May `card` be reviewed now? A claim that is not a candidate always
/// may; a candidate waits until `attack_ready`. Shared by ordinary review
/// and asks, so neither advances a candidate ahead of its open siblings.
pub(crate) fn review_ready(
    card: &Card,
    by_id: &BTreeMap<MsgId, &Card>,
    state: &State,
    ordinary: usize,
) -> bool {
    match card.answers {
        None => true,
        Some(q) => judgeable(card) && attack_ready(card, q, by_id, state, ordinary),
    }
}

/// Is `card` built, or given up on by its builder?
fn judgeable(card: &Card) -> bool {
    card.built || card.exhausted
}

/// May candidate `card` of question `q` be attacked now? Only built (or
/// given-up) siblings count: an unbuilt one cannot hold the review back.
fn attack_ready(
    card: &Card,
    q: MsgId,
    by_id: &BTreeMap<MsgId, &Card>,
    state: &State,
    ordinary: usize,
) -> bool {
    let Some(question) = by_id.get(&q) else {
        return false;
    };
    let seen = state.questions.get(&q).cloned().unwrap_or_default();
    let rebel_settled = seen.rebel_landed || seen.rebel_failures >= REBEL_TRIES;
    if seen.settled.len() < ordinary {
        return false;
    }
    let open: Vec<MsgId> = question
        .candidates
        .iter()
        .copied()
        .filter(|c| {
            by_id
                .get(c)
                .is_some_and(|c| c.status == ClaimStatus::Open && c.built)
        })
        .collect();
    if question.candidates.len() < 2 || !rebel_settled {
        return false;
    }
    let passes = |c: &MsgId| {
        let epoch = by_id.get(c).map_or(0, |c| c.epoch);
        seen.attacks
            .get(c)
            .filter(|a| a.epoch == epoch)
            .map_or(0, |a| a.passes)
    };
    // A paper review is not fairness-ranked: it neither waits for nor
    // holds back the built siblings.
    let least = open.iter().map(passes).min().unwrap_or(0);
    !card.built || passes(&card.id) <= least
}

pub(crate) fn foreign(card: &Card, lens: &str) -> usize {
    card.evidence.iter().filter(|i| i.author.0 != lens).count()
}

pub(crate) fn allowed(lens: &Lens, card: &Card, slot: Slot) -> Allowed {
    match slot {
        Slot::Propose(_) | Slot::Rebel => Allowed {
            evidence: None,
            claims: Some(ClaimRule {
                answers: Some(card.id),
            }),
        },
        Slot::Review | Slot::LookHarder | Slot::Ask(_) => Allowed {
            evidence: Some(EvidenceRule {
                claim: card.id,
                directions: lens.evidence.clone(),
            }),
            claims: lens.claims.then_some(ClaimRule { answers: None }),
        },
    }
}

impl State {
    /// Mark a job started.
    pub fn start(&mut self, job: &Job) {
        self.in_flight.insert(job.key.clone());
        if let (Slot::Propose(_) | Slot::Rebel, Some(p)) = (job.key.slot, job.providers.first()) {
            let q = self.questions.entry(job.key.claim).or_default();
            q.retry.remove(&job.key.slot);
            q.running.insert(job.key.slot, *p);
        }
    }

    /// Settle a proposal slot that no unused cleared provider can serve:
    /// an ordinary slot settles without a candidate, the rebel stops trying.
    pub fn unservable(&mut self, skipped: &Skipped) {
        let q = self.questions.entry(skipped.key.claim).or_default();
        match skipped.key.slot {
            Slot::Propose(n) => {
                q.settled.insert(n);
            }
            Slot::Rebel => q.rebel_failures = q.rebel_failures.max(REBEL_TRIES),
            Slot::Review | Slot::LookHarder | Slot::Ask(_) => {}
        }
    }

    /// Record a job that got an answer from `provider` with `posts` posts,
    /// `counters` of them counter evidence.
    pub fn answered(&mut self, job: &Job, provider: AgentId, posts: usize, counters: usize) {
        self.in_flight.remove(&job.key);
        let key = &job.key;
        let pass = Pass {
            provider,
            posted: posts,
            found_counter: counters > 0,
        };
        match key.slot {
            Slot::Review | Slot::LookHarder | Slot::Ask(_) => {
                let p = self
                    .progress
                    .entry((key.lens.clone(), key.claim))
                    .or_default();
                if p.epoch != job.epoch {
                    *p = Progress {
                        epoch: job.epoch,
                        ..Progress::default()
                    };
                }
                match (key.slot, job.phase) {
                    (Slot::Ask(_), _) | (_, Phase::Informed) => {}
                    (Slot::LookHarder, _) => p.look_harder = Some(pass),
                    (_, Phase::Blind) => p.blind = Some(pass),
                }
                p.foreign_seen = job.foreign_seen;
            }
            Slot::Propose(n) => {
                let q = self.questions.entry(key.claim).or_default();
                q.running.remove(&key.slot);
                if posts == 0 && q.owe_retry(key.slot, provider) {
                    return;
                }
                q.settled.insert(n);
                if posts > 0 {
                    q.used.push(provider);
                }
            }
            Slot::Rebel => {
                let q = self.questions.entry(key.claim).or_default();
                q.running.remove(&key.slot);
                if posts > 0 {
                    q.used.push(provider);
                    q.rebel_landed = true;
                } else {
                    // No candidate: a failed try, retried within REBEL_TRIES.
                    q.rebel_failures += 1;
                }
            }
        }
    }

    /// A proposal whose post may have landed (an unconfirmed write): the
    /// slot settles and is never retried, since a retry could post a duplicate.
    pub fn no_retry(&mut self, job: &Job) {
        if let Some(q) = self.questions.get_mut(&job.key.claim) {
            q.retried.insert(job.key.slot);
        }
    }

    /// Drop a job that ended for a reason of the runner's, not the
    /// provider's (a ceiling, an unsaved meter, a board that refused the
    /// post): nothing is counted, and the rules ask for it again.
    pub fn abandon(&mut self, job: &Job) {
        self.in_flight.remove(&job.key);
        if let Some(q) = self.questions.get_mut(&job.key.claim) {
            q.running.remove(&job.key.slot);
        }
    }

    /// Record a job that no provider could answer. An ordinary proposal
    /// slot gets one retry on the same provider; after
    /// that, or for the rebel, the slot does not ask that provider again:
    /// an ordinary slot moves to an unused provider and settles only once
    /// none is left (see [`State::unservable`]); the rebel also spends one
    /// of its tries.
    pub fn failed(&mut self, job: &Job) {
        self.fail(job, true);
    }

    /// Record a job whose reply the board refused for its content. Like
    /// [`State::failed`], but never retried on the same provider (D378).
    pub fn refused(&mut self, job: &Job) {
        self.fail(job, false);
    }

    fn fail(&mut self, job: &Job, retry: bool) {
        self.in_flight.remove(&job.key);
        if matches!(job.key.slot, Slot::Review | Slot::LookHarder | Slot::Ask(_)) {
            return;
        }
        let q = self.questions.entry(job.key.claim).or_default();
        q.running.remove(&job.key.slot);
        let first = job.providers.first().copied();
        if let (true, Some(p)) = (retry, first) {
            if q.owe_retry(job.key.slot, p) {
                return;
            }
        }
        q.tried
            .entry(job.key.slot)
            .or_default()
            .extend(job.providers.iter().copied());
        if job.key.slot == Slot::Rebel {
            q.rebel_failures += 1;
        }
    }

    /// Count an attack pass on a candidate of `question` in the
    /// candidate's `epoch`; passes from an earlier epoch are dropped.
    pub fn attacked(&mut self, question: MsgId, candidate: MsgId, epoch: u32) {
        let a = self
            .questions
            .entry(question)
            .or_default()
            .attacks
            .entry(candidate)
            .or_default();
        if a.epoch != epoch {
            *a = Attacks { epoch, passes: 0 };
        }
        a.passes += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::fixtures::{card, item};
    use crate::class::DataClass;
    use crate::config::tests::STARTER;
    use rusty_bbp::Direction;

    fn config() -> LensConfig {
        LensConfig::parse(STARTER).expect("config")
    }

    fn id(s: &str) -> AgentId {
        AgentId::new(s).expect("id")
    }

    fn plain(n: u64) -> Card {
        let mut c = card(vec![]);
        c.id = MsgId(n);
        c.answers = None;
        c
    }

    fn jobs_for<'a>(jobs: &'a [Job], lens: &str) -> Vec<&'a Job> {
        jobs.iter().filter(|j| j.key.lens == lens).collect()
    }

    #[test]
    fn every_reviewing_lens_starts_blind() {
        let (jobs, skipped) = schedule(&config(), &[plain(7)], &State::default());
        assert!(skipped.is_empty());
        let lenses: BTreeSet<&str> = jobs.iter().map(|j| j.key.lens.as_str()).collect();
        assert_eq!(lenses, ["adversary", "operator", "research"].into());
        assert!(jobs
            .iter()
            .all(|j| j.phase == Phase::Blind && j.key.slot == Slot::Review));
        let adv = jobs_for(&jobs, "adversary")[0];
        assert_eq!(adv.providers, [id("codex"), id("local")]);
        assert!(adv.allowed.claims.is_none());
    }

    #[test]
    fn a_job_in_flight_is_not_repeated() {
        let cfg = config();
        let (jobs, _) = schedule(&cfg, &[plain(7)], &State::default());
        let mut st = State::default();
        for j in &jobs {
            st.start(j);
        }
        assert!(schedule(&cfg, &[plain(7)], &st).0.is_empty());
    }

    fn after_blind(found_counter: bool, posted: usize) -> (State, Job) {
        let (jobs, _) = schedule(&config(), &[plain(7)], &State::default());
        let job = jobs_for(&jobs, "adversary")[0].clone();
        let mut st = State::default();
        st.start(&job);
        st.answered(&job, id("codex"), posted, usize::from(found_counter));
        (st, job)
    }

    #[test]
    fn a_reopened_claim_starts_the_lens_over_blind() {
        let (mut st, _) = after_blind(true, 0);
        let (jobs, _) = schedule(&config(), &[plain(7)], &st);
        assert!(jobs_for(&jobs, "adversary").is_empty(), "done this epoch");
        let mut reopened = plain(7);
        reopened.epoch = 1;
        let (jobs, _) = schedule(&config(), &[reopened.clone()], &st);
        let again = jobs_for(&jobs, "adversary");
        assert_eq!(again.len(), 1);
        assert_eq!(
            (again[0].key.slot, again[0].phase),
            (Slot::Review, Phase::Blind)
        );
        assert_eq!(again[0].epoch, 1);
        let j = again[0].clone();
        st.start(&j);
        st.answered(&j, id("codex"), 0, 1);
        let p = &st.progress[&("adversary".to_owned(), MsgId(7))];
        assert_eq!(p.epoch, 1);
        assert!(p.look_harder.is_none(), "the old epoch's passes are gone");
        let (jobs, _) = schedule(&config(), &[reopened], &st);
        assert!(
            jobs_for(&jobs, "adversary").is_empty(),
            "done this epoch too"
        );
    }

    /// Answer every blind and look-harder job once, with nothing found.
    fn answer_blind_jobs(st: &mut State, card: &Card) -> usize {
        let (jobs, _) = schedule(&config(), std::slice::from_ref(card), st);
        let blind: Vec<Job> = jobs
            .into_iter()
            .filter(|j| j.phase == Phase::Blind)
            .collect();
        for j in &blind {
            st.start(j);
            st.answered(j, j.providers[0], 0, 0);
        }
        blind.len()
    }

    #[test]
    fn reviews_settle_after_every_blind_pass_and_owed_look_harder() {
        let c = config();
        let mut st = State::default();
        let card = plain(7);
        assert!(!reviews_settled(&c, &card, &st), "nobody looked yet");
        assert_eq!(answer_blind_jobs(&mut st, &card), 3);
        assert!(!reviews_settled(&c, &card, &st), "look-harder owed");
        assert!(answer_blind_jobs(&mut st, &card) > 0);
        assert!(reviews_settled(&c, &card, &st));
        let mut reopened = card.clone();
        reopened.epoch = 1;
        assert!(
            !reviews_settled(&c, &reopened, &st),
            "a new epoch starts over"
        );
        let proposer_only = LensConfig {
            lenses: c
                .lenses
                .iter()
                .filter(|l| l.id == "architect")
                .cloned()
                .collect(),
            ..c.clone()
        };
        assert!(
            !reviews_settled(&proposer_only, &card, &st),
            "no review lens follows the claim"
        );
    }

    #[test]
    fn nothing_found_gets_one_look_harder_on_another_provider() {
        let (mut st, _) = after_blind(false, 0);
        let (jobs, _) = schedule(&config(), &[plain(7)], &st);
        let again = jobs_for(&jobs, "adversary");
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].key.slot, Slot::LookHarder);
        assert_eq!(again[0].phase, Phase::Blind);
        assert!(!again[0].providers.contains(&id("codex")));
        assert_eq!(again[0].suffix, Some(LOOK_HARDER));
        let j = again[0].clone();
        st.start(&j);
        st.answered(&j, id("local"), 0, 0);
        let (jobs, _) = schedule(&config(), &[plain(7)], &st);
        assert!(
            jobs_for(&jobs, "adversary").is_empty(),
            "never a second re-ask"
        );
    }

    #[test]
    fn a_counter_found_gets_no_re_ask_and_informed_waits_for_the_post() {
        let (st, _) = after_blind(true, 1);
        let mut c = plain(7);
        c.evidence = vec![item(
            20,
            "operator",
            Direction::Support,
            DataClass::Internal,
        )];
        let (jobs, _) = schedule(&config(), &[c.clone()], &st);
        assert!(
            jobs_for(&jobs, "adversary").is_empty(),
            "the blind post is not on the card yet"
        );
        c.evidence.push(item(
            21,
            "adversary",
            Direction::Counter,
            DataClass::Internal,
        ));
        let (jobs, _) = schedule(&config(), &[c], &st);
        let informed = jobs_for(&jobs, "adversary");
        assert_eq!(informed.len(), 1);
        assert_eq!(informed[0].phase, Phase::Informed);
    }

    #[test]
    fn informed_runs_only_on_new_foreign_evidence() {
        let (mut st, _) = after_blind(true, 1);
        let mut c = plain(7);
        c.evidence = vec![item(
            21,
            "adversary",
            Direction::Counter,
            DataClass::Internal,
        )];
        let (jobs, _) = schedule(&config(), &[c.clone()], &st);
        assert!(
            jobs_for(&jobs, "adversary").is_empty(),
            "nothing new from others"
        );
        c.evidence.push(item(
            22,
            "operator",
            Direction::Support,
            DataClass::Internal,
        ));
        let (jobs, _) = schedule(&config(), &[c.clone()], &st);
        let j = jobs_for(&jobs, "adversary")[0].clone();
        st.start(&j);
        st.answered(&j, id("codex"), 0, 0);
        let (jobs, _) = schedule(&config(), &[c], &st);
        assert!(jobs_for(&jobs, "adversary").is_empty(), "seen it already");
    }

    fn question(n: u64, candidates: &[u64]) -> Card {
        let mut q = plain(n);
        q.domains = vec![QUESTION_DOMAIN.to_owned()];
        q.candidates = candidates.iter().copied().map(MsgId).collect();
        q
    }

    fn candidate(n: u64, q: u64) -> Card {
        let mut c = plain(n);
        c.answers = Some(MsgId(q));
        c.built = true;
        c
    }

    /// Two settled proposers and a landed rebel, so only the build gate
    /// can hold a candidate's review back.
    fn proposed() -> State {
        let mut st = State::default();
        st.questions.insert(
            MsgId(3),
            Proposals {
                settled: [0, 1].into(),
                rebel_landed: true,
                ..Proposals::default()
            },
        );
        st
    }

    fn reviewed(jobs: &[Job], claim: u64) -> bool {
        jobs.iter().any(|j| j.key.claim == MsgId(claim))
    }

    #[test]
    fn no_review_before_a_test_report() {
        let cfg = config();
        let st = proposed();
        let mut a = candidate(10, 3);
        let mut b = candidate(11, 3);
        a.built = false;
        b.built = false;
        let cards = [question(3, &[10, 11]), a.clone(), b.clone()];
        let (jobs, _) = schedule(&cfg, &cards, &st);
        assert!(!reviewed(&jobs, 10) && !reviewed(&jobs, 11));
        a.built = true;
        let cards = [question(3, &[10, 11]), a, b];
        let (jobs, _) = schedule(&cfg, &cards, &st);
        assert!(reviewed(&jobs, 10) && !reviewed(&jobs, 11));
        assert!(jobs
            .iter()
            .filter(|j| j.key.claim == MsgId(10))
            .all(|j| !j.on_paper));
    }

    #[test]
    fn an_unbuilt_sibling_does_not_block_a_built_one() {
        let cfg = config();
        let mut st = proposed();
        let mut unbuilt = candidate(11, 3);
        unbuilt.built = false;
        let cards = [question(3, &[10, 11]), candidate(10, 3), unbuilt];
        let (jobs, _) = schedule(&cfg, &cards, &st);
        assert!(reviewed(&jobs, 10), "the built one is reviewed");
        // Fairness still counts only built siblings: one pass on 10 is
        // not held back by the unbuilt 11 having none.
        st.attacked(MsgId(3), MsgId(10), 0);
        let (jobs, _) = schedule(&cfg, &cards, &st);
        assert!(reviewed(&jobs, 10));
    }

    #[test]
    fn a_paper_review_does_not_hold_back_a_built_candidate() {
        let cfg = config();
        let mut st = proposed();
        let mut gone = candidate(11, 3);
        gone.built = false;
        gone.exhausted = true;
        let cards = [question(3, &[10, 11]), candidate(10, 3), gone];
        st.attacked(MsgId(3), MsgId(10), 0);
        let (jobs, _) = schedule(&cfg, &cards, &st);
        assert!(
            reviewed(&jobs, 10),
            "10 has a pass, 11 none: still reviewed"
        );
        assert!(reviewed(&jobs, 11));
    }

    #[test]
    fn a_builder_exhausted_claim_is_reviewed_on_paper_with_that_stated() {
        let cfg = config();
        let st = proposed();
        let mut gone = candidate(11, 3);
        gone.built = false;
        let cards = [question(3, &[10, 11]), candidate(10, 3), gone];
        assert!(!reviewed(&schedule(&cfg, &cards, &st).0, 11));
        let mut cards = cards;
        cards[2].exhausted = true;
        let (jobs, _) = schedule(&cfg, &cards, &st);
        let paper: Vec<&Job> = jobs.iter().filter(|j| j.key.claim == MsgId(11)).collect();
        assert!(!paper.is_empty());
        assert!(paper.iter().all(|j| j.on_paper));
        assert!(jobs
            .iter()
            .filter(|j| j.key.claim == MsgId(10))
            .all(|j| !j.on_paper));
    }

    #[test]
    fn a_question_gets_two_proposers_and_the_rebel_blind() {
        let (jobs, _) = schedule(&config(), &[question(3, &[])], &State::default());
        let arch = jobs_for(&jobs, "architect");
        let slots: Vec<Slot> = arch.iter().map(|j| j.key.slot).collect();
        assert_eq!(slots, [Slot::Propose(0), Slot::Propose(1), Slot::Rebel]);
        assert_eq!(arch[0].providers[0], id("claude"));
        assert_eq!(arch[1].providers[0], id("local"));
        assert_eq!(arch[2].providers, [id("codex")]);
        assert!(arch.iter().all(|j| j.providers.len() == 1), "no fallback");
        assert_eq!(arch[2].suffix, Some(REBEL));
        assert!(arch.iter().all(|j| j.allowed.claims
            == Some(ClaimRule {
                answers: Some(MsgId(3))
            })));
        assert!(
            jobs.iter().all(|j| j.key.lens == "architect"),
            "nobody reviews a question"
        );
    }

    #[test]
    fn a_proposal_fallback_never_reuses_a_model() {
        let mut st = State::default();
        let q = st.questions.entry(MsgId(3)).or_default();
        q.used = vec![id("claude")];
        q.settled = [0].into();
        let (jobs, _) = schedule(&config(), &[question(3, &[10])], &st);
        let arch = jobs_for(&jobs, "architect");
        let slots: Vec<Slot> = arch.iter().map(|j| j.key.slot).collect();
        assert_eq!(slots, [Slot::Propose(1), Slot::Rebel]);
        assert!(arch.iter().all(|j| !j.providers.contains(&id("claude"))));
    }

    #[test]
    fn candidates_wait_for_two_and_the_rebel() {
        let cfg = config();
        let mut st = State::default();
        let one = [question(3, &[10]), candidate(10, 3)];
        let (jobs, _) = schedule(&cfg, &one, &st);
        assert!(
            jobs.iter().all(|j| j.key.claim == MsgId(3)),
            "a sole candidate gets no job"
        );

        let two = [question(3, &[10, 11]), candidate(10, 3), candidate(11, 3)];
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(
            jobs.iter().all(|j| j.key.claim == MsgId(3)),
            "the rebel has not landed"
        );

        let q = st.questions.entry(MsgId(3)).or_default();
        q.rebel_failures = REBEL_TRIES;
        q.settled = [0].into();
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(
            jobs.iter().all(|j| j.key.claim == MsgId(3)),
            "ordinary slot 1 has not settled"
        );

        st.questions.entry(MsgId(3)).or_default().settled = [0, 1].into();
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(10)));
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(11)));
    }

    fn arch_jobs(cfg: &LensConfig, cards: &[Card], st: &State) -> Vec<Job> {
        schedule(cfg, cards, st)
            .0
            .into_iter()
            .filter(|j| j.key.lens == "architect")
            .collect()
    }

    fn slot_job(jobs: &[Job], slot: Slot) -> Job {
        jobs.iter()
            .find(|j| j.key.slot == slot)
            .cloned()
            .expect("job for slot")
    }

    #[test]
    fn an_answered_slot_is_not_asked_again_out_of_order() {
        let cfg = config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let jobs = arch_jobs(&cfg, &q, &st);
        for j in &jobs {
            st.start(j);
        }
        st.answered(&slot_job(&jobs, Slot::Propose(1)), id("local"), 1, 0);
        assert!(
            arch_jobs(&cfg, &q, &st).is_empty(),
            "slot 1 answered; slot 0 and the rebel are still running"
        );
        st.answered(&slot_job(&jobs, Slot::Rebel), id("codex"), 1, 0);
        st.refused(&slot_job(&jobs, Slot::Propose(0)));
        assert!(arch_jobs(&cfg, &q, &st).is_empty(), "every slot settled");
    }

    #[test]
    fn an_abandoned_slot_is_asked_again_and_counts_nothing() {
        let cfg = config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let jobs = arch_jobs(&cfg, &q, &st);
        for j in &jobs {
            st.start(j);
        }
        let rebel = slot_job(&jobs, Slot::Rebel);
        st.abandon(&rebel);
        let seen = &st.questions[&MsgId(3)];
        assert_eq!(seen.rebel_failures, 0);
        assert!(!seen.running.contains_key(&Slot::Rebel));
        assert!(seen.tried.is_empty());
        assert_eq!(arch_jobs(&cfg, &q, &st), [rebel]);
    }

    #[test]
    fn attacks_wait_for_the_second_ordinary_proposer() {
        let cfg = config();
        let mut st = State::default();
        let jobs = arch_jobs(&cfg, &[question(3, &[])], &st);
        st.answered(&slot_job(&jobs, Slot::Propose(0)), id("claude"), 1, 0);
        st.answered(&slot_job(&jobs, Slot::Rebel), id("codex"), 1, 0);
        let two = [question(3, &[10, 11]), candidate(10, 3), candidate(11, 3)];
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(
            jobs.iter().all(|j| j.key.claim == MsgId(3)),
            "ordinary 1 is still out"
        );
        st.answered(
            &slot_job(&arch_jobs(&cfg, &two, &st), Slot::Propose(1)),
            id("local"),
            1,
            0,
        );
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(10)));
    }

    #[test]
    fn an_empty_rebel_answer_is_a_failed_try_and_cannot_strand_the_question() {
        let cfg = config();
        let mut st = State::default();
        let q = [question(3, &[])];
        let jobs = arch_jobs(&cfg, &q, &st);
        st.answered(&slot_job(&jobs, Slot::Propose(0)), id("claude"), 1, 0);
        st.answered(&slot_job(&jobs, Slot::Propose(1)), id("local"), 1, 0);
        st.answered(&slot_job(&jobs, Slot::Rebel), id("codex"), 0, 0);
        let seen = &st.questions[&MsgId(3)];
        assert_eq!(seen.rebel_failures, 1);
        assert!(!seen.used.contains(&id("codex")), "no candidate, no use");

        let retry = slot_job(&arch_jobs(&cfg, &q, &st), Slot::Rebel);
        assert_eq!(retry.providers[0], id("codex"));
        st.answered(&retry, id("codex"), 0, 0);
        let two = [question(3, &[10, 11]), candidate(10, 3), candidate(11, 3)];
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(10)));
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(11)));
    }

    #[test]
    fn a_failed_ordinary_slot_moves_on_then_settles() {
        let cfg = config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let jobs = arch_jobs(&cfg, &q, &st);
        for j in &jobs {
            st.start(j);
        }
        // local fails slot 1; claude (slot 0) and codex (rebel) still run.
        st.refused(&slot_job(&jobs, Slot::Propose(1)));
        assert!(
            arch_jobs(&cfg, &q, &st).is_empty(),
            "every other model is busy"
        );

        // claude proposes, so it is used; the rebel fails on codex.
        st.answered(&slot_job(&jobs, Slot::Propose(0)), id("claude"), 1, 0);
        st.failed(&slot_job(&jobs, Slot::Rebel));
        let retry = slot_job(&arch_jobs(&cfg, &q, &st), Slot::Propose(1));
        assert_eq!(retry.providers, [id("codex")], "an untried, unused model");

        st.start(&retry);
        st.refused(&retry);
        let (jobs, skipped) = schedule(&cfg, &q, &st);
        assert!(!jobs.iter().any(|j| j.key.slot == Slot::Propose(1)));
        let slot1 = skipped
            .iter()
            .find(|s| s.key.slot == Slot::Propose(1))
            .expect("slot 1 exhausted");
        st.unservable(slot1);
        assert!(st.questions[&MsgId(3)].settled.contains(&1));
    }

    #[test]
    fn concurrent_proposals_never_share_a_model() {
        let cfg = config();
        let mut q = question(3, &[]);
        q.class = DataClass::Sensitive;
        let mut st = State::default();
        let (jobs, skipped) = schedule(&cfg, std::slice::from_ref(&q), &st);
        let arch: Vec<&Job> = jobs_for(&jobs, "architect");
        assert_eq!(arch.len(), 1, "only local is cleared; the rest wait");
        assert_eq!(arch[0].providers, [id("local")]);
        assert!(skipped.is_empty(), "waiting is not unservable");
        st.start(arch[0]);
        let (again, skipped) = schedule(&cfg, std::slice::from_ref(&q), &st);
        assert!(jobs_for(&again, "architect").is_empty());
        assert!(skipped.is_empty());

        // Local proposes a candidate: no unused cleared provider is left.
        st.answered(arch[0], id("local"), 1, 0);
        let (again, skipped) = schedule(&cfg, std::slice::from_ref(&q), &st);
        assert!(jobs_for(&again, "architect").is_empty());
        let slots: Vec<Slot> = skipped.iter().map(|s| s.key.slot).collect();
        assert_eq!(slots, [Slot::Propose(1), Slot::Rebel]);
        for s in &skipped {
            st.unservable(s);
        }
        let (again, skipped) = schedule(&cfg, std::slice::from_ref(&q), &st);
        assert!(again.is_empty() && skipped.is_empty(), "terminal");
        let seen = &st.questions[&MsgId(3)];
        assert_eq!(seen.settled, [0, 1].into());
        assert_eq!(seen.rebel_failures, REBEL_TRIES);
    }

    #[test]
    fn unservable_slots_open_attacks_on_two_sole_provider_candidates() {
        let cfg = config();
        let sensitive = |mut c: Card| {
            c.class = DataClass::Sensitive;
            c
        };
        let mut st = State::default();
        let q = [sensitive(question(3, &[]))];
        let first = arch_jobs(&cfg, &q, &st);
        st.start(&first[0]);
        st.answered(&first[0], id("local"), 2, 0);
        let board = [
            sensitive(question(3, &[10, 11])),
            sensitive(candidate(10, 3)),
            sensitive(candidate(11, 3)),
        ];
        let (jobs, skipped) = schedule(&cfg, &board, &st);
        assert!(jobs.iter().all(|j| j.key.claim == MsgId(3)), "gate shut");
        for s in &skipped {
            st.unservable(s);
        }
        let (jobs, _) = schedule(&cfg, &board, &st);
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(10)));
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(11)));
    }

    #[test]
    fn attacks_stay_within_one_pass_of_each_other() {
        let cfg = config();
        let mut st = State::default();
        let q = st.questions.entry(MsgId(3)).or_default();
        q.rebel_landed = true;
        q.settled = [0, 1].into();
        st.attacked(MsgId(3), MsgId(10), 0);
        let two = [question(3, &[10, 11]), candidate(10, 3), candidate(11, 3)];
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(
            !jobs.iter().any(|j| j.key.claim == MsgId(10)),
            "10 is ahead"
        );
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(11)));
        st.attacked(MsgId(3), MsgId(11), 0);
        let (jobs, _) = schedule(&cfg, &two, &st);
        assert!(jobs.iter().any(|j| j.key.claim == MsgId(10)));
    }

    /// STARTER with the default `proposal_slots`: three proposers and a rebel.
    fn four_slot_config() -> LensConfig {
        let text = crate::config::tests::STARTER
            .replace(
                r#""proposers": ["claude", "local"]"#,
                r#""proposers": ["claude", "local", "local-high"]"#,
            )
            .replace(r#", "proposal_slots": 3"#, "");
        LensConfig::parse(&text).expect("config")
    }

    #[test]
    fn four_slots_are_scheduled_by_default() {
        let cfg = four_slot_config();
        let (jobs, _) = schedule(&cfg, &[question(3, &[])], &State::default());
        let slots: Vec<Slot> = jobs_for(&jobs, "architect")
            .iter()
            .map(|j| j.key.slot)
            .collect();
        assert_eq!(
            slots,
            [
                Slot::Propose(0),
                Slot::Propose(1),
                Slot::Propose(2),
                Slot::Rebel
            ]
        );
    }

    #[test]
    fn attacks_wait_for_all_three_ordinary_slots() {
        let cfg = four_slot_config();
        let q = [question(3, &[4, 5]), candidate(4, 3), candidate(5, 3)];
        let mut st = State::default();
        let jobs = arch_jobs(&cfg, &q[..1], &st);
        for j in &jobs {
            st.start(j);
        }
        st.answered(&slot_job(&jobs, Slot::Propose(0)), id("claude"), 1, 0);
        st.answered(&slot_job(&jobs, Slot::Propose(1)), id("local"), 1, 0);
        st.answered(&slot_job(&jobs, Slot::Rebel), id("codex"), 1, 0);
        let reviews = |st: &State| {
            let (jobs, _) = schedule(&cfg, &q, st);
            jobs.iter().filter(|j| j.key.slot == Slot::Review).count()
        };
        assert_eq!(reviews(&st), 0, "slot 2 has not settled");
        st.answered(&slot_job(&jobs, Slot::Propose(2)), id("local-high"), 1, 0);
        assert!(reviews(&st) > 0);
    }

    /// Start every job and return the one in `slot`.
    fn started(cfg: &LensConfig, q: &[Card], st: &mut State, slot: Slot) -> Job {
        let jobs = arch_jobs(cfg, q, st);
        let job = slot_job(&jobs, slot);
        st.start(&job);
        job
    }

    #[test]
    fn an_empty_reply_is_retried_once_on_the_same_provider() {
        let cfg = four_slot_config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let first = started(&cfg, &q, &mut st, Slot::Propose(0));
        st.answered(&first, id("claude"), 0, 0);
        assert!(
            !st.questions[&MsgId(3)].settled.contains(&0),
            "not settled yet"
        );
        let retry = slot_job(&arch_jobs(&cfg, &q, &st), Slot::Propose(0));
        assert_eq!(retry.providers, first.providers, "same provider");
        st.start(&retry);
        st.answered(&retry, id("claude"), 0, 0);
        assert!(
            st.questions[&MsgId(3)].settled.contains(&0),
            "one retry only"
        );
    }

    #[test]
    fn a_failed_reply_is_retried_once_on_the_same_provider_then_moves_on() {
        let cfg = four_slot_config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let first = started(&cfg, &q, &mut st, Slot::Propose(1));
        st.failed(&first);
        let retry = slot_job(&arch_jobs(&cfg, &q, &st), Slot::Propose(1));
        assert_eq!(retry.providers, first.providers);
        st.start(&retry);
        st.failed(&retry);
        let after = arch_jobs(&cfg, &q, &st);
        let next = slot_job(&after, Slot::Propose(1));
        assert_ne!(next.providers, first.providers, "moved to another provider");
    }

    #[test]
    fn a_refused_reply_is_never_retried_on_the_same_provider() {
        let cfg = four_slot_config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let first = started(&cfg, &q, &mut st, Slot::Propose(1));
        st.refused(&first);
        let next = slot_job(&arch_jobs(&cfg, &q, &st), Slot::Propose(1));
        assert_ne!(next.providers, first.providers);
    }

    #[test]
    fn a_landed_proposal_gets_no_retry() {
        let cfg = four_slot_config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let first = started(&cfg, &q, &mut st, Slot::Propose(0));
        st.answered(&first, id("claude"), 1, 0);
        assert!(st.questions[&MsgId(3)].settled.contains(&0));
        assert!(st.questions[&MsgId(3)].retry.is_empty());
    }

    #[test]
    fn a_one_lens_view_takes_the_slot_count_of_the_whole_config() {
        let cfg = config();
        let one = LensConfig {
            lenses: vec![cfg.lens("adversary").expect("adversary").clone()],
            ..cfg.clone()
        };
        let q = [question(3, &[4, 5]), candidate(4, 3), candidate(5, 3)];
        let mut st = State::default();
        let p = st.questions.entry(MsgId(3)).or_default();
        p.settled = [0, 1].into();
        p.rebel_landed = true;
        let reviews = |(jobs, _): (Vec<Job>, Vec<Skipped>)| {
            jobs.iter().filter(|j| j.key.slot == Slot::Review).count()
        };
        assert_eq!(reviews(schedule(&one, &q, &st)), 0, "guesses the default 3");
        let n = ordinary_slots(&cfg);
        assert!(reviews(schedule_with(&one, &q, &st, n)) > 0);
    }

    #[test]
    fn an_unconfirmed_proposal_post_settles_without_a_retry() {
        let cfg = four_slot_config();
        let q = [question(3, &[])];
        let mut st = State::default();
        let first = started(&cfg, &q, &mut st, Slot::Propose(0));
        st.no_retry(&first);
        st.answered(&first, id("claude"), 0, 0);
        assert!(st.questions[&MsgId(3)].settled.contains(&0));
        assert!(st.questions[&MsgId(3)].retry.is_empty());
    }

    #[test]
    fn a_sensitive_claim_without_a_cleared_provider_is_skipped() {
        let mut c = plain(7);
        c.class = DataClass::Sensitive;
        let (jobs, skipped) = schedule(&config(), &[c], &State::default());
        assert!(jobs
            .iter()
            .all(|j| j.providers.iter().all(|p| p.as_str().starts_with("local"))));
        assert!(skipped
            .iter()
            .any(|s| s.key.lens == "research" && s.reason == "no cleared provider"));
    }

    #[test]
    fn closed_claims_get_nothing() {
        let mut c = plain(7);
        c.status = ClaimStatus::Accepted;
        assert!(schedule(&config(), &[c], &State::default()).0.is_empty());
    }
}
