//! The model ↔ harness tool seam.
//!
//! A [`ToolSpec`] carries the name and JSON schema advertised to the model; the
//! real async body runs in [`ToolFn::call`]. This replaces the aisdk `#[tool]`
//! descriptor that spike 01 (`docs/spike/01-aisdk-tool-seam.md`) used purely as
//! a schema carrier; the advertised schemas are unchanged (pinned by
//! `tests/schema_snapshot.rs`).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use rk_constrain::{Policy, ToolDispatch};
use rk_observe::ToolOutcome;
use serde_json::Value;

/// Object-safe plugin seam (ADR-0024): the registry holds heterogeneous tools
/// behind one type. Execution is `async`; status comes back structurally.
#[async_trait]
pub trait ToolFn: Send + Sync {
    /// Tool name surfaced to the model.
    fn name(&self) -> &str;
    /// JSON schema advertised to the model.
    fn schema(&self) -> Value;
    /// Execute. Policy vetting already happened in [`ToolRegistry::dispatch`].
    async fn call(&self, args: Value) -> ToolOutcome;
}

type BoxFut = Pin<Box<dyn Future<Output = Result<String, crate::error::ToolError>> + Send>>;
type AsyncInvoke = Box<dyn Fn(Value) -> BoxFut + Send + Sync>;

/// What the model is told about a tool: its name and JSON-schema `input_schema`.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    /// Tool name surfaced to the model.
    pub name: String,
    /// JSON schema of the tool's arguments.
    pub schema: Value,
}

impl ToolSpec {
    /// A spec for a tool whose arguments are all required strings, in `params` order.
    pub fn strings(name: &str, params: &[&str]) -> Self {
        let properties: serde_json::Map<String, Value> = params
            .iter()
            .map(|p| ((*p).to_string(), serde_json::json!({ "type": "string" })))
            .collect();
        Self {
            name: name.to_string(),
            schema: serde_json::json!({
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "properties": properties,
                "required": params,
                "title": "Function",
                "type": "object",
            }),
        }
    }
}

/// Adapts a [`ToolSpec`] + an async body into a [`ToolFn`].
pub struct FnTool {
    spec: ToolSpec,
    invoke: AsyncInvoke,
}

impl FnTool {
    /// Build from a spec and an async invoke closure.
    pub fn new<F, Fut>(spec: ToolSpec, invoke: F) -> Self
    where
        F: Fn(Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<String, crate::error::ToolError>> + Send + 'static,
    {
        Self {
            spec,
            invoke: Box::new(move |args| Box::pin(invoke(args))),
        }
    }
}

#[async_trait]
impl ToolFn for FnTool {
    fn name(&self) -> &str {
        &self.spec.name
    }

    fn schema(&self) -> Value {
        self.spec.schema.clone()
    }

    async fn call(&self, args: Value) -> ToolOutcome {
        match (self.invoke)(args).await {
            Ok(s) => ToolOutcome::ok(s),
            Err(e) => crate::error::outcome_from_error(e),
        }
    }
}

/// Holds registered tools and the policy that vets every call. Implements the
/// `constrain::ToolDispatch` seam the kernel consumes.
pub struct ToolRegistry {
    tools: HashMap<String, Box<dyn ToolFn>>,
    policy: Arc<dyn Policy>,
    tracer: Option<Arc<rk_observe::Tracer>>,
}

impl ToolRegistry {
    /// New empty registry guarded by `policy`.
    pub fn new(policy: Arc<dyn Policy>) -> Self {
        Self {
            tools: HashMap::new(),
            policy,
            tracer: None,
        }
    }

    /// Attach a tracer so each dispatch is recorded into the turn's `Episode`.
    pub fn with_tracer(mut self, tracer: Arc<rk_observe::Tracer>) -> Self {
        self.tracer = Some(tracer);
        self
    }

    /// Register a tool under its own name.
    pub fn insert(&mut self, tool: Box<dyn ToolFn>) {
        self.tools.insert(tool.name().to_string(), tool);
    }
}

#[async_trait]
impl ToolDispatch for ToolRegistry {
    async fn dispatch(&self, name: &str, args: Value) -> ToolOutcome {
        // Keep a copy for the tracer before `args` is moved into the tool body.
        let recorded = self.tracer.as_ref().map(|_| args.clone());

        // Policy vets BEFORE the tool body runs (ADR-0007); on a block we never
        // reach `ToolFn::call`. The block reason is the PolicyError's structured
        // Display — feed does not match on specific variants.
        let outcome = if let Err(e) = self.policy.before_tool(name, &args).await {
            ToolOutcome::blocked(e.to_string())
        } else {
            match self.tools.get(name) {
                Some(tool) => tool.call(args).await,
                None => crate::error::outcome_from_error(crate::error::ToolError::NotFound(
                    name.to_string(),
                )),
            }
        };

        if let Some(tracer) = &self.tracer {
            tracer.record_tool(name, recorded.unwrap_or(Value::Null), &outcome);
        }
        outcome
    }

    fn schemas(&self) -> Vec<(String, Value)> {
        let mut out: Vec<_> = self
            .tools
            .values()
            .map(|t| (t.name().to_string(), t.schema()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}
