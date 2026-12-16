pub mod aisf_stage;
pub mod anthropic;
pub mod azure_openai;
mod child;
pub mod claude_cli;
pub mod factory;
mod http;
pub mod mock;
pub mod openai_compat;

pub use aisf_stage::AisfStageBackend;
pub use anthropic::AnthropicBackend;
pub use azure_openai::AzureOpenAiBackend;
pub use claude_cli::ClaudeCliBackend;
pub use factory::build_backend;
pub use mock::MockBackend;
pub use openai_compat::OpenAiCompatBackend;

#[cfg(test)]
mod test_http;
