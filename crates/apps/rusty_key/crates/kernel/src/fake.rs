//! `FakeLanguageModel` — a scripted [`ChatModel`] for offline, deterministic
//! tests (testing-strategy.md). [`crate::run_turn`] drives the genuine loop
//! (and the policy-vetting dispatcher) against it with no live provider.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use rk_model::{ChatModel, ModelError, Request, Step, ToolCall, Usage};
use serde_json::Value;

/// One unit of scripted model output.
#[derive(Debug, Clone)]
pub enum Scripted {
    /// Emit assistant text (ends the turn if it is the last content).
    Text(String),
    /// Request a tool call with `name`/`args`.
    ToolCall {
        /// Tool name.
        name: String,
        /// JSON arguments.
        args: Value,
    },
}

/// A model whose per-call responses are a fixed script.
#[derive(Debug, Clone)]
pub struct FakeLanguageModel {
    script: Arc<Mutex<VecDeque<Vec<Scripted>>>>,
    /// Optional per-call provider usage (P4). `None` ⇒ no usage reported, like a
    /// provider that omits it; the budget then falls back to its estimate.
    usage: Option<(usize, usize)>,
}

impl FakeLanguageModel {
    /// Build from an ordered list of per-call response batches.
    pub fn new(turns: Vec<Vec<Scripted>>) -> Self {
        Self {
            script: Arc::new(Mutex::new(turns.into_iter().collect())),
            usage: None,
        }
    }

    /// Report `(input_tokens, output_tokens)` on every response, simulating a
    /// provider that returns real usage (P4).
    pub fn with_usage(mut self, input_tokens: usize, output_tokens: usize) -> Self {
        self.usage = Some((input_tokens, output_tokens));
        self
    }

    /// Pop the next scripted batch (empty when the script is exhausted) and fold
    /// it into one [`Step`]: texts concatenate, tool calls get sequential ids.
    fn next_step(&self) -> Step {
        let batch = self
            .script
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pop_front()
            .unwrap_or_default();
        let mut step = Step {
            usage: Usage {
                input_tokens: self.usage.map(|(i, _)| i),
                output_tokens: self.usage.map(|(_, o)| o),
            },
            ..Step::default()
        };
        for item in batch {
            match item {
                Scripted::Text(t) => step.text.push_str(&t),
                Scripted::ToolCall { name, args } => {
                    let id = format!("fake-{}", step.tool_calls.len());
                    step.tool_calls.push(ToolCall { id, name, args });
                }
            }
        }
        step
    }
}

#[async_trait]
impl ChatModel for FakeLanguageModel {
    async fn step(&self, _request: &Request) -> Result<Step, ModelError> {
        Ok(self.next_step())
    }

    async fn step_streaming(
        &self,
        _request: &Request,
        on_text: &mut (dyn for<'s> FnMut(&'s str) + Send),
    ) -> Result<Step, ModelError> {
        let step = self.next_step();
        if !step.text.is_empty() {
            on_text(&step.text);
        }
        Ok(step)
    }
}
