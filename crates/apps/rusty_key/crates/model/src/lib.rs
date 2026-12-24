#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]
//! `model` — the language-model port for rusty_key, replacing aisdk.
//!
//! [`ChatModel`] is one model *step*: a conversation plus advertised tools in,
//! text and/or tool calls plus usage out. The multi-step tool loop and policy
//! vetting stay in `rk-kernel`; this crate does no looping and knows no tools
//! beyond their schemas. [`OpenAiCompatible`] is the real adapter, built on
//! `rp-providers` (rusty_request + rusty_stream), so there is one OpenAI wire
//! implementation in the workspace, not two.

mod openai;

pub use openai::OpenAiCompatible;

use async_trait::async_trait;
use serde_json::Value;

/// Model errors (kept stringly on purpose: callers only display them).
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    /// The provider call failed (network, auth, upstream status, timeout).
    #[error("provider error: {0}")]
    Provider(String),
    /// The provider answered, but not with something we can use.
    #[error("bad model response: {0}")]
    Protocol(String),
}

/// A tool advertised to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    /// Tool name.
    pub name: String,
    /// JSON schema of the arguments.
    pub schema: Value,
}

/// A tool invocation requested by the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Provider-assigned call id, echoed back in [`Message::ToolResult`].
    pub id: String,
    /// Tool name.
    pub name: String,
    /// Parsed arguments (`{}` when the model sent none).
    pub args: Value,
}

/// One conversation message after the system prompt.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A user turn.
    User(String),
    /// A model turn, possibly requesting tools.
    Assistant {
        /// Text the model produced (may be empty).
        text: String,
        /// Tools it asked to run.
        tool_calls: Vec<ToolCall>,
    },
    /// The result of running a requested tool.
    ToolResult {
        /// Id of the [`ToolCall`] this answers.
        call_id: String,
        /// Rendered outcome.
        content: String,
    },
}

/// Input to one model step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Request {
    /// System prompt (omitted from the wire when empty).
    pub system: String,
    /// Conversation so far.
    pub messages: Vec<Message>,
    /// Tools the model may call (none = plain completion).
    pub tools: Vec<ToolDef>,
}

/// Real provider token usage; `None` = the provider did not report it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Prompt tokens billed.
    pub input_tokens: Option<usize>,
    /// Completion tokens generated.
    pub output_tokens: Option<usize>,
}

/// What the model produced in one step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Step {
    /// Text produced (accumulated, when streamed).
    pub text: String,
    /// Tool calls requested; empty means the model is done.
    pub tool_calls: Vec<ToolCall>,
    /// Usage for this step.
    pub usage: Usage,
}

/// One model step. Implemented by [`OpenAiCompatible`] and by test fakes.
#[async_trait]
pub trait ChatModel: Send + Sync + 'static {
    /// Run one step to completion.
    async fn step(&self, request: &Request) -> Result<Step, ModelError>;

    /// Run one step, passing each text delta to `on_text` as it arrives; the
    /// returned [`Step`] holds the accumulated text.
    async fn step_streaming(
        &self,
        request: &Request,
        on_text: &mut (dyn for<'s> FnMut(&'s str) + Send),
    ) -> Result<Step, ModelError>;
}
