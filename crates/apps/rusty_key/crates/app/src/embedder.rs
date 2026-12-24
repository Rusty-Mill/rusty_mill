//! The live embedding adapter (Phase 5). Wraps an [`rk_model::OpenAiCompatible`]
//! client pointed at an OpenAI-compatible embedding endpoint. This is the single
//! place a model client meets the [`Embedder`] seam.

use async_trait::async_trait;
use rk_feed::{Embedder, ToolError};
use rk_model::OpenAiCompatible;

/// Adapts an [`OpenAiCompatible`] embedding client to the [`Embedder`] seam.
pub struct ModelEmbedder {
    model: OpenAiCompatible,
}

impl ModelEmbedder {
    /// Wrap `model`.
    pub fn new(model: OpenAiCompatible) -> Self {
        Self { model }
    }
}

#[async_trait]
impl Embedder for ModelEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>, ToolError> {
        self.model
            .embed(text)
            .await
            .map_err(|e| ToolError::Other(e.to_string()))
    }
}
