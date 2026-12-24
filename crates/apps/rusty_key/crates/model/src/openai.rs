//! [`ChatModel`] over an OpenAI-compatible endpoint, via `rp-providers`.

use std::sync::Arc;

use async_trait::async_trait;
use rp_core::{
    ChatChunk, ChatMessage, ChatRequest, ChatResponse, EmbeddingsInput, EmbeddingsRequest,
    FunctionCall, MessageContent, Provider, ProviderError, Role, Tool, ToolCall as WireToolCall,
    Usage as WireUsage,
};
use rp_providers::OpenAiCompatibleProvider;
use rusty_stream::StreamExt;
use serde_json::{json, Value};

use crate::{ChatModel, Message, ModelError, Request, Step, ToolCall, Usage};

/// An OpenAI-compatible chat + embeddings client for one model name.
#[derive(Clone)]
pub struct OpenAiCompatible {
    provider: Arc<OpenAiCompatibleProvider>,
    model: String,
}

impl OpenAiCompatible {
    /// `base_url` is the API root (e.g. `https://api.openai.com/v1`).
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            provider: Arc::new(
                OpenAiCompatibleProvider::new("openai", base_url, api_key).with_stream_usage(),
            ),
            model: model.into(),
        }
    }

    /// Embed `text` with this client's model.
    pub async fn embed(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        let req = EmbeddingsRequest {
            model: self.model.clone(),
            input: EmbeddingsInput::Single(text.to_string()),
            encoding_format: None,
            dimensions: None,
        };
        let resp = self
            .provider
            .embeddings(&req, &self.model, None)
            .await
            .map_err(provider_err)?;
        resp.data
            .into_iter()
            .next()
            .map(|d| d.embedding)
            .ok_or_else(|| ModelError::Protocol("empty embedding response".into()))
    }

    fn wire_request(&self, request: &Request, stream: bool) -> Result<ChatRequest, ModelError> {
        let mut messages = Vec::with_capacity(request.messages.len() + 1);
        if !request.system.is_empty() {
            messages.push(ChatMessage::system(request.system.clone()));
        }
        messages.extend(request.messages.iter().map(wire_message));
        let tools: Vec<Tool> = request
            .tools
            .iter()
            .map(|t| {
                serde_json::from_value(json!({
                    "type": "function",
                    "function": { "name": t.name, "parameters": t.schema },
                }))
                .map_err(|e| ModelError::Protocol(e.to_string()))
            })
            .collect::<Result<_, _>>()?;
        // `ChatRequest` has dozens of optional router fields and no `Default`;
        // deserialising names only what we set and lets the rest default.
        serde_json::from_value(json!({
            "model": self.model,
            "messages": messages,
            "stream": stream,
            "tools": (!tools.is_empty()).then_some(tools),
        }))
        .map_err(|e| ModelError::Protocol(e.to_string()))
    }
}

fn wire_message(m: &Message) -> ChatMessage {
    match m {
        Message::User(text) => ChatMessage::user(text.clone()),
        Message::Assistant { text, tool_calls } => {
            let mut msg = ChatMessage::assistant(text.clone());
            if !tool_calls.is_empty() {
                msg.tool_calls = Some(
                    tool_calls
                        .iter()
                        .map(|c| WireToolCall {
                            id: c.id.clone(),
                            kind: "function".into(),
                            function: FunctionCall {
                                name: c.name.clone(),
                                arguments: c.args.to_string(),
                            },
                        })
                        .collect(),
                );
            }
            msg
        }
        Message::ToolResult { call_id, content } => ChatMessage {
            role: Role::Tool,
            content: Some(MessageContent::text(content.clone())),
            tool_call_id: Some(call_id.clone()),
            ..ChatMessage::user("")
        },
    }
}

fn provider_err(e: ProviderError) -> ModelError {
    ModelError::Provider(e.to_string())
}

fn usage(u: Option<&WireUsage>) -> Usage {
    Usage {
        input_tokens: u.map(|u| u.prompt_tokens as usize),
        output_tokens: u.map(|u| u.completion_tokens as usize),
    }
}

fn parse_args(raw: &str) -> Result<Value, ModelError> {
    if raw.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(raw).map_err(|e| ModelError::Protocol(format!("tool arguments: {e}")))
}

fn step_from_response(resp: ChatResponse) -> Result<Step, ModelError> {
    let usage = usage(resp.usage.as_ref());
    let msg = resp
        .choices
        .into_iter()
        .next()
        .ok_or_else(|| ModelError::Protocol("response has no choices".into()))?
        .message;
    let text = match msg.content {
        Some(MessageContent::Text(t)) => t,
        _ => String::new(),
    };
    let tool_calls = msg
        .tool_calls
        .unwrap_or_default()
        .into_iter()
        .map(|c| {
            Ok(ToolCall {
                id: c.id,
                name: c.function.name,
                args: parse_args(&c.function.arguments)?,
            })
        })
        .collect::<Result<_, ModelError>>()?;
    Ok(Step {
        text,
        tool_calls,
        usage,
    })
}

/// Tool call being assembled from streamed deltas.
#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

#[derive(Default)]
struct StreamAcc {
    text: String,
    calls: Vec<PartialCall>,
    usage: Option<WireUsage>,
    finished: bool,
}

impl StreamAcc {
    /// Fold in one chunk; returns the text it added (to forward to the caller).
    fn push(&mut self, chunk: ChatChunk) -> String {
        let mut added = String::new();
        if chunk.usage.is_some() {
            self.usage = chunk.usage;
        }
        for choice in chunk.choices {
            self.finished |= choice.finish_reason.is_some();
            if let Some(delta) = choice.delta.content.filter(|d| !d.is_empty()) {
                added.push_str(&delta);
                self.text.push_str(&delta);
            }
            for d in choice.delta.tool_calls.unwrap_or_default() {
                let i = d.index as usize;
                if self.calls.len() <= i {
                    self.calls.resize_with(i + 1, PartialCall::default);
                }
                let call = &mut self.calls[i];
                if let Some(id) = d.id {
                    call.id = id;
                }
                if let Some(f) = d.function {
                    call.name.push_str(&f.name.unwrap_or_default());
                    call.args.push_str(&f.arguments.unwrap_or_default());
                }
            }
        }
        added
    }

    fn finish(self) -> Result<Step, ModelError> {
        if !self.finished {
            return Err(ModelError::Protocol(
                "stream ended without a finish_reason".into(),
            ));
        }
        let tool_calls = self
            .calls
            .into_iter()
            .map(|c| {
                Ok(ToolCall {
                    id: c.id,
                    name: c.name,
                    args: parse_args(&c.args)?,
                })
            })
            .collect::<Result<_, ModelError>>()?;
        Ok(Step {
            text: self.text,
            tool_calls,
            usage: usage(self.usage.as_ref()),
        })
    }
}

#[async_trait]
impl ChatModel for OpenAiCompatible {
    async fn step(&self, request: &Request) -> Result<Step, ModelError> {
        let wire = self.wire_request(request, false)?;
        let resp = self
            .provider
            .chat(&wire, &self.model, None)
            .await
            .map_err(provider_err)?;
        step_from_response(resp)
    }

    async fn step_streaming(
        &self,
        request: &Request,
        on_text: &mut (dyn for<'s> FnMut(&'s str) + Send),
    ) -> Result<Step, ModelError> {
        let wire = self.wire_request(request, true)?;
        let mut stream = self
            .provider
            .chat_stream(&wire, &self.model, None)
            .await
            .map_err(provider_err)?;
        let mut acc = StreamAcc::default();
        while let Some(chunk) = stream.next().await {
            let added = acc.push(chunk.map_err(provider_err)?);
            if !added.is_empty() {
                on_text(&added);
            }
        }
        acc.finish()
    }
}
