#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]
//! `kernel` — the bounded tool loop over [`rk_model::ChatModel`], dispatching
//! through the abstract `constrain::ToolDispatch` seam (ARCHITECTURE §4-5, §54).
//!
//! The model port does one step; this crate owns the loop. Each requested tool
//! runs through [`ToolDispatch`], so policy vetting stays in one place and the
//! structural `rk_observe::ToolOutcome` is rendered exactly once, here, into the
//! text the model reads.

#[cfg(feature = "fake")]
pub mod fake;

use std::sync::Arc;

use rk_constrain::ToolDispatch;
use rk_model::{ChatModel, Message, ModelError, Request, Step, ToolDef};

/// Kernel errors (ADR-0023).
#[derive(Debug, thiserror::Error)]
pub enum KernelError {
    /// The underlying model/provider failed.
    #[error("model error: {0}")]
    Model(String),
}

impl From<ModelError> for KernelError {
    fn from(e: ModelError) -> Self {
        Self::Model(e.to_string())
    }
}

/// Real provider token usage for a turn (P4). `None` fields mean the provider
/// did not report usage (e.g. the offline fake); callers fall back to their
/// heuristic estimate so compaction still works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TurnUsage {
    /// Prompt/input tokens the provider billed — the real context-window pressure.
    pub input_tokens: Option<usize>,
    /// Completion/output tokens generated.
    pub output_tokens: Option<usize>,
}

/// Add `b` to `a`, keeping `None` only when neither side reported.
fn add(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    match (a, b) {
        (None, None) => None,
        (x, y) => Some(x.unwrap_or(0) + y.unwrap_or(0)),
    }
}

impl TurnUsage {
    fn absorb(&mut self, step: &Step) {
        self.input_tokens = add(self.input_tokens, step.usage.input_tokens);
        self.output_tokens = add(self.output_tokens, step.usage.output_tokens);
    }
}

/// Token sink for the streaming loop.
type OnToken<'a> = &'a mut (dyn for<'s> FnMut(&'s str) + Send);

/// The loop, bounded by `max_steps` model calls (ADR-0039, the P0 safety
/// floor): a model that calls tools indefinitely stops at the cap, returning no
/// final answer, which `compose::CleanTermination` classifies as a failed turn.
async fn drive<M: ChatModel>(
    model: &M,
    system: &str,
    user_prompt: &str,
    dispatch: &Arc<dyn ToolDispatch>,
    max_steps: usize,
    mut on_token: Option<OnToken<'_>>,
) -> Result<(String, TurnUsage), KernelError> {
    let mut request = Request {
        system: system.to_string(),
        messages: vec![Message::User(user_prompt.to_string())],
        tools: dispatch
            .schemas()
            .into_iter()
            .map(|(name, schema)| ToolDef { name, schema })
            .collect(),
    };
    let mut usage = TurnUsage::default();
    for _ in 0..max_steps {
        let step = match on_token.as_deref_mut() {
            Some(sink) => model.step_streaming(&request, sink).await?,
            None => model.step(&request).await?,
        };
        usage.absorb(&step);
        if step.tool_calls.is_empty() {
            return Ok((step.text, usage));
        }
        request.messages.push(Message::Assistant {
            text: step.text,
            tool_calls: step.tool_calls.clone(),
        });
        for call in step.tool_calls {
            let outcome = dispatch.dispatch(&call.name, call.args).await;
            request.messages.push(Message::ToolResult {
                call_id: call.id,
                content: outcome.render(),
            });
        }
    }
    Ok((String::new(), usage))
}

/// Run one user turn to completion. Each tool call is vetted + executed via
/// `dispatch`; the loop is bounded by `max_steps` (the P0 safety floor).
/// Returns the final text and the provider's real token usage (P4), summed
/// over the steps taken.
pub async fn run_turn<M: ChatModel>(
    model: M,
    system: &str,
    user_prompt: &str,
    dispatch: Arc<dyn ToolDispatch>,
    max_steps: usize,
) -> Result<(String, TurnUsage), KernelError> {
    drive(&model, system, user_prompt, &dispatch, max_steps, None).await
}

/// A single no-tools completion (system + prompt → text). Used for the post-turn
/// memory work — consolidation and grooming JSON emits (PRD 03) — which do not
/// dispatch tools.
pub async fn complete<M: ChatModel>(
    model: M,
    system: &str,
    prompt: &str,
) -> Result<String, KernelError> {
    let request = Request {
        system: system.to_string(),
        messages: vec![Message::User(prompt.to_string())],
        tools: Vec::new(),
    };
    Ok(model.step(&request).await?.text)
}

/// Run one user turn with streaming. Identical dispatch semantics to
/// [`run_turn`], but each text delta is handed to `on_token` as it arrives;
/// returns the accumulated final text and the provider's real token usage (P4).
pub async fn stream_turn<M: ChatModel>(
    model: M,
    system: &str,
    user_prompt: &str,
    dispatch: Arc<dyn ToolDispatch>,
    max_steps: usize,
    mut on_token: impl FnMut(&str) + Send,
) -> Result<(String, TurnUsage), KernelError> {
    let sink: OnToken<'_> = &mut on_token;
    drive(
        &model,
        system,
        user_prompt,
        &dispatch,
        max_steps,
        Some(sink),
    )
    .await
}
