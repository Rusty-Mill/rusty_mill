//! One job's call: fit the context to each provider in the job's fallback
//! order, reserve its worst case, ask, settle what it cost. Pure over the
//! [`Model`] port and the [`Meter`]; the shell supplies both.
//!
//! - A provider that is not built, whose window the context cannot fit,
//!   that the experiment ceiling stops (free providers go on), or that
//!   answers `Unavailable` is passed over, with the reason recorded.
//! - `Permanent` and `Transient` end the job on that provider: a bad reply
//!   is not retried elsewhere, and a retry is the scheduler's call.
//! - A task ceiling ends the job before any call.
//! - A reply using more output tokens than allowed is refused as
//!   `Permanent`; its cost is still settled.
//! - The meter is saved after every reservation, before the provider is
//!   asked, and again after it settles. A reservation that cannot be saved
//!   is released and ends the job: no call goes out unrecorded. A
//!   settlement that cannot be saved ends the fallback too, so no further
//!   provider is asked before the shell sees it.

use std::collections::BTreeMap;

use orch_core::AgentId;
use orch_dispatch::{AgentError, ClassifiedError};

use crate::class::DataClass;
use crate::config::{Provider, Tools};
use crate::context::{fit, Parts, Refusal, Window};
use crate::meter::{cost, worst_case, Meter, Stop};
use crate::port::{Answer, Model, Question, Reply, Shape};
use crate::post::{allowance, Post};
use crate::schedule::Job;

/// Output tokens one lens reply may use, on every provider.
pub const MAX_OUTPUT_TOKENS: u32 = 4_096;

/// The built adapters, by provider id.
pub trait Models {
    /// Provider `id`'s adapter for a lens with `tools`, or `None` when it
    /// was not built.
    fn get(&mut self, id: AgentId, tools: Tools) -> Option<&mut dyn Model>;
}

/// How a job's call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Answered {
        provider: AgentId,
        posts: Vec<Post>,
    },
    /// `Permanent` or `Transient` from `provider`.
    Failed {
        provider: AgentId,
        error: ClassifiedError,
    },
    /// A ceiling stops the job; no call was made after it.
    Stopped(Stop),
    /// Every provider was passed over.
    Exhausted,
    /// The meter could not be saved: a reservation (released, nothing
    /// asked) or a passed-over provider's settlement (no further provider
    /// asked).
    Unsaved(String),
}

/// A job's call: the providers passed over, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    pub passed: Vec<(AgentId, String)>,
    /// Composed sections each provider's context left out to fit its
    /// window (#723), including those tried before a refusal.
    pub trimmed: Vec<(AgentId, Vec<String>)>,
    pub end: End,
    /// A settlement that could not be saved. The saved reservation then
    /// settles at its worst case on restart; the shell should stop.
    pub unsaved: Option<String>,
}

/// What a call is billed to and sized by: the task, the configured
/// providers and the experiment's one meter.
pub struct Ctx<'a> {
    pub task: &'a str,
    pub providers: &'a BTreeMap<AgentId, Provider>,
    pub meter: &'a mut Meter,
    /// Persists the meter; called after each reserve and each settle.
    pub save: &'a mut dyn FnMut(&Meter) -> Result<(), String>,
}

/// Appended to the question of a review of a claim that has no build.
pub const ON_PAPER: &str = "No build exists for this candidate: its builder attempts ran out. Judge it on paper and say so in your notes.";

/// The job's question suffix: the allowance, the job's own suffix, and the
/// on-paper warning when the claim has no build.
fn suffix(job: &Job) -> String {
    let mut out = allowance(&job.allowed);
    for extra in job
        .suffix
        .into_iter()
        .chain(job.on_paper.then_some(ON_PAPER))
        .chain(job.brief.as_deref())
    {
        out.push('\n');
        out.push_str(extra);
    }
    out
}

/// Run `job` with `parts`. Its phase comes from the job, and its suffix is
/// what the job may post ([`allowance`]) then the job's own suffix.
pub fn call(job: &Job, parts: &Parts<'_>, mut ctx: Ctx<'_>, models: &mut dyn Models) -> Called {
    let suffix = suffix(job);
    let parts = Parts {
        phase: job.phase,
        suffix: Some(&suffix),
        ..*parts
    };
    let mut passed = Vec::new();
    let mut trimmed = Vec::new();
    let mut experiment = false;
    let mut unsaved = None;
    for &id in &job.providers {
        match attempt(
            job,
            &parts,
            id,
            &mut ctx,
            models,
            &mut unsaved,
            &mut trimmed,
        ) {
            Step::Pass(reason) => {
                passed.push((id, reason));
                if let Some(e) = &unsaved {
                    let end = End::Unsaved(e.clone());
                    return Called {
                        passed,
                        trimmed,
                        end,
                        unsaved,
                    };
                }
            }
            Step::Experiment => {
                experiment = true;
                passed.push((id, Stop::Experiment.to_string()));
            }
            Step::End(end) => {
                return Called {
                    passed,
                    trimmed,
                    end,
                    unsaved,
                }
            }
        }
    }
    let end = if experiment {
        End::Stopped(Stop::Experiment)
    } else {
        End::Exhausted
    };
    Called {
        passed,
        trimmed,
        end,
        unsaved,
    }
}

enum Step {
    Pass(String),
    Experiment,
    End(End),
}

fn attempt(
    job: &Job,
    parts: &Parts<'_>,
    id: AgentId,
    ctx: &mut Ctx<'_>,
    models: &mut dyn Models,
    unsaved: &mut Option<String>,
    trimmed: &mut Vec<(AgentId, Vec<String>)>,
) -> Step {
    let providers = ctx.providers;
    let Some(provider) = providers.get(&id) else {
        return Step::Pass("not configured".to_owned());
    };
    let window = Window {
        context_tokens: provider.context_tokens,
        max_output_tokens: MAX_OUTPUT_TOKENS,
        clearance: provider.max_class,
    };
    let (prefix, body) = match fit(parts, window) {
        Ok(f) => {
            if !f.dropped.is_empty() {
                trimmed.push((id, f.dropped));
            }
            (f.prefix, f.body)
        }
        Err(refusal) => {
            if let Refusal::TooLarge { dropped, .. } = &refusal {
                if !dropped.is_empty() {
                    trimmed.push((id, dropped.clone()));
                }
            }
            return Step::Pass(refused(&refusal));
        }
    };
    let Some(model) = models.get(id, job.tools) else {
        return Step::Pass("not built".to_owned());
    };
    let question = Question {
        prefix,
        body,
        shape: Shape::Posts(job.allowed.clone()),
        max_output_tokens: MAX_OUTPUT_TOKENS,
    };
    match metered(&question, provider, model, ctx, unsaved) {
        Metered::Pass(reason) => Step::Pass(reason),
        Metered::Experiment => Step::Experiment,
        Metered::End(end) => Step::End(end.with(id)),
        Metered::Asked { answer, .. } => match answer.reply {
            Reply::Posts(posts) => Step::End(End::Answered {
                provider: id,
                posts,
            }),
            // An adapter that ignored the question's shape.
            Reply::Raw(_) => Step::End(End::Failed {
                provider: id,
                error: ClassifiedError::Permanent(AgentError(
                    "raw reply to a posts question".to_owned(),
                )),
            }),
        },
    }
}

/// How one metered ask went, before its reply is read.
enum Metered {
    Pass(String),
    Experiment,
    End(Ended),
    /// Answered within the output cap; `cost` is what was settled.
    Asked {
        answer: Answer,
        cost: u64,
    },
}

/// A metered ask that ended the job, before the provider is named.
enum Ended {
    Stopped(Stop),
    Unsaved(String),
    /// `tokens` is the call's measured usage, `None` when unknown.
    Failed {
        error: ClassifiedError,
        tokens: Option<u64>,
    },
}

impl Ended {
    fn with(self, provider: AgentId) -> End {
        match self {
            Self::Stopped(stop) => End::Stopped(stop),
            Self::Unsaved(e) => End::Unsaved(e),
            Self::Failed { error, .. } => End::Failed { provider, error },
        }
    }
}

/// Reserve `question`'s worst case, save, ask, settle what it cost and
/// save again; refuse a reply over the output cap (its cost still
/// settles). Shared by job calls and [`ask_raw`].
fn metered(
    question: &Question,
    provider: &Provider,
    model: &mut dyn Model,
    ctx: &mut Ctx<'_>,
    unsaved: &mut Option<String>,
) -> Metered {
    let bytes = (question.prefix.len() + question.body.len()) as u64;
    let held = worst_case(bytes, question.max_output_tokens, &provider.price);
    let ticket = match ctx.meter.reserve(ctx.task, held) {
        Ok(t) => t,
        Err(Stop::Experiment) => return Metered::Experiment,
        Err(stop) => return Metered::End(Ended::Stopped(stop)),
    };
    if let Err(e) = (ctx.save)(ctx.meter) {
        ctx.meter.release(ticket);
        return Metered::End(Ended::Unsaved(e));
    }
    let settle = |amount: u64| {
        ctx.meter.settle(ticket, amount);
        if let Err(e) = (ctx.save)(ctx.meter) {
            unsaved.get_or_insert(e);
        }
    };
    match model.ask(question) {
        Ok(answer) => {
            let spent = cost(&answer.usage, &provider.price);
            settle(spent);
            if answer.usage.output_tokens > u64::from(question.max_output_tokens) {
                let error = ClassifiedError::Permanent(AgentError(format!(
                    "reply used {} output tokens, over {}",
                    answer.usage.output_tokens, question.max_output_tokens
                )));
                return Metered::End(Ended::Failed {
                    error,
                    tokens: Some(answer.usage.input_tokens + answer.usage.output_tokens),
                });
            }
            Metered::Asked {
                answer,
                cost: spent,
            }
        }
        Err(ClassifiedError::Unavailable(e)) => {
            settle(0);
            Metered::Pass(format!("unavailable: {e}"))
        }
        // Usage is unknown: settle the worst case, so a restart errs
        // toward stopping.
        Err(error) => {
            settle(held);
            Metered::End(Ended::Failed {
                error,
                tokens: None,
            })
        }
    }
}

/// One raw question for a caller-side parser (#708): what it is billed to
/// and who may answer it.
pub struct Raw<'a> {
    /// Providers to try, in order.
    pub providers: &'a [AgentId],
    pub tools: Tools,
    /// The highest data class in the question; a provider cleared below
    /// it is passed over.
    pub class: DataClass,
    pub prefix: &'a str,
    pub body: &'a str,
}

/// How a raw question ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawEnd {
    Answered {
        provider: AgentId,
        text: String,
        tokens: u64,
        /// Micro-dollars settled for the call.
        cost: u64,
    },
    Failed {
        provider: AgentId,
        error: ClassifiedError,
        /// The call's measured usage when the provider reported it (a
        /// refused reply still used tokens); `None` when unknown.
        tokens: Option<u64>,
    },
    Stopped(Stop),
    Exhausted,
    Unsaved(String),
}

/// A raw question's call: the providers passed over, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCalled {
    pub passed: Vec<(AgentId, String)>,
    pub end: RawEnd,
    /// As [`Called::unsaved`].
    pub unsaved: Option<String>,
}

/// Ask `raw` over its providers in order, metered and passed over exactly
/// as a job's [`call`] is. A provider passes when it is not configured,
/// cleared below `raw.class`, too small for the text, not built, stopped
/// by the experiment ceiling, or unavailable.
pub fn ask_raw(raw: &Raw<'_>, mut ctx: Ctx<'_>, models: &mut dyn Models) -> RawCalled {
    let mut passed = Vec::new();
    let mut experiment = false;
    let mut unsaved = None;
    let done = |passed, end, unsaved| RawCalled {
        passed,
        end,
        unsaved,
    };
    for &id in raw.providers {
        let reason = match raw_attempt(raw, id, &mut ctx, models, &mut unsaved) {
            Ok(end) => return done(passed, end, unsaved),
            Err(None) => {
                experiment = true;
                Stop::Experiment.to_string()
            }
            Err(Some(reason)) => reason,
        };
        passed.push((id, reason));
        if let Some(e) = &unsaved {
            let end = RawEnd::Unsaved(e.clone());
            return done(passed, end, unsaved);
        }
    }
    let end = if experiment {
        RawEnd::Stopped(Stop::Experiment)
    } else {
        RawEnd::Exhausted
    };
    done(passed, end, unsaved)
}

/// `Ok` ends the call; `Err(Some(reason))` passes the provider over;
/// `Err(None)` passes it over for the experiment ceiling.
fn raw_attempt(
    raw: &Raw<'_>,
    id: AgentId,
    ctx: &mut Ctx<'_>,
    models: &mut dyn Models,
    unsaved: &mut Option<String>,
) -> Result<RawEnd, Option<String>> {
    let providers = ctx.providers;
    let provider = providers.get(&id).ok_or("not configured".to_owned())?;
    if !crate::class::admit(raw.class, provider.max_class) {
        return Err(Some(format!(
            "question is {:?}, provider cleared for {:?}",
            raw.class, provider.max_class
        )));
    }
    let room = u64::from(provider.context_tokens.saturating_sub(MAX_OUTPUT_TOKENS))
        * crate::context::BYTES_PER_TOKEN;
    let needed = (raw.prefix.len() + raw.body.len()) as u64;
    if needed > room {
        return Err(Some(format!(
            "context needs {needed} bytes, window holds {room}"
        )));
    }
    let model = models.get(id, raw.tools).ok_or("not built".to_owned())?;
    let question = Question {
        prefix: raw.prefix.to_owned(),
        body: raw.body.to_owned(),
        shape: Shape::Raw,
        max_output_tokens: MAX_OUTPUT_TOKENS,
    };
    match metered(&question, provider, model, ctx, unsaved) {
        Metered::Pass(reason) => Err(Some(reason)),
        Metered::Experiment => Err(None),
        Metered::End(Ended::Stopped(stop)) => Ok(RawEnd::Stopped(stop)),
        Metered::End(Ended::Unsaved(e)) => Ok(RawEnd::Unsaved(e)),
        Metered::End(Ended::Failed { error, tokens }) => Ok(RawEnd::Failed {
            provider: id,
            error,
            tokens,
        }),
        Metered::Asked { answer, cost } => match answer.reply {
            Reply::Raw(text) => Ok(RawEnd::Answered {
                provider: id,
                text,
                tokens: answer.usage.input_tokens + answer.usage.output_tokens,
                cost,
            }),
            Reply::Posts(_) => Ok(RawEnd::Failed {
                provider: id,
                error: ClassifiedError::Permanent(AgentError(
                    "posts reply to a raw question".to_owned(),
                )),
                tokens: Some(answer.usage.input_tokens + answer.usage.output_tokens),
            }),
        },
    }
}

fn refused(r: &Refusal) -> String {
    match r {
        Refusal::AboveClearance { card, clearance } => {
            format!("claim is {card:?}, provider cleared for {clearance:?}")
        }
        Refusal::TooLarge {
            needed,
            room,
            dropped,
        } if dropped.is_empty() => format!("context needs {needed} bytes, window holds {room}"),
        Refusal::TooLarge { needed, room, .. } => format!(
            "context needs {needed} bytes with every composed section left out, window holds {room}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use rusty_bbp::{MsgId, PrincipalId};
    use rusty_json::Map;

    use super::*;
    use crate::card::fixtures::{card, item};
    use crate::class::DataClass;
    use crate::context::Phase;
    use crate::meter::{Ceilings, Price};
    use crate::port::{Answer, Usage};
    use crate::post::Allowed;
    use crate::schedule::{JobKey, Slot};
    use rusty_bbp::Direction;

    const T: &str = "task-1";
    const USD: u64 = 1_000_000;
    const PAID: Price = Price {
        input: 3 * USD,
        output: 15 * USD,
        cached_input: 300_000,
    };

    fn id(s: &str) -> AgentId {
        AgentId::new(s).expect("id")
    }

    fn provider(context_tokens: u32, price: Price) -> Provider {
        Provider {
            kind: crate::config::ProviderKind::OpenAiHttp,
            max_class: DataClass::Internal,
            context_tokens,
            price,
            settings: Map::new(),
        }
    }

    fn providers(list: &[(&str, Provider)]) -> BTreeMap<AgentId, Provider> {
        list.iter().map(|(n, p)| (id(n), p.clone())).collect()
    }

    fn meter(experiment: u64, task_calls: u32) -> Meter {
        Meter::new(
            Ceilings {
                experiment,
                task: 25 * USD,
                task_calls,
            },
            0,
        )
    }

    #[derive(Default)]
    struct Fake {
        replies: VecDeque<Result<Answer, ClassifiedError>>,
        asked: Vec<Question>,
    }

    impl Model for Fake {
        fn ask(&mut self, q: &Question) -> Result<Answer, ClassifiedError> {
            self.asked.push(q.clone());
            self.replies
                .pop_front()
                .unwrap_or_else(|| Err(ClassifiedError::Permanent(AgentError("no reply".into()))))
        }
    }

    struct Fakes(BTreeMap<AgentId, Fake>);

    impl Models for Fakes {
        fn get(&mut self, id: AgentId, _: Tools) -> Option<&mut dyn Model> {
            self.0.get_mut(&id).map(|f| f as &mut dyn Model)
        }
    }

    impl Fakes {
        fn new(list: Vec<(&str, Vec<Result<Answer, ClassifiedError>>)>) -> Self {
            Self(
                list.into_iter()
                    .map(|(n, r)| {
                        let fake = Fake {
                            replies: r.into(),
                            asked: Vec::new(),
                        };
                        (id(n), fake)
                    })
                    .collect(),
            )
        }

        fn asked(&self, n: &str) -> &[Question] {
            &self.0[&id(n)].asked
        }
    }

    fn answer(output_tokens: u64) -> Result<Answer, ClassifiedError> {
        Ok(Answer {
            reply: Reply::Posts(Vec::new()),
            usage: Usage {
                input_tokens: 1_000,
                output_tokens,
                cached_input_tokens: 0,
            },
        })
    }

    fn err(f: fn(AgentError) -> ClassifiedError) -> Result<Answer, ClassifiedError> {
        Err(f(AgentError("down".into())))
    }

    fn job(order: &[&str]) -> Job {
        Job {
            key: JobKey {
                lens: "adversary".to_owned(),
                claim: MsgId(7),
                slot: Slot::Review,
            },
            phase: Phase::Blind,
            providers: order.iter().map(|n| id(n)).collect(),
            allowed: Allowed {
                evidence: None,
                claims: None,
            },
            suffix: Some("Look harder."),
            foreign_seen: 0,
            epoch: 0,
            tools: Tools::None,
            on_paper: false,
            brief: None,
            cite: Vec::new(),
        }
    }

    struct Run {
        called: Called,
        fakes: Fakes,
        meter: Meter,
    }

    fn run(job: &Job, cfg: &BTreeMap<AgentId, Provider>, meter: Meter, fakes: Fakes) -> Run {
        run_saving(job, cfg, meter, fakes, &mut |_| Ok(()))
    }

    fn run_saving(
        job: &Job,
        cfg: &BTreeMap<AgentId, Provider>,
        mut meter: Meter,
        mut fakes: Fakes,
        save: &mut dyn FnMut(&Meter) -> Result<(), String>,
    ) -> Run {
        let c = card(vec![item(
            20,
            "operator",
            Direction::Counter,
            DataClass::Internal,
        )]);
        let lens = PrincipalId("adversary".to_owned());
        let parts = Parts {
            prefix: crate::context::Prefix::Flat("# Intent\nx\n"),
            card: &c,
            lens: &lens,
            phase: Phase::Informed,
            lines: &[],
            record: None,
            suffix: None,
        };
        let ctx = Ctx {
            task: T,
            providers: cfg,
            meter: &mut meter,
            save,
        };
        let called = call(job, &parts, ctx, &mut fakes);
        Run {
            called,
            fakes,
            meter,
        }
    }

    const FREE: Price = Price {
        input: 0,
        output: 0,
        cached_input: 0,
    };

    #[test]
    fn unavailable_moves_to_the_next_provider() {
        let cfg = providers(&[("a", provider(32_768, FREE)), ("b", provider(32_768, FREE))]);
        let fakes = Fakes::new(vec![
            ("a", vec![err(ClassifiedError::Unavailable)]),
            ("b", vec![answer(10)]),
        ]);
        let r = run(&job(&["a", "b"]), &cfg, meter(USD, 10), fakes);
        assert_eq!(
            r.called.end,
            End::Answered {
                provider: id("b"),
                posts: Vec::new()
            }
        );
        assert_eq!(
            r.called.passed,
            vec![(id("a"), "unavailable: down".to_owned())]
        );
        assert_eq!(r.meter.calls(T), 2, "both calls count");
    }

    #[test]
    fn permanent_and_transient_do_not_fall_back() {
        for f in [ClassifiedError::Permanent, ClassifiedError::Transient] {
            let cfg = providers(&[("a", provider(32_768, FREE)), ("b", provider(32_768, FREE))]);
            let fakes = Fakes::new(vec![("a", vec![err(f)]), ("b", vec![answer(10)])]);
            let r = run(&job(&["a", "b"]), &cfg, meter(USD, 10), fakes);
            assert_eq!(
                r.called.end,
                End::Failed {
                    provider: id("a"),
                    error: f(AgentError("down".into()))
                }
            );
            assert!(r.fakes.asked("b").is_empty(), "b is never asked");
        }
    }

    #[test]
    fn a_context_too_large_for_one_provider_moves_to_the_next() {
        let cfg = providers(&[
            ("a", provider(MAX_OUTPUT_TOKENS + 10, FREE)),
            ("b", provider(32_768, FREE)),
        ]);
        let fakes = Fakes::new(vec![("a", vec![answer(10)]), ("b", vec![answer(10)])]);
        let r = run(&job(&["a", "b"]), &cfg, meter(USD, 10), fakes);
        assert!(matches!(r.called.end, End::Answered { provider, .. } if provider == id("b")));
        assert!(
            r.called.passed[0].1.starts_with("context needs"),
            "{:?}",
            r.called.passed
        );
        assert!(r.fakes.asked("a").is_empty());
        assert_eq!(r.meter.calls(T), 1, "a refused fit is not a call");
    }

    #[test]
    fn unknown_or_unbuilt_providers_are_passed_over() {
        let cfg = providers(&[("a", provider(32_768, FREE))]);
        let r = run(
            &job(&["ghost", "a"]),
            &cfg,
            meter(USD, 10),
            Fakes::new(vec![]),
        );
        assert_eq!(r.called.end, End::Exhausted);
        assert_eq!(
            r.called.passed,
            vec![
                (id("ghost"), "not configured".to_owned()),
                (id("a"), "not built".to_owned())
            ]
        );
    }

    #[test]
    fn the_experiment_ceiling_stops_paid_calls_and_lets_free_ones_go_on() {
        let cfg = providers(&[
            ("paid", provider(32_768, PAID)),
            ("free", provider(32_768, FREE)),
        ]);
        let fakes = Fakes::new(vec![("paid", vec![answer(10)]), ("free", vec![answer(10)])]);
        let r = run(&job(&["paid", "free"]), &cfg, meter(0, 10), fakes);
        assert!(matches!(r.called.end, End::Answered { provider, .. } if provider == id("free")));
        assert!(r.fakes.asked("paid").is_empty());

        let fakes = Fakes::new(vec![("paid", vec![answer(10)])]);
        let r = run(&job(&["paid"]), &cfg, meter(0, 10), fakes);
        assert_eq!(r.called.end, End::Stopped(Stop::Experiment));
        assert_eq!(r.meter.calls(T), 0);
    }

    #[test]
    fn a_task_ceiling_ends_the_job_before_any_call() {
        let cfg = providers(&[("a", provider(32_768, FREE)), ("b", provider(32_768, FREE))]);
        let fakes = Fakes::new(vec![("a", vec![answer(10)]), ("b", vec![answer(10)])]);
        let r = run(&job(&["a", "b"]), &cfg, meter(USD, 0), fakes);
        assert_eq!(r.called.end, End::Stopped(Stop::TaskCalls));
        assert!(r.fakes.asked("a").is_empty() && r.fakes.asked("b").is_empty());
    }

    #[test]
    fn a_raw_reply_to_a_posts_question_fails_and_asks_no_one_else() {
        let cfg = providers(&[("a", provider(32_768, FREE)), ("b", provider(32_768, FREE))]);
        let raw = Ok(Answer {
            reply: Reply::Raw("text".to_owned()),
            usage: Usage::default(),
        });
        let fakes = Fakes::new(vec![("a", vec![raw]), ("b", vec![answer(10)])]);
        let r = run(&job(&["a", "b"]), &cfg, meter(USD, 10), fakes);
        assert!(
            matches!(&r.called.end, End::Failed { provider, error: ClassifiedError::Permanent(e) }
                if *provider == id("a") && e.0.contains("raw reply")),
            "{:?}",
            r.called.end
        );
        assert!(r.fakes.asked("b").is_empty());
        assert!(matches!(r.fakes.asked("a")[0].shape, Shape::Posts(_)));
    }

    #[test]
    fn an_over_long_reply_is_refused_and_still_paid_for() {
        let cfg = providers(&[("paid", provider(32_768, PAID))]);
        let over = u64::from(MAX_OUTPUT_TOKENS) + 1;
        let fakes = Fakes::new(vec![("paid", vec![answer(over)])]);
        let r = run(&job(&["paid"]), &cfg, meter(100 * USD, 10), fakes);
        assert!(
            matches!(&r.called.end, End::Failed { error: ClassifiedError::Permanent(e), .. } if e.0.contains("output tokens")),
            "{:?}",
            r.called.end
        );
        let usage = Usage {
            input_tokens: 1_000,
            output_tokens: over,
            cached_input_tokens: 0,
        };
        assert_eq!(r.meter.task_spent(T), cost(&usage, &PAID));
    }

    #[test]
    fn a_failure_with_unknown_usage_settles_the_worst_case() {
        let cfg = providers(&[("paid", provider(32_768, PAID))]);
        let fakes = Fakes::new(vec![("paid", vec![err(ClassifiedError::Transient)])]);
        let r = run(&job(&["paid"]), &cfg, meter(100 * USD, 10), fakes);
        let q = &r.fakes.asked("paid")[0];
        let held = worst_case(
            (q.prefix.len() + q.body.len()) as u64,
            MAX_OUTPUT_TOKENS,
            &PAID,
        );
        assert!(held > 0);
        assert_eq!(r.meter.task_spent(T), held);
        assert_eq!(r.meter.reserved(), 0, "nothing left held");
    }

    #[test]
    fn an_on_paper_job_tells_the_reviewer_no_build_exists() {
        let mut j = job(&["a"]);
        assert!(!suffix(&j).contains(ON_PAPER));
        j.on_paper = true;
        let s = suffix(&j);
        assert!(s.contains(ON_PAPER) && s.contains("Look harder."), "{s}");
    }

    #[test]
    fn the_job_sets_phase_suffix_and_output_limit() {
        let cfg = providers(&[("a", provider(32_768, FREE))]);
        let fakes = Fakes::new(vec![("a", vec![answer(10)])]);
        let r = run(&job(&["a"]), &cfg, meter(USD, 10), fakes);
        let q = &r.fakes.asked("a")[0];
        assert!(
            !q.body.contains("note 20"),
            "blind hides foreign evidence: {}",
            q.body
        );
        assert!(q.body.contains("Look harder."), "{}", q.body);
        assert!(
            q.body.contains("What you may post: nothing"),
            "the allowance comes before the job's suffix: {}",
            q.body
        );
        assert_eq!(q.max_output_tokens, MAX_OUTPUT_TOKENS);
    }

    #[test]
    fn the_reservation_is_saved_before_the_provider_is_asked() {
        let cfg = providers(&[("paid", provider(32_768, PAID))]);
        let fakes = Fakes::new(vec![("paid", vec![answer(10)])]);
        let mut held = Vec::new();
        let r = run_saving(
            &job(&["paid"]),
            &cfg,
            meter(100 * USD, 10),
            fakes,
            &mut |m| {
                held.push((m.reserved(), m.calls(T)));
                Ok(())
            },
        );
        assert!(matches!(r.called.end, End::Answered { .. }));
        assert_eq!(held.len(), 2, "after reserve and after settle");
        assert!(
            held[0].0 > 0 && held[0].1 == 0,
            "held, not yet a call: {held:?}"
        );
        assert_eq!(held[1], (0, 1), "settled");
        assert_eq!(r.called.unsaved, None);
    }

    #[test]
    fn an_unsaved_reservation_is_released_and_nothing_is_asked() {
        let cfg = providers(&[("a", provider(32_768, FREE)), ("b", provider(32_768, FREE))]);
        let fakes = Fakes::new(vec![("a", vec![answer(10)]), ("b", vec![answer(10)])]);
        let r = run_saving(&job(&["a", "b"]), &cfg, meter(USD, 10), fakes, &mut |_| {
            Err("disk full".to_owned())
        });
        assert_eq!(r.called.end, End::Unsaved("disk full".to_owned()));
        assert!(r.fakes.asked("a").is_empty() && r.fakes.asked("b").is_empty());
        assert_eq!((r.meter.reserved(), r.meter.calls(T)), (0, 0));
    }

    #[test]
    fn an_unsaved_settlement_keeps_the_answer_and_is_reported() {
        let cfg = providers(&[("a", provider(32_768, FREE))]);
        let fakes = Fakes::new(vec![("a", vec![answer(10)])]);
        let mut n = 0;
        let r = run_saving(&job(&["a"]), &cfg, meter(USD, 10), fakes, &mut |_| {
            n += 1;
            if n == 1 {
                Ok(())
            } else {
                Err("disk full".to_owned())
            }
        });
        assert!(matches!(r.called.end, End::Answered { .. }));
        assert_eq!(r.called.unsaved, Some("disk full".to_owned()));
    }

    #[test]
    fn an_unsaved_settlement_stops_the_fallback() {
        let cfg = providers(&[("a", provider(32_768, FREE)), ("b", provider(32_768, FREE))]);
        let fakes = Fakes::new(vec![
            ("a", vec![err(ClassifiedError::Unavailable)]),
            ("b", vec![answer(10)]),
        ]);
        let mut n = 0;
        let r = run_saving(&job(&["a", "b"]), &cfg, meter(USD, 10), fakes, &mut |_| {
            n += 1;
            if n == 2 {
                Err("disk full".to_owned())
            } else {
                Ok(())
            }
        });
        assert_eq!(r.called.end, End::Unsaved("disk full".to_owned()));
        assert_eq!(r.called.unsaved, Some("disk full".to_owned()));
        assert!(r.fakes.asked("b").is_empty(), "no provider after it");
    }

    fn raw_answer(text: &str) -> Result<Answer, ClassifiedError> {
        Ok(Answer {
            reply: Reply::Raw(text.to_owned()),
            usage: Usage {
                input_tokens: 1_000,
                output_tokens: 10,
                cached_input_tokens: 0,
            },
        })
    }

    fn ask(
        order: &[&str],
        class: DataClass,
        cfg: &BTreeMap<AgentId, Provider>,
        fakes: &mut Fakes,
        m: &mut Meter,
    ) -> RawCalled {
        let ids: Vec<AgentId> = order.iter().map(|n| id(n)).collect();
        let raw = Raw {
            providers: &ids,
            tools: Tools::None,
            class,
            prefix: "p",
            body: "b",
        };
        let mut save = |_: &Meter| Ok(());
        let ctx = Ctx {
            task: T,
            providers: cfg,
            meter: m,
            save: &mut save,
        };
        ask_raw(&raw, ctx, fakes)
    }

    #[test]
    fn a_raw_question_is_metered_and_answered_with_its_cost() {
        let cfg = providers(&[("a", provider(32_768, PAID))]);
        let mut fakes = Fakes::new(vec![("a", vec![raw_answer("{}")])]);
        let mut m = meter(USD, 10);
        let r = ask(&["a"], DataClass::Internal, &cfg, &mut fakes, &mut m);
        let RawEnd::Answered {
            provider,
            text,
            tokens,
            cost,
        } = r.end
        else {
            panic!("{:?}", r.end);
        };
        assert_eq!((provider, text.as_str(), tokens), (id("a"), "{}", 1_010));
        assert!(cost > 0);
        assert_eq!(m.task_spent(T), cost, "settled at what it cost");
        assert_eq!(fakes.asked("a")[0].shape, Shape::Raw);
    }

    #[test]
    fn a_raw_question_passes_over_uncleared_too_small_and_unbuilt_providers() {
        let low = Provider {
            max_class: DataClass::Public,
            ..provider(32_768, FREE)
        };
        let cfg = providers(&[
            ("low", low),
            ("tiny", provider(4_096, FREE)),
            ("gone", provider(32_768, FREE)),
            ("ok", provider(32_768, FREE)),
        ]);
        let mut fakes = Fakes::new(vec![
            ("low", vec![]),
            ("tiny", vec![]),
            ("ok", vec![raw_answer("x")]),
        ]);
        let mut m = meter(USD, 10);
        let r = ask(
            &["low", "tiny", "gone", "ok"],
            DataClass::Internal,
            &cfg,
            &mut fakes,
            &mut m,
        );
        assert!(
            matches!(&r.end, RawEnd::Answered { provider, .. } if *provider == id("ok")),
            "{:?}",
            r.end
        );
        let why: Vec<&str> = r.passed.iter().map(|(_, w)| w.as_str()).collect();
        assert!(
            why[0].contains("cleared for")
                && why[1].contains("window holds")
                && why[2] == "not built",
            "{why:?}"
        );
        assert!(fakes.asked("low").is_empty() && fakes.asked("tiny").is_empty());
    }

    #[test]
    fn a_refused_raw_reply_keeps_its_measured_tokens_and_an_error_has_none() {
        let cfg = providers(&[("a", provider(32_768, FREE))]);
        let over = u64::from(MAX_OUTPUT_TOKENS) + 1;
        let big = Ok(Answer {
            reply: Reply::Raw("x".to_owned()),
            usage: Usage {
                input_tokens: 1_000,
                output_tokens: over,
                cached_input_tokens: 0,
            },
        });
        let boom = Err(ClassifiedError::Permanent(AgentError("boom".to_owned())));
        let mut fakes = Fakes::new(vec![("a", vec![big, answer(10), boom])]);
        let mut m = meter(USD, 10);
        let mut tokens = || match ask(&["a"], DataClass::Internal, &cfg, &mut fakes, &mut m).end {
            RawEnd::Failed { tokens, .. } => tokens,
            other => panic!("{other:?}"),
        };
        assert_eq!(tokens(), Some(1_000 + over), "over the cap");
        assert_eq!(tokens(), Some(1_010), "a posts reply");
        assert_eq!(tokens(), None, "an error: usage unknown");
    }

    #[test]
    fn a_posts_reply_to_a_raw_question_fails_and_a_ceiling_stops_it() {
        let cfg = providers(&[("a", provider(32_768, FREE))]);
        let mut fakes = Fakes::new(vec![("a", vec![answer(10)])]);
        let mut m = meter(USD, 10);
        let r = ask(&["a"], DataClass::Internal, &cfg, &mut fakes, &mut m);
        assert!(
            matches!(&r.end, RawEnd::Failed { error: ClassifiedError::Permanent(e), .. } if e.0.contains("posts reply")),
            "{:?}",
            r.end
        );
        let mut none = meter(USD, 0);
        let r = ask(&["a"], DataClass::Internal, &cfg, &mut fakes, &mut none);
        assert!(matches!(r.end, RawEnd::Stopped(_)), "{:?}", r.end);
        let r = ask(&[], DataClass::Internal, &cfg, &mut fakes, &mut m);
        assert_eq!(r.end, RawEnd::Exhausted);
    }
}
