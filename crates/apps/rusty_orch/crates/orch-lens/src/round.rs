//! One runner round: schedule the board's cards, call each job and post
//! what comes back. Pure over four ports the shell supplies: [`Models`],
//! the meter's save, the [`Board`] and the track record's write-ahead.
//!
//! - Jobs run one at a time, in schedule order; the next round sees what
//!   this one posted.
//! - An answer is posted as its lens, then recorded; an attack on a
//!   candidate also counts a pass for the fairness rule. A blind review's
//!   row is saved `pending` before its first post (D92 write-ahead).
//! - A provider's failure (`Failed`, `Exhausted`) is recorded and the round
//!   goes on; the rules decide what to ask next.
//! - The runner's own failures end the round and record nothing, so the
//!   rules ask again once fixed: a task ceiling, a meter that could not be
//!   saved, a board that refused a post, a lens with no prefix. An
//!   experiment stop only drops that job: free providers go on.
//! - A post the board refused for its own content, with nothing landed, is
//!   the provider's failure, not the runner's (lel:596:refused-post-fails-job):
//!   the job fails as a permanent provider error and the round goes on,
//!   until one provider reaches [`REFUSAL_CAP`] in the run ([`Refusals`]):
//!   that refusal ends the round at once, before any later job.
//! - A proposal slot that no cleared provider can serve is settled.
//! - The run [`Policy`] picks which scheduled jobs run, and in what order;
//!   a shadow policy's pick for the same jobs is reported, not run (#596).

use std::collections::BTreeMap;

use orch_core::AgentId;
use orch_dispatch::ClassifiedError;
use rusty_bbp::{Code, Direction, MsgId};

use crate::ask::{asks, Asked, Gap};
use crate::call::{call, Ctx, End, Models};
use crate::card::Card;
use crate::class::DataClass;
use crate::compose::{domain_set, Plan};
use crate::config::{LensConfig, Provider};
use crate::context::{Frame, Line, Parts, Phase, Prefix};
use crate::meter::Stop;
use crate::policy::Policy;
use crate::post::Post;
use crate::record::Review;
use crate::schedule::{ordinary_slots, schedule_with, Job, JobKey, Skipped, Slot, State};
use crate::taint;

/// Where answers go: the shared board.
pub trait Board {
    /// Post `posts` as lens `lens`, with its credential, and return their
    /// message ids in order.
    ///
    /// # Errors
    ///
    /// The failure, with the ids of the posts that landed before it.
    fn post(&mut self, lens: &str, posts: &[Post]) -> Result<Vec<MsgId>, PostError>;
}

/// A post that failed partway: what landed before it stays on the board,
/// so it stays the job's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostError {
    /// The ids the board answered with, in order.
    pub posted: Vec<MsgId>,
    /// The failing post's answer was lost: it may have landed, unknown.
    pub unsure: bool,
    /// BBP's rejection code, when the board answered with one; `None` for
    /// the runner's own refusals and lost or unreadable answers.
    pub code: Option<Code>,
    pub error: String,
}

impl PostError {
    /// A refused post: nothing more landed than `posted`.
    pub fn refused(posted: Vec<MsgId>, error: impl Into<String>) -> Self {
        Self {
            posted,
            unsure: false,
            code: None,
            error: error.into(),
        }
    }

    /// The code of a refusal caused by the post's own content, with nothing
    /// landed and nothing unsure; `None` for anything that should halt.
    fn content(&self) -> Option<Code> {
        let code = self.code?;
        (self.posted.is_empty() && !self.unsure && is_content(code)).then_some(code)
    }
}

/// Refusals one provider may cause in a run before the shell halts it
/// (lel:596:refused-post-details). Frozen with the D307 weights for Phase B.
pub const REFUSAL_CAP: u32 = 3;

/// Content refusals per provider over a whole run: the shell keeps one for
/// the run and passes it to every round, so the cap holds mid-round
/// (lel:596:refused-post-details). In memory only: a resumed run starts
/// from zero.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refusals(BTreeMap<AgentId, u32>);

impl Refusals {
    /// Count one refusal by `provider`: the halt once it reaches
    /// [`REFUSAL_CAP`].
    fn count(&mut self, r: &Refusal) -> Option<Halt> {
        let n = self.0.entry(r.provider).or_default();
        *n += 1;
        (*n >= REFUSAL_CAP).then(|| Halt::Refused {
            provider: r.provider,
            refusals: *n,
            last: r.error.clone(),
        })
    }
}

/// A rejection caused by what the model wrote, not by the board, the
/// runner's credential or the task's state (lel:596:refused-post-details).
fn is_content(code: Code) -> bool {
    matches!(
        code,
        Code::BadClaim
            | Code::RefUnresolved
            | Code::WrongKind
            | Code::RefsRequired
            | Code::EvidenceRequired
            | Code::EvidenceUnbound
            | Code::NotPassed
            | Code::TestsUnendorsed
            | Code::BodyTooLong
            | Code::UnknownKind
            | Code::BadReplyTo
            | Code::BadRecipient
            | Code::DepClosed
    )
}

/// One lens's composed prefixes (#723): its frame, and a plan per claim
/// domain set ([`domain_set`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composing {
    pub frame: Frame,
    pub plans: BTreeMap<Vec<String>, Plan>,
}

/// What the shell read for this round.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub cards: &'a [Card],
    /// Settled and related claims, newest first.
    pub lines: &'a [Line],
    /// Each lens's prefix ([`crate::context::prefix`]), by lens id.
    pub prefixes: &'a BTreeMap<String, String>,
    /// #723 composed prefixes, by lens id: a job whose claim's domain set
    /// has a plan uses it, fitted to each provider, instead of its flat
    /// prefix. Empty when composition is off.
    pub composed: &'a BTreeMap<String, Composing>,
    /// Each lens's track-record line, by lens id; a lens without one gets
    /// none.
    pub records: &'a BTreeMap<String, String>,
    /// The task's past asks, from its question records (lel:596:ask-slot).
    pub asked: &'a [Asked],
    /// Every lens, for the ask rotation: a round may run on one lens's
    /// config, but the rotation is across all of them.
    pub whole: &'a LensConfig,
}

/// One ask that made a call (lel:596:question-record): the shell saves it
/// as a question record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskEnd {
    pub key: JobKey,
    pub epoch: u32,
    pub gap: Gap,
    /// The provider the call ended on.
    pub provider: AgentId,
    /// It answered; otherwise it failed.
    pub answered: bool,
    /// The posts that landed.
    pub posts: Vec<MsgId>,
}

/// The policy a round runs, and one it only reports (#596 Phase A).
pub struct Policies<'a> {
    pub run: &'a mut dyn Policy,
    pub shadow: Option<&'a mut dyn Policy>,
}

/// Why a round ended early. Nothing is recorded for the job it ended on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    /// A task ceiling: the task pauses.
    Task(Stop),
    /// The meter or a write-ahead row could not be saved; the shell should
    /// stop.
    Unsaved(String),
    /// The board refused a post.
    Board(String),
    /// The shell gave no prefix for this lens.
    NoPrefix(String),
    /// One provider's posts were refused for their content
    /// [`REFUSAL_CAP`] times in a run; `last` is the latest refusal.
    Refused {
        provider: AgentId,
        refusals: u32,
        last: String,
    },
}

/// What a round did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Each job called, and how its call ended.
    pub ran: Vec<(JobKey, End)>,
    /// Jobs the rules allow but no provider can take.
    pub skipped: Vec<Skipped>,
    /// Blind review jobs that ended, for the track record (#599).
    pub reviews: Vec<Review>,
    /// Each post that landed, with the class of the context its lens was
    /// shown (#598 taint): the shell raises its taint table by these.
    pub taints: Vec<(MsgId, DataClass)>,
    /// Composed sections left out to fit a provider's window (#723).
    pub trimmed: Vec<(JobKey, AgentId, Vec<String>)>,
    /// The jobs the shadow policy would have run, in its order (#596).
    pub shadow: Option<Vec<JobKey>>,
    /// Asks that made a call, in order (lel:596:ask-slot).
    pub asks: Vec<AskEnd>,
    /// Posts the board refused for their content: the job failed and the
    /// round went on, unless it was the provider's [`REFUSAL_CAP`]th.
    pub refused: Vec<Refusal>,
    pub halt: Option<Halt>,
}

/// A post the board refused for its content (see [`Report::refused`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub key: JobKey,
    pub provider: AgentId,
    pub code: Code,
    pub error: String,
}

/// Saves a blind review's row before its first post; see [`Review::pending`].
pub type Ahead<'a> = &'a mut dyn FnMut(&Review) -> Result<(), String>;

/// Run one round over `view`, updating `state` and the meter in `ctx`.
/// `policies.run` picks which scheduled jobs run; `policies.shadow`'s pick
/// is only reported. `refusals` is the run's count of content refusals.
// Each argument is a distinct port or input; bundling them would only
// rename the list.
#[allow(clippy::too_many_arguments)]
pub fn round(
    config: &LensConfig,
    view: &View<'_>,
    policies: Policies<'_>,
    state: &mut State,
    ctx: Ctx<'_>,
    models: &mut dyn Models,
    board: &mut dyn Board,
    ahead: Ahead<'_>,
    refusals: &mut Refusals,
) -> Report {
    let Ctx {
        task,
        providers,
        meter,
        save,
    } = ctx;
    state.open_fresh_round(config, view.cards);
    let (jobs, skipped) = schedule_with(config, view.cards, state, ordinary_slots(view.whole));
    for s in &skipped {
        state.unservable(s);
    }
    let asking = policies.run.asks() || policies.shadow.as_ref().is_some_and(|p| p.asks());
    let mut offered_asks: Vec<Job> = Vec::new();
    if asking {
        offered_asks = asks(view.whole, view.cards, state, view.asked)
            .into_iter()
            .filter(|j| config.lens(&j.key.lens).is_some())
            .collect();
    }
    let offer = |p: &dyn Policy| -> Vec<Job> {
        let extra = if p.asks() {
            offered_asks.as_slice()
        } else {
            &[]
        };
        jobs.iter().chain(extra).cloned().collect()
    };
    let shadow = policies.shadow.map(|p| {
        let offered = offer(&*p);
        keys(only_scheduled(
            &offered,
            p.pick(view.cards, state, offered.clone()),
        ))
    });
    let offered = offer(&*policies.run);
    let jobs = only_scheduled(
        &offered,
        policies.run.pick(view.cards, state, offered.clone()),
    );
    let by_id: BTreeMap<MsgId, &Card> = view.cards.iter().map(|c| (c.id, c)).collect();
    let mut out = Report {
        ran: Vec::new(),
        skipped,
        reviews: Vec::new(),
        taints: Vec::new(),
        trimmed: Vec::new(),
        shadow,
        asks: Vec::new(),
        refused: Vec::new(),
        halt: None,
    };
    for job in &jobs {
        let Some(card) = by_id.get(&job.key.claim) else {
            continue;
        };
        let Some(prefix) = prefix_for(view, &job.key.lens, card) else {
            out.halt = Some(Halt::NoPrefix(job.key.lens.clone()));
            return out;
        };
        let lens = rusty_bbp::PrincipalId(job.key.lens.clone());
        let parts = Parts {
            prefix,
            card,
            lens: &lens,
            phase: job.phase,
            lines: view.lines,
            record: view.records.get(&job.key.lens).map(String::as_str),
            suffix: job.suffix,
        };
        state.start(job);
        let ctx = Ctx {
            task,
            providers,
            meter: &mut *meter,
            save: &mut *save,
        };
        let called = call(job, &parts, ctx, models);
        out.trimmed.extend(
            called
                .trimmed
                .iter()
                .map(|(id, d)| (job.key.clone(), *id, d.clone())),
        );
        let settled = settle(job, card, &called.end, state, board, &mut *ahead);
        let class = seen(&parts, &called.end, providers);
        if !settled.abandoned {
            let refused = settled.refused.is_some();
            out.asks
                .extend(ask_end(job, &called.end, &settled.landed, refused));
        }
        let Settled {
            row,
            halt: halted,
            landed,
            refused,
            ..
        } = settled;
        let refusal = refused.map(|(provider, code, error)| Refusal {
            key: job.key.clone(),
            provider,
            code,
            error,
        });
        let capped = refusal.as_ref().and_then(|r| refusals.count(r));
        out.refused.extend(refusal);
        out.taints.extend(landed.into_iter().map(|id| (id, class)));
        out.reviews.extend(row);
        let halt = halted
            .or_else(|| called.unsaved.clone().map(Halt::Unsaved))
            .or(capped);
        out.ran.push((job.key.clone(), called.end));
        if halt.is_some() {
            out.halt = halt;
            return out;
        }
    }
    out
}

/// The scheduler's own job for each picked key, in the policy's order and
/// each once. Only the key of a pick is read, so a policy cannot make a
/// job the rules did not, nor change one they did (its phase, providers,
/// tools, allowed posts or suffix).
fn only_scheduled(scheduled: &[Job], picked: Vec<Job>) -> Vec<Job> {
    let mut by_key: BTreeMap<&JobKey, &Job> = scheduled.iter().map(|j| (&j.key, j)).collect();
    picked
        .iter()
        .filter_map(|p| by_key.remove(&p.key))
        .cloned()
        .collect()
}

/// The record of a kept ask job that made a call: answered, or failed.
/// The caller skips an abandoned job (a refused post with nothing landed,
/// or a write-ahead that failed), so it is asked again; a post whose
/// answer was lost is kept and recorded, so it is never asked twice. An
/// answer refused for its content counts as failed.
fn ask_end(job: &Job, end: &End, landed: &[MsgId], refused: bool) -> Option<AskEnd> {
    let Slot::Ask(gap) = job.key.slot else {
        return None;
    };
    let (provider, answered) = match end {
        End::Answered { provider, .. } => (*provider, !refused),
        End::Failed { provider, .. } => (*provider, false),
        _ => return None,
    };
    Some(AskEnd {
        key: job.key.clone(),
        epoch: job.epoch,
        gap,
        provider,
        answered,
        posts: landed.to_vec(),
    })
}

fn keys(jobs: Vec<Job>) -> Vec<JobKey> {
    jobs.into_iter().map(|j| j.key).collect()
}

/// The prefix a job on `card` uses: composed for its domains, else flat.
fn prefix_for<'v>(view: &View<'v>, lens: &str, card: &Card) -> Option<Prefix<'v>> {
    let composed = view.composed.get(lens).and_then(|c| {
        let plan = c.plans.get(&domain_set(&card.domains))?;
        Some(Prefix::Composed {
            frame: &c.frame,
            plan,
        })
    });
    composed.or_else(|| view.prefixes.get(lens).map(|p| Prefix::Flat(p)))
}

/// The highest class the answering provider could have been shown: the
/// taint of everything it posted. A provider not in the config (never the
/// case for an answer) is taken as cleared for everything, so the taint
/// may overstate, never understate.
fn seen(parts: &Parts<'_>, end: &End, providers: &BTreeMap<AgentId, Provider>) -> DataClass {
    let clearance = match end {
        End::Answered { provider, .. } => providers.get(provider).map(|p| p.max_class),
        _ => None,
    };
    taint::of_context(parts, clearance.unwrap_or(DataClass::Sensitive))
}

/// The track-record row of a blind review job that ended with `items`
/// posted; `None` for any other job.
fn review(job: &Job, items: Vec<MsgId>) -> Option<Review> {
    let blind = match job.key.slot {
        Slot::Review => job.phase == Phase::Blind,
        Slot::LookHarder => true,
        Slot::Propose(_) | Slot::Rebel | Slot::Revise(_) | Slot::Ask(_) => false,
    };
    blind.then(|| Review {
        lens: job.key.lens.clone(),
        claim: job.key.claim,
        epoch: job.epoch,
        look_harder: job.key.slot == Slot::LookHarder,
        items,
        unsure: false,
        pending: false,
    })
}

/// Post and record one job's end: a blind review's track-record row, if
/// any, and a halt that ends the round. The row holds what the job posted,
/// or nothing for a reply the protocol refused, so refusing is not free. A
/// post that failed partway halts (see [`partial`]); so does a write-ahead
/// that could not be saved, before anything is posted.
fn settle(
    job: &Job,
    card: &Card,
    end: &End,
    state: &mut State,
    board: &mut dyn Board,
    ahead: Ahead<'_>,
) -> Settled {
    match end {
        End::Answered { provider, posts } => {
            if let Err(e) = write_ahead(job, ahead) {
                state.abandon(job);
                return Settled::abandoned(Some(Halt::Unsaved(e)));
            }
            let posts = &cite(job, posts);
            let ids = match post(board, &job.key.lens, posts) {
                Ok(ids) => ids,
                Err(e) => return partial(job, card, *provider, posts, e, state),
            };
            state.answered(job, *provider, posts.len(), counters(posts));
            if let (Slot::Review | Slot::LookHarder | Slot::Ask(_), Some(q)) =
                (job.key.slot, card.answers)
            {
                state.attacked(q, card.id, card.epoch);
            }
            Settled::kept(review(job, ids.clone()), None, ids)
        }
        End::Failed { error, .. } => {
            state.failed(job);
            if !matches!(error, ClassifiedError::Permanent(_)) {
                return Settled::kept(None, None, Vec::new());
            }
            if let Err(e) = write_ahead(job, ahead) {
                return Settled::kept(None, Some(Halt::Unsaved(e)), Vec::new());
            }
            Settled::kept(review(job, Vec::new()), None, Vec::new())
        }
        End::Exhausted => {
            state.failed(job);
            Settled::kept(None, None, Vec::new())
        }
        End::Stopped(Stop::Experiment) => {
            state.abandon(job);
            Settled::abandoned(None)
        }
        End::Stopped(stop) => {
            state.abandon(job);
            Settled::abandoned(Some(Halt::Task(*stop)))
        }
        End::Unsaved(e) => {
            state.abandon(job);
            Settled::abandoned(Some(Halt::Unsaved(e.clone())))
        }
    }
}

/// A post that failed partway. Refused for its own content, nothing
/// landed: the provider's failure, as a permanent one (see
/// [`Settled::refused`]). Otherwise nothing on the board: the job is
/// abandoned and asked again. Something landed, or may have (a lost answer): the job
/// is answered with what landed and never asked again, since a retry would
/// post fresh evidence beside it. Its row keeps the landed posts and
/// whether one is unknown.
fn partial(
    job: &Job,
    card: &Card,
    provider: AgentId,
    posts: &[Post],
    e: PostError,
    state: &mut State,
) -> Settled {
    if let Some(code) = e.content() {
        return Settled::refused(job, state, (provider, code, e.error));
    }
    let halt = Some(Halt::Board(e.error));
    if e.posted.is_empty() && !e.unsure {
        state.abandon(job);
        return Settled::abandoned(halt);
    }
    let landed = &posts[..e.posted.len().min(posts.len())];
    if landed.is_empty() {
        state.no_retry(job);
    }
    state.answered(job, provider, landed.len(), counters(landed));
    if let (Slot::Review | Slot::LookHarder | Slot::Ask(_), Some(q)) = (job.key.slot, card.answers)
    {
        state.attacked(q, card.id, card.epoch);
    }
    let landed = e.posted;
    let row = review(job, landed.clone()).map(|r| Review {
        unsure: e.unsure,
        ..r
    });
    Settled::kept(row, halt, landed)
}

/// How a job's end settled: its track-record row, a halt, the ids that
/// landed, and whether the job was abandoned (asked again, nothing kept).
/// A post whose answer was lost is kept, not abandoned: it may have landed.
struct Settled {
    row: Option<Review>,
    halt: Option<Halt>,
    landed: Vec<MsgId>,
    abandoned: bool,
    /// Refused for its content: the provider, the code and the error.
    refused: Option<(AgentId, Code, String)>,
}

impl Settled {
    fn kept(row: Option<Review>, halt: Option<Halt>, landed: Vec<MsgId>) -> Self {
        Self {
            row,
            halt,
            landed,
            abandoned: false,
            refused: None,
        }
    }

    /// A post refused for its content, nothing landed: settled like a
    /// permanent provider failure. The job is failed, not abandoned, so the
    /// same provider is not asked to repeat it; a blind review keeps its
    /// row with no items, replacing its write-ahead.
    fn refused(job: &Job, state: &mut State, refusal: (AgentId, Code, String)) -> Self {
        state.refused(job);
        Self {
            row: review(job, Vec::new()),
            halt: None,
            landed: Vec::new(),
            abandoned: false,
            refused: Some(refusal),
        }
    }

    fn abandoned(halt: Option<Halt>) -> Self {
        Self {
            row: None,
            halt,
            landed: Vec::new(),
            abandoned: true,
            refused: None,
        }
    }
}

/// Save a blind review's row `pending` before anything else of the
/// attempt: its posts, or the empty row of a reply with none or one the
/// protocol refused. A crash or a failed save after it leaves the job
/// unscored, never scored on part of its items. Every row a round saves
/// follows its own write-ahead, so a save that clears `pending` always
/// completes the same attempt, and a write-ahead over a row still pending
/// is always a retry of one interrupted (D92 write-ahead).
fn write_ahead(job: &Job, ahead: Ahead<'_>) -> Result<(), String> {
    let Some(row) = review(job, Vec::new()) else {
        return Ok(());
    };
    ahead(&Review {
        pending: true,
        ..row
    })
    .map_err(|e| format!("track record not saved: {e}"))
}

/// An empty answer posts nothing.
/// `posts` with the job's `cite` added to the `refs` of each claim: a
/// revision always cites the critics' fix notes it was shown (#1849).
fn cite(job: &Job, posts: &[Post]) -> Vec<Post> {
    posts
        .iter()
        .cloned()
        .map(|p| match p {
            Post::Claim { body, mut refs } if !job.cite.is_empty() => {
                for m in &job.cite {
                    let r = rusty_bbp::Ref::Msg(*m);
                    if !refs.contains(&r) {
                        refs.push(r);
                    }
                }
                Post::Claim { body, refs }
            }
            other => other,
        })
        .collect()
}

fn post(board: &mut dyn Board, lens: &str, posts: &[Post]) -> Result<Vec<MsgId>, PostError> {
    if posts.is_empty() {
        return Ok(Vec::new());
    }
    board.post(lens, posts)
}

fn counters(posts: &[Post]) -> usize {
    posts
        .iter()
        .filter(
            |p| matches!(p, Post::Evidence { body, .. } if body.direction == Direction::Counter),
        )
        .count()
}

#[cfg(test)]
mod tests {
    use crate::schedule::schedule;
    use std::collections::BTreeSet;

    use orch_core::AgentId;
    use orch_dispatch::{AgentError, ClassifiedError};
    use rusty_bbp::{EvidenceBody, EvidenceKind};

    use super::*;
    use crate::card::fixtures::card;
    use crate::config::tests::STARTER;
    use crate::config::Tools;
    use crate::meter::{Ceilings, Meter};
    use crate::policy::{EventDriven, ValueDriven};
    use crate::port::{Answer, Model, Question, Reply, Usage};

    const USD: u64 = 1_000_000;
    const LENSES: [&str; 4] = ["adversary", "architect", "operator", "research"];

    /// STARTER, with adversary answering the `no_execution` gap.
    fn config() -> LensConfig {
        let text = STARTER.replace(
            r#""id": "adversary","#,
            r#""id": "adversary", "gaps": ["no_execution"],"#,
        );
        LensConfig::parse(&text).expect("config")
    }

    fn plain(n: u64) -> Card {
        let mut c = card(vec![]);
        c.id = MsgId(n);
        c.answers = None;
        c
    }

    fn counter(claim: u64) -> Post {
        Post::Evidence {
            body: EvidenceBody {
                claim: MsgId(claim),
                direction: Direction::Counter,
                kind: EvidenceKind::Cited,
                strength: 2,
                note: "fails on empty files".to_owned(),
            },
            evidence: Vec::new(),
        }
    }

    /// Every provider gives the same reply; records who was asked how.
    struct Echo {
        reply: Result<Vec<Post>, ClassifiedError>,
        asked: Vec<(AgentId, Tools, Question)>,
        current: Option<(AgentId, Tools)>,
    }

    impl Echo {
        fn new(reply: Result<Vec<Post>, ClassifiedError>) -> Self {
            Self {
                reply,
                asked: Vec::new(),
                current: None,
            }
        }
    }

    impl Model for Echo {
        fn ask(&mut self, q: &Question) -> Result<Answer, ClassifiedError> {
            if let Some((id, tools)) = self.current {
                self.asked.push((id, tools, q.clone()));
            }
            self.reply.clone().map(|posts| Answer {
                reply: Reply::Posts(posts),
                usage: Usage {
                    input_tokens: 100,
                    output_tokens: 10,
                    cached_input_tokens: 0,
                },
            })
        }
    }

    impl Models for Echo {
        fn get(&mut self, id: AgentId, tools: Tools) -> Option<&mut dyn Model> {
            self.current = Some((id, tools));
            Some(self)
        }
    }

    #[derive(Default)]
    struct Posted {
        posts: Vec<(String, Vec<Post>)>,
        refuse: bool,
        /// Refuse after this many posts have landed in one call.
        refuse_after: Option<usize>,
        /// The write-ahead save fails.
        ahead_fails: bool,
        /// The first post's answer is lost: it may have landed.
        lost: bool,
        /// Refuse every post with this BBP code, nothing landed.
        code: Option<Code>,
        /// The run's refusals before this round.
        refusals: Refusals,
    }

    impl Board for Posted {
        fn post(&mut self, lens: &str, posts: &[Post]) -> Result<Vec<MsgId>, PostError> {
            if self.refuse {
                return Err(PostError::refused(Vec::new(), "board is read-only"));
            }
            if self.lost {
                return Err(PostError {
                    posted: Vec::new(),
                    unsure: true,
                    code: None,
                    error: "reply lost".to_owned(),
                });
            }
            if let Some(code) = self.code {
                return Err(PostError {
                    posted: Vec::new(),
                    unsure: false,
                    code: Some(code),
                    error: format!("post: {code:?}: msg:0"),
                });
            }
            if let Some(n) = self.refuse_after.filter(|n| *n < posts.len()) {
                let first = 100 + self.posts.iter().map(|(_, p)| p.len() as u64).sum::<u64>();
                self.posts.push((lens.to_owned(), posts[..n].to_vec()));
                return Err(PostError::refused(
                    (first..first + n as u64).map(MsgId).collect(),
                    "rejected",
                ));
            }
            let first = 100 + self.posts.iter().map(|(_, p)| p.len() as u64).sum::<u64>();
            self.posts.push((lens.to_owned(), posts.to_vec()));
            Ok((first..first + posts.len() as u64).map(MsgId).collect())
        }
    }

    fn prefixes() -> BTreeMap<String, String> {
        LENSES
            .iter()
            .map(|l| ((*l).to_owned(), format!("# Your lens\n{l}\n")))
            .collect()
    }

    struct Out {
        report: Report,
        state: State,
        meter: Meter,
        echo: Echo,
        board: Posted,
        /// The write-ahead rows saved, in order.
        ahead: Vec<Review>,
    }

    fn go(cards: &[Card], state: State, task_calls: u32, echo: Echo, board: Posted) -> Out {
        go_with(
            cards,
            state,
            task_calls,
            echo,
            board,
            &prefixes(),
            &BTreeMap::new(),
        )
    }

    fn go_with(
        cards: &[Card],
        state: State,
        task_calls: u32,
        echo: Echo,
        board: Posted,
        prefixes: &BTreeMap<String, String>,
        composed: &BTreeMap<String, Composing>,
    ) -> Out {
        let setup = (state, task_calls, echo, board);
        let policies = Policies {
            run: &mut EventDriven,
            shadow: None,
        };
        go_policies(cards, setup, prefixes, composed, policies)
    }

    fn go_policies(
        cards: &[Card],
        (mut state, task_calls, mut echo, mut board): (State, u32, Echo, Posted),
        prefixes: &BTreeMap<String, String>,
        composed: &BTreeMap<String, Composing>,
        policies: Policies<'_>,
    ) -> Out {
        let cfg = config();
        let ceilings = Ceilings {
            experiment: 200 * USD,
            task: 25 * USD,
            task_calls,
        };
        let mut meter = Meter::new(ceilings, 0);
        let records = BTreeMap::new();
        let view = View {
            cards,
            lines: &[],
            prefixes,
            composed,
            records: &records,
            asked: &[],
            whole: &cfg,
        };
        let ctx = Ctx {
            task: "task-1",
            providers: &cfg.providers,
            meter: &mut meter,
            save: &mut |_| Ok(()),
        };
        let fails = board.ahead_fails;
        let mut board_refusals = std::mem::take(&mut board.refusals);
        let mut ahead = Vec::new();
        let mut save_ahead = |r: &Review| {
            if fails {
                return Err("disk full".to_owned());
            }
            ahead.push(r.clone());
            Ok(())
        };
        let report = round(
            &cfg,
            &view,
            policies,
            &mut state,
            ctx,
            &mut echo,
            &mut board,
            &mut save_ahead,
            &mut board_refusals,
        );
        Out {
            report,
            state,
            meter,
            echo,
            board,
            ahead,
        }
    }

    fn lenses_of<'a>(it: impl Iterator<Item = &'a str>) -> BTreeSet<&'a str> {
        it.collect()
    }

    #[test]
    fn each_landed_post_is_tainted_by_what_its_provider_could_see() {
        let cfg = config();
        let mut meter = Meter::new(cfg.ceilings, 0);
        let lines = [Line {
            text: "real rows were read".to_owned(),
            class: DataClass::Sensitive,
        }];
        let records = BTreeMap::new();
        let prefixes = prefixes();
        let view = View {
            cards: &[plain(7)],
            lines: &lines,
            prefixes: &prefixes,
            composed: &BTreeMap::new(),
            records: &records,
            asked: &[],
            whole: &cfg,
        };
        let ctx = Ctx {
            task: "task-1",
            providers: &cfg.providers,
            meter: &mut meter,
            save: &mut |_| Ok(()),
        };
        let mut board = Posted::default();
        let report = round(
            &cfg,
            &view,
            Policies {
                run: &mut EventDriven,
                shadow: None,
            },
            &mut State::default(),
            ctx,
            &mut Echo::new(Ok(vec![counter(7)])),
            &mut board,
            &mut |_| Ok(()),
            &mut Refusals::default(),
        );
        assert_eq!(report.halt, None);
        // Posts land as 100, 101, ... in the board's order; operator's first
        // provider is `local` (cleared for sensitive), the others are cloud.
        let by_lens: BTreeMap<&str, DataClass> = board
            .posts
            .iter()
            .zip(&report.taints)
            .map(|((lens, _), (_, class))| (lens.as_str(), *class))
            .collect();
        assert_eq!(by_lens["operator"], DataClass::Sensitive);
        assert_eq!(by_lens["adversary"], DataClass::Internal);
        assert_eq!(by_lens["research"], DataClass::Internal);
        let ids: Vec<u64> = report.taints.iter().map(|(m, _)| m.0).collect();
        assert_eq!(ids, [100, 101, 102]);
    }

    #[test]
    fn a_post_that_landed_before_a_refusal_is_tainted_too() {
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7), counter(7)])),
            Posted {
                refuse_after: Some(1),
                ..Posted::default()
            },
        );
        assert!(matches!(out.report.halt, Some(Halt::Board(_))));
        assert_eq!(out.report.taints, [(MsgId(100), DataClass::Internal)]);
    }

    #[test]
    fn answers_are_posted_as_their_lens_and_recorded() {
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            Posted::default(),
        );
        assert_eq!(out.report.halt, None);
        let reviewers = ["adversary", "operator", "research"];
        assert_eq!(
            lenses_of(out.board.posts.iter().map(|(l, _)| l.as_str())),
            reviewers.into()
        );
        assert!(out.board.posts.iter().all(|(_, p)| p == &[counter(7)]));
        for lens in reviewers {
            let p = &out.state.progress[&(lens.to_owned(), MsgId(7))];
            assert!(p.blind.is_some_and(|b| b.found_counter && b.posted == 1));
        }
        assert!(out.state.in_flight.is_empty());
        assert_eq!(out.meter.snapshot().tasks, [("task-1".to_owned(), 0, 3)]);
    }

    #[test]
    fn blind_reviews_are_kept_for_the_track_record() {
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            Posted::default(),
        );
        let mut rows = out.report.reviews.clone();
        rows.sort_by(|a, b| a.lens.cmp(&b.lens));
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.claim == MsgId(7) && !r.look_harder));
        let mut items: Vec<MsgId> = rows.iter().flat_map(|r| r.items.clone()).collect();
        items.sort();
        assert_eq!(items, [MsgId(100), MsgId(101), MsgId(102)], "one post each");

        // A reply the protocol refused is kept with nothing posted; a
        // provider that couldn't answer is not kept.
        let refused = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Err(ClassifiedError::Permanent(AgentError("bad".into())))),
            Posted::default(),
        );
        assert_eq!(refused.report.reviews.len(), 3);
        assert!(refused.report.reviews.iter().all(|r| r.items.is_empty()));
        let down = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Err(ClassifiedError::Transient(AgentError("busy".into())))),
            Posted::default(),
        );
        assert!(down.report.reviews.is_empty());
    }

    #[test]
    fn each_blind_review_is_saved_pending_before_it_posts() {
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            Posted::default(),
        );
        assert_eq!(out.ahead.len(), 3, "one write-ahead per blind review");
        assert!(out.ahead.iter().all(|r| r.pending && r.items.is_empty()));
        assert!(
            out.report.reviews.iter().all(|r| !r.pending),
            "the save after the posts clears it"
        );
    }

    /// An empty answer and a refused reply also save a row, so they write
    /// ahead too: a row that clears `pending` always ends its own attempt.
    #[test]
    fn rows_with_nothing_posted_are_written_ahead_too() {
        for reply in [
            Ok(vec![]),
            Err(ClassifiedError::Permanent(AgentError("bad".into()))),
        ] {
            let out = go(
                &[plain(7)],
                State::default(),
                400,
                Echo::new(reply),
                Posted::default(),
            );
            assert_eq!(out.report.reviews.len(), 3);
            assert_eq!(out.ahead.len(), 3, "one write-ahead per row");
            assert!(out.ahead.iter().all(|r| r.pending));
        }
        let down = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Err(ClassifiedError::Transient(AgentError("busy".into())))),
            Posted::default(),
        );
        assert!(down.ahead.is_empty(), "no row, no write-ahead");
    }

    #[test]
    fn a_failed_write_ahead_posts_nothing_and_halts() {
        let board = Posted {
            ahead_fails: true,
            ..Posted::default()
        };
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            board,
        );
        assert!(out.board.posts.is_empty(), "nothing posted without a row");
        assert!(out.report.reviews.is_empty());
        assert!(matches!(
            out.report.halt,
            Some(Halt::Unsaved(ref e)) if e.contains("track record not saved")
        ));
    }

    #[test]
    fn a_post_that_fails_partway_keeps_its_landed_items_and_halts() {
        let board = Posted {
            refuse_after: Some(1),
            ..Posted::default()
        };
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7), counter(7)])),
            board,
        );
        assert!(
            matches!(&out.report.halt, Some(Halt::Board(e)) if e == "rejected"),
            "{:?}",
            out.report.halt
        );
        assert_eq!(
            out.report.reviews.len(),
            1,
            "the round stops at the first job"
        );
        assert_eq!(out.report.reviews[0].items, [MsgId(100)]);
        // The job's first post is on the board: it is answered, not asked
        // again, so a later round can't post fresh evidence beside it.
        let lens = out.report.reviews[0].lens.clone();
        let again = go(
            &[plain(7)],
            out.state,
            400,
            Echo::new(Ok(vec![counter(7)])),
            Posted::default(),
        );
        assert!(
            again.report.ran.iter().all(|(k, _)| k.lens != lens),
            "{:?}",
            again.report.ran
        );
        assert_eq!(again.report.ran.len(), 2, "the other lenses still run");
    }

    #[test]
    fn each_call_gets_its_lens_prefix_and_tools() {
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![])),
            Posted::default(),
        );
        assert!(out.board.posts.is_empty(), "an empty answer posts nothing");
        for (_, tools, q) in &out.echo.asked {
            let lens = LENSES
                .iter()
                .find(|l| q.prefix.contains(&format!("\n{l}\n")))
                .expect("a lens prefix");
            let want = if *lens == "research" {
                Tools::ReadOnly
            } else {
                Tools::None
            };
            assert_eq!(*tools, want, "{lens}");
        }
        assert_eq!(out.echo.asked.len(), 3);
    }

    #[test]
    fn a_provider_failure_is_recorded_and_the_round_goes_on() {
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Err(ClassifiedError::Permanent(AgentError("bad".into())))),
            Posted::default(),
        );
        assert_eq!(out.report.halt, None);
        assert_eq!(out.report.ran.len(), 3);
        assert!(out
            .report
            .ran
            .iter()
            .all(|(_, e)| matches!(e, End::Failed { .. })));
        assert!(out.state.in_flight.is_empty());
        assert!(out.state.progress.is_empty(), "no blind pass recorded");
    }

    #[test]
    fn a_board_refusal_ends_the_round_and_records_nothing() {
        let board = Posted {
            refuse: true,
            ..Posted::default()
        };
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            board,
        );
        assert_eq!(
            out.report.halt,
            Some(Halt::Board("board is read-only".to_owned()))
        );
        assert_eq!(out.report.ran.len(), 1);
        assert!(out.state.in_flight.is_empty());
        assert!(out.state.progress.is_empty());
    }

    #[test]
    fn a_task_ceiling_ends_the_round() {
        let out = go(
            &[plain(7)],
            State::default(),
            1,
            Echo::new(Ok(vec![counter(7)])),
            Posted::default(),
        );
        assert_eq!(out.report.halt, Some(Halt::Task(Stop::TaskCalls)));
        assert_eq!(out.report.ran.len(), 2);
        assert_eq!(out.board.posts.len(), 1);
        assert!(out.state.in_flight.is_empty());
        assert_eq!(out.state.progress.len(), 1, "only the answered job");
    }

    #[test]
    fn a_composed_prefix_replaces_the_flat_one_for_its_domains() {
        let mut rust = plain(7);
        rust.domains = vec!["rust".to_owned(), "cli".to_owned()];
        let mut term = plain(8);
        term.domains = vec!["terminal".to_owned()];
        let (sel, _) = crate::compose::select(
            &BTreeMap::from([(
                "rust".to_owned(),
                crate::compose::Packs {
                    knowledge: vec!["k/rust.md".to_owned()],
                    standards: vec![],
                },
            )]),
            &["rust".to_owned()],
        );
        let texts = BTreeMap::from([(
            "k/rust.md".to_owned(),
            crate::compose::Text::Loaded("RUST PACK".to_owned()),
        )]);
        let composed: BTreeMap<String, Composing> = LENSES
            .iter()
            .map(|l| {
                let domains = ["rust".to_owned(), "cli".to_owned(), "rust".to_owned()];
                let plan = Plan::new(l, None, &sel, &texts, crate::compose::Limits::default())
                    .expect("plans");
                let composing = Composing {
                    frame: Frame::new("intent", "rules"),
                    plans: BTreeMap::from([(domain_set(&domains), plan)]),
                };
                ((*l).to_owned(), composing)
            })
            .collect();
        let out = go_with(
            &[rust, term],
            State::default(),
            400,
            Echo::new(Ok(vec![])),
            Posted::default(),
            &prefixes(),
            &composed,
        );
        let asked = |claim: &str| {
            out.echo
                .asked
                .iter()
                .filter(|(_, _, q)| q.body.contains(claim))
                .map(|(_, _, q)| q.prefix.contains("RUST PACK"))
                .collect::<Vec<_>>()
        };
        assert_eq!(out.echo.asked.len(), 6);
        assert_eq!(asked("domains: rust").len(), 3);
        assert_eq!(asked("domains: terminal").len(), 3);
        assert!(
            asked("domains: rust").iter().all(|r| *r),
            "rust claim gets the pack"
        );
        assert!(
            asked("domains: terminal").iter().all(|r| !*r),
            "terminal claim stays flat"
        );
        assert!(out.report.trimmed.is_empty(), "everything fit");
    }

    #[test]
    fn a_lens_without_a_prefix_ends_the_round() {
        let out = go_with(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![])),
            Posted::default(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert!(matches!(out.report.halt, Some(Halt::NoPrefix(_))));
        assert!(out.report.ran.is_empty());
        assert!(out.state.in_flight.is_empty());
    }

    #[test]
    fn a_revision_cites_its_fix_notes_without_repeating_a_ref() {
        use rusty_bbp::{ClaimBody, Ref, Stakes};
        let mut q = plain(3);
        q.domains = vec![crate::schedule::QUESTION_DOMAIN.to_owned()];
        let (jobs, _) = schedule(&config(), &[q], &State::default());
        let mut job = jobs.into_iter().next().expect("a proposal job");
        job.cite = vec![MsgId(100), MsgId(5)];
        let body = ClaimBody {
            text: "better".to_owned(),
            domains: vec!["dedup".to_owned()],
            deps: vec![],
            answers: Some(MsgId(3)),
            supersedes: Some(MsgId(10)),
            stakes: Stakes::Low,
            reversible: true,
        };
        let posts = vec![Post::Claim {
            body,
            refs: vec![Ref::Msg(MsgId(5))],
        }];
        let Post::Claim { refs, .. } = &cite(&job, &posts)[0] else {
            panic!("claim");
        };
        assert_eq!(refs, &[Ref::Msg(MsgId(5)), Ref::Msg(MsgId(100))]);
        job.cite.clear();
        assert_eq!(cite(&job, &posts), posts);
    }

    #[test]
    fn an_attack_on_a_candidate_counts_a_pass() {
        let mut q = plain(3);
        q.domains = vec!["question".to_owned()];
        q.candidates = vec![MsgId(10), MsgId(11)];
        let cand = |n| {
            let mut c = plain(n);
            c.answers = Some(MsgId(3));
            c.built = true;
            c
        };
        let mut st = State::default();
        let p = st.questions.entry(MsgId(3)).or_default();
        p.settled = [0, 1].into();
        p.rebel_landed = true;
        let out = go(
            &[q, cand(10), cand(11)],
            st,
            400,
            Echo::new(Ok(vec![])),
            Posted::default(),
        );
        assert_eq!(out.report.halt, None);
        let attacks = &out.state.questions[&MsgId(3)].attacks;
        assert!(attacks[&MsgId(10)].passes > 0);
        assert_eq!(attacks[&MsgId(10)], attacks[&MsgId(11)]);
    }

    #[test]
    fn the_run_policy_picks_and_the_shadow_is_only_reported() {
        let mut low = plain(7);
        low.stakes = rusty_bbp::Stakes::Low;
        let cards = [low, plain(8)];
        let mut value = ValueDriven::new(std::num::NonZeroUsize::MIN);
        let policies = Policies {
            run: &mut value,
            shadow: Some(&mut EventDriven),
        };
        let out = go_policies(
            &cards,
            (
                State::default(),
                400,
                Echo::new(Ok(vec![])),
                Posted::default(),
            ),
            &prefixes(),
            &BTreeMap::new(),
            policies,
        );
        assert!(!out.report.ran.is_empty());
        assert!(out.report.ran.iter().all(|(k, _)| k.claim == MsgId(8)));
        let shadow = out.report.shadow.expect("a shadow pick");
        assert!(shadow.iter().any(|k| k.claim == MsgId(7)));
        assert!(shadow.len() > out.report.ran.len());
    }

    #[test]
    fn no_shadow_reports_none() {
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![])),
            Posted::default(),
        );
        assert_eq!(out.report.shadow, None);
    }

    /// Returns every job tampered with, reversed, with a duplicate and an
    /// unknown key added.
    struct Tamper;

    impl Policy for Tamper {
        fn pick(&mut self, _: &[Card], _: &State, jobs: Vec<Job>) -> Vec<Job> {
            let mut out: Vec<Job> = jobs
                .into_iter()
                .rev()
                .map(|mut j| {
                    j.phase = crate::context::Phase::Informed;
                    j.tools = Tools::ReadOnly;
                    j.allowed = crate::post::Allowed {
                        evidence: None,
                        claims: None,
                    };
                    j.providers.clear();
                    j.suffix = Some("tampered");
                    j
                })
                .collect();
            if let Some(first) = out.first().cloned() {
                out.push(first.clone());
                let mut unknown = first;
                unknown.key.claim = MsgId(99);
                out.push(unknown);
            }
            out
        }
    }

    #[test]
    fn a_pick_keeps_only_the_schedulers_jobs() {
        let cfg = config();
        let cards = [plain(7)];
        let scheduled = schedule(&cfg, &cards, &State::default()).0;
        assert!(scheduled.len() > 1);
        let picked = Tamper.pick(&cards, &State::default(), scheduled.clone());
        let kept = only_scheduled(&scheduled, picked);
        let mut want = scheduled.clone();
        want.reverse();
        assert_eq!(kept, want, "scheduler's jobs, policy's order, once each");
    }

    #[test]
    fn a_tampering_policy_runs_and_shadows_only_scheduled_jobs() {
        let cards = [plain(7)];
        let scheduled = schedule(&config(), &cards, &State::default()).0;
        let mut shadow = Tamper;
        let policies = Policies {
            run: &mut Tamper,
            shadow: Some(&mut shadow),
        };
        let out = go_policies(
            &cards,
            (
                State::default(),
                400,
                Echo::new(Ok(vec![])),
                Posted::default(),
            ),
            &prefixes(),
            &BTreeMap::new(),
            policies,
        );
        let mut want: Vec<JobKey> = scheduled.iter().map(|j| j.key.clone()).collect();
        want.reverse();
        let ran: Vec<JobKey> = out.report.ran.iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(ran, want);
        assert_eq!(out.report.shadow, Some(want));
        assert_eq!(out.echo.asked.len(), scheduled.len());
        for (agent, tools, q) in &out.echo.asked {
            assert!(!q.body.contains("tampered"));
            let job = scheduled
                .iter()
                .find(|j| q.prefix.contains(&format!("\n{}\n", j.key.lens)))
                .expect("a scheduled lens");
            assert!(job.providers.contains(agent));
            assert_eq!(*tools, job.tools);
            assert_eq!(q.shape, crate::port::Shape::Posts(job.allowed.clone()));
        }
    }

    /// Every review lens has its blind pass and look-harder recorded on
    /// claim 7, so nothing is scheduled there and it may be asked.
    fn reviewed() -> State {
        let mut s = State::default();
        for l in ["adversary", "operator", "research"] {
            let pass = Some(crate::schedule::Pass {
                provider: AgentId::new("claude").expect("id"),
                posted: 0,
                found_counter: false,
            });
            s.progress.insert(
                (l.to_owned(), MsgId(7)),
                crate::schedule::Progress {
                    blind: pass,
                    look_harder: pass,
                    foreign_seen: 0,
                    epoch: 0,
                },
            );
        }
        s
    }

    #[test]
    fn only_an_asking_policy_is_offered_the_boards_asks() {
        let run = |policies: Policies<'_>| {
            go_policies(
                &[plain(7)],
                (
                    reviewed(),
                    400,
                    Echo::new(Ok(vec![counter(7)])),
                    Posted::default(),
                ),
                &prefixes(),
                &BTreeMap::new(),
                policies,
            )
        };
        let mut value = ValueDriven::new(std::num::NonZeroUsize::MIN);
        let out = run(Policies {
            run: &mut value,
            shadow: Some(&mut EventDriven),
        });
        let ask = JobKey {
            lens: "adversary".to_owned(),
            claim: MsgId(7),
            slot: Slot::Ask(Gap::NoExecution),
        };
        let ran: Vec<&JobKey> = out.report.ran.iter().map(|(k, _)| k).collect();
        assert_eq!(ran, [&ask]);
        assert_eq!(
            out.report.shadow,
            Some(vec![]),
            "the baseline is not offered asks"
        );
        assert_eq!(out.report.asks.len(), 1);
        let end = &out.report.asks[0];
        assert_eq!(
            (&end.key, end.gap, end.answered),
            (&ask, Gap::NoExecution, true)
        );
        assert_eq!(end.posts, vec![MsgId(100)]);
        let q = &out.echo.asked[0].2;
        assert!(
            q.body.contains(Gap::NoExecution.template()),
            "the template is appended"
        );
        let p = &out.state.progress[&("adversary".to_owned(), MsgId(7))];
        assert!(
            p.blind.is_some() && p.foreign_seen == 0,
            "settled like an informed review"
        );
        assert!(out.state.in_flight.is_empty());

        let mut value = ValueDriven::new(std::num::NonZeroUsize::MIN);
        let shadowed = run(Policies {
            run: &mut EventDriven,
            shadow: Some(&mut value),
        });
        assert!(shadowed.report.ran.is_empty(), "the baseline asks nothing");
        assert!(shadowed.report.asks.is_empty());
        assert_eq!(
            shadowed.report.shadow,
            Some(vec![ask]),
            "the value shadow would ask"
        );
    }

    #[test]
    fn a_failed_ask_is_recorded_and_an_abandoned_one_is_not() {
        let err = Err(ClassifiedError::Permanent(AgentError("no".into())));
        let mut value = ValueDriven::new(std::num::NonZeroUsize::MIN);
        let out = go_policies(
            &[plain(7)],
            (reviewed(), 400, Echo::new(err), Posted::default()),
            &prefixes(),
            &BTreeMap::new(),
            Policies {
                run: &mut value,
                shadow: None,
            },
        );
        assert_eq!(out.report.asks.len(), 1);
        assert!(!out.report.asks[0].answered);
        assert!(out.report.asks[0].posts.is_empty());
        let refusing = Posted {
            refuse: true,
            ..Posted::default()
        };
        let mut value = ValueDriven::new(std::num::NonZeroUsize::MIN);
        let out = go_policies(
            &[plain(7)],
            (reviewed(), 400, Echo::new(Ok(vec![counter(7)])), refusing),
            &prefixes(),
            &BTreeMap::new(),
            Policies {
                run: &mut value,
                shadow: None,
            },
        );
        assert!(matches!(out.report.halt, Some(Halt::Board(_))));
        assert!(
            out.report.asks.is_empty(),
            "nothing landed: asked again later"
        );
    }

    #[test]
    fn an_ask_whose_post_may_have_landed_is_recorded_so_never_asked_twice() {
        let lost = Posted {
            lost: true,
            ..Posted::default()
        };
        let mut value = ValueDriven::new(std::num::NonZeroUsize::MIN);
        let out = go_policies(
            &[plain(7)],
            (reviewed(), 400, Echo::new(Ok(vec![counter(7)])), lost),
            &prefixes(),
            &BTreeMap::new(),
            Policies {
                run: &mut value,
                shadow: None,
            },
        );
        assert!(matches!(out.report.halt, Some(Halt::Board(_))));
        assert_eq!(out.report.asks.len(), 1, "kept, not abandoned");
        assert!(out.report.asks[0].answered);
        assert!(out.report.asks[0].posts.is_empty());
    }

    #[test]
    fn a_content_refusal_fails_the_job_and_the_round_goes_on() {
        let board = Posted {
            code: Some(Code::RefUnresolved),
            ..Posted::default()
        };
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            board,
        );
        assert_eq!(out.report.halt, None);
        assert!(out.report.ran.len() > 1, "later jobs still ran");
        assert_eq!(out.report.refused.len(), out.report.ran.len());
        let r = &out.report.refused[0];
        assert_eq!(r.code, Code::RefUnresolved);
        assert_eq!(r.key, out.report.ran[0].0);
        assert!(out.state.in_flight.is_empty());
        assert!(
            out.report.reviews.iter().all(|r| r.items.is_empty()),
            "a blind row is kept, with nothing posted"
        );
    }

    #[test]
    fn a_board_side_rejection_still_halts() {
        let board = Posted {
            code: Some(Code::Forbidden),
            ..Posted::default()
        };
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            board,
        );
        assert!(matches!(out.report.halt, Some(Halt::Board(_))));
        assert!(out.report.refused.is_empty());
        assert_eq!(out.report.ran.len(), 1);
    }

    #[test]
    fn a_content_refusal_after_a_landed_post_still_halts() {
        let e = PostError {
            posted: vec![MsgId(100)],
            unsure: false,
            code: Some(Code::RefUnresolved),
            error: "rejected".to_owned(),
        };
        assert_eq!(e.content(), None);
        let unsure = PostError {
            posted: Vec::new(),
            unsure: true,
            ..e
        };
        assert_eq!(unsure.content(), None);
    }

    #[test]
    fn an_ask_refused_for_its_content_is_recorded_as_failed() {
        let refusing = Posted {
            code: Some(Code::BadClaim),
            ..Posted::default()
        };
        let mut value = ValueDriven::new(std::num::NonZeroUsize::MIN);
        let out = go_policies(
            &[plain(7)],
            (reviewed(), 400, Echo::new(Ok(vec![counter(7)])), refusing),
            &prefixes(),
            &BTreeMap::new(),
            Policies {
                run: &mut value,
                shadow: None,
            },
        );
        assert_eq!(out.report.halt, None);
        assert_eq!(out.report.asks.len(), 1, "kept, so not asked of it again");
        assert!(!out.report.asks[0].answered);
        assert!(out.report.asks[0].posts.is_empty());
    }

    #[test]
    fn a_providers_capth_refusal_ends_the_round_before_any_later_job() {
        let first = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            Posted::default(),
        );
        assert!(first.report.ran.len() > 1, "the round has later jobs");
        let provider = first.report.ran[0].0.clone();
        let mut prior = Refusals::default();
        let r = Refusal {
            key: provider,
            provider: match &first.report.ran[0].1 {
                End::Answered { provider, .. } => *provider,
                other => panic!("answered first: {other:?}"),
            },
            code: Code::RefUnresolved,
            error: "earlier".to_owned(),
        };
        for _ in 1..REFUSAL_CAP {
            assert_eq!(prior.count(&r), None);
        }
        let board = Posted {
            code: Some(Code::RefUnresolved),
            refusals: prior,
            ..Posted::default()
        };
        let out = go(
            &[plain(7)],
            State::default(),
            400,
            Echo::new(Ok(vec![counter(7)])),
            board,
        );
        assert!(
            matches!(&out.report.halt, Some(Halt::Refused { provider, refusals, .. })
                if *provider == r.provider && *refusals == REFUSAL_CAP),
            "{:?}",
            out.report.halt
        );
        assert_eq!(out.report.ran.len(), 1, "no later job was called");
        assert_eq!(out.report.refused.len(), 1);
    }
}
